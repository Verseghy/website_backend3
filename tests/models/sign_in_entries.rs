//! The account events of sign-in and logout on the `users` model (ADR 0006
//! §4, §2; ADR 0011 §4, §5): `authenticate` tells a known account from an
//! address that names none; `record_sign_in` sets `last_login_at` from
//! PostgreSQL's clock, never backwards, and writes `login` on the same
//! transaction, but only while the account is still the live, active one
//! at the token version that the sign-in checked; `record_failed_sign_in`
//! counts the failure and writes `login_failed`, and `account_locked` when
//! the failure locks the account, on one transaction of its own, so a
//! rollback elsewhere leaves them, and leaves no entry for an address
//! without an account; `log_out` revokes and writes `logout` on one
//! transaction. None of them writes a revision or touches `updated_at`, and
//! a refused entry rolls its change back.
//!
//! Addresses come from the documentation ranges of RFC 5737 and RFC 3849;
//! every account and password is invented.

use std::{net::IpAddr, time::Duration};

use backend3::{
    controllers::admin::auth::sign_in_rules,
    domain::{
        activity::{Action, Actor, EntryError},
        password_step::PasswordStep as Step,
        throttle::ThrottleKey,
    },
    models::{
        activity_log::{self, RequestContext},
        login_throttle_accounts,
        users::{self, AcceptedSignIn, ActiveModel, Model, RecordSignInError, SignInOutcome},
    },
};
use loco_rs::model::ModelError;
use sea_orm::{
    ActiveModelTrait, ActiveValue, ConnectionTrait, DatabaseConnection, DbBackend, EntityTrait,
    IntoActiveModel, QueryOrder, Statement, TransactionTrait,
    entity::prelude::DateTimeWithTimeZone,
};

use crate::support::{authenticate, with_app};

/// The password of every account below.
const PASSWORD: &str = "helyes jelszó 2026";

/// The request id of the requests below, in the form Loco makes.
const REQUEST_ID: &str = "0b1c2d3e-4f50-4a6b-8c7d-9e0f1a2b3c4d";

/// The `updated_at` every account starts with, and the instant at which the
/// passwords are checked.
fn instant() -> DateTimeWithTimeZone {
    DateTimeWithTimeZone::parse_from_rfc3339("2026-10-25T08:00:00+00:00").expect("RFC 3339")
}

/// A request with [`REQUEST_ID`] from `address`.
fn request_from(address: &str) -> RequestContext {
    RequestContext {
        request_id: Some(REQUEST_ID.to_owned()),
        ip: Some(address.parse().expect("an address")),
    }
}

/// Inserts a live, active account with `email`, the Argon2id hash of
/// [`PASSWORD`] and `updated_at` at [`instant`], after `change` has adjusted
/// it.
async fn account(
    db: &DatabaseConnection,
    email: &str,
    change: impl FnOnce(&mut ActiveModel),
) -> Model {
    let mut new = ActiveModel {
        email: ActiveValue::Set(Some(email.to_owned())),
        name: ActiveValue::Set("Próba Szerkesztő".to_owned()),
        password_hash: ActiveValue::Set(Some(users::hash_password(PASSWORD).expect("hash"))),
        updated_at: ActiveValue::Set(instant()),
        ..Default::default()
    };
    change(&mut new);
    new.insert(db).await.expect("insert the account")
}

/// The stored row of `user`.
async fn stored(db: &DatabaseConnection, user: &Model) -> Model {
    Model::find_by_pid(db, &user.pid.to_string())
        .await
        .expect("the stored account")
}

/// What [`entries`] returns while the log is empty.
const NO_ENTRIES: [activity_log::Model; 0] = [];

/// Every activity entry, oldest first.
async fn entries(db: &DatabaseConnection) -> Vec<activity_log::Model> {
    activity_log::Entity::find()
        .order_by_asc(activity_log::Column::Id)
        .all(db)
        .await
        .expect("read the activity log")
}

