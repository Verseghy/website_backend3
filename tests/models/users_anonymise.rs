//! The permanent delete of an account, its anonymisation (parity RBAC-02,
//! NEW-05; ADR 0011 §5, §6; ADR 0050 §4; ADR 0070 §1):
//! `ActiveModel::anonymise` keeps the row, under the name „Törölt
//! felhasználó #<id>”, so that every revision and entry that names the
//! account still does, and takes the person's data out of it in one
//! permanent-delete transaction: the address, the password, the temporary
//! password, the two-factor secret, the recovery codes, the reset links, the
//! roles and the extra grants, the account's own revisions, and the client
//! address of its own entries and of the failed sign-ins and locks about it.
//! The account's work stays: the revisions that it wrote of other records,
//! its entries, and the credentials that it issued for others, which stop
//! working because their issuer is no longer live (ADR 0070 §2). Only an
//! account in the trash is anonymised; one that is live, missing or
//! anonymised already is `EntityNotFound` and nothing is written, and a
//! refused entry rolls it all back. Every account is invented, and the
//! addresses come from the documentation ranges of RFC 5737.

use std::net::IpAddr;

use backend3::{
    controllers::admin::auth::sign_in_rules,
    domain::{
        activity::{Action, Actor},
        authz::{AccountGrants, Permission, Role},
        throttle::ThrottleKey,
        users::{ADDRESS_CLEARED_SYSTEM_ACTIONS, UserInput, anonymised_name},
    },
    models::{
        activity_log::{self, EntityRef, Entry, RequestContext},
        password_reset_tokens, revisions, user_permissions, user_recovery_codes, user_roles,
        users::{self, ActiveModel, Model},
    },
};
use chrono::{DateTime, Duration, Utc};
use loco_rs::{app::AppContext, model::ModelError};
use sea_orm::{
    ActiveValue, ColumnTrait, ConnectionTrait, DatabaseConnection, DbBackend, EntityTrait,
    IntoActiveModel, PaginatorTrait, QueryFilter, QueryOrder, Statement, TransactionTrait,
};

use super::users_write::{create, stored};
use crate::support::{
    admin_probe::{account_with, give},
    safety_net::assert_refused_entry_fails,
    with_app,
};

/// The request id of the permanent delete, in the form Loco makes.
const REQUEST_ID: &str = "5d6e7f80-91a2-4b3c-8d4e-5f60718293a4";

/// The instant at which the failed sign-ins below are counted.
fn instant() -> DateTime<Utc> {
    "2026-12-01T09:00:00Z".parse().expect("RFC 3339")
}

/// Account `id` as an active model that holds nothing but the id, so that
/// the anonymisation's own condition decides, not a finder's.
fn account(id: i64) -> ActiveModel {
    ActiveModel {
        id: ActiveValue::Unchanged(id),
        ..Default::default()
    }
}

/// `text` as a client address.
fn address(text: &str) -> IpAddr {
    text.parse().expect("an address")
}

/// Anonymises account `id` as `actor` on a transaction of its own, which is
/// committed only when it succeeds.
async fn anonymise(
    db: &DatabaseConnection,
    actor: Actor,
    id: i64,
    request_id: Option<&str>,
) -> Result<Model, ModelError> {
    let txn = db.begin().await.expect("begin");
    let outcome = account(id)
        .anonymise(&txn, actor, request_id.map(str::to_owned))
        .await;
    let ended = match outcome {
        Ok(_) => txn.commit().await,
        Err(_) => txn.rollback().await,
    };
    ended.expect("end the transaction");
    outcome
}

/// Moves account `id` to the trash as `actor`.
async fn trash(db: &DatabaseConnection, actor: Actor, id: i64) -> Model {
    let txn = db.begin().await.expect("begin");
    let user = account(id)
        .move_to_trash(&txn, actor, None)
        .await
        .unwrap_or_else(|error| panic!("move account {id} to the trash: {error}"));
    txn.commit().await.expect("commit");
    user
}

/// Writes an account entry of `action` about account `about` as `actor`, from
/// `ip`.
async fn account_entry(
    db: &DatabaseConnection,
    actor: Actor,
    action: Action,
    about: i64,
    ip: &str,
) {
    let entry = Entry {
        entity: Some(EntityRef::record("users", about)),
        ip: Some(address(ip)),
        ..Entry::new(action)
    };
    activity_log::record(db, actor, entry)
        .await
        .unwrap_or_else(|error| panic!("record {action:?} about {about}: {error}"));
}

