//! The branches of `users::Model::start_two_factor`, `enable_two_factor` and
//! `disable_two_factor` (ADR 0006 §6) that only the locked row decides, which
//! the request tests (`account_totp`) cannot reach: the session check reads
//! the account on every request, and every change of two-factor there also
//! ends the sessions. Here the row changes outside the request's view, as
//! another backend3 replica or an operator's fix could change it, while the
//! session state stays the same. Each write then finds on the locked row that
//! two-factor is on already, is off already, or was never started; a stored
//! secret that cannot be used is an error, never a refused code; and a
//! session that ended meanwhile (a new `token_version`, a deactivation, a
//! trash) changes nothing. Every account is invented.

use backend3::{
    domain::{
        totp::{TotpSecret, code_for_step, step_at},
        totp_secret::{DecryptError, NONCE_LEN, PUBLISHED_LOCAL_KEY, TotpEncryptionKey, encrypt},
    },
    models::{
        activity_log::{self, RequestContext},
        users::{
            ActiveModel, Column, DisableOutcome, EnableOutcome, Entity, Model, StartOutcome,
            StoredSecretError,
        },
    },
};
use chrono::{DateTime, Utc};
use loco_rs::{app::AppContext, model::ModelError};
use sea_orm::{
    ActiveValue, ColumnTrait, DatabaseConnection, EntityTrait, PaginatorTrait, QueryFilter,
    TransactionTrait,
};

use crate::support::{admin_probe::account_with, with_app};

/// The instant of every check, as the app clock would give it.
fn now() -> DateTime<Utc> {
    "2026-12-07T08:00:00Z".parse().expect("RFC 3339")
}

/// The published local key, which the test configuration derives too.
fn published_key() -> TotpEncryptionKey {
    TotpEncryptionKey::from_base64(PUBLISHED_LOCAL_KEY).expect("the published local key")
}

/// An invented secret.
fn invented_secret() -> TotpSecret {
    TotpSecret::from_bytes([7; 20])
}

/// A fixed nonce: only one value is ever encrypted with it in a test.
const NONCE: [u8; NONCE_LEN] = [3; NONCE_LEN];

/// The code of [`invented_secret`] at [`now`], which every check accepts.
fn current_code() -> String {
    let step = u64::try_from(step_at(now().timestamp())).expect("a step after the epoch");
    code_for_step(&invented_secret(), step)
}

/// The stored account `id`.
async fn stored(db: &DatabaseConnection, id: i64) -> Model {
    let user = Entity::find_by_id(id).one(db).await;
    user.expect("read the account").expect("the account exists")
}

/// How many activity entries the database holds.
async fn entries(db: &DatabaseConnection) -> u64 {
    let count = activity_log::Entity::find().count(db).await;
    count.expect("count the entries")
}

/// Changes the stored row of `user` outside every write of backend3, with
/// `columns`, and returns the stored row. Nothing else changes, its session
/// state included unless `columns` names it.
async fn change(ctx: &AppContext, user: &Model, columns: ActiveModel) -> Model {
    Entity::update_many()
        .set(columns)
        .filter(Column::Id.eq(user.id))
        .exec(&ctx.db)
        .await
        .expect("change the row");
    stored(&ctx.db, user.id).await
}

/// The columns of two-factor turned on with `stored_secret`, as a
/// confirmation leaves them.
fn turned_on(stored_secret: Option<Vec<u8>>) -> ActiveModel {
    ActiveModel {
        totp_secret_encrypted: ActiveValue::Set(stored_secret),
        totp_enabled_at: ActiveValue::Set(Some(now().into())),
        totp_last_step: ActiveValue::Set(None),
        ..Default::default()
    }
}

/// The columns of two-factor turned off, as a turn-off leaves them.
fn turned_off() -> ActiveModel {
    ActiveModel {
        totp_secret_encrypted: ActiveValue::Set(None),
        totp_enabled_at: ActiveValue::Set(None),
        totp_last_step: ActiveValue::Set(None),
        ..Default::default()
    }
}