/// The number of revisions of every record.
async fn revision_count(db: &DatabaseConnection) -> i64 {
    value(db, "SELECT count(*) FROM revisions").await
}

/// The one value that `sql` returns on `db`.
async fn value<C, T>(db: &C, sql: &str) -> T
where
    C: ConnectionTrait,
    T: sea_orm::TryGetable,
{
    db.query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .expect(sql)
        .expect("one row")
        .try_get_by_index(0)
        .expect(sql)
}

/// Asserts that `entry` is the account entry `action` about `user`, by
/// `actor`, from [`request_from`]`(address)`.
fn assert_account_entry(
    entry: &activity_log::Model,
    action: Action,
    actor: Actor,
    user: &Model,
    address: &str,
) {
    assert_eq!(entry.action(), Ok(action));
    assert_eq!(entry.actor(), Ok(actor), "{action}");
    assert_eq!(entry.entity_type.as_deref(), Some("users"), "{action}");
    assert_eq!(entry.entity_id, Some(user.id), "{action}");
    assert_eq!(entry.revision_id, None, "{action}");
    // An account is a person: no label, ever (ADR 0011 §5).
    assert_eq!(entry.label, None, "{action}");
    assert_eq!(entry.details, None, "{action}");
    assert_eq!(entry.request_id.as_deref(), Some(REQUEST_ID), "{action}");
    assert_eq!(
        entry.client_address(),
        Some(address.parse::<IpAddr>().expect("an address")),
        "{action}"
    );
}

/// The [`EntryError`] inside a refusal of `activity_log::record`.
fn entry_error(error: &ModelError) -> &EntryError {
    match error {
        ModelError::Any(inner) => inner
            .downcast_ref::<EntryError>()
            .unwrap_or_else(|| panic!("not an EntryError: {inner}")),
        other => panic!("not ModelError::Any: {other:?}"),
    }
}

#[tokio::test]
async fn authenticate_leads_a_right_password_with_two_factor_on_to_the_code() {
    // ADR 0006 §4: the right password of an account with two-factor on
    // opens no session; the code comes next, with the step that the
    // password rules decided. A wrong password, and a password that the
    // rules refuse, fail as they do without two-factor.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let on = |new: &mut ActiveModel| {
            new.totp_enabled_at = ActiveValue::Set(Some(instant()));
        };
        let two_factor = account(db, "ketlepcsos@example.test", on).await;
        let due = account(db, "ketlepcsos-csere@example.test", |new| {
            on(new);
            new.must_change_password = ActiveValue::Set(true);
        })
        .await;
        let expired = account(db, "ketlepcsos-lejart@example.test", |new| {
            on(new);
            new.temp_password_expires_at = ActiveValue::Set(Some(instant()));
        })
        .await;
        for (user, step) in [(&two_factor, Step::Done), (&due, Step::ChangePassword)] {
            let email = user.email.clone().expect("an address");
            let found = authenticate(db, &email, PASSWORD, true, instant()).await;
            let expected = SignInOutcome::TwoFactorDue {
                sign_in: Box::new(AcceptedSignIn {
                    user: user.clone(),
                    rehashed_password: None,
                }),
                step,
            };
            assert_eq!(found, expected, "{email}");
            // Only `Accepted` hands out the account.
            assert_eq!(found.accepted(), None, "{email}");
        }
        for (case, user, password) in [
            ("wrong password", &two_factor, "rossz"),
            ("expired temporary password", &expired, PASSWORD),
        ] {
            let email = user.email.clone().expect("an address");
            assert_eq!(
                authenticate(db, &email, password, true, instant()).await,
                SignInOutcome::Refused {
                    account_id: user.id
                },
                "{case}"
            );
        }
        assert_eq!(entries(db).await, NO_ENTRIES);
    })
    .await;
}

