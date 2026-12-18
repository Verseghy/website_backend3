//! The sign-in throttle on its table (ADR 0023 §3): a locked key never
//! reaches the check of its secret, shown with a counting stub; failures add
//! up to the lock and a success removes them; attempts that run at the same
//! time learn no more than the rules allow; one address has one counter
//! however it is spelt, and the table holds only its hash. A client address
//! is refused the same way once its window is full, whatever the attempts
//! named, and a success does not empty it; the addresses of one IPv6 /64
//! network share a window (ADR 0050 §3). A counted failure says what it
//! locked. The purge removes exactly the rows that no longer count, and keeps
//! one that a failure renews at the same time. The use of a reset link ends
//! the lock of its account's address with its transaction, and no other
//! counter, keeps the failures of the client, and never waits for a counter
//! that another transaction holds (ADR 0066 §3). An account's lock is read as
//! a sign-in would meet it, and „Zárolás feloldása” forgets the key's failures,
//! whether they lock it or not, with its transaction, after a failure being
//! recorded, and leaves every other counter and the failures of every client
//! (ADR 0006 §5, ADR 0023 §3).
//!
//! The rules themselves are tested in `src/domain/throttle.rs`, and the
//! sign-ins through HTTP in `tests/requests/auth_throttle.rs`. Every e-mail
//! address is invented, and the client addresses come from the documentation
//! ranges of RFC 5737 and RFC 3849.

use std::{
    net::IpAddr,
    num::{NonZeroU16, NonZeroU32},
    time::Duration,
};

use backend3::{
    app::App,
    domain::throttle::{AccountThrottle, AddressThrottle, Failures, Locked, ThrottleKey},
    models::{
        login_throttle::{
            Purged, account_lock, clear_account_lock, end_lock, purge_expired, record_failure,
            reset, throttle_check,
        },
        login_throttle_accounts, login_throttle_addresses,
    },
    settings::LoginThrottleSettings,
};
use chrono::{DateTime, TimeDelta, Utc};
use loco_rs::app::Hooks;
use sea_orm::{
    ConnectionTrait, DatabaseConnection, EntityTrait, IntoActiveModel, TransactionTrait,
};
use tokio::time::timeout;

use crate::support::{
    concurrent::{commit_once_one_waits, with_second_pool},
    time_limit, with_app,
};

/// The values of ADR 0023 §3, as every committed configuration writes them.
fn rules() -> LoginThrottleSettings {
    let secs = |value| NonZeroU32::new(value).expect("positive");
    let failures = |value| NonZeroU16::new(value).expect("positive");
    LoginThrottleSettings {
        account: AccountThrottle::new(failures(5), secs(60), secs(900), secs(86_400))
            .expect("valid"),
        address: AddressThrottle::new(failures(20), secs(900)),
    }
}

fn now() -> DateTime<Utc> {
    "2026-12-07T08:00:00Z".parse().expect("RFC 3339")
}

/// Passes `key` through the throttle at `at` with a stub in place of the
/// password verification, and returns whether the stub ran, or the lock.
async fn attempt(
    db: &DatabaseConnection,
    key: &ThrottleKey,
    at: DateTime<Utc>,
) -> (u32, Result<(), Locked>) {
    attempt_from(db, None, key, at).await
}

/// [`attempt`] from the client address `client`.
async fn attempt_from(
    db: &DatabaseConnection,
    client: Option<IpAddr>,
    key: &ThrottleKey,
    at: DateTime<Utc>,
) -> (u32, Result<(), Locked>) {
    let mut verifications = 0;
    let checked = throttle_check(db, rules(), at, key, client, || {
        verifications += 1;
        async { Ok(()) }
    })
    .await
    .expect("query");
    (verifications, checked)
}

/// Counts a failure of `key` at `at` on a transaction of its own.
async fn fail(
    db: &DatabaseConnection,
    key: &ThrottleKey,
    at: DateTime<Utc>,
) -> Result<Failures, Locked> {
    fail_from(db, None, key, at).await
}

/// [`fail`] from the client address `client`. A refused failure is rolled
/// back, as the sign-in does.
async fn fail_from(
    db: &DatabaseConnection,
    client: Option<IpAddr>,
    key: &ThrottleKey,
    at: DateTime<Utc>,
) -> Result<Failures, Locked> {
    let txn = db.begin().await.expect("begin");
    let recorded = record_failure(&txn, rules(), at, key, client)
        .await
        .expect("write");
    if recorded.is_ok() {
        txn.commit().await.expect("commit");
    } else {
        txn.rollback().await.expect("roll back");
    }
    recorded.map(|counted| counted.failures)
}

