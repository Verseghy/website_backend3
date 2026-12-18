//! `users::ActiveModel::issue_reset_link` and the `password_reset_tokens`
//! model (ADR 0006 §5, §7): what the request tests (`admin_reset_link`) do not
//! reach. Two issues for one account at once leave the later link only, the
//! system can issue one, a failed issue leaves the account as it was, and the
//! table refuses a value that is no SHA-256 and a hash that it has already.
//! Every account is invented.

use backend3::{
    domain::activity::Actor,
    models::{
        activity_log::{self, RequestContext},
        password_reset_tokens,
        users::{ActiveModel, Entity, Model},
    },
};
use chrono::{DateTime, Utc};
use loco_rs::model::ModelResult;
use sea_orm::{
    ConnectionTrait, DatabaseConnection, DatabaseTransaction, EntityTrait, IntoActiveModel,
    PaginatorTrait, TransactionTrait,
};

use crate::support::{
    admin_probe::account_with,
    concurrent::{commit_once_one_waits, with_second_pool},
    with_app,
};

/// Issues the link with the hash `[byte; 32]` for `user` as the system.
async fn issue(
    txn: &DatabaseTransaction,
    user: ActiveModel,
    byte: u8,
) -> ModelResult<password_reset_tokens::Model> {
    let expires_at: DateTime<Utc> = "2030-01-10T10:00:00Z".parse().expect("RFC 3339");
    let request = RequestContext {
        request_id: None,
        ip: None,
    };
    user.issue_reset_link(txn, Actor::System, [byte; 32], expires_at, request)
        .await
}

/// The first byte of every stored hash.
async fn links(db: &DatabaseConnection) -> Vec<u8> {
    let links = password_reset_tokens::Entity::find().all(db).await;
    let links = links.expect("read the links");
    links.iter().map(|link| link.token_sha256[0]).collect()
}

/// The stored account `id`.
async fn stored(db: &DatabaseConnection, id: i64) -> Model {
    let user = Entity::find_by_id(id).one(db).await;
    user.expect("read the account").expect("the account exists")
}

#[tokio::test]
async fn two_issues_at_once_leave_the_later_link() {
    with_app(|_router, ctx| async move {
        let user = account_with(&ctx, "anna@example.test", &[], &[], |_| {}).await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| {
            let (ctx, user) = (&ctx, &user);
            async move {
                let first = pool.begin().await.expect("begin the first issue");
                let link = issue(&first, user.clone().into_active_model(), 1).await;
                assert_eq!(link.expect("the first link").issued_by, None);
                let second = async {
                    let txn = pool.begin().await.expect("begin the second issue");
                    let link = issue(&txn, user.clone().into_active_model(), 2).await;
                    link.expect("the second link");
                    txn.commit().await.expect("commit the second issue");
                };
                tokio::join!(second, commit_once_one_waits(&ctx.db, first));
                assert_eq!(links(&ctx.db).await, [2]);
                let version = stored(&ctx.db, user.id).await.token_version;
                assert_eq!(version, user.token_version + 2);
            }
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_failed_issue_leaves_the_link_and_the_sessions() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let anna = account_with(&ctx, "anna@example.test", &[], &[], |_| {}).await;
        let bela = account_with(&ctx, "bela@example.test", &[], &[], |_| {}).await;
        for (user, byte) in [(&anna, 1), (&bela, 2)] {
            let txn = db.begin().await.expect("begin");
            let link = issue(&txn, user.clone().into_active_model(), byte).await;
            link.expect("a link");
            txn.commit().await.expect("commit");
        }
        let before = stored(db, anna.id).await;

        // The hash of another account's link: the unique constraint refuses it.
        let txn = db.begin().await.expect("begin");
        let refused = issue(&txn, anna.into_active_model(), 2).await;
        refused.expect_err("a hash that is stored already");
        txn.rollback().await.expect("roll back");

        assert_eq!(links(db).await, [1, 2]);
        assert_eq!(stored(db, before.id).await, before);
        let entries = activity_log::Entity::find().count(db).await;
        assert_eq!(entries.expect("count the entries"), 2);
    })
    .await;
}

#[tokio::test]
async fn the_table_takes_a_sha256_only() {
    with_app(|_router, ctx| async move {
        let user = account_with(&ctx, "anna@example.test", &[], &[], |_| {}).await;
        let sql = format!(
            "INSERT INTO password_reset_tokens (user_id, token_sha256, expires_at) \
             VALUES ({}, 'a token', CURRENT_TIMESTAMP)",
            user.id
        );
        let refused = ctx.db.execute_unprepared(&sql).await;
        let error = refused.expect_err("no SHA-256").to_string();
        assert!(
            error.contains("password_reset_tokens_token_is_sha256"),
            "{error}"
        );
    })
    .await;
}
