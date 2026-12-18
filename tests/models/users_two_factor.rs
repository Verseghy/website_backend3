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
//! trash) changes nothing.
//!
//! The sign-in's TOTP step, `sign_in_with_code` (ADR 0006 §4, §6), and the
//! password step before it, `record_password_step`, are tested here on the
//! model too: a right code stores its step, so neither it nor an earlier
//! one signs in again; the step it opens follows the password rules of the
//! locked row, with `last_login_at` and the `login` entry only for the full
//! session, and judges a temporary password's expiry at the password step's
//! instant; and a sign-in that cannot complete tests no code. A script's
//! sign-in, `record_sign_in_with_code` (ADR 0006 §3), takes both steps on
//! one transaction: only a right code commits them, the rehash included,
//! and the two sign-ins share the last used step. A stored secret that
//! cannot be used is an error there too; the session follows the locked
//! row, which the caller compares with its answer; and two sign-ins with one
//! code at once sign in once. An account manager's reset,
//! `reset_two_factor`, reads only the locked row: it clears two-factor that
//! is on, whatever its stored secret holds, and writes nothing for two-factor
//! that is off or only started. Every account is invented.

use backend3::{
    domain::{
        activity::Actor,
        password_step::PasswordStep,
        totp::{CodeRejection, TotpSecret, code_for_step, step_at},
        totp_secret::{DecryptError, NONCE_LEN, PUBLISHED_LOCAL_KEY, TotpEncryptionKey, encrypt},
    },
    models::{
        activity_log::{self, RequestContext},
        user_recovery_codes,
        users::{
            AcceptedSignIn, ActiveModel, CodeInstants, CodeSignInOutcome, Column, DisableOutcome,
            EnableOutcome, Entity, Model, ResetOutcome, StartOutcome, StoredSecretError,
        },
    },
};
use chrono::{DateTime, TimeDelta, Utc};
use loco_rs::{app::AppContext, model::ModelError};
use sea_orm::{
    ActiveValue, ColumnTrait, DatabaseConnection, EntityTrait, IntoActiveModel, PaginatorTrait,
    QueryFilter, QueryOrder, QuerySelect, TransactionTrait, sea_query::LockType,
};

use crate::support::{
    admin_probe::account_with,
    concurrent::{until_waiting, with_second_pool},
    with_app,
};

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
            Ok(&[]),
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
            Ok(&[]),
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
            Ok(&[]),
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
                Ok(&[]),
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

/// The code of [`invented_secret`] for the step `offset` steps from the one
/// that contains [`now`].
fn code_at(offset: i64) -> String {
    let step = u64::try_from(step_at(now().timestamp()) + offset).expect("a step after the epoch");
    code_for_step(&invented_secret(), step)
}

/// The activity entries' actions, oldest first.
async fn actions(db: &DatabaseConnection) -> Vec<String> {
    let found = activity_log::Entity::find()
        .order_by_asc(activity_log::Column::Id)
        .all(db)
        .await
        .expect("read the activity log");
    found.into_iter().map(|entry| entry.action).collect()
}

/// An account with two-factor on with [`invented_secret`], after `change`
/// has adjusted it, as stored.
async fn two_factor_account(
    ctx: &AppContext,
    email: &str,
    change_row: impl FnOnce(&mut ActiveModel),
) -> Model {
    let user = account_with(ctx, email, &[], &[], change_row).await;
    let encrypted = encrypt(&published_key(), user.id, NONCE, &invented_secret()).to_vec();
    change(ctx, &user, turned_on(Some(encrypted))).await
}

/// Both steps of a sign-in at [`now`].
fn at_once() -> CodeInstants {
    CodeInstants {
        now: now(),
        password_checked: now(),
    }
}

/// Runs `sign_in_with_code` for `user` with `code`, password and code both
/// at [`now`], as [`sign_in_at`] does.
async fn sign_in_with(ctx: &AppContext, user: &Model, code: &str) -> CodeSignInOutcome {
    sign_in_at(ctx, user, code, at_once()).await
}