/// Fails `count` attempts from `client` at `at`, each for another address.
async fn fill(db: &DatabaseConnection, client: IpAddr, count: u32, at: DateTime<Utc>) {
    for number in 0..count {
        let key = ThrottleKey::email(&format!("{number}@example.test"));
        let counted = fail_from(db, Some(client), &key, at).await;
        counted.expect("counted");
    }
}

/// The stored failures of every client address.
async fn clients(db: &DatabaseConnection) -> Vec<login_throttle_addresses::Model> {
    login_throttle_addresses::Entity::find()
        .all(db)
        .await
        .expect("read the failures")
}

/// Every stored counter.
async fn counters(db: &DatabaseConnection) -> Vec<login_throttle_accounts::Model> {
    login_throttle_accounts::Entity::find()
        .all(db)
        .await
        .expect("read the counters")
}

#[tokio::test]
async fn a_locked_key_is_refused_before_its_secret_is_verified() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let key = ThrottleKey::email("zarolt@example.test");
        for count in 1..=5 {
            assert_eq!(attempt(db, &key, now()).await, (1, Ok(())), "{count}");
            assert_eq!(
                fail(db, &key, now()).await,
                Ok(Failures {
                    count,
                    last_failed_at: now()
                })
            );
        }
        let until = now() + TimeDelta::minutes(1);
        assert_eq!(
            attempt(db, &key, now()).await,
            (0, Err(Locked { until })),
            "no verification while locked"
        );
        // Another address is not affected, and the lock ends by itself.
        let other = ThrottleKey::email("masik@example.test");
        assert_eq!(attempt(db, &other, now()).await, (1, Ok(())));
        assert_eq!(attempt(db, &key, until).await, (1, Ok(())));
        // The next failure locks for twice as long.
        assert_eq!(fail(db, &key, until).await.expect("counted").count, 6);
        let doubled = until + TimeDelta::minutes(2);
        assert_eq!(
            attempt(db, &key, until).await,
            (0, Err(Locked { until: doubled }))
        );
    })
    .await;
}

#[tokio::test]
async fn attempts_at_the_same_time_learn_no_more_than_the_rules_allow() {
    // A burst passes the check before any of it has failed. Five wrong
    // secrets are answered; after them the key is locked, and neither a
    // wrong nor a right secret of the same burst is.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let key = ThrottleKey::email("roham@example.test");
        for _ in 0..8 {
            assert_eq!(attempt(db, &key, now()).await, (1, Ok(())));
        }
        for count in 1..=5 {
            assert_eq!(fail(db, &key, now()).await.expect("counted").count, count);
        }
        let locked = Locked {
            until: now() + TimeDelta::minutes(1),
        };
        let before = counters(db).await;
        // An attempt that began a little earlier sees the lock as well.
        for at in [now(), now() - TimeDelta::seconds(5)] {
            assert_eq!(fail(db, &key, at).await, Err(locked));
            let txn = db.begin().await.expect("begin");
            assert_eq!(
                reset(&txn, rules(), at, &key, None).await.expect("write"),
                Err(locked)
            );
            txn.rollback().await.expect("roll back");
        }
        assert_eq!(counters(db).await, before, "the lock did not change");
    })
    .await;
}

#[tokio::test]
async fn a_success_removes_the_counter_with_its_transaction() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let key = ThrottleKey::email("siker@example.test");
        for _ in 0..4 {
            fail(db, &key, now()).await.expect("counted");
        }
        // Rolled back with the success it belongs to, then committed.
        for (commit, left) in [(false, 1), (true, 0)] {
            let txn = db.begin().await.expect("begin");
            let removed = reset(&txn, rules(), now(), &key, None)
                .await
                .expect("write");
            assert_eq!(removed, Ok(()));
            if commit {
                txn.commit().await.expect("commit");
            } else {
                txn.rollback().await.expect("roll back");
            }
            assert_eq!(counters(db).await.len(), left, "commit: {commit}");
        }
        assert_eq!(fail(db, &key, now()).await.expect("counted").count, 1);
        // Without a counter there is nothing to remove.
        let txn = db.begin().await.expect("begin");
        let unknown = ThrottleKey::email("nincs@example.test");
        let removed = reset(&txn, rules(), now(), &unknown, None)
            .await
            .expect("write");
        assert_eq!(removed, Ok(()));
    })
    .await;
}