/// Counts the failed sign-ins of `email` from `ip` until they lock it, as
/// the sign-in does: five `login_failed` entries and one `account_locked`,
/// all written by the system about account `id`.
async fn fail_sign_ins(ctx: &AppContext, email: &str, id: i64, ip: &str) {
    let throttle = sign_in_rules(ctx).expect("rules").throttle;
    let request = RequestContext {
        request_id: None,
        ip: Some(address(ip)),
    };
    for _ in 0..5 {
        users::record_failed_sign_in(
            &ctx.db,
            throttle,
            instant(),
            &ThrottleKey::email(email),
            Some(id),
            request.clone(),
        )
        .await
        .expect("count the failure")
        .expect("not locked yet");
    }
}

/// Gives account `id` a password, a pending temporary password from
/// `issuer`, two-factor sign-in and one recovery code, as a signed-in
/// account that got all of them has.
async fn give_credentials(db: &DatabaseConnection, id: i64, issuer: i64) {
    // Argon2id hashes of invented values, made at run time; they protect
    // nothing.
    let hash = users::hash_password("kitalált jelszó 2026").expect("hash an invented password");
    let code = users::hash_password("KITALALTKOD").expect("hash an invented code");
    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "UPDATE users SET password_hash = $1, must_change_password = true, \
         temp_password_expires_at = CURRENT_TIMESTAMP + interval '1 day', \
         temp_password_issued_by = $2, totp_secret_encrypted = '\\x00112233'::bytea, \
         totp_enabled_at = CURRENT_TIMESTAMP, totp_last_step = 42 WHERE id = $3",
        [hash.into(), issuer.into(), id.into()],
    ))
    .await
    .expect("give the credentials");
    let txn = db.begin().await.expect("begin");
    user_recovery_codes::Model::replace_set(&txn, id, &[code])
        .await
        .expect("store a recovery code");
    txn.commit().await.expect("commit");
}

/// Stores a reset link for account `id` that `issuer` issued, with the token
/// hash `seed` repeated.
async fn reset_link(db: &DatabaseConnection, issuer: Actor, id: i64, seed: u8) {
    let txn = db.begin().await.expect("begin");
    let expires_at = instant() + Duration::days(365);
    password_reset_tokens::Model::store(&txn, issuer, id, [seed; 32], expires_at)
        .await
        .expect("store a reset link");
    txn.commit().await.expect("commit");
}

/// What a test reads about one account's side rows: its roles, its extra
/// grants, its recovery codes and its reset links.
async fn side_rows(db: &DatabaseConnection, id: i64) -> [u64; 4] {
    [
        user_roles::Entity::find()
            .filter(user_roles::Column::UserId.eq(id))
            .count(db)
            .await
            .expect("roles"),
        user_permissions::Entity::find()
            .filter(user_permissions::Column::UserId.eq(id))
            .count(db)
            .await
            .expect("grants"),
        user_recovery_codes::Entity::find()
            .filter(user_recovery_codes::Column::UserId.eq(id))
            .count(db)
            .await
            .expect("recovery codes"),
        password_reset_tokens::Entity::find()
            .filter(password_reset_tokens::Column::UserId.eq(id))
            .count(db)
            .await
            .expect("reset links"),
    ]
}

/// The revisions of the account `id`.
async fn own_revisions(db: &DatabaseConnection, id: i64) -> u64 {
    revisions::Entity::find()
        .filter(revisions::Column::EntityType.eq("users"))
        .filter(revisions::Column::EntityId.eq(id))
        .count(db)
        .await
        .expect("revisions")
}

/// The revisions that account `id` wrote, of any record.
async fn revisions_by(db: &DatabaseConnection, id: i64) -> u64 {
    revisions::Entity::find()
        .filter(revisions::Column::CreatedBy.eq(id))
        .count(db)
        .await
        .expect("revisions")
}

/// Every activity entry, in the order written.
async fn entries(db: &DatabaseConnection) -> Vec<activity_log::Model> {
    activity_log::Entity::find()
        .order_by_asc(activity_log::Column::Id)
        .all(db)
        .await
        .expect("the log")
}