/// Runs `sign_in_with_code` for `user` with `code` at `instants` on a
/// transaction of its own, which it commits after a sign-in and rolls back
/// otherwise, as the TOTP step does.
async fn sign_in_at(
    ctx: &AppContext,
    user: &Model,
    code: &str,
    instants: CodeInstants,
) -> CodeSignInOutcome {
    let txn = ctx.db.begin().await.expect("begin");
    let outcome = user
        .sign_in_with_code(
            &txn,
            &published_key(),
            code,
            instants,
            RequestContext::default(),
        )
        .await
        .expect("no error");
    if matches!(outcome, CodeSignInOutcome::SignedIn { .. }) {
        txn.commit().await.expect("commit");
    } else {
        txn.rollback().await.expect("rollback");
    }
    outcome
}

#[tokio::test]
async fn a_right_code_completes_the_sign_in_and_signs_in_once() {
    with_app(|_router, ctx| async move {
        let user = two_factor_account(&ctx, "anna@example.test", |_| {}).await;
        let outcome = sign_in_with(&ctx, &user, &current_code()).await;
        let CodeSignInOutcome::SignedIn {
            user: signed_in,
            step,
        } = outcome
        else {
            panic!("a right code: {outcome:?}");
        };
        assert_eq!(step, PasswordStep::Done);
        let after = stored(&ctx.db, user.id).await;
        assert_eq!(*signed_in, after);
        assert_eq!(after.totp_last_step, Some(step_at(now().timestamp())));
        // The full session: `last_login_at` from PostgreSQL's clock, and the
        // `login` entry; the session state stays, so the token stays valid.
        assert!(after.last_login_at.is_some());
        assert_eq!(after.session_state(), user.session_state());
        assert_eq!(
            (after.updated_at, after.updated_by),
            (user.updated_at, user.updated_by)
        );
        assert_eq!(actions(&ctx.db).await, ["login"]);

        // The same code, and the code of an earlier step that the clock skew
        // would otherwise accept, never sign in again; the next step's code
        // does (ADR 0006 §6, "Replay").
        for (case, code) in [
            ("the same code", current_code()),
            ("an earlier step", code_at(-1)),
        ] {
            let outcome = sign_in_with(&ctx, &after, &code).await;
            assert!(
                matches!(
                    outcome,
                    CodeSignInOutcome::WrongCode(CodeRejection::Replayed)
                ),
                "{case}: {outcome:?}"
            );
        }
        assert_eq!(stored(&ctx.db, user.id).await, after);
        assert_eq!(actions(&ctx.db).await, ["login"]);
        let outcome = sign_in_with(&ctx, &after, &code_at(1)).await;
        assert!(
            matches!(outcome, CodeSignInOutcome::SignedIn { .. }),
            "{outcome:?}"
        );
        let later = stored(&ctx.db, user.id).await;
        assert_eq!(later.totp_last_step, Some(step_at(now().timestamp()) + 1));
        assert_eq!(actions(&ctx.db).await, ["login", "login"]);
    })
    .await;
}

#[tokio::test]
async fn a_wrong_code_writes_nothing() {
    with_app(|_router, ctx| async move {
        let user = two_factor_account(&ctx, "anna@example.test", |_| {}).await;
        let wrong = format!(
            "{:06}",
            (current_code().parse::<u32>().expect("digits") + 1) % 1_000_000
        );
        for code in [wrong.as_str(), "12345", "abcdef"] {
            let outcome = sign_in_with(&ctx, &user, code).await;
            assert!(
                matches!(outcome, CodeSignInOutcome::WrongCode(_)),
                "{code}: {outcome:?}"
            );
        }
        assert_eq!(stored(&ctx.db, user.id).await, user);
        assert_eq!(entries(&ctx.db).await, 0);
    })
    .await;
}