#[tokio::test]
async fn every_spelling_that_finds_the_account_shares_its_counter() {
    // PostgreSQL's `lower()` maps both U+0130 (İ) and U+212A (the Kelvin
    // sign) to plain ASCII letters, so these spellings all find the account
    // `kiss@example.test` (`users::Model::find_live_by_email`). Rust's
    // `to_lowercase` gives the first another text.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let spellings = [
            "kiss@example.test",
            "KISS@Example.Test",
            "k\u{130}ss@example.test",
            "\u{212a}iss@example.test",
        ];
        for (count, email) in (1..).zip(spellings) {
            let counted = fail(db, &ThrottleKey::email(email), now()).await;
            assert_eq!(counted.expect("counted").count, count, "{email}");
        }
        assert_eq!(counters(db).await.len(), 1);

        // Locked in one spelling, the address is locked in all of them: the
        // check finds the counter, and so does a success that came too late.
        let fifth = fail(db, &ThrottleKey::email(spellings[0]), now()).await;
        assert_eq!(fifth.expect("counted").count, 5);
        let until = now() + TimeDelta::minutes(1);
        for email in spellings {
            let key = ThrottleKey::email(email);
            let locked = Err(Locked { until });
            assert_eq!(attempt(db, &key, now()).await, (0, locked), "{email}");
            let txn = db.begin().await.expect("begin");
            let late = reset(&txn, rules(), now(), &key, None)
                .await
                .expect("write");
            assert_eq!(late, locked, "{email}");
            txn.rollback().await.expect("roll back");
        }
    })
    .await;
}

#[tokio::test]
async fn truncate_removes_every_counter() {
    with_app(|_router, ctx| async move {
        fill(&ctx.db, "192.0.2.7".parse().expect("IPv4"), 1, now()).await;
        assert_eq!(counters(&ctx.db).await.len(), 1);
        assert_eq!(clients(&ctx.db).await.len(), 1);
        App::truncate(&ctx).await.expect("truncate");
        assert_eq!(counters(&ctx.db).await, []);
        assert_eq!(clients(&ctx.db).await, []);
    })
    .await;
}

#[tokio::test]
async fn a_client_with_twenty_failures_is_refused_before_any_secret_is_verified() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let client: IpAddr = "2001:db8::7".parse().expect("IPv6");
        let fresh = ThrottleKey::email("uj@example.test");
        // Twenty addresses, one failure each, so none of them is locked.
        let first = now() - TimeDelta::minutes(5);
        fill(db, client, 1, first).await;
        for number in 1..20 {
            let key = ThrottleKey::email(&format!("{number}@example.test"));
            let checked = attempt_from(db, Some(client), &key, now()).await;
            assert_eq!(checked, (1, Ok(())), "{number}");
            let counted = fail_from(db, Some(client), &key, now()).await;
            assert_eq!(counted.expect("counted").count, 1, "{number}");
        }

        // The 21st is refused, whatever it names, and counts nowhere: not
        // at the check, and not when it was already being verified.
        let until = first + TimeDelta::minutes(15);
        let locked = Err(Locked { until });
        let before = (counters(db).await, clients(db).await);
        let refused = attempt_from(db, Some(client), &fresh, now()).await;
        assert_eq!(refused, (0, locked));
        let late = fail_from(db, Some(client), &fresh, now()).await;
        assert_eq!(late, Err(Locked { until }));
        let txn = db.begin().await.expect("begin");
        let late = reset(&txn, rules(), now(), &fresh, Some(client)).await;
        assert_eq!(late.expect("write"), locked);
        txn.rollback().await.expect("roll back");
        assert_eq!((counters(db).await, clients(db).await), before);

        // Another client, and one whose address is not known, are not.
        let other = "2001:db8:0:1::7".parse().ok();
        for client in [other, None] {
            let checked = attempt_from(db, client, &fresh, now()).await;
            assert_eq!(checked, (1, Ok(())), "{client:?}");
        }
        // The window has room once the first failure is 15 minutes old.
        let checked = attempt_from(db, Some(client), &fresh, until).await;
        assert_eq!(checked, (1, Ok(())));
    })
    .await;
}