#[tokio::test]
async fn authenticate_tells_a_known_account_from_an_unknown_address() {
    // A known account is one the sign-in finds by its address: live, in any
    // other state (ADR 0006 §4). Its failures are `Refused` with its id; an
    // address that names none, a trashed account's included, is
    // `UnknownAccount`.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let live = account(db, "elo@example.test", |_| {}).await;
        let inactive = account(db, "inaktiv@example.test", |new| {
            new.active = ActiveValue::Set(false);
        })
        .await;
        let pending = account(db, "fuggo@example.test", |new| {
            new.password_hash = ActiveValue::Set(None);
        })
        .await;
        let must_change = account(db, "csere@example.test", |new| {
            new.must_change_password = ActiveValue::Set(true);
        })
        .await;
        let expired = account(db, "lejart@example.test", |new| {
            new.temp_password_expires_at = ActiveValue::Set(Some(instant()));
        })
        .await;
        account(db, "lomtar@example.test", |new| {
            new.deleted_at = ActiveValue::Set(Some(instant()));
        })
        .await;

        let outcome = |email: &'static str, password: &'static str| {
            let db = db.clone();
            async move { authenticate(&db, email, password, true, instant()).await }
        };
        assert_eq!(
            outcome("ELO@example.test", PASSWORD).await,
            SignInOutcome::Accepted(Box::new(AcceptedSignIn {
                user: live.clone(),
                rehashed_password: None,
            }))
        );
        for (case, email, password, user) in [
            ("wrong password", "elo@example.test", "rossz", &live),
            ("inactive", "inaktiv@example.test", PASSWORD, &inactive),
            ("no password yet", "fuggo@example.test", PASSWORD, &pending),
            (
                "expired temporary password",
                "lejart@example.test",
                PASSWORD,
                &expired,
            ),
        ] {
            assert_eq!(
                outcome(email, password).await,
                SignInOutcome::Refused {
                    account_id: user.id
                },
                "{case}"
            );
        }
        for (case, email) in [
            ("no account", "nincs@example.test"),
            ("trashed", "lomtar@example.test"),
            ("no account can hold it", "elo\0@example.test"),
        ] {
            assert_eq!(
                outcome(email, PASSWORD).await,
                SignInOutcome::UnknownAccount,
                "{case}"
            );
        }
        let due = SignInOutcome::MustChangePassword(Box::new(AcceptedSignIn {
            user: must_change,
            rehashed_password: None,
        }));
        assert_eq!(outcome("csere@example.test", PASSWORD).await, due);
        // Only `Accepted` hands out the account.
        assert_eq!(due.accepted(), None);
        assert_eq!(
            SignInOutcome::Accepted(Box::new(AcceptedSignIn {
                user: live.clone(),
                rehashed_password: None,
            }))
            .accepted(),
            Some(live.clone())
        );
        assert_eq!(
            SignInOutcome::Refused {
                account_id: live.id
            }
            .accepted(),
            None
        );
        assert_eq!(SignInOutcome::UnknownAccount.accepted(), None);
        // `authenticate` itself writes nothing.
        assert_eq!(entries(db).await, NO_ENTRIES);
        assert_eq!(stored(db, &live).await, live);
    })
    .await;
}