/// The number of counters of the sign-in throttle, per e-mail address and
/// per client address.
async fn throttle_rows(db: &DatabaseConnection) -> [i64; 2] {
    let mut counts = [0; 2];
    for (count, table) in counts
        .iter_mut()
        .zip(["login_throttle_accounts", "login_throttle_addresses"])
    {
        let row = db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                format!("SELECT count(*) AS n FROM {table}"),
            ))
            .await
            .expect("count")
            .expect("a row");
        *count = row.try_get("", "n").expect("the count");
    }
    counts
}

/// The client address of `entry`, if it keeps one.
fn ip_of(entry: &activity_log::Model) -> Option<IpAddr> {
    entry.ip.map(|network| network.ip())
}

/// Creates and commits an account as `actor`, a user editor, and returns the
/// stored row, whose `created_by` and `updated_by` name the editor.
///
/// - `db`: the test's database.
/// - `actor`: who creates it.
/// - `email`: its address.
async fn create_as(db: &DatabaseConnection, actor: Actor, email: &str) -> Model {
    let txn = db.begin().await.expect("begin");
    let input = UserInput::check("Próba Anna", email).expect("valid");
    let user = Model::create(&txn, actor, &input, None)
        .await
        .unwrap_or_else(|error| panic!("create {email}: {error}"));
    txn.commit().await.expect("commit");
    user
}

/// Saves a new name over account `id` as `actor`, through the user editor's
/// save, so that `actor` becomes its `updated_by`. The save gives the account
/// no role and no extra grant, so call it before the account gets any: it
/// then leaves them as they were.
///
/// - `db`: the test's database.
/// - `actor`: who saves it.
/// - `id`: the account.
/// - `email`: its address, which stays.
async fn rename_as(db: &DatabaseConnection, actor: Actor, id: i64, email: &str) {
    let txn = db.begin().await.expect("begin");
    let input = UserInput::check("Próba Anna Mária", email).expect("valid");
    let none = AccountGrants::default();
    account(id)
        .edit(&txn, actor, &input, &none, None, RequestContext::default())
        .await
        .unwrap_or_else(|error| panic!("save account {id}: {error}"));
    txn.commit().await.expect("commit");
}

/// Records a completed sign-in of account `id` from `ip`, as the sign-in
/// does: `last_login_at` and the `login` entry, from PostgreSQL's clock
/// (ADR 0006 §4).
///
/// - `db`: the test's database.
/// - `id`: the account, live and active.
/// - `ip`: the client address of the sign-in.
async fn sign_in(db: &DatabaseConnection, id: i64, ip: &str) {
    let request = RequestContext {
        request_id: None,
        ip: Some(address(ip)),
    };
    let txn = db.begin().await.expect("begin");
    stored(db, id)
        .await
        .into_active_model()
        .record_sign_in(&txn, request)
        .await
        .expect("record the sign-in")
        .expect("the account still matches");
    txn.commit().await.expect("commit");
}

/// The accounts of the first test: the admin who anonymises, Anna, whom the
/// admin anonymises, the editor who created her, `other`, whom nothing
/// happens to, and the account that Anna created.
struct Scene {
    /// The admin, with the `admin` role.
    admin: Model,
    /// Anna, in the trash, as the trash step stored her.
    anna: Model,
    /// The holder of `edit users` who created Anna.
    editor: Model,
    /// Another account with the same rows as Anna, who saved her last.
    other: Model,
    /// The account that Anna created, with its revision and entry.
    created: Model,
}

