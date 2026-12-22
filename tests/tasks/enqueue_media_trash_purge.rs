//! The `enqueue_media_trash_purge` task (ADR 0016 §4, ADR 0015 §3): it
//! queues one `PurgeMediaTrash` job and does nothing else, under the task
//! lock, in a pod without the uploads volume.
//!
//! The task runs as the CLI runs it, through `loco_rs::boot::run_task` with
//! the app's own task registry. Most tests give it production's queue
//! (`support::queued`), where the job stays as the task leaves it; one lets
//! the test configuration run the job inline.

use backend3::{
    app::App, domain::activity::Actor, domain::media_paths::UploadsPath,
    models::media_library::trash::delete, tasks::enqueue_media_trash_purge::TASK_NAME,
    workers::purge_media_trash::MediaTrash,
};
use chrono::{DateTime, TimeDelta, Utc};
use loco_rs::{Result, app::AppContext, boot::run_task, task::Vars};
use serde_json::{Value, json};

use crate::support::{
    TempMedia, create_queue_table, hold_task_lock,
    queued::{queued_context, queued_jobs},
    with_app, with_app_at,
};

/// Runs the task through the app's registry with `key:value` arguments.
async fn run(ctx: &AppContext, arguments: &[(&str, &str)]) -> Result<()> {
    let arguments = arguments
        .iter()
        .map(|&(key, value)| (key.to_owned(), value.to_owned()))
        .collect();
    let vars = Vars::from_cli_args(arguments);
    run_task::<App>(ctx, Some(&TASK_NAME.to_owned()), &vars).await
}

/// A job as the task queues it.
fn job() -> (String, String, Value) {
    ("PurgeMediaTrash".to_owned(), "queued".to_owned(), json!({}))
}

/// Points the worker, and so an inline job, at a volume of the test's own.
fn use_volume(ctx: &AppContext, volume: &TempMedia) {
    ctx.shared_store.insert(MediaTrash {
        media: volume.settings().clone(),
    });
}

/// A `CronJob` pod has no volume: were the task to touch it, it would fail.
#[tokio::test]
async fn the_task_queues_one_job_without_the_volume() {
    with_app(|_router, ctx| async move {
        create_queue_table(&ctx).await;
        let volume = TempMedia::new();
        use_volume(&ctx, &volume);
        std::fs::remove_dir_all(volume.base()).expect("no volume");
        let queued = queued_context(&ctx);
        run(&queued, &[]).await.expect("queued");
        assert_eq!(queued_jobs(&ctx).await, [job()]);
        assert!(!volume.base().exists());
        // Two jobs give the result of one: the second finds nothing to do.
        run(&queued, &[]).await.expect("queued again");
        assert_eq!(queued_jobs(&ctx).await, [job(), job()]);
    })
    .await;
}

/// The lock-held test every task has (ADR 0016, Consequences; recipe 6).
#[tokio::test]
async fn the_task_queues_nothing_while_another_run_holds_the_lock() {
    with_app(|_router, ctx| async move {
        create_queue_table(&ctx).await;
        let queued = queued_context(&ctx);
        let other_run = hold_task_lock(&ctx.db, TASK_NAME).await;
        run(&queued, &[])
            .await
            .expect("exit 0 while the lock is held");
        assert_eq!(queued_jobs(&ctx).await, []);

        other_run.rollback().await.expect("release the other run");
        run(&queued, &[]).await.expect("a free lock runs the task");
        assert_eq!(queued_jobs(&ctx).await, [job()]);
    })
    .await;
}

#[tokio::test]
async fn an_argument_is_refused_and_nothing_is_queued() {
    with_app(|_router, ctx| async move {
        create_queue_table(&ctx).await;
        let queued = queued_context(&ctx);
        let error = run(&queued, &[("days", "7"), ("apply", "yes")])
            .await
            .expect_err("refused");
        assert_eq!(
            error.to_string(),
            "enqueue_media_trash_purge takes no arguments, but got: apply, days; run it without \
             them"
        );
        assert_eq!(queued_jobs(&ctx).await, []);
    })
    .await;
}

/// Where the queue is missing, nothing was queued, and the run says so.
#[tokio::test]
async fn a_job_that_cannot_be_queued_fails_the_run() {
    with_app(|_router, ctx| async move {
        // No queue table on this database.
        let error = run(&queued_context(&ctx), &[]).await.expect_err("no table");
        assert!(error.to_string().contains("pg_loco_queue"), "{error}");
    })
    .await;
}

/// The task, the job and the clean-up together, as the configurations that
/// run jobs inline run them.
#[tokio::test]
async fn the_queued_job_is_the_one_that_cleans_the_trash_up() {
    let start: DateTime<Utc> = "2026-12-22T03:00:00Z".parse().expect("RFC 3339");
    with_app_at(start, |_router, ctx, clock| async move {
        let volume = TempMedia::new();
        use_volume(&ctx, &volume);
        let uploads = volume.settings().root.join("uploads");
        std::fs::create_dir(&uploads).expect("create");
        std::fs::write(uploads.join("a.pdf"), "a").expect("write");
        let path = UploadsPath::parse("uploads/a.pdf").expect("a path");
        delete(&ctx.db, Actor::System, None, volume.settings(), &path)
            .await
            .expect("deleted");
        run(&ctx, &[]).await.expect("nothing is due");
        assert_eq!(TempMedia::files(&volume.settings().trash_dir).len(), 1);
        // Far past the item's 30 days, whatever the database's clock says.
        clock.advance(TimeDelta::days(36_500));
        run(&ctx, &[]).await.expect("cleaned up");
        assert_eq!(TempMedia::files(&volume.settings().trash_dir).len(), 0);
    })
    .await;
}
