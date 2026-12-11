//! The recovery codes of two-factor sign-in, „Helyreállító kódok”
//! (ADR 0006 §6, §7), on the model: the rows of `user_recovery_codes`, the
//! account events that write them, and the hashing that compares a typed
//! code with them.
//!
//! A set replaces the old one; a code is used once, by the `UPDATE` that
//! marks it, so a code that another request used meanwhile changes nothing;
//! a sign-in with a code writes `recovery_code_used` before `login`, and a
//! turn-off with one writes it before `totp_disabled` and deletes every
//! code; new codes need a current code of the app, whose step they use up,
//! and end no session. Only an Argon2id hash is ever stored. Every account,
//! password and code is invented.

use backend3::{
    domain::{
        password_hash::DUMMY_PASSWORD_HASH,
        password_step::PasswordStep,
        recovery_codes::{
            RECOVERY_CODE_COUNT, RECOVERY_CODE_LEN, RecoveryCode, typed_recovery_code,
        },
        totp::{CodeRejection, TotpSecret, code_for_step, step_at},
        totp_secret::{NONCE_LEN, PUBLISHED_LOCAL_KEY, TotpEncryptionKey, encrypt},
    },
    models::{
        activity_log::{self, RequestContext},
        user_recovery_codes::{self, OpenCode},
        users::{
            self, ActiveModel, CodeSignInOutcome, Column, DisableOutcome, EnableOutcome, Entity,
            Model, RecoveryCodeCheck, RegenerateOutcome, SetUpCheck,
        },
    },
};
use chrono::{DateTime, TimeDelta, Utc};
use loco_rs::app::AppContext;
use sea_orm::{
    ActiveValue, ColumnTrait, DatabaseConnection, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, TransactionTrait,
};

use crate::support::{
    admin_probe::account_with,
    hashing,
    hashing_cost::{assert_hashing_cost_floor, assert_same_hashing_cost},
    with_app,
};

/// The row id of a typed recovery code that matched none of the open ones.
const MATCHED_NONE: Option<i64> = None;

/// The instant of every check, as the app clock would give it.
fn now() -> DateTime<Utc> {
    "2026-12-10T08:00:00Z".parse().expect("RFC 3339")
}

/// The published local key, which the test configuration derives too.
fn published_key() -> TotpEncryptionKey {
    TotpEncryptionKey::from_base64(PUBLISHED_LOCAL_KEY).expect("the published local key")
}

/// An invented secret.
fn invented_secret() -> TotpSecret {
    TotpSecret::from_bytes([5; 20])
}

/// The code of [`invented_secret`] at [`now`].
fn current_code() -> String {
    let step = u64::try_from(step_at(now().timestamp())).expect("a step after the epoch");
    code_for_step(&invented_secret(), step)
}

/// An invented password, whose hash the test accounts hold.
const PASSWORD: &str = "próba-jelszó-123";

/// A wrong password for the accounts with [`PASSWORD`].
const WRONG_PASSWORD: &str = "rossz-jelszó-1234";

/// The recovery code that the invented bytes `byte` give.
fn code_of(byte: u8) -> RecoveryCode {
    RecoveryCode::from_random([byte; RECOVERY_CODE_LEN])
}

/// The Argon2id hashes of `codes`, as a new set stores them.
fn hashes_of(codes: &[RecoveryCode]) -> Vec<String> {
    codes
        .iter()
        .map(|code| users::hash_password(code.as_str()).expect("hash an invented code"))
        .collect()
}

/// An account with `PASSWORD` and two-factor on with [`invented_secret`],
/// after `change_row` has adjusted it, as stored.
async fn two_factor_account(
    ctx: &AppContext,
    email: &str,
    change_row: impl FnOnce(&mut ActiveModel),
) -> Model {
    let password_hash = users::hash_password(PASSWORD).expect("hash an invented password");
    let user = account_with(ctx, email, &[], &[], |row| {
        row.password_hash = ActiveValue::Set(Some(password_hash));
        row.totp_enabled_at = ActiveValue::Set(Some(now().into()));
        change_row(row);
    })
    .await;
    let encrypted = encrypt(
        &published_key(),
        user.id,
        [3; NONCE_LEN],
        &invented_secret(),
    );
    let columns = ActiveModel {
        totp_secret_encrypted: ActiveValue::Set(Some(encrypted.to_vec())),
        ..Default::default()
    };
    change(ctx, &user, columns).await
}

/// Changes the stored row of `user` with `columns`, outside every write of
/// backend3, and returns the stored row.
async fn change(ctx: &AppContext, user: &Model, columns: ActiveModel) -> Model {
    Entity::update_many()
        .set(columns)
        .filter(Column::Id.eq(user.id))
        .exec(&ctx.db)
        .await
        .expect("change the row");
    stored(&ctx.db, user.id).await
}

/// The stored account `id`.
async fn stored(db: &DatabaseConnection, id: i64) -> Model {
    let user = Entity::find_by_id(id).one(db).await;
    user.expect("read the account").expect("the account exists")
}

/// Stores `hashes` as the set of `user`, committed.
async fn store_set(db: &DatabaseConnection, user: &Model, hashes: &[String]) {
    let txn = db.begin().await.expect("begin");
    user_recovery_codes::Model::replace_set(&txn, user.id, hashes)
        .await
        .expect("store the set");
    txn.commit().await.expect("commit");
}