#[tokio::test]
async fn a_due_password_change_opens_only_that_step() {
    // ADR 0006 §4: the forced change completes the sign-in, so the code
    // writes neither `last_login_at` nor `login`; its step is stored all
    // the same.
    with_app(|_router, ctx| async move {
        let user = two_factor_account(&ctx, "anna@example.test", |row| {
            row.must_change_password = ActiveValue::Set(true);
            row.temp_password_expires_at =
                ActiveValue::Set(Some((now() + chrono::Duration::hours(1)).into()));
        })
        .await;
        let outcome = sign_in_with(&ctx, &user, &current_code()).await;
        let CodeSignInOutcome::SignedIn {
            user: signed_in,
            step,
        } = outcome
        else {
            panic!("a right code: {outcome:?}");
        };
        assert_eq!(step, PasswordStep::ChangePassword);
        assert_eq!(signed_in.last_login_at, None);
        assert_eq!(signed_in.totp_last_step, Some(step_at(now().timestamp())));
        assert_eq!(
            *signed_in,
            Model {
                totp_last_step: signed_in.totp_last_step,
                ..user
            }
        );
        assert_eq!(entries(&ctx.db).await, 0);
    })
    .await;
}

#[tokio::test]
async fn a_temporary_password_that_expires_between_the_steps_still_opens_the_change() {
    // ADR 0061 §2 (research: DECISIONS R48 (D207)): the expiry is a rule of
    // the sign-in's password, judged when the password was checked.
    with_app(|_router, ctx| async move {
        let user = two_factor_account(&ctx, "anna@example.test", |row| {
            row.must_change_password = ActiveValue::Set(true);
            row.temp_password_expires_at = ActiveValue::Set(Some(now().into()));
        })
        .await;
        let just_before = CodeInstants {
            now: now(),
            password_checked: now() - TimeDelta::seconds(1),
        };
        let outcome = sign_in_at(&ctx, &user, &current_code(), just_before).await;
        let CodeSignInOutcome::SignedIn {
            user: signed_in,
            step,
        } = outcome
        else {
            panic!("a password typed in time: {outcome:?}");
        };
        assert_eq!(step, PasswordStep::ChangePassword);
        assert_eq!(signed_in.last_login_at, None);
        assert_eq!(signed_in.totp_last_step, Some(step_at(now().timestamp())));
        assert_eq!(entries(&ctx.db).await, 0);

        // At its instant, the password had expired: nothing opens.
        let other = two_factor_account(&ctx, "bela@example.test", |row| {
            row.must_change_password = ActiveValue::Set(true);
            row.temp_password_expires_at = ActiveValue::Set(Some(now().into()));
        })
        .await;
        let at_expiry = CodeInstants {
            now: now() + TimeDelta::seconds(1),
            password_checked: now(),
        };
        let outcome = sign_in_at(&ctx, &other, &current_code(), at_expiry).await;
        assert!(
            matches!(outcome, CodeSignInOutcome::PasswordExpired),
            "{outcome:?}"
        );
        assert_eq!(stored(&ctx.db, other.id).await, other);
    })
    .await;
}