#[tokio::test]
async fn an_ipv4_address_and_an_ipv6_64_have_one_row_each() {
    // ADR 0050 §3. A /64 is stored without host bits, whichever of its
    // addresses failed, and an IPv4 address the same way in either form.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for client in [
            "2001:db8:0:7::1",
            "2001:db8:0:7:ffff:ffff:ffff:ffff",
            "2001:db8:0:8::1",
            "192.0.2.7",
            "::ffff:192.0.2.7",
            "192.0.2.8",
        ] {
            let address = client.parse().expect("an address");
            fill(db, address, 1, now()).await;
            // Five failures would lock the e-mail address that `fill` names,
            // before the sixth client. A success removes its counter and
            // keeps the failures of the client.
            let key = ThrottleKey::email("0@example.test");
            let txn = db.begin().await.expect("begin");
            let removed = reset(&txn, rules(), now(), &key, Some(address)).await;
            assert_eq!(removed.expect("write"), Ok(()), "{client}");
            txn.commit().await.expect("commit");
        }
        let mut stored: Vec<_> = clients(db)
            .await
            .into_iter()
            .map(|client| (client.address.to_string(), client.failed_at.len()))
            .collect();
        stored.sort_unstable();
        let expected = [
            ("192.0.2.7/32", 2),
            ("192.0.2.8/32", 1),
            ("2001:db8:0:7::/64", 2),
            ("2001:db8:0:8::/64", 1),
        ]
        .map(|(network, failures)| (network.to_owned(), failures));
        assert_eq!(stored, expected);
    })
    .await;
}

#[tokio::test]
async fn ending_a_lock_forgets_its_failures_with_its_transaction_and_waits_for_nobody() {
    // The use of a reset link ends the lock of its account's address
    // (ADR 0066 §3).
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let client: IpAddr = "192.0.2.7".parse().expect("IPv4");
        let key = ThrottleKey::email("zarolt@example.test");
        for _ in 0..5 {
            fail_from(db, Some(client), &key, now())
                .await
                .expect("counted");
        }
        let until = now() + TimeDelta::minutes(1);
        assert_eq!(attempt(db, &key, now()).await, (0, Err(Locked { until })));

        // In another spelling of the address, and only with the transaction
        // of the success it belongs to.
        let spelt = ThrottleKey::email("ZAROLT@Example.Test");
        for (commit, left) in [(false, 1), (true, 0)] {
            let txn = db.begin().await.expect("begin");
            assert!(end_lock(&txn, &spelt).await.expect("write"));
            if commit {
                txn.commit().await.expect("commit");
            } else {
                txn.rollback().await.expect("roll back");
            }
            assert_eq!(counters(db).await.len(), left, "commit: {commit}");
        }
        assert_eq!(attempt(db, &key, now()).await, (1, Ok(())));
        // The failures of the client stay.
        assert_eq!(clients(db).await[0].failed_at, [now(); 5]);
        // Without a counter there is nothing to end.
        let txn = db.begin().await.expect("begin");
        assert!(!end_lock(&txn, &key).await.expect("write"));
        txn.rollback().await.expect("roll back");

        // A failure that is being recorded holds the counter's row: the
        // counter is left as that failure leaves it, at once.
        fail(db, &key, now()).await.expect("counted");
        let holder = db.begin().await.expect("begin");
        let counted = record_failure(&holder, rules(), now(), &key, None).await;
        let counted = counted.expect("write").expect("not locked");
        assert_eq!(counted.failures.count, 2);
        let txn = db.begin().await.expect("begin");
        let ended = timeout(time_limit(Duration::from_secs(5)), end_lock(&txn, &key)).await;
        assert!(!ended.expect("no wait for the row").expect("write"));
        txn.rollback().await.expect("roll back");
        holder.commit().await.expect("commit");
        assert_eq!(counters(db).await[0].failures, 2);
    })
    .await;
}

#[tokio::test]
async fn ending_a_lock_leaves_every_other_counter() {
    // Only the counter of the account's own address goes (ADR 0066 §3):
    // another address and a reset link keep their locks and their failures.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let key = ThrottleKey::email("zarolt@example.test");
        let others = [
            ThrottleKey::email("masik@example.test"),
            ThrottleKey::reset_link([7; 32]),
        ];
        for locked in std::iter::once(&key).chain(&others) {
            for _ in 0..5 {
                fail(db, locked, now()).await.expect("counted");
            }
        }
        let until = now() + TimeDelta::minutes(1);

        let txn = db.begin().await.expect("begin");
        assert!(end_lock(&txn, &key).await.expect("write"));
        txn.commit().await.expect("commit");

        assert_eq!(attempt(db, &key, now()).await, (1, Ok(())));
        for other in &others {
            assert_eq!(attempt(db, other, now()).await, (0, Err(Locked { until })));
        }
        let failures: Vec<_> = counters(db).await.iter().map(|c| c.failures).collect();
        assert_eq!(failures, [5, 5]);
    })
    .await;
}