#[tokio::test]
async fn record_sign_in_sets_last_login_at_and_writes_login_on_its_transaction() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let user = account(db, "belep@example.test", |_| {}).await;
        let other = account(db, "marad@example.test", |_| {}).await;
        assert_eq!(user.last_login_at, None);

        let txn = db.begin().await.expect("begin");
        let transaction_start: DateTimeWithTimeZone = value(&txn, "SELECT now()").await;
        let signed_in = user
            .clone()
            .into_active_model()
            .record_sign_in(&txn, request_from("192.0.2.20"))
            .await
            .expect("record the sign-in")
            .expect("the account still matches");
        // Nothing is visible outside the transaction before it commits.
        assert_eq!(stored(db, &user).await.last_login_at, None);
        assert_eq!(entries(db).await, NO_ENTRIES);
        txn.commit().await.expect("commit");

        // `last_login_at` is PostgreSQL's clock at the start of the
        // transaction, the instant of the entry too (recipe 7 step 6).
        assert_eq!(signed_in.last_login_at, Some(transaction_start));
        assert_eq!(signed_in, stored(db, &user).await);
        let [login] = &entries(db).await[..] else {
            panic!("one entry expected");
        };
        assert_account_entry(
            login,
            Action::Login,
            Actor::User(user.id),
            &user,
            "192.0.2.20",
        );
        assert_eq!(Some(login.occurred_at), signed_in.last_login_at);

        // An account event (ADR 0011 §4): only `last_login_at` changed, not
        // `updated_at` or `updated_by`, and no revision was written.
        assert_eq!(
            Model {
                last_login_at: None,
                ..signed_in.clone()
            },
            user
        );
        assert_eq!(
            (signed_in.updated_at, signed_in.updated_by),
            (instant(), None)
        );
        assert_eq!(revision_count(db).await, 0);
        assert_eq!(stored(db, &other).await, other);

        // The next sign-in moves it on, again with the entry's instant.
        let txn = db.begin().await.expect("begin");
        let again = signed_in
            .into_active_model()
            .record_sign_in(&txn, request_from("2001:db8::20"))
            .await
            .expect("record the second sign-in")
            .expect("the account still matches");
        txn.commit().await.expect("commit");
        let all = entries(db).await;
        assert_eq!(all.len(), 2);
        assert_eq!(again.last_login_at, Some(all[1].occurred_at));
        assert!(all[1].occurred_at >= all[0].occurred_at);
        assert_eq!(all[1].client_address(), "2001:db8::20".parse().ok());
    })
    .await;
}

#[tokio::test]
async fn a_refused_login_entry_rolls_last_login_at_back() {
    // ADR 0011 §5: a failed insert of the entry rolls the change back. A
    // request id of 0 characters breaks a rule of `check_entry`, so
    // `record` refuses the entry after the `UPDATE`; the caller drops the
    // transaction.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let user = account(db, "visszagorgetes@example.test", |_| {}).await;
        let txn = db.begin().await.expect("begin");
        let error = user
            .clone()
            .into_active_model()
            .record_sign_in(
                &txn,
                RequestContext {
                    request_id: Some(String::new()),
                    ip: None,
                },
            )
            .await
            .expect_err("the entry is refused");
        assert!(matches!(
            entry_error(&error),
            EntryError::RequestIdLength { chars: 0, .. }
        ));
        txn.rollback().await.expect("roll back");
        assert_eq!(stored(db, &user).await, user);
        assert_eq!(entries(db).await, NO_ENTRIES);
    })
    .await;
}

#[tokio::test]
async fn record_sign_in_writes_the_pending_changes_in_the_same_update() {
    // An account event that belongs to the sign-in that completes in this
    // request can ride in its `UPDATE`: the bcrypt-to-Argon2id rehash of
    // ADR 0006 §4 when the password step itself issues the full `admin`
    // session. An account that goes on to the forced password change gets
    // no `admin` session at the password step: `require_password_change`
    // stores its rehash (`legacy_passwords.rs`).
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let user = account(db, "athash@example.test", |_| {}).await;
        let new_hash = users::hash_password(PASSWORD).expect("hash");
        let mut active = user.clone().into_active_model();
        active.password_hash = ActiveValue::Set(Some(new_hash.clone()));
        let txn = db.begin().await.expect("begin");
        let signed_in = active
            .record_sign_in(&txn, RequestContext::default())
            .await
            .expect("record the sign-in")
            .expect("the account still matches");
        txn.commit().await.expect("commit");
        assert_eq!(signed_in.password_hash, Some(new_hash));
        assert!(signed_in.last_login_at.is_some());
        assert_eq!(signed_in.updated_at, instant());
        // Without a request, the entry has neither part.
        let [login] = &entries(db).await[..] else {
            panic!("one entry expected");
        };
        assert_eq!((login.request_id.as_deref(), login.ip), (None, None));
    })
    .await;
}