/// Builds the [`Scene`]: Anna, created by the editor, saved last by `other`
/// and signed in once, so that her `created_by`, `updated_by` and
/// `last_login_at` hold values, each another one than the admin's (ADR 0081
/// §3); Anna and `other` with a role, an extra grant, a password, a pending
/// temporary password, two-factor sign-in, a recovery code, a reset link,
/// sign-in and account entries with their client addresses and five failed
/// sign-ins that locked them; Anna's work (an account she created, a
/// temporary password and a reset link that she issued for `other`); an
/// admin's entry about Anna, with the admin's address; and Anna moved to the
/// trash by the admin.
async fn scene(ctx: &AppContext) -> Scene {
    let db = &ctx.db;
    let admin = account_with(ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
    let by_admin = Actor::User(admin.id);
    let editor = account_with(
        ctx,
        "szerk@example.test",
        &[],
        &[Permission::EditUsers],
        |_| {},
    )
    .await;
    // Created by the editor and saved last by `other`, so that a purge that
    // cleared either column, or wrote the admin into it, would show.
    let anna = create_as(db, Actor::User(editor.id), "anna@example.test").await;
    let other = create(db, "masik@example.test").await;
    rename_as(db, Actor::User(other.id), anna.id, "anna@example.test").await;
    for user in [&anna, &other] {
        give(ctx, user, &[Role::Writer], &[Permission::EditUsers]).await;
    }
    // A sign-in that the sign-in's own step records, so that `last_login_at`
    // is set; before the temporary password below, which a later sign-in
    // would have to change.
    sign_in(db, anna.id, "192.0.2.10").await;
    for user in [&anna, &other] {
        give_credentials(db, user.id, admin.id).await;
    }
    let by_anna = Actor::User(anna.id);
    let txn = db.begin().await.expect("begin");
    let input = UserInput::check("Próba Új", "uj@example.test").expect("valid");
    let created = Model::create(&txn, by_anna, &input, None)
        .await
        .expect("create as anna");
    txn.commit().await.expect("commit");
    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "UPDATE users SET temp_password_issued_by = $1 WHERE id = $2",
        [anna.id.into(), other.id.into()],
    ))
    .await
    .expect("anna issued other's temporary password");
    reset_link(db, by_anna, other.id, 1).await;
    reset_link(db, by_admin, anna.id, 2).await;
    reset_link(db, by_admin, other.id, 3).await;
    account_entry(db, by_anna, Action::PasswordChanged, anna.id, "192.0.2.11").await;
    account_entry(db, by_anna, Action::Logout, anna.id, "192.0.2.12").await;
    fail_sign_ins(ctx, "anna@example.test", anna.id, "192.0.2.20").await;
    fail_sign_ins(ctx, "masik@example.test", other.id, "192.0.2.30").await;
    account_entry(
        db,
        by_admin,
        Action::ResetLinkIssued,
        anna.id,
        "198.51.100.5",
    )
    .await;
    account_entry(db, by_anna, Action::ResetLinkIssued, other.id, "192.0.2.40").await;
    let anna = trash(db, by_admin, anna.id).await;
    Scene {
        admin,
        anna,
        editor,
        other,
        created,
    }
}

/// Asserts what the anonymisation of `anna` by `admin` did to the log, from
/// `before` to `after`: one new entry, the purge, which names the account by
/// its id only, under [`REQUEST_ID`]; and every older entry as it was, but
/// for the client address of Anna's own entries and of the failed sign-ins
/// and locks about her (ADR 0011 §6, ADR 0050 §4).
fn assert_log(
    before: &[activity_log::Model],
    after: &[activity_log::Model],
    anna: i64,
    admin: i64,
) {
    let [purge] = &after[before.len()..] else {
        panic!(
            "one new entry expected, found {}",
            after.len() - before.len()
        );
    };
    assert_eq!(purge.action, "purge");
    assert_eq!(
        (purge.actor_id, purge.actor_kind.as_str()),
        (Some(admin), "user")
    );
    assert_eq!(purge.entity_type.as_deref(), Some("users"));
    assert_eq!(purge.entity_id, Some(anna));
    assert_eq!((purge.label.as_ref(), purge.details.as_ref()), (None, None));
    assert_eq!((purge.revision_id, purge.ip), (None, None));
    assert_eq!(purge.request_id.as_deref(), Some(REQUEST_ID));

    let mut cleared = 0;
    for (old, new) in before.iter().zip(after) {
        let own = old.actor_id == Some(anna);
        let about_her = old.entity_type.as_deref() == Some("users")
            && old.entity_id == Some(anna)
            && ADDRESS_CLEARED_SYSTEM_ACTIONS
                .iter()
                .any(|action| action.as_str() == old.action);
        if (own || about_her) && old.ip.is_some() {
            cleared += 1;
            let expected = activity_log::Model {
                ip: None,
                ..old.clone()
            };
            assert_eq!(new, &expected, "entry {} loses its address", old.id);
        } else {
            assert_eq!(new, old, "entry {} stays", old.id);
        }
    }
    // Her sign-in, password change, sign-out and the reset link that she
    // issued for `other`, five failures and one lock.
    assert_eq!(cleared, 4 + 5 + 1);
    let kept: Vec<_> = after.iter().filter_map(ip_of).collect();
    assert!(
        kept.contains(&address("198.51.100.5")),
        "the admin's address"
    );
    assert!(kept.contains(&address("192.0.2.30")), "other's failures");
    let hers = [
        "192.0.2.10",
        "192.0.2.11",
        "192.0.2.12",
        "192.0.2.20",
        "192.0.2.40",
    ];
    for gone in hers.map(address) {
        assert!(!kept.contains(&gone), "{gone} is gone from the log");
    }
}

