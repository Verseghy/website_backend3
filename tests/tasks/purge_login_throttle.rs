//! Tests of the `purge_login_throttle` task (ADR 0023 §3, ADR 0016 §4).
//!
//! The task runs as the CLI runs it, through `loco_rs::boot::run_task` with
//! the app's own task registry, on a per-test database with a stopped app
//! clock. Which rows expire, to the microsecond, is tested in
//! `tests/models/login_throttle.rs`. Every e-mail address is invented, and
//! the client addresses come from the documentation range of RFC 5737.

use backend3::{
    app::App,
    controllers::admin::auth::sign_in_rules,
    domain::throttle::ThrottleKey,
    models::{login_throttle, login_throttle_accounts, login_throttle_addresses},
    tasks::purge_login_throttle::TASK_NAME,
};
use chrono::{DateTime, TimeDelta, Utc};
use loco_rs::{Result, app::AppContext, boot::run_task, task::Vars};
use sea_orm::{EntityTrait, PaginatorTrait, TransactionTrait};

use crate::support::{hold_task_lock, with_app_at};

fn instant() -> DateTime<Utc> {
    "2026-12-08T03:00:00Z".parse().expect("RFC 3339")
}

/// Runs the task through the app's registry with `key:value` arguments.
async fn run(ctx: &AppContext, arguments: &[(&str, &str)]) -> Result<()> {
    let arguments = arguments
        .iter()
        .map(|&(key, value)| (key.to_owned(), value.to_owned()))
        .collect();
    let vars = Vars::from_cli_args(arguments);
    run_task::<App>(ctx, Some(&TASK_NAME.to_owned()), &vars).await
}

/// Counts a failure `age` before [`instant`] for an e-mail address and a
/// client address of its own.
async fn failure(ctx: &AppContext, email: &str, client: &str, age: TimeDelta) {
    let rules = sign_in_rules(ctx).expect("rules").throttle;
    let (key, client) = (ThrottleKey::email(email), client.parse().ok());
    let txn = ctx.db.begin().await.expect("begin");
    login_throttle::record_failure(&txn, rules, instant() - age, &key, client)
        .await
        .expect("write")
        .expect("not locked");
    txn.commit().await.expect("commit");
}

/// How many rows each of the two tables holds.
async fn rows(ctx: &AppContext) -> (u64, u64) {
    let accounts = login_throttle_accounts::Entity::find().count(&ctx.db).await;
    let addresses = login_throttle_addresses::Entity::find()
        .count(&ctx.db)
        .await;
    (accounts.expect("count"), addresses.expect("count"))
}

/// One failure that counts in both tables, one only for its e-mail address,
/// and one in neither.
async fn three_failures(ctx: &AppContext) {
    failure(ctx, "a@example.test", "192.0.2.1", TimeDelta::zero()).await;
    failure(ctx, "b@example.test", "192.0.2.2", TimeDelta::hours(1)).await;
    failure(ctx, "c@example.test", "192.0.2.3", TimeDelta::days(2)).await;
    assert_eq!(rows(ctx).await, (3, 3));
}

#[tokio::test]
async fn the_task_removes_the_expired_rows_of_both_tables_once() {
    with_app_at(instant(), |_router, ctx, clock| async move {
        three_failures(&ctx).await;
        // A second run finds nothing more to remove.
        for attempt in ["first", "second"] {
            run(&ctx, &[]).await.expect(attempt);
            assert_eq!(rows(&ctx).await, (2, 1), "{attempt}");
        }
        // "Now" is the app clock's.
        clock.advance(TimeDelta::days(1));
        run(&ctx, &[]).await.expect("a day later");
        assert_eq!(rows(&ctx).await, (0, 0));
    })
    .await;
}

/// The lock-held test every task has (ADR 0016, Consequences; recipe 6).
#[tokio::test]
async fn the_task_removes_nothing_while_another_run_holds_the_lock() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        three_failures(&ctx).await;
        let other_run = hold_task_lock(&ctx.db, TASK_NAME).await;
        run(&ctx, &[]).await.expect("exit 0 while the lock is held");
        assert_eq!(rows(&ctx).await, (3, 3));

        other_run.rollback().await.expect("release the other run");
        run(&ctx, &[]).await.expect("a free lock runs the task");
        assert_eq!(rows(&ctx).await, (2, 1));
    })
    .await;
}

#[tokio::test]
async fn an_argument_is_refused_and_nothing_is_removed() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        three_failures(&ctx).await;
        let arguments = [("mode", "dry-run"), ("days", "3")];
        let error = run(&ctx, &arguments).await.expect_err("refused");
        assert_eq!(
            error.to_string(),
            "purge_login_throttle takes no arguments, but got: days, mode; run it without them"
        );
        assert_eq!(rows(&ctx).await, (3, 3));
    })
    .await;
}
