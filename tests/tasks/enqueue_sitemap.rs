//! The `enqueue_sitemap` task (ADR 0019 §4, ADR 0016 §4, ADR 0015 §3): it
//! queues one `GenerateSitemap` job and does nothing else, under the task
//! lock, in a pod without the uploads volume.
//!
//! The task runs as the CLI runs it, through `loco_rs::boot::run_task` with
//! the app's own task registry. Most tests give it production's queue
//! (`support::queued`), where the job stays as the task leaves it; one lets
//! the test configuration run the job inline.

use backend3::{
    app::App,
    domain::storage_rules::SITEMAP,
    tasks::enqueue_sitemap::TASK_NAME,
    workers::generate_sitemap::{Sitemap, enqueue},
};
use loco_rs::{Result, app::AppContext, boot::run_task, task::Vars};
use serde_json::{Value, json};

use crate::support::{
    TempMedia, create_queue_table, hold_task_lock,
    queued::{queued_context, queued_jobs},
    with_app,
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
    ("GenerateSitemap".to_owned(), "queued".to_owned(), json!({}))
}

/// Points the worker, and so an inline job, at a volume of the test's own.
fn use_volume(ctx: &AppContext, volume: &TempMedia) {
    let handle = ctx.shared_store.get::<Sitemap>().expect("the handle");
    ctx.shared_store.insert(Sitemap {
        media: volume.settings().clone(),
        allow_without_import: true,
        ..handle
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
        // Neither a second run nor a change of the content adds a job to one
        // that waits.
        run(&queued, &[]).await.expect("waits already");
        enqueue(&queued).await.expect("waits already");
        assert_eq!(queued_jobs(&ctx).await, [job()]);
    })
    .await;
}

/// The lock-held test every task has (ADR 0016, Consequences; recipe 6): of
/// two runs at once, the second queues nothing and exits with 0.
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
        // The task's lock is the task's alone: a change of the content queues
        // its job meanwhile.
        enqueue(&queued).await.expect("queued");
        assert_eq!(queued_jobs(&ctx).await, [job()]);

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
        let error = run(&queued, &[("now", "yes"), ("force", "1")])
            .await
            .expect_err("refused");
        assert_eq!(
            error.to_string(),
            "enqueue_sitemap takes no arguments, but got: force, now; run it without them"
        );
        assert_eq!(queued_jobs(&ctx).await, []);
    })
    .await;
}

/// Unlike a save, the task fails when no job was queued: the run is all there
/// is to report it.
#[tokio::test]
async fn a_job_that_cannot_be_queued_fails_the_run() {
    with_app(|_router, ctx| async move {
        // No queue table on this database.
        let error = run(&queued_context(&ctx), &[]).await.expect_err("no table");
        assert!(error.to_string().contains("pg_loco_queue"), "{error}");
    })
    .await;
}

/// The task and the job together, as the configurations that run jobs inline
/// run them.
#[tokio::test]
async fn the_queued_job_is_the_one_that_writes_the_sitemap() {
    with_app(|_router, ctx| async move {
        let volume = TempMedia::new();
        use_volume(&ctx, &volume);
        run(&ctx, &[]).await.expect("written");
        let file = std::fs::read_to_string(volume.settings().root.join(SITEMAP));
        assert!(file.expect("a sitemap").contains("<urlset"));
    })
    .await;
}
