//! The sign-in throttle on its table (ADR 0023 §3): a locked key never
//! reaches the check of its secret, shown with a counting stub; failures add
//! up to the lock and a success removes them; attempts that run at the same
//! time learn no more than the rules allow; one address has one counter
//! however it is spelt, and the table holds only its hash.
//!
//! The rules themselves are tested in `src/domain/throttle.rs`, and the
//! sign-ins through HTTP in `tests/requests/auth_throttle.rs`. Every address
//! is invented.

use std::num::{NonZeroU16, NonZeroU32};

use backend3::{
    app::App,
    domain::throttle::{AccountThrottle, Failures, Locked, ThrottleKey},
    models::{
        login_throttle::{record_failure, reset, throttle_check},
        login_throttle_accounts,
    },
};
use chrono::{DateTime, TimeDelta, Utc};
use loco_rs::app::Hooks;
use sea_orm::{ConnectionTrait, DatabaseConnection, EntityTrait, TransactionTrait};

use crate::support::with_app;

/// The values of ADR 0023 §3, as every committed configuration writes them.
fn rules() -> AccountThrottle {
    let secs = |value| NonZeroU32::new(value).expect("positive");
    let max_failures = NonZeroU16::new(5).expect("positive");
    AccountThrottle::new(max_failures, secs(60), secs(900), secs(86_400)).expect("valid")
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
    let mut verifications = 0;
    let checked = throttle_check(db, rules(), at, key, || {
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
    let txn = db.begin().await.expect("begin");
    let recorded = record_failure(&txn, rules(), at, key).await.expect("write");
    txn.commit().await.expect("commit");
    recorded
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
                reset(&txn, rules(), at, &key).await.expect("write"),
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
            let removed = reset(&txn, rules(), now(), &key).await.expect("write");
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
        let removed = reset(&txn, rules(), now(), &unknown).await.expect("write");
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
            let late = reset(&txn, rules(), now(), &key).await.expect("write");
            assert_eq!(late, locked, "{email}");
            txn.rollback().await.expect("roll back");
        }
    })
    .await;
}

#[tokio::test]
async fn truncate_removes_every_counter() {
    with_app(|_router, ctx| async move {
        let key = ThrottleKey::email("zarolt@example.test");
        fail(&ctx.db, &key, now()).await.expect("counted");
        assert_eq!(counters(&ctx.db).await.len(), 1);
        App::truncate(&ctx).await.expect("truncate");
        assert_eq!(counters(&ctx.db).await, []);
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
