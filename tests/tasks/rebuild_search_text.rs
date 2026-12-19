//! Tests of the `rebuild_search_text` task (ADR 0020 §2, ADR 0016 §4).
//!
//! The task runs as the CLI runs it, through `loco_rs::boot::run_task` with
//! the app's own task registry, on a per-test database. Which rows the
//! rebuild rewrites, and what it leaves, is tested in
//! `tests/models/content.rs`. Every post is invented.

use backend3::{app::App, tasks::rebuild_search_text::TASK_NAME};
use loco_rs::{Result, app::AppContext, boot::run_task, task::Vars};
use sea_orm::{ConnectionTrait, DbBackend, Statement};

use crate::support::{hold_task_lock, with_app};

/// Runs the task through the app's registry with `key:value` arguments.
async fn run(ctx: &AppContext, arguments: &[(&str, &str)]) -> Result<()> {
    let arguments = arguments
        .iter()
        .map(|&(key, value)| (key.to_owned(), value.to_owned()))
        .collect();
    let vars = Vars::from_cli_args(arguments);
    run_task::<App>(ctx, Some(&TASK_NAME.to_owned()), &vars).await
}

/// Two posts whose search text is out of step with their body.
async fn stale_posts(ctx: &AppContext) {
    ctx.db
        .execute_unprepared(
            "INSERT INTO posts (id, title, color, preview_token, content, content_text) VALUES \
             (1, 'Egy', '#123456', 'egy', '<p>Első&nbsp;hír</p>', 'régi'), \
             (2, 'Kettő', '#123456', 'ketto', NULL, 'maradék')",
        )
        .await
        .expect("the posts");
}

/// The search texts of the posts, by id.
async fn texts(ctx: &AppContext) -> Vec<String> {
    let sql = "SELECT content_text FROM posts ORDER BY id";
    ctx.db
        .query_all_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .expect(sql)
        .iter()
        .map(|row| row.try_get_by_index::<String>(0).expect("text"))
        .collect()
}

#[tokio::test]
async fn the_task_recomputes_the_search_text_once() {
    with_app(|_router, ctx| async move {
        stale_posts(&ctx).await;
        for attempt in ["first", "second"] {
            run(&ctx, &[]).await.expect(attempt);
            assert_eq!(texts(&ctx).await, ["Első hír", ""], "{attempt}");
        }
    })
    .await;
}

/// The lock-held test every task has (ADR 0016, Consequences; recipe 6).
#[tokio::test]
async fn the_task_rewrites_nothing_while_another_run_holds_the_lock() {
    with_app(|_router, ctx| async move {
        stale_posts(&ctx).await;
        let other_run = hold_task_lock(&ctx.db, TASK_NAME).await;
        run(&ctx, &[]).await.expect("exit 0 while the lock is held");
        assert_eq!(texts(&ctx).await, ["régi", "maradék"]);

        other_run.rollback().await.expect("release the other run");
        run(&ctx, &[]).await.expect("a free lock runs the task");
        assert_eq!(texts(&ctx).await, ["Első hír", ""]);
    })
    .await;
}

#[tokio::test]
async fn an_argument_is_refused_and_nothing_is_rewritten() {
    with_app(|_router, ctx| async move {
        stale_posts(&ctx).await;
        let error = run(&ctx, &[("only", "posts"), ("dry", "run")])
            .await
            .expect_err("refused");
        assert_eq!(
            error.to_string(),
            "rebuild_search_text takes no arguments, but got: dry, only; run it without them"
        );
        assert_eq!(texts(&ctx).await, ["régi", "maradék"]);
    })
    .await;
}