/// The error `error` wraps, which must be a [`StoredSecretError`].
fn stored_secret_error(error: &ModelError) -> StoredSecretError {
    match error {
        ModelError::Any(inner) => *inner
            .downcast_ref::<StoredSecretError>()
            .unwrap_or_else(|| panic!("not a StoredSecretError: {inner}")),
        other => panic!("not ModelError::Any: {other:?}"),
    }
}

#[tokio::test]
async fn each_write_reads_the_two_factor_state_of_the_locked_row() {
    with_app(|_router, ctx| async move {
        let (key, secret) = (published_key(), invented_secret());
        let off = account_with(&ctx, "anna@example.test", &[], &[], |_| {}).await;
        let encrypted = encrypt(&key, off.id, NONCE, &secret).to_vec();
        // Turned on outside the request's view: the request saw it off.
        let on = change(&ctx, &off, turned_on(Some(encrypted))).await;
        assert_eq!(on.session_state(), off.session_state());

        let txn = ctx.db.begin().await.expect("begin");
        let started = off.start_two_factor(&txn, &key, &secret, NONCE).await;
        assert_eq!(started.expect("no error"), StartOutcome::AlreadyOn);
        let code = current_code();
        let enabled = off.enable_two_factor(
            &txn,
            &key,
            &code,
            now().timestamp(),
            RequestContext::default(),
        );
        assert!(
            matches!(enabled.await.expect("no error"), EnableOutcome::AlreadyOn),
            "a second confirmation"
        );
        txn.rollback().await.expect("rollback");
        assert_eq!(stored(&ctx.db, off.id).await, on);

        // Turned off outside the request's view: the request saw it on.
        let cleared = change(&ctx, &off, turned_off()).await;
        let txn = ctx.db.begin().await.expect("begin");
        let disabled = on.disable_two_factor(
            &txn,
            &key,
            &code,
            now().timestamp(),
            RequestContext::default(),
        );
        assert!(
            matches!(disabled.await.expect("no error"), DisableOutcome::NotOn),
            "a second turn-off"
        );
        // And no set-up is pending to confirm.
        let enabled = off.enable_two_factor(
            &txn,
            &key,
            &code,
            now().timestamp(),
            RequestContext::default(),
        );
        assert!(
            matches!(enabled.await.expect("no error"), EnableOutcome::NotStarted),
            "a confirmation without a start"
        );
        txn.rollback().await.expect("rollback");
        assert_eq!(stored(&ctx.db, off.id).await, cleared);
        assert_eq!(entries(&ctx.db).await, 0);
    })
    .await;
}

#[tokio::test]
async fn a_stored_secret_that_cannot_be_used_is_an_error_and_changes_nothing() {
    with_app(|_router, ctx| async move {
        let (key, secret) = (published_key(), invented_secret());
        let user = account_with(&ctx, "anna@example.test", &[], &[], |_| {}).await;
        let code = current_code();
        // Bytes of another account's row: the associated data differs.
        let copied = encrypt(&key, user.id + 1, NONCE, &secret).to_vec();
        let unreadable = StoredSecretError::Unreadable {
            account_id: user.id,
            source: DecryptError::Authentication,
        };

        // A pending set-up whose secret does not decrypt.
        let pending = ActiveModel {
            totp_secret_encrypted: ActiveValue::Set(Some(copied.clone())),
            ..Default::default()
        };
        let pending = change(&ctx, &user, pending).await;
        let txn = ctx.db.begin().await.expect("begin");
        let enabled = user.enable_two_factor(
            &txn,
            &key,
            &code,
            now().timestamp(),
            RequestContext::default(),
        );
        let error = enabled.await.expect_err("an unreadable secret");
        assert_eq!(stored_secret_error(&error), unreadable);
        txn.rollback().await.expect("rollback");
        assert_eq!(stored(&ctx.db, user.id).await, pending);

        // Two-factor on with that secret, and then with none at all.
        for (columns, expected) in [
            (turned_on(Some(copied)), unreadable),
            (
                turned_on(None),
                StoredSecretError::Missing {
                    account_id: user.id,
                },
            ),
        ] {
            let on = change(&ctx, &user, columns).await;
            let txn = ctx.db.begin().await.expect("begin");
            let disabled = on.disable_two_factor(
                &txn,
                &key,
                &code,
                now().timestamp(),
                RequestContext::default(),
            );
            let error = disabled.await.expect_err("no usable secret");
            assert_eq!(stored_secret_error(&error), expected);
            // The message names the account and what to look at.
            let message = error.to_string();
            assert!(
                message.contains(&format!("account {}", user.id)),
                "{message}"
            );
            assert!(message.contains("ADR 0006 §6"), "{message}");
            txn.rollback().await.expect("rollback");
            assert_eq!(stored(&ctx.db, user.id).await, on);
        }
        assert_eq!(entries(&ctx.db).await, 0);
    })
    .await;
}