#[tokio::test]
async fn a_sign_in_that_cannot_complete_tests_no_code() {
    with_app(|_router, ctx| async move {
        // A temporary password that had expired at the password step: only
        // a change outside backend3 between the steps gets here, as the
        // password step refuses it itself.
        let expired = two_factor_account(&ctx, "anna@example.test", |row| {
            row.must_change_password = ActiveValue::Set(true);
            row.temp_password_expires_at = ActiveValue::Set(Some(now().into()));
        })
        .await;
        let outcome = sign_in_with(&ctx, &expired, &current_code()).await;
        assert!(
            matches!(outcome, CodeSignInOutcome::PasswordExpired),
            "{outcome:?}"
        );
        assert_eq!(stored(&ctx.db, expired.id).await, expired);

        // Sessions ended since the `mfa` token was issued, and two-factor
        // turned off outside backend3 with the session state unchanged.
        let user = two_factor_account(&ctx, "bela@example.test", |_| {}).await;
        let ended = change(
            &ctx,
            &user,
            ActiveModel {
                token_version: ActiveValue::Set(user.token_version + 1),
                ..Default::default()
            },
        )
        .await;
        let outcome = sign_in_with(&ctx, &user, &current_code()).await;
        assert!(
            matches!(outcome, CodeSignInOutcome::SessionEnded),
            "{outcome:?}"
        );
        assert_eq!(stored(&ctx.db, user.id).await, ended);
        let off = change(&ctx, &ended, turned_off()).await;
        let outcome = sign_in_with(&ctx, &ended, &current_code()).await;
        assert!(
            matches!(outcome, CodeSignInOutcome::SessionEnded),
            "{outcome:?}"
        );
        assert_eq!(stored(&ctx.db, user.id).await, off);

        // Two-factor on without a stored secret is a defect, never a code.
        let broken = change(&ctx, &off, turned_on(None)).await;
        let (key, code) = (published_key(), current_code());
        let txn = ctx.db.begin().await.expect("begin");
        let signed_in =
            broken.sign_in_with_code(&txn, &key, &code, at_once(), RequestContext::default());
        let error = signed_in.await.expect_err("no secret");
        assert_eq!(
            stored_secret_error(&error),
            StoredSecretError::Missing {
                account_id: user.id
            }
        );
        txn.rollback().await.expect("rollback");
        assert_eq!(entries(&ctx.db).await, 0);
    })
    .await;
}

#[tokio::test]
async fn the_password_step_stores_the_rehash_and_the_due_change_only() {
    // ADR 0006 §4, "Order of steps": the password step of an account with
    // two-factor on records what the password decided, and nothing that a
    // completed sign-in records.
    with_app(|_router, ctx| async move {
        let user = two_factor_account(&ctx, "anna@example.test", |_| {}).await;
        for (step, must_change) in [
            (PasswordStep::ChangePassword, true),
            (PasswordStep::Done, false),
        ] {
            let current = stored(&ctx.db, user.id).await;
            let accepted = AcceptedSignIn {
                user: current.clone(),
                rehashed_password: Some(format!("invented rehash {must_change}")),
            };
            let txn = ctx.db.begin().await.expect("begin");
            let recorded = accepted
                .into_active_model()
                .record_password_step(&txn, step);
            let recorded = recorded
                .await
                .expect("no error")
                .expect("the account matched");
            txn.commit().await.expect("commit");
            assert_eq!(
                recorded,
                Model {
                    must_change_password: must_change,
                    password_hash: Some(format!("invented rehash {must_change}")),
                    ..current
                },
                "{step:?}"
            );
            assert_eq!(stored(&ctx.db, user.id).await, recorded);
        }
        assert_eq!(entries(&ctx.db).await, 0);

        // An account whose sessions ended since its password was checked:
        // nothing is written.
        let checked = stored(&ctx.db, user.id).await;
        let ended = change(
            &ctx,
            &checked,
            ActiveModel {
                token_version: ActiveValue::Set(checked.token_version + 1),
                ..Default::default()
            },
        )
        .await;
        let txn = ctx.db.begin().await.expect("begin");
        let recorded = checked
            .into_active_model()
            .record_password_step(&txn, PasswordStep::ChangePassword);
        assert_eq!(recorded.await.expect("no error"), None);
        txn.commit().await.expect("commit");
        assert_eq!(stored(&ctx.db, user.id).await, ended);
    })
    .await;
}

