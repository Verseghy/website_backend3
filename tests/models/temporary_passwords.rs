//! `users::ActiveModel::issue_temporary_password` (ADR 0006 §2, §5; ADR 0011
//! §4, §5; ADR 0070 §1): what the request tests (`admin_temporary_password`)
//! do not reach. The system can issue one, as the `create_account` task
//! (`backend3::tasks::create_account`, parity AUTH-09) does, with an entry
//! that has no actor, no request id and no address, and with no issuer
//! stored, so that it replaces an account's; two issues for one account at
//! once leave the later password; and an issue that fails, also at its last
//! statement, the entry, leaves the account, its links, its sessions and the
//! lock on its e-mail address as they were (ADR 0070 §3). Every account and
//! hash is invented: the hashes are no hashes of any password.

use backend3::{
    controllers::admin::auth::sign_in_rules,
    domain::{activity::Actor, throttle::ThrottleKey},
    models::{
        activity_log::{self, RequestContext},
        database_failure::in_chain,
        login_throttle, login_throttle_accounts, password_reset_tokens, revisions,
        users::{ActiveModel, Entity, Model},
    },
};
use chrono::{DateTime, Utc};
use loco_rs::model::ModelResult;
use sea_orm::{
    ActiveValue, ConnectionTrait, DatabaseConnection, DatabaseTransaction, EntityTrait,
    IntoActiveModel, PaginatorTrait, TransactionTrait,
};

use crate::support::{
    admin_probe::account_with,
    concurrent::{commit_once_one_waits, with_second_pool},
    with_app,
};

/// The expiry of every password that these tests issue.
fn until() -> DateTime<Utc> {
    "2030-01-13T10:00:00Z".parse().expect("RFC 3339")
}

/// Issues the invented hash `hash` for `user` as the system.
async fn issue(txn: &DatabaseTransaction, user: ActiveModel, hash: &str) -> ModelResult<Model> {
    let request = RequestContext {
        request_id: None,
        ip: None,
    };
    user.issue_temporary_password(txn, Actor::System, hash.to_owned(), until(), request)
        .await
}

/// Issues the invented hash `hash` for `user` as the account `issuer`.
async fn issue_as(
    txn: &DatabaseTransaction,
    user: ActiveModel,
    issuer: i64,
    hash: &str,
) -> ModelResult<Model> {
    let request = RequestContext {
        request_id: None,
        ip: None,
    };
    let issuer = Actor::User(issuer);
    user.issue_temporary_password(txn, issuer, hash.to_owned(), until(), request)
        .await
}

/// The stored account `id`.
async fn stored(db: &DatabaseConnection, id: i64) -> Model {
    let user = Entity::find_by_id(id).one(db).await;
    user.expect("read the account").expect("the account exists")
}

/// Stores an unused link with the hash `[byte; 32]` for `user`.
async fn link(db: &DatabaseConnection, user: &Model, byte: u8) {
    let txn = db.begin().await.expect("begin");
    password_reset_tokens::Model::store(&txn, Actor::System, user.id, [byte; 32], until())
        .await
        .expect("store the link");
    txn.commit().await.expect("commit");
}

/// The first byte of every stored link's hash.
async fn links(db: &DatabaseConnection) -> Vec<u8> {
    let links = password_reset_tokens::Entity::find().all(db).await;
    let links = links.expect("read the links");
    links.iter().map(|link| link.token_sha256[0]).collect()
}

/// The failures of every stored counter of the sign-in throttle.
async fn counters(db: &DatabaseConnection) -> Vec<i32> {
    let counters = login_throttle_accounts::Entity::find().all(db).await;
    let counters = counters.expect("read the counters");
    counters.iter().map(|counter| counter.failures).collect()
}