#[tokio::test]
async fn a_session_that_ended_meanwhile_changes_nothing() {
    // The request's session was checked against `user`; each change below
    // ends it before the write locks the row (ADR 0006 §2).
    with_app(|_router, ctx| async move {
        let (key, secret) = (published_key(), invented_secret());
        let user = account_with(&ctx, "anna@example.test", &[], &[], |row| {
            row.active = ActiveValue::Set(true);
        })
        .await;
        let code = current_code();
        let encrypted = encrypt(&key, user.id, NONCE, &secret).to_vec();
        let ended = [
            ActiveModel {
                token_version: ActiveValue::Set(user.token_version + 1),
                ..Default::default()
            },
            ActiveModel {
                active: ActiveValue::Set(false),
                ..Default::default()
            },
            ActiveModel {
                deleted_at: ActiveValue::Set(Some(now().into())),
                ..Default::default()
            },
        ];
        for (case, ending) in ended.into_iter().enumerate() {
            // Every case starts from the session's state, with a set-up
            // pending, so that each write would otherwise go through.
            let mut back = turned_off();
            back.totp_secret_encrypted = ActiveValue::Set(Some(encrypted.clone()));
            back.token_version = ActiveValue::Set(user.token_version);
            back.active = ActiveValue::Set(true);
            back.deleted_at = ActiveValue::Set(None);
            let pending = change(&ctx, &user, back).await;
            assert_eq!(pending.session_state(), user.session_state(), "{case}");
            let after = change(&ctx, &user, ending).await;
            assert_ne!(after.session_state(), user.session_state(), "{case}");

            let txn = ctx.db.begin().await.expect("begin");
            let started = pending.start_two_factor(&txn, &key, &secret, [4; NONCE_LEN]);
            assert_eq!(
                started.await.expect("no error"),
                StartOutcome::SessionEnded,
                "{case}"
            );
            let enabled = pending.enable_two_factor(
                &txn,
                &key,
                &code,
                now().timestamp(),
                RequestContext::default(),
            );
            let enabled = enabled.await.expect("no error");
            assert!(
                matches!(enabled, EnableOutcome::SessionEnded),
                "{case}: {enabled:?}"
            );
            txn.rollback().await.expect("rollback");

            // The same for a turn-off, of an account that has two-factor on.
            let on = change(&ctx, &user, turned_on(Some(encrypted.clone()))).await;
            let txn = ctx.db.begin().await.expect("begin");
            let request_view = Model {
                totp_enabled_at: on.totp_enabled_at,
                ..pending.clone()
            };
            let disabled = request_view.disable_two_factor(
                &txn,
                &key,
                &code,
                now().timestamp(),
                RequestContext::default(),
            );
            let disabled = disabled.await.expect("no error");
            assert!(
                matches!(disabled, DisableOutcome::SessionEnded),
                "{case}: {disabled:?}"
            );
            txn.rollback().await.expect("rollback");
            assert_eq!(stored(&ctx.db, user.id).await, on, "{case}");
        }
        assert_eq!(entries(&ctx.db).await, 0);
    })
    .await;
}