#[tokio::test]
async fn record_sign_in_refuses_a_model_it_cannot_check_or_with_a_last_login_of_its_own() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let user = account(db, "hibas@example.test", |_| {}).await;
        let no_id = ActiveModel {
            name: ActiveValue::Set("Próba Szerkesztő".to_owned()),
            ..Default::default()
        };
        let mut own_instant = user.clone().into_active_model();
        own_instant.last_login_at = ActiveValue::Set(Some(instant()));
        // The stored version, but set: the caller means to change it.
        let mut set_version = user.clone().into_active_model();
        set_version.token_version = ActiveValue::Set(user.token_version);
        let mut no_version = user.clone().into_active_model();
        no_version.token_version = ActiveValue::NotSet;
        for (case, active, expected) in [
            ("no id", no_id, RecordSignInError::NoId),
            (
                "a last_login_at of its own",
                own_instant,
                RecordSignInError::LastLoginAtSet,
            ),
            (
                "a token_version that was set",
                set_version,
                RecordSignInError::TokenVersionNotStored,
            ),
            (
                "no token_version",
                no_version,
                RecordSignInError::TokenVersionNotStored,
            ),
        ] {
            let txn = db.begin().await.expect("begin");
            let error = active
                .record_sign_in(&txn, RequestContext::default())
                .await
                .expect_err("refused before any query");
            txn.commit().await.expect("commit");
            // The message says what to fix.
            assert_eq!(error.to_string(), expected.to_string(), "{case}");
        }
        assert!(
            RecordSignInError::NoId
                .to_string()
                .contains("into_active_model")
        );
        assert!(
            RecordSignInError::LastLoginAtSet
                .to_string()
                .contains("PostgreSQL's clock")
        );
        assert!(
            RecordSignInError::TokenVersionNotStored
                .to_string()
                .contains("into_active_model")
        );
        // Nothing was written.
        assert_eq!(stored(db, &user).await, user);
        assert_eq!(entries(db).await, NO_ENTRIES);

        // An id that names no row matches nothing: no entry either.
        let mut gone = user.into_active_model();
        gone.id = ActiveValue::Unchanged(i64::MAX);
        let txn = db.begin().await.expect("begin");
        let missing = gone
            .record_sign_in(&txn, RequestContext::default())
            .await
            .expect("no error");
        assert_eq!(missing, None);
        txn.rollback().await.expect("roll back");
        assert_eq!(entries(db).await, NO_ENTRIES);
    })
    .await;
}

#[tokio::test]
async fn record_sign_in_writes_nothing_for_an_account_changed_since_the_check() {
    // ADR 0006 §1, §2: the session that the sign-in issues holds only while
    // the account is live, active and at the token version the token
    // carries. An `edit users` holder can change any of them while the
    // password is being verified; the sign-in then records nothing, so no
    // `login` entry ever names a session that the next request refuses.
    // An anonymised account is always in the trash too (ADR 0006 §7's
    // CHECKs), so the trash case stands for it.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // Each case's `SET` list: how the account changes after the sign-in
        // checked it.
        for (case, set) in [
            ("deactivated", "active = false"),
            ("trashed", "deleted_at = now()"),
            ("sessions ended", "token_version = token_version + 1"),
        ] {
            let email = format!("{}@example.test", case.replace(' ', "."));
            let checked = account(db, &email, |_| {}).await;
            db.execute_unprepared(&format!("UPDATE users SET {set} WHERE id = {}", checked.id))
                .await
                .expect(case);
            let after_change = stored(db, &checked).await;

            let txn = db.begin().await.expect("begin");
            let recorded = checked
                .clone()
                .into_active_model()
                .record_sign_in(&txn, request_from("192.0.2.25"))
                .await
                .expect("no error");
            txn.commit().await.expect("commit");

            assert_eq!(recorded, None, "{case}");
            assert_eq!(stored(db, &checked).await, after_change, "{case}");
            assert_eq!(after_change.last_login_at, None, "{case}");
        }
        assert_eq!(entries(db).await, NO_ENTRIES);
    })
    .await;
}