#[tokio::test]
async fn the_system_issues_one_with_an_entry_of_its_own() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let anna = account_with(&ctx, "anna@example.test", &[], &[], |_| {}).await;
        let bela = account_with(&ctx, "bela@example.test", &[], &[], |_| {}).await;
        link(db, &anna, 1).await;
        link(db, &bela, 2).await;

        let txn = db.begin().await.expect("begin");
        let issued = issue(&txn, anna.clone().into_active_model(), "invented hash").await;
        let issued = issued.expect("the issue");
        txn.commit().await.expect("commit");

        let expected = Model {
            password_hash: Some("invented hash".to_owned()),
            must_change_password: true,
            temp_password_expires_at: Some(until().fixed_offset()),
            temp_password_issued_by: None,
            token_version: anna.token_version + 1,
            ..anna.clone()
        };
        assert_eq!(issued, expected);
        assert_eq!(stored(db, anna.id).await, expected);
        // Only the account's own unused link is gone.
        assert_eq!(links(db).await, [2]);
        assert_eq!(stored(db, bela.id).await, bela);

        let entries = activity_log::Entity::find().all(db).await;
        let entries = entries.expect("read the entries");
        let [entry] = entries.as_slice() else {
            panic!("one entry: {entries:?}");
        };
        assert_eq!(entry.action, "temporary_password_issued");
        assert_eq!(entry.actor_id, None);
        assert_eq!(entry.entity_type.as_deref(), Some("users"));
        assert_eq!(entry.entity_id, Some(anna.id));
        assert_eq!((&entry.request_id, &entry.ip), (&None, &None));
        let revisions = revisions::Entity::find().count(db).await;
        assert_eq!(revisions.expect("count the revisions"), 0);
    })
    .await;
}

#[tokio::test]
async fn an_account_s_issue_stores_its_issuer_and_the_system_s_replaces_it_with_none() {
    // ADR 0070 §1: the issuer of the pending temporary password, or NULL for
    // the system's.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let editor = account_with(&ctx, "kezelo@example.test", &[], &[], |_| {}).await;
        let anna = account_with(&ctx, "anna@example.test", &[], &[], |_| {}).await;

        let txn = db.begin().await.expect("begin");
        let issued = issue_as(
            &txn,
            anna.clone().into_active_model(),
            editor.id,
            "invented hash",
        );
        let issued = issued.await.expect("the editor's issue");
        txn.commit().await.expect("commit");
        assert_eq!(issued.temp_password_issued_by, Some(editor.id));
        assert_eq!(stored(db, anna.id).await, issued);

        let txn = db.begin().await.expect("begin");
        let issued = issue(&txn, issued.into_active_model(), "second hash").await;
        let issued = issued.expect("the system's issue");
        txn.commit().await.expect("commit");
        assert_eq!(issued.temp_password_issued_by, None);
        assert_eq!(stored(db, anna.id).await, issued);
        // The editor's account is left as it was.
        assert_eq!(stored(db, editor.id).await, editor);
    })
    .await;
}