#[tokio::test]
async fn an_anonymised_account_keeps_its_id_and_its_work_and_loses_the_person_s_data() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let Scene {
            admin,
            anna: trashed,
            editor,
            other,
            created,
        } = scene(&ctx).await;
        let anna = trashed.id;
        let other_before = stored(db, other.id).await;
        let other_rows = side_rows(db, other.id).await;
        let other_revisions = own_revisions(db, other.id).await;
        let created_revisions = own_revisions(db, created.id).await;
        let by_anna_revisions = revisions_by(db, anna).await;
        let log_before = entries(db).await;
        let throttle_before = throttle_rows(db).await;
        assert_eq!(side_rows(db, anna).await, [1, 1, 1, 1]);
        assert_eq!(own_revisions(db, anna).await, 2, "her create and save");
        assert_eq!(by_anna_revisions, 1, "the account she created");
        // The history columns that the anonymisation keeps (ADR 0081 §3)
        // hold values, and none of them is the admin's, who anonymises her:
        // the comparisons below then fail on a purge that clears one or
        // writes its own actor or instant into it.
        assert_eq!(
            (trashed.created_by, trashed.updated_by),
            (Some(editor.id), Some(other.id))
        );
        let login = log_before
            .iter()
            .rfind(|entry| entry.action == "login" && entry.entity_id == Some(anna))
            .expect("her sign-in's entry");
        assert_eq!(trashed.last_login_at, Some(login.occurred_at));

        let by_admin = Actor::User(admin.id);
        let anonymised = anonymise(db, by_admin, anna, Some(REQUEST_ID))
            .await
            .expect("anonymise");
        let row = stored(db, anna).await;
        assert_eq!(anonymised, row);

        // The row keeps its id, its key and its history columns.
        assert_eq!(row.name, anonymised_name(anna));
        assert_eq!(row.name, format!("Törölt felhasználó #{anna}"));
        assert!(row.anonymised_at.is_some());
        assert_eq!(
            (row.deleted_at, row.deleted_by),
            (trashed.deleted_at, trashed.deleted_by)
        );
        assert!(!row.active);
        assert_eq!(
            (row.pid, row.token_version),
            (trashed.pid, trashed.token_version)
        );
        assert_eq!(
            (row.created_at, row.created_by),
            (trashed.created_at, trashed.created_by)
        );
        assert_eq!(
            (row.updated_at, row.updated_by),
            (trashed.updated_at, trashed.updated_by)
        );
        // Still the instant of her newest `login` entry, which the log keeps.
        assert_eq!(row.last_login_at, trashed.last_login_at);
        // Nothing of the person's data or credentials stays.
        assert_eq!((row.email, row.password_hash), (None, None));
        assert!(!row.must_change_password);
        assert_eq!(
            (row.temp_password_expires_at, row.temp_password_issued_by),
            (None, None)
        );
        assert_eq!(row.totp_secret_encrypted, None);
        assert_eq!((row.totp_enabled_at, row.totp_last_step), (None, None));
        assert_eq!(side_rows(db, anna).await, [0; 4]);
        assert_eq!(own_revisions(db, anna).await, 0);

        // Her work stays, and so does everything of the other accounts: the
        // temporary password and the reset link that she issued stay, and
        // stop working because she is no longer live (ADR 0070 §2).
        assert_eq!(revisions_by(db, anna).await, by_anna_revisions);
        assert_eq!(own_revisions(db, created.id).await, created_revisions);
        assert_eq!(own_revisions(db, other.id).await, other_revisions);
        assert_eq!(side_rows(db, other.id).await, other_rows);
        assert_eq!(stored(db, other.id).await, other_before);
        assert_eq!(other_before.temp_password_issued_by, Some(anna));
        let issued = password_reset_tokens::Entity::find()
            .filter(password_reset_tokens::Column::UserId.eq(other.id))
            .filter(password_reset_tokens::Column::IssuedBy.eq(anna))
            .count(db)
            .await
            .expect("the links she issued");
        assert_eq!(issued, 1);
        // The throttle's counters hold no account id and are left to their
        // daily purge (ADR 0023 §3).
        assert_eq!(throttle_rows(db).await, throttle_before);

        assert_log(&log_before, &entries(db).await, anna, admin.id);
    })
    .await;
}