/// Runs `record_sign_in_with_code` for `user` with `code` at [`now`], as a
/// script's sign-in does, on a transaction of its own, which it commits
/// after a sign-in and rolls back otherwise.
///
/// - `user`: the account as the password check saw it.
/// - `step`: what the password rules decided for the right password.
/// - `rehash`: the rehash of a legacy password, if the password was one.
async fn script_sign_in(
    ctx: &AppContext,
    user: &Model,
    step: PasswordStep,
    rehash: Option<&str>,
    code: &str,
) -> CodeSignInOutcome {
    let accepted = AcceptedSignIn {
        user: user.clone(),
        rehashed_password: rehash.map(str::to_owned),
    };
    let txn = ctx.db.begin().await.expect("begin");
    let key = published_key();
    let recorded = accepted.into_active_model().record_sign_in_with_code(
        &txn,
        step,
        &key,
        code,
        now(),
        RequestContext::default(),
    );
    let outcome = recorded.await.expect("no error");
    if matches!(outcome, CodeSignInOutcome::SignedIn { .. }) {
        txn.commit().await.expect("commit");
    } else {
        txn.rollback().await.expect("rollback");
    }
    outcome
}

#[tokio::test]
async fn a_script_s_sign_in_records_the_password_step_and_the_code_together() {
    // ADR 0006 §3: a script sends the code with its password, so both steps
    // are recorded on one transaction, and only a right code commits them.
    with_app(|_router, ctx| async move {
        let user = two_factor_account(&ctx, "anna@example.test", |_| {}).await;
        let rehash = "invented rehash of a legacy password";

        // A wrong code: nothing is written, the rehash included.
        let wrong = format!(
            "{:06}",
            (current_code().parse::<u32>().expect("digits") + 1) % 1_000_000
        );
        let outcome = script_sign_in(&ctx, &user, PasswordStep::Done, Some(rehash), &wrong).await;
        assert!(
            matches!(
                outcome,
                CodeSignInOutcome::WrongCode(CodeRejection::Mismatch)
            ),
            "{outcome:?}"
        );
        assert_eq!(stored(&ctx.db, user.id).await, user);
        assert_eq!(entries(&ctx.db).await, 0);

        // A right code: the rehash, the code's step, `last_login_at` and the
        // `login` entry, as the two steps of the browser write them; the
        // session state stays, so the token holds.
        let outcome = script_sign_in(
            &ctx,
            &user,
            PasswordStep::Done,
            Some(rehash),
            &current_code(),
        )
        .await;
        let CodeSignInOutcome::SignedIn {
            user: signed_in,
            step,
        } = outcome
        else {
            panic!("a right code: {outcome:?}");
        };
        assert_eq!(step, PasswordStep::Done);
        let after = stored(&ctx.db, user.id).await;
        assert_eq!(*signed_in, after);
        assert_eq!(after.password_hash.as_deref(), Some(rehash));
        assert_eq!(after.totp_last_step, Some(step_at(now().timestamp())));
        assert!(after.last_login_at.is_some());
        assert!(!after.must_change_password);
        assert_eq!(after.session_state(), user.session_state());
        assert_eq!(actions(&ctx.db).await, ["login"]);

        // The same code, and one of an earlier step, never sign in again,
        // whichever sign-in used them (ADR 0006 §6, "Replay").
        for (case, code) in [
            ("the same code", current_code()),
            ("an earlier step", code_at(-1)),
        ] {
            let outcome = script_sign_in(&ctx, &after, PasswordStep::Done, None, &code).await;
            assert!(
                matches!(
                    outcome,
                    CodeSignInOutcome::WrongCode(CodeRejection::Replayed)
                ),
                "{case}: {outcome:?}"
            );
            let outcome = sign_in_with(&ctx, &after, &code).await;
            assert!(
                matches!(
                    outcome,
                    CodeSignInOutcome::WrongCode(CodeRejection::Replayed)
                ),
                "{case}, at the browser's step: {outcome:?}"
            );
        }
        assert_eq!(stored(&ctx.db, user.id).await, after);
        assert_eq!(actions(&ctx.db).await, ["login"]);
    })
    .await;
}