#[tokio::test]
async fn two_issues_at_once_leave_the_later_password() {
    with_app(|_router, ctx| async move {
        let user = account_with(&ctx, "anna@example.test", &[], &[], |_| {}).await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| {
            let (ctx, user) = (&ctx, &user);
            async move {
                let first = pool.begin().await.expect("begin the first issue");
                let issued = issue(&first, user.clone().into_active_model(), "first").await;
                issued.expect("the first issue");
                let second = async {
                    let txn = pool.begin().await.expect("begin the second issue");
                    let issued = issue(&txn, user.clone().into_active_model(), "second").await;
                    issued.expect("the second issue");
                    txn.commit().await.expect("commit the second issue");
                };
                tokio::join!(second, commit_once_one_waits(&ctx.db, first));
                let stored = stored(&ctx.db, user.id).await;
                assert_eq!(stored.password_hash.as_deref(), Some("second"));
                assert_eq!(stored.token_version, user.token_version + 2);
                let entries = activity_log::Entity::find().count(&ctx.db).await;
                assert_eq!(entries.expect("count the entries"), 2);
            }
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_failed_issue_leaves_the_account_its_links_and_its_lock() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let editor = account_with(&ctx, "kezelo@example.test", &[], &[], |_| {}).await;
        let anna = account_with(&ctx, "anna@example.test", &[], &[], |_| {}).await;
        link(db, &anna, 1).await;
        // A failed sign-in counted on the account's address, which a
        // completed issue removes (ADR 0070 §3).
        let throttle = sign_in_rules(&ctx).expect("the sign-in rules").throttle;
        let failed_at = "2030-01-10T10:00:00Z".parse().expect("RFC 3339");
        let key = ThrottleKey::email("anna@example.test");
        let txn = db.begin().await.expect("begin");
        let counted = login_throttle::record_failure(&txn, throttle, failed_at, &key, None).await;
        counted.expect("count the failure").expect("not locked");
        txn.commit().await.expect("commit");

        // The entry is the issue's last statement. Refused, it fails the issue
        // after the `UPDATE` (the password, its expiry, its issuer and the
        // version), the voided link and the ended lock, all on `txn`, and
        // the rollback takes every one of them back.
        let refuse = "ALTER TABLE activity_log ADD CONSTRAINT refuse CHECK \
                      (action <> 'temporary_password_issued')";
        db.execute_unprepared(refuse).await.expect(refuse);
        let txn = db.begin().await.expect("begin");
        let error = issue_as(
            &txn,
            anna.clone().into_active_model(),
            editor.id,
            "invented hash",
        )
        .await
        .expect_err("a refused entry");
        let failure = in_chain(&error).expect("a database failure");
        assert_eq!(failure.constraint.as_deref(), Some("refuse"), "{error:?}");
        txn.rollback().await.expect("roll back");

        // An issuer that is no account: the foreign key of the stored issuer
        // refuses the `UPDATE`, the first statement.
        let txn = db.begin().await.expect("begin");
        let error = issue_as(
            &txn,
            anna.clone().into_active_model(),
            i64::MAX,
            "invented hash",
        )
        .await
        .expect_err("an issuer that is no account");
        let failure = in_chain(&error).expect("a database failure");
        let constraint = failure.constraint.as_deref();
        assert_eq!(constraint, Some("users_temp_password_issued_by_fkey"));
        txn.rollback().await.expect("roll back");

        // The caller may not set the version: the issue increments it itself,
        // and refuses before any statement.
        let mut wrong = anna.clone().into_active_model();
        wrong.token_version = ActiveValue::Set(anna.token_version + 5);
        let txn = db.begin().await.expect("begin");
        issue(&txn, wrong, "invented hash")
            .await
            .expect_err("a version that the caller set");
        txn.rollback().await.expect("roll back");

        assert_eq!(stored(db, anna.id).await, anna);
        assert_eq!(links(db).await, [1]);
        assert_eq!(counters(db).await, [1]);
        let entries = activity_log::Entity::find().count(db).await;
        assert_eq!(entries.expect("count the entries"), 0);

        // Once the entry can be written, the same issue stores the password
        // and its issuer, voids the link and ends the lock. So the link and
        // the counter that stayed above are the ones that the refused issue's
        // writes reached before its entry, and its rollback took them back.
        db.execute_unprepared("ALTER TABLE activity_log DROP CONSTRAINT refuse")
            .await
            .expect("drop the refusal");
        let txn = db.begin().await.expect("begin");
        let issued = issue_as(
            &txn,
            anna.clone().into_active_model(),
            editor.id,
            "invented hash",
        )
        .await
        .expect("the issue");
        txn.commit().await.expect("commit");
        assert_eq!(issued.temp_password_issued_by, Some(editor.id));
        assert_eq!(issued.token_version, anna.token_version + 1);
        assert_eq!(links(db).await, Vec::<u8>::new());
        assert_eq!(counters(db).await, Vec::<i32>::new());
    })
    .await;
}