#[tokio::test]
async fn a_success_keeps_the_failures_of_its_client() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let client: IpAddr = "192.0.2.7".parse().expect("IPv4");
        let key = ThrottleKey::email("0@example.test");
        fill(db, client, 3, now()).await;
        let before = clients(db).await;
        assert_eq!(before[0].failed_at, [now(); 3]);
        let txn = db.begin().await.expect("begin");
        let removed = reset(&txn, rules(), now(), &key, Some(client)).await;
        assert_eq!(removed.expect("write"), Ok(()));
        txn.commit().await.expect("commit");
        assert_eq!(counters(db).await.len(), 2, "only its own counter");
        assert_eq!(clients(db).await, before);
        // A failure without a client address counts on its key only.
        fail(db, &key, now()).await.expect("counted");
        assert_eq!(clients(db).await, before);
    })
    .await;
}

/// Clears the lock of `key` at `at` on a transaction of its own, and returns
/// the lock that it ended.
async fn clear(db: &DatabaseConnection, key: &ThrottleKey, at: DateTime<Utc>) -> Option<Locked> {
    let txn = db.begin().await.expect("begin");
    let ended = clear_account_lock(&txn, rules(), at, key).await;
    txn.commit().await.expect("commit");
    ended.expect("write")
}

#[tokio::test]
async fn an_account_lock_is_read_as_a_sign_in_meets_it() {
    // The end of a lock is not stored: it is computed from the counter at the
    // instant asked about, in every spelling of the address.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let key = ThrottleKey::email("zarolt@example.test");
        let spelt = ThrottleKey::email("Zarolt@EXAMPLE.test");
        let read = |at| account_lock(db, rules(), at, &spelt);
        assert_eq!(read(now()).await.expect("read"), None, "no counter");
        for count in 1..=4 {
            fail(db, &key, now()).await.expect("counted");
            assert_eq!(read(now()).await.expect("read"), None, "{count} failures");
        }
        fail(db, &key, now()).await.expect("counted");
        let until = now() + TimeDelta::minutes(1);
        assert_eq!(read(now()).await.expect("read"), Some(Locked { until }));
        assert_eq!(attempt(db, &key, now()).await, (0, Err(Locked { until })));
        // The lock ends by itself, and the read agrees with the attempt.
        assert_eq!(read(until).await.expect("read"), None);
        assert_eq!(attempt(db, &key, until).await, (1, Ok(())));
        // The read locks nothing: a transaction that holds the counter's row
        // does not hold it up.
        let holder = db.begin().await.expect("begin");
        record_failure(&holder, rules(), until, &key, None)
            .await
            .expect("write")
            .expect("not locked");
        let read = timeout(time_limit(Duration::from_secs(5)), read(now())).await;
        let until = Some(Locked { until });
        assert_eq!(read.expect("no wait for the row").expect("read"), until);
        holder.rollback().await.expect("roll back");
    })
    .await;
}