#[tokio::test]
async fn last_login_at_never_moves_back() {
    // Two sign-ins of one account: the first begins first, but the second
    // commits first. Its `UPDATE` then runs after the second's commit and
    // reads the later instant, which `GREATEST` keeps, so the column stays
    // the instant of the newest `login` entry.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let user = account(db, "ketszer@example.test", |_| {}).await;

        let first = db.begin().await.expect("begin the first sign-in");
        let first_start: DateTimeWithTimeZone = value(&first, "SELECT now()").await;
        // `now()` has a resolution of one microsecond.
        tokio::time::sleep(Duration::from_millis(5)).await;
        let second = db.begin().await.expect("begin the second sign-in");
        let second_start: DateTimeWithTimeZone = value(&second, "SELECT now()").await;
        assert!(first_start < second_start, "{first_start} < {second_start}");

        let later = user
            .clone()
            .into_active_model()
            .record_sign_in(&second, request_from("192.0.2.21"))
            .await
            .expect("record the second sign-in")
            .expect("the account still matches");
        second.commit().await.expect("commit the second sign-in");
        assert_eq!(later.last_login_at, Some(second_start));

        let earlier = user
            .clone()
            .into_active_model()
            .record_sign_in(&first, request_from("192.0.2.22"))
            .await
            .expect("record the first sign-in")
            .expect("the account still matches");
        first.commit().await.expect("commit the first sign-in");

        // The column kept the later instant; both entries hold their own.
        assert_eq!(earlier.last_login_at, Some(second_start));
        assert_eq!(stored(db, &user).await.last_login_at, Some(second_start));
        let all = entries(db).await;
        let instants: Vec<_> = all.iter().map(|entry| entry.occurred_at).collect();
        assert_eq!(instants, [second_start, first_start]);
        assert_eq!(
            instants.iter().max().copied(),
            stored(db, &user).await.last_login_at
        );
    })
    .await;
}

/// The failures counted so far, one number per address.
async fn failure_counts(db: &DatabaseConnection) -> Vec<i32> {
    login_throttle_accounts::Entity::find()
        .order_by_asc(login_throttle_accounts::Column::Failures)
        .all(db)
        .await
        .expect("read the counters")
        .into_iter()
        .map(|counter| counter.failures)
        .collect()
}