#[tokio::test]
async fn only_an_account_in_the_trash_is_anonymised_and_a_refusal_writes_nothing() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let live = create(db, "elo@example.test").await;
        let gone = create(db, "lomtar@example.test").await;
        trash(db, Actor::System, gone.id).await;
        let before = (stored(db, live.id).await, entries(db).await);

        for id in [live.id, gone.id + 1000] {
            let refused = anonymise(db, Actor::System, id, None).await;
            assert!(
                matches!(refused, Err(ModelError::EntityNotFound)),
                "{id}: {refused:?}"
            );
        }
        // A model without an id names no record.
        let txn = db.begin().await.expect("begin");
        let no_id = ActiveModel::default()
            .anonymise(&txn, Actor::System, None)
            .await;
        txn.rollback().await.expect("roll back");
        assert!(no_id.is_err());
        assert_eq!((stored(db, live.id).await, entries(db).await), before);

        // The system may anonymise too: its entry has no actor id.
        anonymise(db, Actor::System, gone.id, None)
            .await
            .expect("anonymise");
        let after = stored(db, gone.id).await;
        let log = entries(db).await;
        let purge = log.last().expect("an entry");
        assert_eq!((purge.action.as_str(), purge.actor_id), ("purge", None));
        assert_eq!(
            (purge.actor_kind.as_str(), purge.request_id.as_ref()),
            ("system", None)
        );

        // An anonymised account is in no trash: a second permanent delete, a
        // restore and the trash's lock find nothing, and write nothing.
        let refused = anonymise(db, Actor::System, gone.id, None).await;
        assert!(
            matches!(refused, Err(ModelError::EntityNotFound)),
            "{refused:?}"
        );
        let txn = db.begin().await.expect("begin");
        let restored = account(gone.id).restore(&txn, Actor::System, None).await;
        assert!(
            matches!(restored, Err(ModelError::EntityNotFound)),
            "{restored:?}"
        );
        let locked = Model::lock_trashed_by_id(&txn, gone.id).await;
        assert!(
            matches!(locked, Err(ModelError::EntityNotFound)),
            "{locked:?}"
        );
        txn.rollback().await.expect("roll back");
        assert_eq!((stored(db, gone.id).await, entries(db).await), (after, log));

        // Its address is free for a new account.
        let again = create(db, "lomtar@example.test").await;
        assert_ne!(again.id, gone.id);
    })
    .await;
}

#[tokio::test]
async fn a_refused_purge_entry_rolls_the_whole_anonymisation_back() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let anna = create(db, "anna@example.test").await;
        give(&ctx, &anna, &[Role::Writer], &[]).await;
        account_entry(
            db,
            Actor::User(anna.id),
            Action::Login,
            anna.id,
            "192.0.2.10",
        )
        .await;
        trash(db, Actor::User(admin.id), anna.id).await;
        let before = (stored(db, anna.id).await, side_rows(db, anna.id).await);
        let (revisions_before, log_before) = (own_revisions(db, anna.id).await, entries(db).await);

        assert_refused_entry_fails(db, "users", async |txn| {
            account(anna.id)
                .anonymise(txn, Actor::User(admin.id), None)
                .await
                .map(|_| ())
        })
        .await;

        assert_eq!(
            (stored(db, anna.id).await, side_rows(db, anna.id).await),
            before
        );
        assert_eq!(own_revisions(db, anna.id).await, revisions_before);
        assert_eq!(entries(db).await, log_before, "the addresses stay too");
    })
    .await;
}