#[tokio::test]
async fn clearing_a_lock_forgets_its_failures_with_its_transaction_and_nothing_else() {
    // „Zárolás feloldása” (ADR 0006 §5, ADR 0023 §3): only the counter of the
    // account's own address goes, and a client whose window is full stays
    // refused for every address.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let client: IpAddr = "192.0.2.7".parse().expect("IPv4");
        let key = ThrottleKey::email("zarolt@example.test");
        let others = [
            ThrottleKey::email("masik@example.test"),
            ThrottleKey::reset_link([7; 32]),
        ];
        for _ in 0..5 {
            fail_from(db, Some(client), &key, now())
                .await
                .expect("counted");
        }
        for other in &others {
            for _ in 0..5 {
                fail(db, other, now()).await.expect("counted");
            }
        }
        fill(db, client, 15, now()).await;
        let before = clients(db).await;
        let until = now() + TimeDelta::minutes(1);

        // In another spelling of the address, and only with its transaction.
        let spelt = ThrottleKey::email("ZAROLT@example.test");
        for commit in [false, true] {
            let txn = db.begin().await.expect("begin");
            let ended = clear_account_lock(&txn, rules(), now(), &spelt).await;
            assert_eq!(ended.expect("write"), Some(Locked { until }), "{commit}");
            if commit {
                txn.commit().await.expect("commit");
            } else {
                txn.rollback().await.expect("roll back");
                assert_eq!(
                    account_lock(db, rules(), now(), &key).await.expect("read"),
                    Some(Locked { until })
                );
            }
        }
        assert_eq!(
            account_lock(db, rules(), now(), &key).await.expect("read"),
            None
        );
        // Every other counter keeps its failures and its lock.
        assert_eq!(
            counters(db).await.len(),
            2 + 15,
            "the others and the filled ones"
        );
        for other in &others {
            assert_eq!(attempt(db, other, now()).await, (0, Err(Locked { until })));
        }
        // The client's window is as full as it was: the account may sign in
        // from anywhere else, but not from there.
        assert_eq!(clients(db).await, before);
        assert_eq!(attempt(db, &key, now()).await, (1, Ok(())));
        let window = now() + TimeDelta::minutes(15);
        assert_eq!(
            attempt_from(db, Some(client), &key, now()).await,
            (0, Err(Locked { until: window }))
        );
    })
    .await;
}

#[tokio::test]
async fn clearing_without_a_running_lock_forgets_the_failures_too() {
    // Failures that lock nothing yet, and those of a lock that has ended, go
    // as a running lock's do, so the next failure counts from none: after an
    // unlock, an ended lock's failures would otherwise lock the key again at
    // once, and for twice as long.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let key = ThrottleKey::email("zarolt@example.test");
        assert_eq!(clear(db, &key, now()).await, None, "no counter");
        assert!(counters(db).await.is_empty(), "and none is made");
        for _ in 0..4 {
            fail(db, &key, now()).await.expect("counted");
        }
        assert_eq!(clear(db, &key, now()).await, None, "four failures");
        assert!(counters(db).await.is_empty(), "four failures forgotten");
        for _ in 0..5 {
            fail(db, &key, now()).await.expect("counted");
        }
        let until = now() + TimeDelta::minutes(1);
        assert_eq!(clear(db, &key, until).await, None, "a lock that has ended");
        assert!(counters(db).await.is_empty(), "its failures forgotten");
        // So the next failure counts from none and locks nothing.
        let counted = fail(db, &key, until).await.expect("counted");
        assert_eq!(counted.count, 1);
        assert_eq!(attempt(db, &key, until).await, (1, Ok(())));
    })
    .await;
}

#[tokio::test]
async fn clearing_waits_for_a_failure_being_recorded_and_ends_its_lock() {
    // The fifth failure is not committed yet when the unlock reads the
    // counter: it waits for that row and ends the lock that the failure put.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // References, which the second pool's closure copies.
        let key = &ThrottleKey::email("zarolt@example.test");
        for _ in 0..4 {
            fail(db, key, now()).await.expect("counted");
        }
        with_second_pool(&ctx.config.database.uri, 2, |pool| async move {
            let fifth = pool.begin().await.expect("begin");
            let counted = record_failure(&fifth, rules(), now(), key, None).await;
            let until = now() + TimeDelta::minutes(1);
            let counted = counted.expect("write").expect("not refused");
            assert!(counted.locks_account, "the fifth failure locks");
            let unlock = async {
                let txn = pool.begin().await.expect("begin");
                let ended = clear_account_lock(&txn, rules(), now(), key).await;
                txn.commit().await.expect("commit");
                ended.expect("write")
            };
            let (ended, ()) = tokio::join!(unlock, commit_once_one_waits(db, fifth));
            assert_eq!(ended, Some(Locked { until }));
        })
        .await;
        assert!(counters(db).await.is_empty(), "the counter is gone");
        assert_eq!(attempt(db, key, now()).await, (1, Ok(())));
    })
    .await;
}

#[tokio::test]
async fn the_lock_that_ends_later_is_answered() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let key = ThrottleKey::email("zarolt@example.test");
        for _ in 0..5 {
            fail(db, &key, now()).await.expect("counted");
        }
        let account = now() + TimeDelta::minutes(1);
        // The client's window ends first, then last.
        for (client, age, until) in [
            ("192.0.2.7", TimeDelta::seconds(870), account),
            (
                "192.0.2.8",
                TimeDelta::zero(),
                now() + TimeDelta::minutes(15),
            ),
        ] {
            let address = client.parse().expect("IPv4");
            fill(db, address, 20, now() - age).await;
            let refused = attempt_from(db, Some(address), &key, now()).await;
            assert_eq!(refused, (0, Err(Locked { until })), "{client}");
        }
    })
    .await;
}