#[tokio::test]
async fn record_failed_sign_in_counts_and_writes_login_failed_on_its_own_transaction() {
    // ADR 0011 §5: a failed sign-in is written on its own, so the rollback of
    // a transaction that the request had open cannot take it back. The
    // function takes the pool, never a transaction (its doc test shows that a
    // transaction does not compile).
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let throttle = sign_in_rules(&ctx).expect("rules").throttle;
        let now = instant().to_utc();
        let user = account(db, "sikertelen@example.test", |_| {}).await;
        let known = ThrottleKey::email("sikertelen@example.test");
        let unknown = ThrottleKey::email("nincs@example.test");

        let request_work = db.begin().await.expect("begin");
        let noted = value::<_, i64>(&request_work, "SELECT count(*) FROM users").await;
        assert_eq!(noted, 1);
        let request = request_from("192.0.2.30");
        for (key, account_id) in [(&known, Some(user.id)), (&unknown, None)] {
            let recorded =
                users::record_failed_sign_in(db, throttle, now, key, account_id, request.clone())
                    .await
                    .expect("record the failure");
            let counted = recorded.expect("not locked");
            assert_eq!(counted.failures.count, 1);
            assert!(!counted.locks_account && !counted.locks_address);
        }
        request_work.rollback().await.expect("roll back");

        // Both are counted; only the known account has an entry.
        assert_eq!(failure_counts(db).await, [1, 1]);
        let [stored_entry] = &entries(db).await[..] else {
            panic!("one entry expected");
        };
        // The caller has not signed in: the system writes it, about the
        // account (ADR 0011 §6 finds these by their record).
        assert_account_entry(
            stored_entry,
            Action::LoginFailed,
            Actor::System,
            &user,
            "192.0.2.30",
        );
        assert_eq!(stored_entry.actor_id, None);
        // The account itself is untouched, `last_login_at` included.
        assert_eq!(stored(db, &user).await, user);
        assert_eq!(revision_count(db).await, 0);

        // A refused entry (a request id that is too long) is lost, the one of
        // the lock too, but the failure still counts.
        let refused = RequestContext {
            request_id: Some("x".repeat(256)),
            ip: None,
        };
        for count in 2..=5 {
            let recorded = users::record_failed_sign_in(
                db,
                throttle,
                now,
                &known,
                Some(user.id),
                refused.clone(),
            )
            .await;
            let counted = recorded.expect("count the failure").expect("not locked");
            assert_eq!(counted.failures.count, count);
            assert_eq!(counted.locks_account, count == 5, "{count}");
        }
        assert_eq!(failure_counts(db).await, [1, 5]);
        assert_eq!(entries(db).await.len(), 1);

        // Those five locked the address: an attempt that was still being
        // verified is neither counted nor recorded.
        let recorded =
            users::record_failed_sign_in(db, throttle, now, &known, Some(user.id), request).await;
        assert!(recorded.expect("query").is_err());
        assert_eq!(failure_counts(db).await, [1, 5]);
        assert_eq!(entries(db).await.len(), 1);
    })
    .await;
}

#[tokio::test]
async fn log_out_revokes_and_writes_logout_on_its_transaction() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let user = account(db, "kilep@example.test", |new| {
            new.token_version = ActiveValue::Set(2);
        })
        .await;
        let txn = db.begin().await.expect("begin");
        let logged_out = user
            .clone()
            .into_active_model()
            .log_out(&txn, request_from("2001:db8::40"))
            .await
            .expect("log out");
        assert_eq!(stored(db, &user).await.token_version, 2, "not committed");
        txn.commit().await.expect("commit");

        assert_eq!(logged_out.token_version, 3);
        assert_eq!(logged_out, stored(db, &user).await);
        let [logout] = &entries(db).await[..] else {
            panic!("one entry expected");
        };
        assert_account_entry(
            logout,
            Action::Logout,
            Actor::User(user.id),
            &user,
            "2001:db8::40",
        );
        // An account event: the version alone moved, no revision.
        assert_eq!(
            Model {
                token_version: user.token_version,
                ..logged_out
            },
            user
        );
        assert_eq!(revision_count(db).await, 0);
    })
    .await;
}

#[tokio::test]
async fn a_refused_logout_entry_rolls_the_revocation_back() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let user = account(db, "marad.bent@example.test", |_| {}).await;
        let txn = db.begin().await.expect("begin");
        let error = user
            .clone()
            .into_active_model()
            .log_out(
                &txn,
                RequestContext {
                    request_id: Some("x".repeat(256)),
                    ip: None,
                },
            )
            .await
            .expect_err("the entry is refused");
        assert!(matches!(
            entry_error(&error),
            EntryError::RequestIdLength { chars: 256, .. }
        ));
        txn.rollback().await.expect("roll back");
        // The sessions hold: the version did not move.
        assert_eq!(stored(db, &user).await, user);
        assert_eq!(entries(db).await, NO_ENTRIES);
    })
    .await;
}