/// The open codes of `user`.
async fn open(db: &DatabaseConnection, user: &Model) -> Vec<OpenCode> {
    user_recovery_codes::Model::open_of(db, user.id)
        .await
        .expect("read the open codes")
}

/// The ids of the open codes of `user`, in order.
async fn open_ids(db: &DatabaseConnection, user: &Model) -> Vec<i64> {
    open(db, user)
        .await
        .into_iter()
        .map(|code| code.id)
        .collect()
}

/// How many rows `user` has in `user_recovery_codes`, used or not.
async fn rows(db: &DatabaseConnection, user: &Model) -> u64 {
    user_recovery_codes::Entity::find()
        .filter(user_recovery_codes::Column::UserId.eq(user.id))
        .count(db)
        .await
        .expect("count the rows")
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

/// Commits `txn` after an outcome that changed something, and rolls it back
/// otherwise.
async fn finish(txn: sea_orm::DatabaseTransaction, changed: bool) {
    if changed {
        txn.commit().await.expect("commit");
    } else {
        txn.rollback().await.expect("rollback");
    }
}

/// Runs `sign_in_with_recovery_code` for `user` with the row `code_id`, or
/// none for a code that matched none, the password checked at
/// `password_checked`, as the TOTP step does.
async fn sign_in(
    ctx: &AppContext,
    user: &Model,
    code_id: impl Into<Option<i64>>,
    password_checked: DateTime<Utc>,
) -> CodeSignInOutcome {
    let txn = ctx.db.begin().await.expect("begin");
    let outcome = user
        .sign_in_with_recovery_code(
            &txn,
            code_id.into(),
            password_checked,
            RequestContext::default(),
        )
        .await
        .expect("no error");
    finish(txn, matches!(outcome, CodeSignInOutcome::SignedIn { .. })).await;
    outcome
}

/// Runs `disable_two_factor_with_recovery_code` for `user` with the row
/// `code_id`, or none for a code that matched none.
async fn turn_off_with(
    ctx: &AppContext,
    user: &Model,
    code_id: impl Into<Option<i64>>,
) -> DisableOutcome {
    let txn = ctx.db.begin().await.expect("begin");
    let outcome = user
        .disable_two_factor_with_recovery_code(&txn, code_id.into(), RequestContext::default())
        .await
        .expect("no error");
    finish(txn, matches!(outcome, DisableOutcome::Disabled(_))).await;
    outcome
}

/// Runs `regenerate_recovery_codes` for `user` with `code` and `hashes`.
async fn regenerate(
    ctx: &AppContext,
    user: &Model,
    code: &str,
    hashes: &[String],
) -> RegenerateOutcome {
    let txn = ctx.db.begin().await.expect("begin");
    let outcome = user
        .regenerate_recovery_codes(
            &txn,
            &published_key(),
            code,
            now().timestamp(),
            hashes,
            RequestContext::default(),
        )
        .await
        .expect("no error");
    finish(txn, outcome == RegenerateOutcome::Regenerated).await;
    outcome
}

#[tokio::test]
async fn a_new_set_replaces_the_old_one_and_each_code_is_used_once() {
    with_app(|_router, ctx| async move {
        let user = account_with(&ctx, "anna@example.test", &[], &[], |_| {}).await;
        let other = account_with(&ctx, "bela@example.test", &[], &[], |_| {}).await;
        store_set(&ctx.db, &user, &hashes_of(&[code_of(1), code_of(2)])).await;
        let ids = open_ids(&ctx.db, &user).await;
        assert_eq!(ids.len(), 2);
        assert!(ids[0] < ids[1], "in the order they were stored");

        let txn = ctx.db.begin().await.expect("begin");
        // Another account's row never matches.
        let foreign = user_recovery_codes::Model::mark_used(&txn, other.id, ids[0]).await;
        assert!(!foreign.expect("no error"));
        let first = user_recovery_codes::Model::mark_used(&txn, user.id, ids[0]).await;
        assert!(first.expect("no error"), "an open code");
        let again = user_recovery_codes::Model::mark_used(&txn, user.id, ids[0]).await;
        assert!(!again.expect("no error"), "a used code");
        txn.commit().await.expect("commit");
        assert_eq!(open_ids(&ctx.db, &user).await, vec![ids[1]]);
        let spent = user_recovery_codes::Entity::find_by_id(ids[0])
            .one(&ctx.db)
            .await
            .expect("read the row")
            .expect("the used row stays");
        assert!(spent.used_at.is_some());

        // A new set deletes every old row, the used one too.
        store_set(&ctx.db, &user, &hashes_of(&[code_of(3)])).await;
        assert_eq!(rows(&ctx.db, &user).await, 1);
        let new = open_ids(&ctx.db, &user).await;
        assert!(new[0] > ids[1]);

        let txn = ctx.db.begin().await.expect("begin");
        let deleted = user_recovery_codes::Model::delete_all(&txn, user.id).await;
        assert_eq!(deleted.expect("no error"), 1);
        txn.commit().await.expect("commit");
        assert_eq!(rows(&ctx.db, &user).await, 0);
        assert_eq!(
            actions(&ctx.db).await,
            Vec::<String>::new(),
            "the rows write no entry"
        );
    })
    .await;
}

#[tokio::test]
async fn only_an_argon2id_hash_is_stored() {
    with_app(|_router, ctx| async move {
        let user = account_with(&ctx, "anna@example.test", &[], &[], |_| {}).await;
        for value in [
            code_of(1).as_str().to_owned(),
            "$argon2i$v=19$m=19456,t=2,p=1$c2FsdA$aGFzaA".to_owned(),
            String::new(),
        ] {
            let txn = ctx.db.begin().await.expect("begin");
            let values = [value.clone()];
            let stored = user_recovery_codes::Model::replace_set(&txn, user.id, &values);
            let error = stored.await.expect_err("refused by the CHECK");
            assert!(
                error
                    .to_string()
                    .contains("user_recovery_codes_hash_is_argon2id"),
                "{value:?}: {error}"
            );
            txn.rollback().await.expect("rollback");
        }
        assert_eq!(rows(&ctx.db, &user).await, 0);
    })
    .await;
}

#[tokio::test]
async fn a_typed_code_matches_only_an_open_code_of_the_set() {
    with_app(|_router, ctx| async move {
        let user = two_factor_account(&ctx, "anna@example.test", |_| {}).await;
        let codes = [code_of(1), code_of(2)];
        store_set(&ctx.db, &user, &hashes_of(&codes)).await;
        let set = open(&ctx.db, &user).await;
        let hashing = hashing();

        // Typed as people type it back from paper.
        let typed = typed_recovery_code(&codes[1].as_str().to_uppercase()).expect("well-formed");
        let found = users::Model::find_recovery_code(&hashing, typed.clone(), set.clone()).await;
        assert_eq!(found.expect("no error").expect("a permit"), Some(set[1].id));
        let unknown = users::Model::find_recovery_code(&hashing, code_of(3), set.clone()).await;
        assert_eq!(unknown.expect("no error").expect("a permit"), None);
        let none_open = users::Model::find_recovery_code(&hashing, typed.clone(), Vec::new()).await;
        assert_eq!(none_open.expect("no error").expect("a permit"), None);

        // With the password of a turn-off.
        for (password, typed, expected) in [
            (
                WRONG_PASSWORD,
                typed.clone(),
                RecoveryCodeCheck::WrongPassword,
            ),
            (PASSWORD, code_of(3), RecoveryCodeCheck::WrongCode),
            (PASSWORD, typed, RecoveryCodeCheck::Matched(set[1].id)),
        ] {
            let checked = user
                .confirm_password_and_recovery_code(
                    &hashing,
                    password.to_owned(),
                    typed,
                    set.clone(),
                )
                .await;
            assert_eq!(checked.expect("no error").expect("a permit"), expected);
        }

        // A new set is answered for the right password only; a wrong one
        // hashes it all the same and drops it (the cost tests below).
        let new = vec![code_of(7), code_of(8)];
        let wrong = user
            .confirm_password_for_new_codes(&hashing, WRONG_PASSWORD.to_owned(), new.clone())
            .await;
        assert_eq!(wrong.expect("no error").expect("a permit"), None);
        let right = user
            .confirm_password_for_new_codes(&hashing, PASSWORD.to_owned(), new.clone())
            .await;
        let hashes = right.expect("no error").expect("a permit").expect("hashed");
        assert_eq!(hashes.len(), new.len());
        for (code, hash) in new.iter().zip(&hashes) {
            assert!(hash.starts_with("$argon2id$"), "{hash}");
            assert!(users::verify_stored_password(Some(hash), code.as_str()));
        }
        assert_eq!(
            RECOVERY_CODE_COUNT, 10,
            "the set that the uniform cost pads to"
        );
    })
    .await;
}

#[tokio::test]
async fn a_recovery_code_signs_in_once_with_its_entry() {
    with_app(|_router, ctx| async move {
        let user = two_factor_account(&ctx, "anna@example.test", |_| {}).await;
        store_set(&ctx.db, &user, &hashes_of(&[code_of(1), code_of(2)])).await;
        let ids = open_ids(&ctx.db, &user).await;

        // A code that matched none passes the account's checks and is then
        // refused, with nothing written: the caller counts it.
        let none = sign_in(&ctx, &user, MATCHED_NONE, now()).await;
        assert!(
            matches!(none, CodeSignInOutcome::WrongRecoveryCode),
            "{none:?}"
        );
        assert_eq!(actions(&ctx.db).await, Vec::<String>::new());
        assert_eq!(stored(&ctx.db, user.id).await, user);

        let outcome = sign_in(&ctx, &user, ids[0], now()).await;
        let CodeSignInOutcome::SignedIn {
            user: signed_in,
            step,
        } = outcome
        else {
            panic!("signed in: {outcome:?}");
        };
        assert_eq!(step, PasswordStep::Done);
        assert!(signed_in.last_login_at.is_some());
        // No step of the app was used, and the session is the token's.
        assert_eq!(signed_in.totp_last_step, user.totp_last_step);
        assert_eq!(signed_in.token_version, user.token_version);
        assert_eq!(actions(&ctx.db).await, ["recovery_code_used", "login"]);
        assert_eq!(open_ids(&ctx.db, &user).await, vec![ids[1]]);

        // The same code again, as a second request that waited for the row.
        let again = sign_in(&ctx, &user, ids[0], now()).await;
        assert!(
            matches!(again, CodeSignInOutcome::WrongRecoveryCode),
            "{again:?}"
        );
        assert_eq!(actions(&ctx.db).await.len(), 2, "nothing more is written");
        assert_eq!(stored(&ctx.db, user.id).await, *signed_in);

        // The entry names the account as its record and its actor.
        let entry = activity_log::Entity::find()
            .filter(activity_log::Column::Action.eq("recovery_code_used"))
            .one(&ctx.db)
            .await
            .expect("read the entry")
            .expect("the entry");
        assert_eq!(entry.actor_id, Some(user.id));
        assert_eq!(entry.entity_id, Some(user.id));
    })
    .await;
}

#[tokio::test]
async fn a_recovery_code_opens_the_forced_password_change_without_login() {
    with_app(|_router, ctx| async move {
        let user = two_factor_account(&ctx, "anna@example.test", |row| {
            row.must_change_password = ActiveValue::Set(true);
        })
        .await;
        store_set(&ctx.db, &user, &hashes_of(&[code_of(1)])).await;
        let ids = open_ids(&ctx.db, &user).await;
        let outcome = sign_in(&ctx, &user, ids[0], now()).await;
        let CodeSignInOutcome::SignedIn {
            user: signed_in,
            step,
        } = outcome
        else {
            panic!("signed in: {outcome:?}");
        };
        assert_eq!(step, PasswordStep::ChangePassword);
        assert!(signed_in.must_change_password);
        assert_eq!(signed_in.last_login_at, None, "no completed sign-in yet");
        // The code is spent all the same.
        assert_eq!(actions(&ctx.db).await, ["recovery_code_used"]);
        assert_eq!(open_ids(&ctx.db, &user).await, Vec::<i64>::new());
    })
    .await;
}

#[tokio::test]
async fn a_sign_in_that_cannot_complete_spends_no_recovery_code() {
    // The account is checked first, as for the app's code, so such a sign-in
    // is refused as it is, whether the recovery code matched or not, and the
    // caller counts neither (ADR 0067 §1, "Every check stays").
    with_app(|_router, ctx| async move {
        // A temporary password that had expired when the password step
        // checked it, changed outside backend3 between the steps.
        let expired = two_factor_account(&ctx, "anna@example.test", |row| {
            row.must_change_password = ActiveValue::Set(true);
            let until = now() - TimeDelta::minutes(1);
            row.temp_password_expires_at = ActiveValue::Set(Some(until.into()));
        })
        .await;
        store_set(&ctx.db, &expired, &hashes_of(&[code_of(1)])).await;
        let ids = open_ids(&ctx.db, &expired).await;
        for code_id in [Some(ids[0]), MATCHED_NONE] {
            let outcome = sign_in(&ctx, &expired, code_id, now()).await;
            assert!(
                matches!(outcome, CodeSignInOutcome::PasswordExpired),
                "{code_id:?}: {outcome:?}"
            );
        }
        assert_eq!(open_ids(&ctx.db, &expired).await, ids);

        // Sessions that ended since the password step, and two-factor that
        // was turned off outside backend3.
        let user = two_factor_account(&ctx, "bela@example.test", |_| {}).await;
        store_set(&ctx.db, &user, &hashes_of(&[code_of(2)])).await;
        let ids = open_ids(&ctx.db, &user).await;
        let ended = ActiveModel {
            token_version: ActiveValue::Set(user.token_version + 1),
            ..Default::default()
        };
        let after = change(&ctx, &user, ended).await;
        for code_id in [Some(ids[0]), MATCHED_NONE] {
            let outcome = sign_in(&ctx, &user, code_id, now()).await;
            assert!(
                matches!(outcome, CodeSignInOutcome::SessionEnded),
                "{code_id:?}: {outcome:?}"
            );
        }
        let off = ActiveModel {
            totp_enabled_at: ActiveValue::Set(None),
            ..Default::default()
        };
        let off = change(&ctx, &after, off).await;
        for code_id in [Some(ids[0]), MATCHED_NONE] {
            let outcome = sign_in(&ctx, &off, code_id, now()).await;
            assert!(
                matches!(outcome, CodeSignInOutcome::SessionEnded),
                "{code_id:?}: {outcome:?}"
            );
        }
        assert_eq!(open_ids(&ctx.db, &user).await, ids);
        assert_eq!(actions(&ctx.db).await, Vec::<String>::new());
    })
    .await;
}

#[tokio::test]
async fn a_recovery_code_turns_two_factor_off_and_every_code_goes() {
    with_app(|_router, ctx| async move {
        let user = two_factor_account(&ctx, "anna@example.test", |_| {}).await;
        store_set(&ctx.db, &user, &hashes_of(&[code_of(1), code_of(2)])).await;
        let ids = open_ids(&ctx.db, &user).await;
        // A code that a sign-in used is no longer open.
        let txn = ctx.db.begin().await.expect("begin");
        let marked = user_recovery_codes::Model::mark_used(&txn, user.id, ids[0]).await;
        assert!(marked.expect("no error"));
        txn.commit().await.expect("commit");
        // That one, and one that matched none, are refused the same way.
        for code_id in [Some(ids[0]), MATCHED_NONE] {
            let refused = turn_off_with(&ctx, &user, code_id).await;
            assert!(
                matches!(refused, DisableOutcome::WrongRecoveryCode),
                "{code_id:?}: {refused:?}"
            );
        }
        assert_eq!(stored(&ctx.db, user.id).await, user);
        assert_eq!(actions(&ctx.db).await, Vec::<String>::new());

        let outcome = turn_off_with(&ctx, &user, ids[1]).await;
        let DisableOutcome::Disabled(off) = outcome else {
            panic!("turned off: {outcome:?}");
        };
        assert_eq!(off.totp_enabled_at, None);
        assert_eq!(off.totp_secret_encrypted, None);
        assert_eq!(off.token_version, user.token_version + 1, "sessions end");
        assert_eq!(rows(&ctx.db, &user).await, 0, "the used codes go too");
        assert_eq!(
            actions(&ctx.db).await,
            ["recovery_code_used", "totp_disabled"]
        );

        // Off already, and a session that ended: nothing changes, and a code
        // that matched none is refused as such too, before it could count.
        for code_id in [Some(ids[1]), MATCHED_NONE] {
            let again = turn_off_with(&ctx, &off, code_id).await;
            assert!(matches!(again, DisableOutcome::NotOn), "{again:?}");
            let again = turn_off_with(&ctx, &user, code_id).await;
            assert!(matches!(again, DisableOutcome::SessionEnded), "{again:?}");
        }
        assert_eq!(actions(&ctx.db).await.len(), 2);
    })
    .await;
}

#[tokio::test]
async fn turning_two_factor_on_stores_the_first_set_and_off_deletes_it() {
    with_app(|_router, ctx| async move {
        let key = published_key();
        let user = account_with(&ctx, "anna@example.test", &[], &[], |_| {}).await;
        // A row that no set-up should keep, as an operator's fix could leave.
        store_set(&ctx.db, &user, &hashes_of(&[code_of(9)])).await;
        let stale = open_ids(&ctx.db, &user).await;
        let encrypted = encrypt(&key, user.id, [3; NONCE_LEN], &invented_secret());
        let pending = ActiveModel {
            totp_secret_encrypted: ActiveValue::Set(Some(encrypted.to_vec())),
            ..Default::default()
        };
        let pending = change(&ctx, &user, pending).await;

        let hashes = hashes_of(&[code_of(1), code_of(2)]);
        let txn = ctx.db.begin().await.expect("begin");
        let code = current_code();
        let enabled = pending
            .enable_two_factor(
                &txn,
                &key,
                &code,
                now().timestamp(),
                Ok(&hashes),
                RequestContext::default(),
            )
            .await
            .expect("no error");
        let EnableOutcome::Enabled(on) = enabled else {
            panic!("turned on: {enabled:?}");
        };
        txn.commit().await.expect("commit");
        let ids = open_ids(&ctx.db, &user).await;
        assert_eq!(ids.len(), 2);
        assert!(!ids.contains(&stale[0]), "the stale row is gone");
        assert_eq!(rows(&ctx.db, &user).await, 2);

        // Off with the app's code: the codes go with the secret.
        let txn = ctx.db.begin().await.expect("begin");
        let next = code_for_step(
            &invented_secret(),
            u64::try_from(step_at(now().timestamp()) + 1).expect("a step"),
        );
        let disabled = on
            .disable_two_factor(
                &txn,
                &key,
                &next,
                now().timestamp(),
                RequestContext::default(),
            )
            .await
            .expect("no error");
        assert!(
            matches!(disabled, DisableOutcome::Disabled(_)),
            "{disabled:?}"
        );
        txn.commit().await.expect("commit");
        assert_eq!(rows(&ctx.db, &user).await, 0);
        assert_eq!(actions(&ctx.db).await, ["totp_enabled", "totp_disabled"]);
    })
    .await;
}

#[tokio::test]
async fn new_codes_need_a_current_code_and_replace_the_set() {
    with_app(|_router, ctx| async move {
        let user = two_factor_account(&ctx, "anna@example.test", |_| {}).await;
        store_set(&ctx.db, &user, &hashes_of(&[code_of(1)])).await;
        let old = open_ids(&ctx.db, &user).await;
        let new = hashes_of(&[code_of(2), code_of(3)]);

        let wrong = regenerate(&ctx, &user, "000000", &new).await;
        assert!(
            matches!(wrong, RegenerateOutcome::WrongCode(CodeRejection::Mismatch)),
            "{wrong:?}"
        );
        assert_eq!(open_ids(&ctx.db, &user).await, old);

        let code = current_code();
        assert_eq!(
            regenerate(&ctx, &user, &code, &new).await,
            RegenerateOutcome::Regenerated
        );
        let after = stored(&ctx.db, user.id).await;
        assert_eq!(after.totp_last_step, Some(step_at(now().timestamp())));
        // An account event that ends no session (ADR 0006 §2).
        assert_eq!(after.token_version, user.token_version);
        assert_eq!(after.updated_at, user.updated_at);
        let ids = open_ids(&ctx.db, &user).await;
        assert_eq!(ids.len(), 2);
        assert!(ids.iter().all(|id| *id > old[0]), "the old set is gone");
        assert_eq!(actions(&ctx.db).await, ["recovery_codes_regenerated"]);

        // The code's step is used up, as at the sign-in.
        let replayed = regenerate(&ctx, &user, &code, &new).await;
        assert!(
            matches!(
                replayed,
                RegenerateOutcome::WrongCode(CodeRejection::Replayed)
            ),
            "{replayed:?}"
        );

        // Off, and a session that ended: nothing changes.
        let ended = ActiveModel {
            token_version: ActiveValue::Set(user.token_version + 1),
            ..Default::default()
        };
        let ended = change(&ctx, &user, ended).await;
        assert_eq!(
            regenerate(&ctx, &user, &code, &new).await,
            RegenerateOutcome::SessionEnded
        );
        let off = ActiveModel {
            totp_enabled_at: ActiveValue::Set(None),
            ..Default::default()
        };
        let off = change(&ctx, &ended, off).await;
        assert_eq!(
            regenerate(&ctx, &off, &code, &new).await,
            RegenerateOutcome::NotOn
        );
        assert_eq!(open_ids(&ctx.db, &user).await, ids);
        assert_eq!(actions(&ctx.db).await.len(), 1);
    })
    .await;
}

#[tokio::test]
async fn a_set_up_code_is_checked_as_turning_on_checks_it() {
    // Turning two-factor on hashes the first set only for a code that
    // `check_setup_code` accepts, because a wrong set-up code is not counted
    // (research: DECISIONS R51 (D227)); without a set, the step refuses the
    // code whatever the locked row says, after the checks that come first.
    with_app(|_router, ctx| async move {
        let key = published_key();
        let at = now().timestamp();
        let user = account_with(&ctx, "anna@example.test", &[], &[], |_| {}).await;
        // No set-up was started: the step answers that itself.
        let unstarted = user.check_setup_code(&key, "000000", at);
        assert_eq!(unstarted.expect("no error"), Ok(()));
        let encrypted = encrypt(&key, user.id, [3; NONCE_LEN], &invented_secret());
        let pending = ActiveModel {
            totp_secret_encrypted: ActiveValue::Set(Some(encrypted.to_vec())),
            ..Default::default()
        };
        let pending = change(&ctx, &user, pending).await;

        // The window of steps that the step accepts, and nothing else.
        let next = code_for_step(
            &invented_secret(),
            u64::try_from(step_at(at) + 1).expect("a step"),
        );
        for (code, expected) in [
            (current_code(), Ok(())),
            (next, Ok(())),
            ("000000".to_owned(), Err(CodeRejection::Mismatch)),
            ("12345".to_owned(), Err(CodeRejection::Malformed)),
        ] {
            let checked = pending.check_setup_code(&key, &code, at);
            assert_eq!(checked.expect("no error"), expected, "{code}");
        }

        // No set: even the right code is refused, and nothing is written.
        let txn = ctx.db.begin().await.expect("begin");
        let code = current_code();
        let without_set = Err(CodeRejection::Mismatch);
        let enabled = pending.enable_two_factor(
            &txn,
            &key,
            &code,
            at,
            without_set,
            RequestContext::default(),
        );
        let enabled = enabled.await.expect("no error");
        assert!(
            matches!(enabled, EnableOutcome::WrongCode(CodeRejection::Mismatch)),
            "{enabled:?}"
        );
        txn.rollback().await.expect("rollback");
        // The checks before the code's come first.
        let ended = ActiveModel {
            token_version: ActiveValue::Set(pending.token_version + 1),
            ..Default::default()
        };
        let ended = change(&ctx, &pending, ended).await;
        let txn = ctx.db.begin().await.expect("begin");
        let enabled = pending.enable_two_factor(
            &txn,
            &key,
            &code,
            at,
            without_set,
            RequestContext::default(),
        );
        let enabled = enabled.await.expect("no error");
        assert!(
            matches!(enabled, EnableOutcome::SessionEnded),
            "{enabled:?}"
        );
        txn.rollback().await.expect("rollback");
        assert_eq!(stored(&ctx.db, user.id).await, ended);
        assert_eq!(rows(&ctx.db, &user).await, 0);
        assert_eq!(actions(&ctx.db).await, Vec::<String>::new());

        // A secret that does not decrypt is an error, as in the step.
        let garbled = ActiveModel {
            totp_secret_encrypted: ActiveValue::Set(Some(vec![0; 48])),
            ..Default::default()
        };
        let garbled = change(&ctx, &ended, garbled).await;
        assert!(garbled.check_setup_code(&key, &code, at).is_err());
    })
    .await;
}

#[tokio::test]
async fn a_recovery_code_costs_ten_verifications_whatever_it_matches() {
    // A refusal can come after the comparison (`429` when others locked the
    // address meanwhile, `503`), so its time must tell neither which code
    // matched nor how many are left: the comparison never stops at a match,
    // and verifies the dummy hash for every code that is not open
    // (`users::Model::find_recovery_code`).
    //
    // The proof counts: every path gives the verification ten hashes. Their
    // time could not show it on a busy machine, where the noise of ten
    // verifications' CPU time is as large as one verification. What time
    // does show is the cost of one verification, which is the same for every
    // hash that the comparison gives it, and that `find_recovery_code`, which
    // the count does not reach, spends at least half of the ten on every
    // path (`support::hashing_cost`).
    with_app(|_router, ctx| async move {
        let user = two_factor_account(&ctx, "anna@example.test", |_| {}).await;
        let codes: Vec<RecoveryCode> = (1..=10).map(code_of).collect();
        store_set(&ctx.db, &user, &hashes_of(&codes)).await;
        let full = open(&ctx.db, &user).await;
        assert_eq!(full.len(), RECOVERY_CODE_COUNT);
        let unknown = code_of(42);
        let paths = [
            // The first code of a full set matches.
            (&codes[0], &full[..], Some(full[0].id)),
            // Three are open, and none matches.
            (&unknown, &full[..3], None),
            // None is open.
            (&codes[0], &full[..0], None),
        ];
        let hashing = hashing();
        for (typed, open, expected) in paths {
            // The comparison that `find_recovery_code` runs in its permit,
            // with its verification, which also writes down every hash that
            // it is given.
            let mut given = Vec::new();
            let found = users::find_open_recovery_code(open, |hash| {
                given.push(hash.to_owned());
                users::verify_recovery_code(typed, hash)
            });
            assert_eq!(found, expected, "{} open", open.len());
            // Each open code's hash once, after a match too, then the dummy
            // hash for each code that is not open: ten on every path.
            let mut expected_hashes: Vec<&str> =
                open.iter().map(|code| code.code_hash.as_str()).collect();
            expected_hashes.resize(RECOVERY_CODE_COUNT, DUMMY_PASSWORD_HASH);
            assert_eq!(given, expected_hashes, "{} open", open.len());
        }

        // `find_recovery_code` makes that comparison in a hashing permit: it
        // finds what the comparison finds, and its time shows that it spends
        // at least half of the ten verifications on every path, which a
        // method that stopped at a match or skipped the dummy does not. It
        // hashes nothing else.
        assert_hashing_cost_floor(
            &paths,
            RECOVERY_CODE_COUNT,
            async |_| {},
            async |(typed, open, expected)| {
                let found =
                    users::Model::find_recovery_code(&hashing, typed.clone(), open.to_vec()).await;
                assert_eq!(found.expect("no error").expect("a permit"), expected);
            },
        )
        .await;

        // One verification costs the same whichever hash it is given: an open
        // code's that matches, one that does not, or the dummy, which has the
        // same Argon2id parameters. A path of a single hash is what
        // `assert_same_hashing_cost` tells apart under load.
        let hashes = [
            full[0].code_hash.as_str(),
            full[1].code_hash.as_str(),
            DUMMY_PASSWORD_HASH,
        ];
        assert_same_hashing_cost(&hashes, async |hash| {
            let matches = users::verify_recovery_code(&codes[0], hash);
            assert_eq!(matches, hash == full[0].code_hash);
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn new_codes_cost_the_same_after_a_right_and_a_wrong_password() {
    // Turning two-factor on and new codes can still be refused after their
    // hashing, when others locked the address meanwhile, and the time of that
    // answer must not tell that the password was right: the codes are hashed
    // for a wrong password too (`users::Model::confirm_password_for_new_codes`,
    // as `a_right_current_password_costs_what_a_wrong_one_costs` in
    // `super::users` for the password change).
    //
    // Every path costs one password check and a whole set's hashes, too many
    // for a check of their time (`support::hashing_cost`), so the two are
    // proven apart: the codes that are hashed are counted for each password,
    // with the set's ten, and the time is that of the password's check alone,
    // with a hashing that hashes nothing. The model method, which the count
    // does not reach, is held to a floor above that check.
    with_app(|_router, ctx| async move {
        let user = two_factor_account(&ctx, "anna@example.test", |_| {}).await;
        let codes: Vec<RecoveryCode> = (1..=10).map(code_of).collect();
        assert_eq!(codes.len(), RECOVERY_CODE_COUNT);
        let stored = user.password_hash.as_deref();
        let hashing = hashing();
        let paths = [PASSWORD, WRONG_PASSWORD];
        for password in paths {
            // What `confirm_password_for_new_codes` runs in its permit, with
            // its hashing, which also writes down every code that it is given
            // and every hash that it makes.
            let mut given = Vec::new();
            let mut made = Vec::new();
            let checked = users::check_password_for_new_codes(stored, password, &codes, |code| {
                given.push(code.clone());
                let hash = users::hash_recovery_code(code)?;
                made.push(hash.clone());
                Ok(hash)
            });
            let hashes = checked.expect("hashed");
            // Every code of the set, once and in order, for either password;
            // the hashes only for the right one.
            assert_eq!(given, codes, "{password}");
            assert_eq!(hashes, (password == PASSWORD).then_some(made), "{password}");
        }

        // The password's check alone, with a hashing that hashes nothing: one
        // bcrypt and one Argon2id hash for either password.
        let password_alone =
            async |password: &str| {
                let checked = users::check_password_for_new_codes(stored, password, &codes, |_| {
                    Ok(String::new())
                });
                let right = checked.expect("nothing to hash").is_some();
                assert_eq!(right, password == PASSWORD, "{password}");
            };
        assert_same_hashing_cost(&paths, &password_alone).await;

        // `confirm_password_for_new_codes` makes that hashing in a hashing
        // permit, and its time shows that it spends at least half of the
        // set's hashes beside the password's check for either password,
        // which a method that skipped the codes for a wrong password does
        // not.
        assert_hashing_cost_floor(
            &paths,
            RECOVERY_CODE_COUNT,
            &password_alone,
            async |password| {
                let checked = user
                    .confirm_password_for_new_codes(&hashing, password.to_owned(), codes.clone())
                    .await;
                let hashes = checked.expect("hashed").expect("a permit");
                let expected = (password == PASSWORD).then_some(codes.len());
                assert_eq!(hashes.map(|hashes| hashes.len()), expected, "{password}");
            },
        )
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_turn_off_with_a_recovery_code_costs_the_same_after_a_right_and_a_wrong_password() {
    // As for new codes: the recovery code is compared for a wrong password
    // too (`users::Model::confirm_password_and_recovery_code`). Every path
    // costs one password check and the comparison's ten verifications, too
    // many hashes for a check of their time (`support::hashing_cost`), so the
    // two are proven apart: the verifications are counted for each password,
    // and the time is that of the password's check alone, with a
    // verification that hashes nothing. The model method, which the count
    // does not reach, is held to a floor above that check.
    with_app(|_router, ctx| async move {
        let user = two_factor_account(&ctx, "anna@example.test", |_| {}).await;
        let codes = [code_of(1), code_of(2)];
        store_set(&ctx.db, &user, &hashes_of(&codes)).await;
        let set = open(&ctx.db, &user).await;
        let stored = user.password_hash.as_deref();
        let hashing = hashing();
        let paths = [
            (PASSWORD, RecoveryCodeCheck::Matched(set[0].id)),
            (WRONG_PASSWORD, RecoveryCodeCheck::WrongPassword),
        ];
        for (password, expected) in paths {
            // What `confirm_password_and_recovery_code` runs in its permit,
            // with its verification, counted.
            let mut verified = 0;
            let checked = users::check_password_and_recovery_code(stored, password, &set, |hash| {
                verified += 1;
                users::verify_recovery_code(&codes[0], hash)
            });
            assert_eq!(checked, expected, "{password}");
            assert_eq!(verified, RECOVERY_CODE_COUNT, "{password}");
        }

        // The password's check alone, with a verification that hashes
        // nothing: one bcrypt and one Argon2id hash for either password.
        let password_alone = async |(password, _): (&str, RecoveryCodeCheck)| {
            let checked =
                users::check_password_and_recovery_code(stored, password, &set, |_| false);
            let right = checked != RecoveryCodeCheck::WrongPassword;
            assert_eq!(right, password == PASSWORD, "{password}");
        };
        assert_same_hashing_cost(&paths, &password_alone).await;

        // `confirm_password_and_recovery_code` makes that check in a hashing
        // permit, and its time shows that it spends at least half of the
        // comparison's verifications beside the password's check for either
        // password, which a method that skipped the comparison for a wrong
        // password does not.
        assert_hashing_cost_floor(
            &paths,
            RECOVERY_CODE_COUNT,
            &password_alone,
            async |(password, expected)| {
                let checked = user
                    .confirm_password_and_recovery_code(
                        &hashing,
                        password.to_owned(),
                        codes[0].clone(),
                        set.clone(),
                    )
                    .await;
                let checked = checked.expect("no error").expect("a permit");
                assert_eq!(checked, expected, "{password}");
            },
        )
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_set_up_hashes_its_set_for_a_confirming_code_only_whatever_the_password() {
    // `users::Model::confirm_password_for_set_up`: a wrong set-up code is not
    // counted (research: DECISIONS R51 (D227)), so it costs the password's
    // check alone, as a bare check does; a confirming one costs the set's
    // hashes too. Neither tells by its time whether the password was right.
    //
    // The set is hashed by `users::check_password_for_new_codes`, whose
    // hashes `new_codes_cost_the_same_after_a_right_and_a_wrong_password`
    // counts for either password. Here, a wrong code's paths are timed
    // against each other, a password check each, and a confirming code's
    // paths, of a whole set's hashes, are held to their floor
    // (`support::hashing_cost`): a set-up that skipped the set for a wrong
    // password does not reach it.
    with_app(|_router, ctx| async move {
        let key = published_key();
        let at = now().timestamp();
        // A started set-up: the secret is stored, two-factor is off.
        let pending = two_factor_account(&ctx, "anna@example.test", |row| {
            row.totp_enabled_at = ActiveValue::Set(None);
        })
        .await;
        let codes: Vec<RecoveryCode> = (1..=10).map(code_of).collect();
        assert_eq!(codes.len(), RECOVERY_CODE_COUNT);
        let hashing = hashing();
        let set_up = async |password: &str, code: &str| {
            let checked = pending
                .confirm_password_for_set_up(
                    &hashing,
                    &key,
                    password.to_owned(),
                    code,
                    at,
                    codes.clone(),
                )
                .await;
            checked.expect("no error").expect("a permit")
        };

        // A wrong code, against a bare check of the password (`None`).
        let paths = [Some(PASSWORD), Some(WRONG_PASSWORD), None];
        assert_same_hashing_cost(&paths, async |password| {
            let Some(password) = password else {
                let bare = pending
                    .confirm_password(&hashing, PASSWORD.to_owned())
                    .await;
                assert!(bare.expect("no error").expect("a permit"));
                return;
            };
            let expected = if password == PASSWORD {
                SetUpCheck::Right(Err(CodeRejection::Mismatch))
            } else {
                SetUpCheck::WrongPassword
            };
            assert_eq!(set_up(password, "000000").await, expected, "{password}");
        })
        .await;

        // A confirming code, with either password: at least half of the
        // set's hashes beside a bare check of the same password, for both.
        let code = current_code();
        let paths = [PASSWORD, WRONG_PASSWORD];
        let bare = async |password: &str| {
            let checked = pending
                .confirm_password(&hashing, password.to_owned())
                .await;
            let right = checked.expect("no error").expect("a permit");
            assert_eq!(right, password == PASSWORD, "{password}");
        };
        assert_hashing_cost_floor(&paths, RECOVERY_CODE_COUNT, bare, async |password| {
            let checked = set_up(password, &code).await;
            match checked {
                SetUpCheck::Right(Ok(hashes)) if password == PASSWORD => {
                    assert_eq!(hashes.len(), codes.len());
                }
                SetUpCheck::WrongPassword if password == WRONG_PASSWORD => {}
                other => panic!("{password}: {other:?}"),
            }
        })
        .await;
        let SetUpCheck::Right(Ok(hashes)) = set_up(PASSWORD, &code).await else {
            panic!("the set is hashed");
        };
        assert_eq!(hashes.len(), codes.len());
        for (code, hash) in codes.iter().zip(&hashes) {
            assert!(hash.starts_with("$argon2id$"), "{hash}");
            assert!(users::verify_stored_password(Some(hash), code.as_str()));
        }
    })
    .await;
}