#[tokio::test]
async fn failures_of_one_client_at_the_same_time_are_counted_one_by_one() {
    // The 20th failure is not committed yet when the 21st, for another
    // address, is recorded: it waits for the first one's row lock and then
    // finds the window full.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let client: IpAddr = "192.0.2.7".parse().expect("IPv4");
        fill(db, client, 19, now()).await;
        with_second_pool(&ctx.config.database.uri, 2, |pool| async move {
            let key = |email| ThrottleKey::email(email);
            let twentieth = pool.begin().await.expect("begin");
            let first = key("elso@example.test");
            record_failure(&twentieth, rules(), now(), &first, Some(client))
                .await
                .expect("write")
                .expect("the 20th failure");
            let second = key("masodik@example.test");
            let (refused, ()) = tokio::join!(
                fail_from(&pool, Some(client), &second, now()),
                commit_once_one_waits(&ctx.db, twentieth)
            );
            let until = now() + TimeDelta::minutes(15);
            assert_eq!(refused, Err(Locked { until }));
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_counted_failure_says_what_it_locked() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let client: IpAddr = "192.0.2.7".parse().expect("IPv4");
        fill(db, client, 14, now()).await;
        let (key, other) = ("zarolt@example.test", "masik@example.test");
        let mut locks = Vec::new();
        let txn = db.begin().await.expect("begin");
        // Failures 1 to 5 of one address and 15 to 19 of the client, then
        // the client's 20th for another address, and one without a client.
        for (email, client) in [(key, Some(client)); 5]
            .into_iter()
            .chain([(other, Some(client)), (other, None)])
        {
            let email = ThrottleKey::email(email);
            let recorded = record_failure(&txn, rules(), now(), &email, client).await;
            let counted = recorded.expect("write").expect("not locked");
            locks.push((counted.locks_account, counted.locks_address));
        }
        let mut expected = [(false, false); 7];
        expected[4].0 = true;
        expected[5].1 = true;
        assert_eq!(locks, expected);
        txn.rollback().await.expect("roll back");
    })
    .await;
}

/// Stores a counter whose last failure was at `at`.
async fn store_counter(db: &DatabaseConnection, email: &str, at: DateTime<Utc>) {
    let sql = format!(
        "INSERT INTO login_throttle_accounts (key_sha256, failures, last_failed_at) \
         VALUES (sha256('{email}'), 9, '{}')",
        at.to_rfc3339()
    );
    db.execute_unprepared(&sql).await.expect(&sql);
}

#[tokio::test]
async fn the_purge_removes_exactly_the_rows_that_no_longer_count() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // PostgreSQL stores microseconds.
        let (micro, quarter) = (TimeDelta::microseconds(1), TimeDelta::minutes(15));
        let (day_ago, ahead) = (now() - TimeDelta::days(1), now() + quarter);
        let kept = [day_ago + micro, now(), ahead];
        for at in kept.into_iter().chain([day_ago, ahead + micro]) {
            store_counter(db, &at.to_rfc3339(), at).await;
        }

        let (old, far) = (now() - quarter, ahead + micro);
        let client = |number: u8, failed_at: &[DateTime<Utc>]| login_throttle_addresses::Model {
            address: format!("192.0.2.{number}/32").parse().expect("a network"),
            failed_at: failed_at.iter().map(DateTime::fixed_offset).collect(),
        };
        // One failure that counts keeps the row, whatever else it holds.
        let kept_clients = [
            client(1, &[old + micro]),
            client(2, &[ahead]),
            client(3, &[old, now(), far]),
        ];
        let expired = [
            client(4, &[old]),
            client(5, &[far, far]),
            client(6, &[old, far]),
            client(7, &[]),
        ];
        let rows = kept_clients.iter().chain(&expired).cloned();
        login_throttle_addresses::Entity::insert_many(rows.map(IntoActiveModel::into_active_model))
            .exec_without_returning(db)
            .await
            .expect("insert the clients");

        for (accounts, addresses) in [(2, 4), (0, 0)] {
            let purged = purge_expired(db, rules(), now()).await.expect("purge");
            assert_eq!(
                purged,
                Purged {
                    accounts,
                    addresses
                }
            );
            let mut left: Vec<_> = counters(db)
                .await
                .into_iter()
                .map(|row| row.last_failed_at.to_utc())
                .collect();
            left.sort_unstable();
            assert_eq!(left, kept);
            let mut left = clients(db).await;
            left.sort_unstable_by_key(|row| row.address);
            assert_eq!(left, kept_clients);
        }
    })
    .await;
}