#[tokio::test]
async fn a_script_s_right_code_with_a_due_password_change_opens_only_that_step() {
    // ADR 0006 §3, §4: the caller answers the 403; the code is used, the
    // change stored, and the sign-in is not complete, so neither
    // `last_login_at` nor `login`.
    with_app(|_router, ctx| async move {
        let user = two_factor_account(&ctx, "anna@example.test", |_| {}).await;
        let outcome = script_sign_in(
            &ctx,
            &user,
            PasswordStep::ChangePassword,
            Some("invented rehash of a short legacy password"),
            &current_code(),
        )
        .await;
        let CodeSignInOutcome::SignedIn {
            user: signed_in,
            step,
        } = outcome
        else {
            panic!("a right code: {outcome:?}");
        };
        assert_eq!(step, PasswordStep::ChangePassword);
        assert_eq!(
            *signed_in,
            Model {
                must_change_password: true,
                password_hash: Some("invented rehash of a short legacy password".to_owned()),
                totp_last_step: Some(step_at(now().timestamp())),
                ..user
            }
        );
        assert_eq!(stored(&ctx.db, user.id).await, *signed_in);
        assert_eq!(entries(&ctx.db).await, 0);
    })
    .await;
}

#[tokio::test]
async fn a_script_s_sign_in_of_a_changed_account_tests_no_code() {
    with_app(|_router, ctx| async move {
        // Sessions ended since the password was checked: the password step
        // matches no row, so no code is tested and nothing is written.
        let user = two_factor_account(&ctx, "anna@example.test", |_| {}).await;
        let ended = change(
            &ctx,
            &user,
            ActiveModel {
                token_version: ActiveValue::Set(user.token_version + 1),
                ..Default::default()
            },
        )
        .await;
        let outcome = script_sign_in(
            &ctx,
            &user,
            PasswordStep::Done,
            Some("rehash"),
            &current_code(),
        )
        .await;
        assert!(
            matches!(outcome, CodeSignInOutcome::SessionEnded),
            "{outcome:?}"
        );
        assert_eq!(stored(&ctx.db, user.id).await, ended);

        // Two-factor turned off outside backend3 with the session state
        // unchanged: the password step matches, the code's check finds
        // two-factor off, and the rollback drops the password step's writes.
        let off = change(&ctx, &ended, turned_off()).await;
        let outcome = script_sign_in(
            &ctx,
            &ended,
            PasswordStep::Done,
            Some("rehash"),
            &current_code(),
        )
        .await;
        assert!(
            matches!(outcome, CodeSignInOutcome::SessionEnded),
            "{outcome:?}"
        );
        assert_eq!(stored(&ctx.db, user.id).await, off);
        assert_eq!(entries(&ctx.db).await, 0);
    })
    .await;
}

#[tokio::test]
async fn a_script_s_sign_in_with_an_unusable_secret_is_an_error_and_writes_nothing() {
    // A defect, never a wrong code: the caller answers `500` and drops the
    // transaction, which takes the password step's writes with it, the
    // rehash included.
    with_app(|_router, ctx| async move {
        let user = two_factor_account(&ctx, "anna@example.test", |_| {}).await;
        // Bytes of another account's row: the associated data differs.
        let copied = encrypt(&published_key(), user.id + 1, NONCE, &invented_secret()).to_vec();
        for (columns, expected) in [
            (
                turned_on(None),
                StoredSecretError::Missing {
                    account_id: user.id,
                },
            ),
            (
                turned_on(Some(copied)),
                StoredSecretError::Unreadable {
                    account_id: user.id,
                    source: DecryptError::Authentication,
                },
            ),
        ] {
            let broken = change(&ctx, &user, columns).await;
            let accepted = AcceptedSignIn {
                user: broken.clone(),
                rehashed_password: Some("invented rehash of a legacy password".to_owned()),
            };
            let (key, code) = (published_key(), current_code());
            let txn = ctx.db.begin().await.expect("begin");
            let recorded = accepted.into_active_model().record_sign_in_with_code(
                &txn,
                PasswordStep::Done,
                &key,
                &code,
                now(),
                RequestContext::default(),
            );
            let error = recorded.await.expect_err("no usable secret");
            assert_eq!(stored_secret_error(&error), expected);
            txn.rollback().await.expect("rollback");
            assert_eq!(stored(&ctx.db, user.id).await, broken);
        }
        assert_eq!(entries(&ctx.db).await, 0);
    })
    .await;
}

#[tokio::test]
async fn a_script_s_sign_in_opens_the_session_of_the_locked_row() {
    // The password check saw no temporary password, so it decided the full
    // session; a temporary password's expiry set outside backend3 since then,
    // without ending the sessions, still lets the password step's `UPDATE`
    // match. The code's check decides from the locked row, as the browser's
    // TOTP step does, and says so: the caller compares it with the session
    // that its answer was built for.
    with_app(|_router, ctx| async move {
        let user = two_factor_account(&ctx, "anna@example.test", |_| {}).await;
        let until = now() + TimeDelta::hours(1);
        let temporary = ActiveModel {
            temp_password_expires_at: ActiveValue::Set(Some(until.into())),
            ..Default::default()
        };
        let changed = change(&ctx, &user, temporary).await;
        assert_eq!(changed.session_state(), user.session_state());
        let outcome = script_sign_in(&ctx, &user, PasswordStep::Done, None, &current_code()).await;
        let CodeSignInOutcome::SignedIn {
            user: signed_in,
            step,
        } = outcome
        else {
            panic!("a right code: {outcome:?}");
        };
        assert_eq!(step, PasswordStep::ChangePassword);
        // The model writes what that session writes: the code's step, and no
        // `last_login_at` or `login`. The controller refuses such a sign-in
        // and rolls it back (`auth_token_totp.rs` tests that); this helper
        // commits every sign-in.
        assert_eq!(signed_in.totp_last_step, Some(step_at(now().timestamp())));
        assert_eq!(signed_in.last_login_at, None);
        assert_eq!(entries(&ctx.db).await, 0);
    })
    .await;
}

#[tokio::test]
async fn two_script_sign_ins_with_one_code_at_once_sign_in_once() {
    // ADR 0006 §6, "Replay": the password step's `UPDATE` locks the row, and
    // the code's check reads the last used step under that lock, so the
    // second sign-in waits for the first and then finds the code used.
    with_app(|_router, ctx| async move {
        let user = two_factor_account(&ctx, "anna@example.test", |_| {}).await;
        let (ctx, user) = (&ctx, &user);
        // One session holds the row, the other polls: the test
        // configuration's two connections both wait in a sign-in.
        with_second_pool(&ctx.config.database.uri, 2, |pool| async move {
            let holding = pool.begin().await.expect("begin");
            let row = Entity::find_by_id(user.id).lock(LockType::NoKeyUpdate);
            let row = row.one(&holding).await.expect("lock the account");
            assert_eq!(row.as_ref(), Some(user));
            let code = current_code();
            let (first, second, ()) = tokio::join!(
                script_sign_in(ctx, user, PasswordStep::Done, None, &code),
                script_sign_in(ctx, user, PasswordStep::Done, None, &code),
                async {
                    until_waiting(&pool, 2).await;
                    holding.commit().await.expect("release the row");
                }
            );
            let signed_in = [&first, &second]
                .into_iter()
                .filter(|outcome| matches!(outcome, CodeSignInOutcome::SignedIn { .. }))
                .count();
            let replayed = [&first, &second]
                .into_iter()
                .filter(|outcome| {
                    matches!(
                        outcome,
                        CodeSignInOutcome::WrongCode(CodeRejection::Replayed)
                    )
                })
                .count();
            assert_eq!((signed_in, replayed), (1, 1), "{first:?}, {second:?}");
        })
        .await;
        let after = stored(&ctx.db, user.id).await;
        assert_eq!(after.totp_last_step, Some(step_at(now().timestamp())));
        assert_eq!(actions(&ctx.db).await, ["login"]);
    })
    .await;
}