#[tokio::test]
async fn the_purge_keeps_a_row_that_a_failure_renews_meanwhile() {
    // Both rows are expired when the purge starts, and a failure that is not
    // committed yet has just renewed them: the purge waits for it and looks
    // again. A failure for a new e-mail address renews only the client's row,
    // so there the purge of the second table is the one that waits.
    with_app(|_router, ctx| async move {
        let client: IpAddr = "192.0.2.7".parse().expect("IPv4");
        let ctx = &ctx;
        with_second_pool(&ctx.config.database.uri, 2, |pool| async move {
            for (email, accounts) in [("0@example.test", 0), ("uj@example.test", 1)] {
                App::truncate(ctx).await.expect("truncate");
                fill(&ctx.db, client, 1, now() - TimeDelta::days(2)).await;
                let key = ThrottleKey::email(email);
                let renewal = pool.begin().await.expect("begin");
                record_failure(&renewal, rules(), now(), &key, Some(client))
                    .await
                    .expect("write")
                    .expect("counted");
                let (purged, ()) = tokio::join!(
                    purge_expired(&pool, rules(), now()),
                    commit_once_one_waits(&ctx.db, renewal)
                );
                let expected = Purged {
                    accounts,
                    addresses: 0,
                };
                assert_eq!(purged.expect("purge"), expected, "{email}");
                let [counter] = &counters(&ctx.db).await[..] else {
                    panic!("{email}: one counter expected");
                };
                assert_eq!(counter.last_failed_at, now(), "{email}");
                assert_eq!(clients(&ctx.db).await[0].failed_at, [now()], "{email}");
            }
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn the_table_refuses_any_other_network_and_a_null_instant() {
    with_app(|_router, ctx| async move {
        let network = "login_throttle_addresses_address_is_ipv4_host_or_ipv6_64";
        for (values, constraint) in [
            ("'192.0.2.0/24', '{}'", network),
            ("'192.0.2.7/24', '{}'", network),
            // A single IPv6 address, a larger network, and a /64 with host
            // bits: no lookup would find any of them.
            ("'2001:db8::7', '{}'", network),
            ("'2001:db8::/48', '{}'", network),
            ("'2001:db8::7/64', '{}'", network),
            (
                "'192.0.2.7', '{NULL}'",
                "login_throttle_addresses_failed_at_has_no_null",
            ),
        ] {
            let error = ctx
                .db
                .execute_unprepared(&format!(
                    "INSERT INTO login_throttle_addresses (address, failed_at) VALUES ({values})"
                ))
                .await
                .expect_err(constraint);
            assert!(error.to_string().contains(constraint), "{error}");
        }
    })
    .await;
}

#[tokio::test]
async fn any_typed_text_is_counted_and_only_its_hash_is_stored() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // Text that `text` cannot hold, and one that no index entry could.
        let long = format!("{}@example.test", "hosszú".repeat(50_000));
        for email in ["nul\0@example.test", &long, ""] {
            let key = ThrottleKey::email(email);
            for count in 1..=2 {
                assert_eq!(fail(db, &key, now()).await.expect("counted").count, count);
            }
        }
        let stored = counters(db).await;
        assert_eq!(stored.len(), 3);
        for counter in stored {
            assert_eq!(counter.key_sha256.len(), 32);
        }
        // The table refuses what the model never writes.
        for (values, constraint) in [
            ("'\\x00', 1", "login_throttle_accounts_key_is_sha256"),
            (
                "sha256(''), -1",
                "login_throttle_accounts_failures_not_negative",
            ),
        ] {
            let error = db
                .execute_unprepared(&format!(
                    "INSERT INTO login_throttle_accounts (key_sha256, failures, last_failed_at) \
                     VALUES ({values}, now())"
                ))
                .await
                .expect_err(constraint);
            assert!(error.to_string().contains(constraint), "{error}");
        }
    })
    .await;
}