/// Resets the two-factor sign-in of `user` on the row that
/// `users::Model::lock_live_by_id` locks, as `actor`, and commits it.
async fn reset_as(ctx: &AppContext, user: &Model, actor: &Model) -> ResetOutcome {
    let txn = ctx.db.begin().await.expect("begin");
    let locked = Model::lock_live_by_id(&txn, user.id).await;
    let locked = locked.expect("the live account");
    let outcome = locked
        .reset_two_factor(&txn, Actor::User(actor.id), RequestContext::default())
        .await
        .expect("the reset");
    txn.commit().await.expect("commit");
    outcome
}

#[tokio::test]
async fn a_reset_clears_two_factor_on_the_locked_row_without_reading_the_secret() {
    // An account manager resets it for the person who lost the device and
    // the codes (ADR 0006 §6), so no code is checked and no secret decrypted:
    // one that no longer decrypts, or is missing, is cleared too.
    with_app(|_router, ctx| async move {
        let manager = account_with(&ctx, "kezelo@example.test", &[], &[], |_| {}).await;
        let user = account_with(&ctx, "anna@example.test", &[], &[], |_| {}).await;
        let copied = encrypt(&published_key(), user.id + 1, NONCE, &invented_secret()).to_vec();
        // Text that the CHECK takes, no hash of anything.
        let code = "$argon2id$invented-not-a-hash".to_owned();
        for (on, codes) in [(turned_on(Some(copied)), 2), (turned_on(None), 0)] {
            let on = change(&ctx, &user, on).await;
            let txn = ctx.db.begin().await.expect("begin");
            let hashes = vec![code.clone(); codes];
            user_recovery_codes::Model::replace_set(&txn, user.id, &hashes)
                .await
                .expect("store the codes");
            txn.commit().await.expect("commit");
            let ResetOutcome::Reset(reset) = reset_as(&ctx, &user, &manager).await else {
                panic!("reset");
            };
            let expected = Model {
                totp_secret_encrypted: None,
                totp_enabled_at: None,
                totp_last_step: None,
                token_version: on.token_version + 1,
                ..on
            };
            assert_eq!(*reset, expected);
            assert_eq!(stored(&ctx.db, user.id).await, expected);
            let open = user_recovery_codes::Model::open_of(&ctx.db, user.id).await;
            assert_eq!(open.expect("read the codes").len(), 0);
        }
        let entries = activity_log::Entity::find()
            .order_by_asc(activity_log::Column::Id)
            .all(&ctx.db)
            .await
            .expect("read the entries");
        let entries: Vec<_> = entries
            .iter()
            .map(|entry| (entry.action.as_str(), entry.actor_id, entry.entity_id))
            .collect();
        let entry = ("totp_reset", Some(manager.id), Some(user.id));
        assert_eq!(entries, [entry, entry]);
    })
    .await;
}

#[tokio::test]
async fn a_reset_of_two_factor_that_is_off_writes_nothing() {
    // Off on the locked row, or only started: a set-up that no code has
    // confirmed signs nobody in, and the person's next start replaces it.
    with_app(|_router, ctx| async move {
        let manager = account_with(&ctx, "kezelo@example.test", &[], &[], |_| {}).await;
        let user = account_with(&ctx, "anna@example.test", &[], &[], |_| {}).await;
        let started = ActiveModel {
            totp_secret_encrypted: ActiveValue::Set(Some(vec![1, 2, 3])),
            ..Default::default()
        };
        for columns in [turned_off(), started] {
            let before = change(&ctx, &user, columns).await;
            assert!(matches!(
                reset_as(&ctx, &user, &manager).await,
                ResetOutcome::NotOn
            ));
            assert_eq!(stored(&ctx.db, user.id).await, before);
        }
        assert_eq!(entries(&ctx.db).await, 0);
    })
    .await;
}
