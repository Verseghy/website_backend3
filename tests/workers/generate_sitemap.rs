//! The `GenerateSitemap` worker (ADR 0019 §4, ADR 0136, ADR 0016 §3): what
//! its file lists beside what the public API answers, when it writes nothing,
//! how it replaces the file, and what is left when it fails.
//!
//! `config/test.yaml` runs jobs inline, so `perform_later` returns the job's
//! own outcome. Each test gives the worker a volume of its own. The selection
//! and the XML are tested in `src/domain/sitemap.rs` and
//! `tests/domain/sitemap.rs`.

use std::{
    collections::{BTreeMap, BTreeSet},
    os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink},
    path::{Path, PathBuf},
    time::Duration,
};

use axum::http::StatusCode;
use backend3::{
    app::App,
    domain::{
        activity::{Action, Actor},
        base_url::BaseUrl,
        public_urls::{fixed_page_urls, page_url, post_url},
        sitemap::{MAX_ADDRESSES, SitemapEffect, WRITE_LOCK, staging_name},
        storage_rules::SITEMAP,
    },
    models::{
        activity_log::{self, EntityRef, Entry},
        pages, posts,
    },
    workers::generate_sitemap::{
        AfterCommit, Sitemap, Worker, WorkerArgs, commit_then_enqueue, enqueue,
    },
};
use chrono::{DateTime, Timelike as _, Utc};
use futures_util::future::join_all;
use loco_rs::{
    app::{AppContext, Hooks as _},
    bgworker::BackgroundWorker,
};
use sea_orm::{
    ConnectOptions, ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbBackend,
    EntityTrait as _, Statement, TransactionTrait as _,
};
use serde_json::{Value, json};
use tokio::time::{sleep, timeout};

use crate::{
    requests::request_log::Log,
    support::{
        LockRequest, TempMedia,
        concurrent::{
            database_default, default_isolation_level, idle_until_the_server_ends_it,
            isolation_level, with_pool, with_second_pool,
        },
        create_queue_table,
        fixtures::{fixture_names, load},
        public_get,
        queued::{queued_context, queued_jobs},
        sitemap_xml, time_limit, wait_for_lock_request, with_app, with_app_as_booted, with_server,
    },
};

/// The public site of these tests, another than the test configuration's.
const SITE: &str = "https://www.example.test";

/// What the old site's sitemap stands for: a file that is not the job's.
const OLD: &str = "the sitemap of the old site";

fn site() -> BaseUrl {
    BaseUrl::parse(SITE).expect("a base URL")
}

/// A volume of the test's own, given to the worker.
///
/// - `ctx`: the test's context.
/// - `allow_without_import`: the setting; `false` as in production.
fn volume(ctx: &AppContext, allow_without_import: bool) -> TempMedia {
    let volume = TempMedia::new();
    ctx.shared_store.insert(Sitemap {
        media: volume.settings().clone(),
        site: site(),
        allow_without_import,
    });
    volume
}

/// Where the volume has its sitemap.
fn file(volume: &TempMedia) -> PathBuf {
    volume.settings().root.join(SITEMAP)
}

/// Runs one job, inline.
async fn run(ctx: &AppContext) -> loco_rs::Result<String> {
    Worker::perform_later(ctx, WorkerArgs {}).await
}

/// `ctx` on another pool, for a job whose sessions differ from those of the
/// test configuration's pool. It shares the store, and so the test's volume.
///
/// - `ctx`: the test's context.
/// - `pool`: the pool that the job runs on.
fn on_pool(ctx: &AppContext, pool: &DatabaseConnection) -> AppContext {
    let mut other = ctx.clone();
    other.db = pool.clone();
    other
}

/// Holds the sitemap's lock, in the place of another run, until the
/// transaction ends.
async fn hold_the_lock(db: &DatabaseConnection) -> DatabaseTransaction {
    let other = db.begin().await.expect("begin");
    other
        .execute_unprepared(&format!(
            "SELECT pg_advisory_xact_lock({}, {})",
            WRITE_LOCK.0, WRITE_LOCK.1
        ))
        .await
        .expect("the lock");
    other
}

/// The sitemap on the volume, read by the strict reader.
fn listed(volume: &TempMedia) -> BTreeMap<String, Option<DateTime<Utc>>> {
    let bytes = std::fs::read(file(volume)).expect("a sitemap");
    sitemap_xml::read(&bytes)
        .unwrap_or_else(|error| panic!("no valid sitemap: {error}"))
        .into_iter()
        .map(|entry| (entry.loc, entry.lastmod))
        .collect()
}

/// Asserts that no run left a staging file on `volume`.
fn assert_nothing_staged(volume: &TempMedia) {
    assert_eq!(
        TempMedia::files(&volume.settings().tmp_dir),
        Vec::<PathBuf>::new()
    );
}

/// Writes the entry that the legacy import writes for `table`.
async fn import_entry(ctx: &AppContext, table: &'static str) {
    let entry = Entry {
        entity: Some(EntityRef::table(table)),
        ..Entry::new(Action::Import)
    };
    activity_log::record(&ctx.db, Actor::Import, entry)
        .await
        .expect("recorded");
}

/// Writes a published page with the slug `slug`.
async fn publish_page(ctx: &AppContext, slug: &str) {
    insert_page(&ctx.db, slug).await;
}

/// [`publish_page`] on a connection or in a transaction.
async fn insert_page(db: &impl ConnectionTrait, slug: &str) {
    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "INSERT INTO pages (title, slug, published) VALUES ('Egy oldal', $1, true)",
        [slug.into()],
    ))
    .await
    .expect("insert");
}

/// The one line that the worker logged, as its level and fields.
fn line(log: &Log) -> (String, Value) {
    let lines: Vec<_> = log
        .take()
        .into_iter()
        .filter(|(text, _)| text.contains("GenerateSitemap"))
        .collect();
    let [(_, line)] = lines.as_slice() else {
        panic!("one line of the worker: {lines:?}");
    };
    (
        line["level"].as_str().expect("a level").to_owned(),
        line["fields"].clone(),
    )
}

/// public-api.md §3: over the fixtures of §17.1, the sitemap lists exactly
/// the posts and pages that answer `200` on the endpoints of §7.3 and §7.12,
/// each with its stored `updated_at`, and beside them the fixed pages. Every
/// row is asked about, drafts, hidden pages and the trashed twins included.
#[tokio::test]
async fn the_sitemap_lists_exactly_what_the_public_api_answers() {
    with_server(|server, ctx| async move {
        load(&ctx.db, &fixture_names()).await;
        let volume = volume(&ctx, true);
        run(&ctx).await.expect("the job succeeds");

        let to_the_second = |instant: DateTime<Utc>| instant.with_nanosecond(0);
        let mut expected: BTreeMap<String, Option<DateTime<Utc>>> = fixed_page_urls(&site())
            .into_iter()
            .map(|url| (url, None))
            .collect();
        let mut hidden = 0;
        let posts = posts::Entity::find().all(&ctx.db).await.expect("posts");
        for post in &posts {
            let answer = public_get(&server, &format!("/api/v1/posts/{}", post.id)).await;
            if answer.status_code() == StatusCode::OK {
                let lastmod = to_the_second(post.updated_at.to_utc());
                expected.insert(post_url(&site(), post.id), lastmod);
            } else {
                assert_eq!(answer.status_code(), StatusCode::NOT_FOUND);
                hidden += 1;
            }
        }
        let pages = pages::Entity::find().all(&ctx.db).await.expect("pages");
        let slugs: BTreeSet<&str> = pages.iter().map(|page| page.slug.as_str()).collect();
        for slug in slugs {
            let answer = public_get(&server, &format!("/api/v1/pages/{slug}")).await;
            if answer.status_code() == StatusCode::OK {
                // A slug may be a trashed page's too; the answer is the live
                // one's.
                let id = answer.json::<Value>()["id"].as_i64().expect("an id");
                let page = pages.iter().find(|page| page.id == id).expect("the page");
                let lastmod = to_the_second(page.updated_at.to_utc());
                expected.insert(page_url(&site(), slug), lastmod);
            } else {
                assert_eq!(answer.status_code(), StatusCode::NOT_FOUND);
                hidden += 1;
            }
        }
        // The fixtures hold both kinds, or the comparison would say little.
        assert!(expected.len() > 4 + 10 && hidden > 10, "{expected:?}");
        assert_eq!(listed(&volume), expected);
    })
    .await;
}

/// ADR 0019 §4: `lastmod` is the item's `updated_at`. The usual edit of a
/// published item changes nothing else in the file, which keeps its size, so
/// a run may not take a file of the right size for the right one.
#[tokio::test]
async fn an_edit_that_changes_only_a_lastmod_is_written() {
    with_app(|_router, ctx| async move {
        load(&ctx.db, &fixture_names()).await;
        let volume = volume(&ctx, true);
        run(&ctx).await.expect("the job succeeds");
        let size = std::fs::metadata(file(&volume)).expect("a file").len();
        let addresses: Vec<String> = listed(&volume).into_keys().collect();

        // Another instant than the `created_at` that the rows keep.
        let edited = "2030-01-02T03:04:05Z";
        for table in ["pages", "posts"] {
            ctx.db
                .execute_unprepared(&format!("UPDATE {table} SET updated_at = '{edited}'"))
                .await
                .expect("edit");
        }
        run(&ctx).await.expect("the job succeeds");
        assert_eq!(
            std::fs::metadata(file(&volume)).expect("a file").len(),
            size
        );
        let edited = edited.parse().expect("an instant");
        let fixed = fixed_page_urls(&site());
        let expected: BTreeMap<String, Option<DateTime<Utc>>> = addresses
            .into_iter()
            .map(|url| {
                let lastmod = (!fixed.contains(&url)).then_some(edited);
                (url, lastmod)
            })
            .collect();
        for kind in ["/information/", "/posts/"] {
            assert!(expected.keys().any(|url| url.contains(kind)), "{kind}");
        }
        assert_eq!(listed(&volume), expected);
    })
    .await;
}

#[tokio::test]
async fn a_new_sitemap_is_readable_by_the_media_server_and_an_unchanged_one_stays() {
    with_app(|_router, ctx| async move {
        let volume = volume(&ctx, true);
        publish_page(&ctx, "felveteli").await;
        let (log, guard) = Log::capture();
        run(&ctx).await.expect("the job succeeds");
        drop(guard);
        let first = std::fs::metadata(file(&volume)).expect("a file");
        assert_eq!(first.permissions().mode() & 0o7777, 0o644);
        assert_nothing_staged(&volume);
        let (level, fields) = line(&log);
        assert_eq!(level, "INFO");
        assert_eq!(
            (&fields["addresses"], &fields["bytes"]),
            (&5.into(), &first.len().into())
        );

        // Idempotent (ADR 0016 §3): the very same file, so the media server
        // goes on answering `304` for it.
        let (log, guard) = Log::capture();
        run(&ctx).await.expect("the second run succeeds");
        drop(guard);
        let second = std::fs::metadata(file(&volume)).expect("a file");
        assert_eq!(
            (second.ino(), second.mtime(), second.mtime_nsec()),
            (first.ino(), first.mtime(), first.mtime_nsec())
        );
        let (level, fields) = line(&log);
        assert_eq!(level, "INFO");
        let message = fields["message"].as_str().expect("a message");
        assert!(message.contains("up to date"), "{message}");
        assert_eq!(fields["addresses"], 5);

        // The mode is part of what the media server needs.
        let private = std::fs::Permissions::from_mode(0o600);
        std::fs::set_permissions(file(&volume), private).expect("chmod");
        run(&ctx).await.expect("the job succeeds");
        let mended = std::fs::metadata(file(&volume)).expect("a file");
        assert_eq!(mended.permissions().mode() & 0o7777, 0o644);

        // A page that leaves the public site leaves the sitemap.
        ctx.db
            .execute_unprepared("UPDATE pages SET published = false")
            .await
            .expect("hide");
        run(&ctx).await.expect("the job succeeds");
        let left: Vec<String> = listed(&volume).into_keys().collect();
        let mut fixed = fixed_page_urls(&site()).to_vec();
        fixed.sort();
        assert_eq!(left, fixed);
        assert_nothing_staged(&volume);
    })
    .await;
}

/// ADR 0136 §1: until the import has written the posts and the pages, the job
/// succeeds and leaves the old site's file alone.
#[tokio::test]
async fn before_the_import_of_both_tables_the_job_writes_nothing_and_succeeds() {
    with_app(|_router, ctx| async move {
        let volume = volume(&ctx, false);
        std::fs::write(file(&volume), OLD).expect("write");
        publish_page(&ctx, "felveteli").await;
        // An import that had no step for the two tables yet is not enough.
        import_entry(&ctx, "events").await;
        for (table, waits_for) in [
            (None, json!("[\"pages\", \"posts\"]")),
            (Some("posts"), json!("[\"pages\"]")),
        ] {
            if let Some(table) = table {
                import_entry(&ctx, table).await;
            }
            let (log, guard) = Log::capture();
            run(&ctx).await.expect("waiting is no failure");
            drop(guard);
            let (level, fields) = line(&log);
            assert_eq!(level, "INFO");
            assert_eq!(fields["waits_for"], waits_for);
            assert_eq!(std::fs::read_to_string(file(&volume)).expect("read"), OLD);
            // The volume was not even looked at.
            assert!(!volume.settings().tmp_dir.exists());
        }

        import_entry(&ctx, "pages").await;
        run(&ctx).await.expect("the job succeeds");
        let listed = listed(&volume);
        assert!(listed.contains_key(&page_url(&site(), "felveteli")));
    })
    .await;
}

/// The pages alone are not enough either: the file lists both.
#[tokio::test]
async fn the_job_waits_for_the_posts_when_only_the_pages_are_imported() {
    with_app(|_router, ctx| async move {
        let volume = volume(&ctx, false);
        import_entry(&ctx, "pages").await;
        let (log, guard) = Log::capture();
        run(&ctx).await.expect("waiting is no failure");
        drop(guard);
        assert_eq!(line(&log).1["waits_for"], "[\"posts\"]");
        assert_eq!(
            TempMedia::files(volume.base()),
            Vec::<PathBuf>::new(),
            "nothing on the volume"
        );
    })
    .await;
}

#[tokio::test]
async fn the_process_gives_the_worker_its_settings() {
    with_app_as_booted(|_router, ctx| async move {
        let handle = ctx.shared_store.get::<Sitemap>().expect("the handle");
        assert!(handle.media.root.ends_with("target/media/test/public"));
        assert_eq!(handle.site.as_str(), "http://localhost");
        // config/test.yaml: no import runs before most tests.
        assert!(handle.allow_without_import);
        drop(ctx.shared_store.remove::<Sitemap>());
        let error = run(&ctx).await.expect_err("no handle").to_string();
        assert!(error.contains("App::after_context"), "{error}");
    })
    .await;
}

/// The job as production's queue stores it (ADR 0016 §3).
#[tokio::test]
async fn a_queued_job_holds_no_arguments() {
    with_app(|_router, ctx| async move {
        create_queue_table(&ctx).await;
        let queued = queued_context(&ctx);
        Worker::perform_later(&queued, WorkerArgs {})
            .await
            .expect("queued");
        assert_eq!(
            queued_jobs(&queued).await,
            [("GenerateSitemap".to_owned(), "queued".to_owned(), json!({}))]
        );
    })
    .await;
}

/// A server's worker finds this job's handler among those that
/// `App::connect_workers` registers. The other tests run the job inline,
/// which passes the registry by, and the queue leaves a job without a handler
/// in `processing` with no more than a line in the log.
#[tokio::test]
async fn the_workers_of_the_application_run_a_queued_job() {
    with_app(|_router, ctx| async move {
        create_queue_table(&ctx).await;
        let volume = volume(&ctx, true);
        let queued = queued_context(&ctx);
        let queue = queued.queue_provider.clone().expect("a queue");
        App::connect_workers(&queued, &queue)
            .await
            .expect("registered");
        Worker::perform_later(&queued, WorkerArgs {})
            .await
            .expect("queued");
        assert!(!file(&volume).exists(), "the job waits for a worker");

        let until_it_ended = async {
            let ended = timeout(time_limit(Duration::from_secs(60)), async {
                loop {
                    let jobs = queued_jobs(&queued).await;
                    if !matches!(jobs[0].1.as_str(), "queued" | "processing") {
                        break jobs;
                    }
                    sleep(Duration::from_millis(50)).await;
                }
            })
            .await;
            // Before any assertion, so that the worker below ends too.
            queue.shutdown().expect("stop the worker");
            ended
        };
        let (worked, ended) = tokio::join!(queue.run(Vec::new()), until_it_ended);
        worked.expect("the worker ends");
        assert_eq!(
            ended.expect("the job ends in time"),
            [(
                "GenerateSitemap".to_owned(),
                "completed".to_owned(),
                json!({})
            )]
        );
        assert_eq!(listed(&volume).len(), 4);
    })
    .await;
}

/// The statuses of the jobs in the queue, in the order in which they were
/// queued; each is a sitemap's job without arguments.
async fn statuses(ctx: &AppContext) -> Vec<String> {
    let jobs = queued_jobs(ctx).await;
    for (name, _, arguments) in &jobs {
        assert_eq!((name.as_str(), arguments), ("GenerateSitemap", &json!({})));
    }
    jobs.into_iter().map(|(_, status, _)| status).collect()
}

/// ADR 0016 §3: a burst of changes leaves one job in the queue and not one
/// each, whoever asks for it.
#[tokio::test]
async fn a_job_that_waits_answers_for_every_change_before_it_runs() {
    with_app(|_router, ctx| async move {
        create_queue_table(&ctx).await;
        let queued = queued_context(&ctx);
        let first = enqueue(&queued).await.expect("queued");
        for _ in 0..5 {
            assert_eq!(enqueue(&queued).await.expect("waits already"), first);
        }
        assert_eq!(statuses(&ctx).await, ["queued"]);
        // A job that has ended, well or not, is no waiting one.
        for ended in ["completed", "failed", "cancelled"] {
            let sql = format!("UPDATE pg_loco_queue SET status = '{ended}'");
            ctx.db.execute_unprepared(&sql).await.expect("ended");
            let next = enqueue(&queued).await.expect("queued");
            assert_ne!(next, first, "{ended}");
            let waiting = statuses(&ctx).await;
            assert_eq!(waiting.last().map(String::as_str), Some("queued"));
            assert_eq!(
                waiting.iter().filter(|status| *status == "queued").count(),
                1
            );
        }
    })
    .await;
}

/// The unique job is safe: a change that is committed while a job runs gets a
/// job of its own, because a running job is no waiting one. The run here has
/// read the pages already when the page is published, so its file cannot list
/// it, and only the second job's can.
#[tokio::test]
async fn a_change_that_a_running_job_missed_gets_a_run_of_its_own() {
    with_app(|_router, ctx| async move {
        create_queue_table(&ctx).await;
        let volume = volume(&ctx, true);
        let queued = queued_context(&ctx);
        let queue = queued.queue_provider.clone().expect("a queue");
        App::connect_workers(&queued, &queue)
            .await
            .expect("registered");
        let uri = ctx.config.database.uri.clone();
        // The test's own statements go through a pool of their own: the job
        // and the queue need the two connections of the application's.
        with_second_pool(&uri, 3, |pool| async move {
            let blocker = pool.begin().await.expect("begin");
            blocker
                .execute_unprepared("LOCK TABLE posts IN ACCESS EXCLUSIVE MODE")
                .await
                .expect("the table lock");
            enqueue(&queued).await.expect("queued");

            let (log, guard) = Log::capture();
            let outside = on_pool(&ctx, &pool);
            let while_it_runs = async {
                let posts = LockRequest::Table {
                    table: "posts",
                    mode: "AccessShareLock",
                };
                wait_for_lock_request(&pool, posts).await;
                publish_page(&outside, "kozben").await;
                enqueue(&queued).await.expect("a second job");
                assert_eq!(statuses(&outside).await, ["processing", "queued"]);
                // The next change shares the second job.
                publish_page(&outside, "utana").await;
                enqueue(&queued).await.expect("waits already");
                assert_eq!(statuses(&outside).await, ["processing", "queued"]);
                blocker.commit().await.expect("release");
                until_all_completed(&outside).await;
            };
            let watched = async {
                let ended = timeout(time_limit(Duration::from_secs(60)), while_it_runs).await;
                // Before any assertion on it, so that the worker below ends.
                queue.shutdown().expect("stop the worker");
                ended
            };
            let (worked, ended) = tokio::join!(queue.run(Vec::new()), watched);
            worked.expect("the worker ends");
            ended.expect("both jobs end in time");
            drop(guard);
            assert_eq!(statuses(&outside).await, ["completed", "completed"]);

            let written: Vec<i64> = log
                .take()
                .into_iter()
                .filter(|(text, _)| text.contains("GenerateSitemap: wrote the sitemap"))
                .map(|(_, line)| line["fields"]["addresses"].as_i64().expect("a count"))
                .collect();
            assert_eq!(written, [4, 6], "the first run missed both pages");
            let listed = listed(&volume);
            for slug in ["kozben", "utana"] {
                assert!(listed.contains_key(&page_url(&site(), slug)), "{slug}");
            }
        })
        .await;
    })
    .await;
}

/// Waits until no job waits or runs; the caller's time limit ends it.
async fn until_all_completed(ctx: &AppContext) {
    while statuses(ctx)
        .await
        .iter()
        .any(|status| status != "completed")
    {
        sleep(Duration::from_millis(50)).await;
    }
}

/// `commit_then_enqueue` queues for a write that changes the sitemap and for
/// no other, and commits both. A commit that fails queues nothing.
#[tokio::test]
async fn a_job_is_queued_only_after_a_commit_that_changes_the_sitemap() {
    with_app(|_router, ctx| async move {
        create_queue_table(&ctx).await;
        let queued = queued_context(&ctx);
        for (slug, effect, outcome, jobs) in [
            ("a", SitemapEffect::Nothing, AfterCommit::NothingToWrite, 0),
            ("b", SitemapEffect::Changes, AfterCommit::Enqueued, 1),
        ] {
            let txn = ctx.db.begin().await.expect("begin");
            insert_page(&txn, slug).await;
            let done = commit_then_enqueue(&queued, txn, effect).await;
            assert_eq!(done.expect("committed"), outcome);
            assert_eq!(statuses(&ctx).await.len(), jobs, "{slug}");
        }
        ctx.db
            .execute_unprepared("DELETE FROM pg_loco_queue")
            .await
            .expect("empty the queue");

        // Refused at the commit itself, after every statement went through.
        ctx.db
            .execute_unprepared(
                "CREATE FUNCTION refuse_page() RETURNS trigger LANGUAGE plpgsql AS \
                 $$ BEGIN RAISE EXCEPTION 'refused at the commit'; END $$; \
                 CREATE CONSTRAINT TRIGGER refuse_page AFTER INSERT ON pages \
                 DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION refuse_page()",
            )
            .await
            .expect("the trigger");
        let txn = ctx.db.begin().await.expect("begin");
        insert_page(&txn, "c").await;
        let error = commit_then_enqueue(&queued, txn, SitemapEffect::Changes)
            .await
            .expect_err("refused");
        assert!(
            error.to_string().contains("refused at the commit"),
            "{error}"
        );
        assert_eq!(statuses(&ctx).await, Vec::<String>::new());
        let stored = pages::Entity::find().all(&ctx.db).await.expect("pages");
        let mut slugs: Vec<&str> = stored.iter().map(|page| page.slug.as_str()).collect();
        slugs.sort_unstable();
        assert_eq!(slugs, ["a", "b"]);
    })
    .await;
}

/// A queue that takes no job does not take the change back, and the log says
/// what is out of date and what repairs it.
#[tokio::test]
async fn a_job_that_cannot_be_queued_leaves_the_change_and_an_error_in_the_log() {
    with_app(|_router, ctx| async move {
        // No queue table on this database.
        let queued = queued_context(&ctx);
        let txn = ctx.db.begin().await.expect("begin");
        insert_page(&txn, "megmarad").await;
        let (log, guard) = Log::capture();
        let done = commit_then_enqueue(&queued, txn, SitemapEffect::Changes).await;
        drop(guard);
        assert_eq!(done.expect("committed"), AfterCommit::NotEnqueued);
        assert_eq!(
            pages::Entity::find()
                .all(&ctx.db)
                .await
                .expect("pages")
                .len(),
            1
        );
        let (level, fields) = line(&log);
        assert_eq!(level, "ERROR");
        let message = fields["message"].as_str().expect("a message");
        assert!(message.contains("enqueue_sitemap"), "{message}");
        let reason = fields["error"].as_str().expect("the reason");
        assert!(reason.contains("pg_loco_queue"), "{reason}");
    })
    .await;
}

/// A client that goes away drops its request where it is waiting. Dropped
/// between the commit and the queueing, it leaves the change saved and no line
/// in the log, and the next job that is asked for makes up for it.
#[tokio::test]
async fn a_request_dropped_while_it_queues_leaves_the_change_to_the_next_job() {
    with_app(|_router, ctx| async move {
        create_queue_table(&ctx).await;
        let queued = queued_context(&ctx);
        let uri = ctx.config.database.uri.clone();
        with_second_pool(&uri, 2, |pool| async move {
            let blocker = pool.begin().await.expect("begin");
            blocker
                .execute_unprepared("LOCK TABLE pg_loco_queue IN ACCESS EXCLUSIVE MODE")
                .await
                .expect("the table lock");
            let txn = ctx.db.begin().await.expect("begin");
            insert_page(&txn, "megmarad").await;
            let (log, guard) = Log::capture();
            tokio::select! {
                done = commit_then_enqueue(&queued, txn, SitemapEffect::Changes) => {
                    panic!("queued past the table lock: {done:?}")
                }
                () = wait_for_lock_request(&pool, LockRequest::QueueTable("RowExclusiveLock")) => {}
            }
            drop(guard);
            assert!(
                !log.take()
                    .iter()
                    .any(|(text, _)| text.contains("GenerateSitemap"))
            );
            blocker.commit().await.expect("release");

            let outside = on_pool(&ctx, &pool);
            let stored = pages::Entity::find().all(&pool).await.expect("pages");
            assert_eq!(stored.len(), 1);
            enqueue(&queued).await.expect("the next job");
            assert_eq!(statuses(&outside).await, ["queued"]);
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_symbolic_link_is_replaced_and_never_followed() {
    with_app(|_router, ctx| async move {
        let volume = volume(&ctx, true);
        let outside = volume.base().join("outside.xml");
        std::fs::write(&outside, OLD).expect("write");
        symlink(&outside, file(&volume)).expect("symlink");
        run(&ctx).await.expect("the job succeeds");
        assert_eq!(std::fs::read_to_string(&outside).expect("read"), OLD);
        let written = std::fs::symlink_metadata(file(&volume)).expect("a file");
        assert!(written.is_file());
        assert_eq!(listed(&volume).len(), 4);

        // Not even one to a file that is up to date already.
        std::fs::rename(file(&volume), &outside).expect("move");
        symlink(&outside, file(&volume)).expect("symlink");
        run(&ctx).await.expect("the job succeeds");
        let written = std::fs::symlink_metadata(file(&volume)).expect("a file");
        assert!(written.is_file());
    })
    .await;
}

#[tokio::test]
async fn what_a_killed_run_left_is_removed_and_an_upload_is_not() {
    with_app(|_router, ctx| async move {
        let volume = volume(&ctx, true);
        let tmp_dir = &volume.settings().tmp_dir;
        std::fs::create_dir(tmp_dir).expect("create");
        let upload = format!("upload-{}.part", "0".repeat(32));
        std::fs::write(tmp_dir.join(&upload), "an upload that arrives").expect("write");
        for run_number in 0..3 {
            std::fs::write(tmp_dir.join(staging_name([run_number; 16])), "half").expect("write");
        }
        run(&ctx).await.expect("the job succeeds");
        assert_eq!(TempMedia::files(tmp_dir), [PathBuf::from(&upload)]);

        // Also when there is nothing to write.
        std::fs::write(tmp_dir.join(staging_name([9; 16])), "half").expect("write");
        run(&ctx).await.expect("the job succeeds");
        assert_eq!(TempMedia::files(tmp_dir), [PathBuf::from(&upload)]);
    })
    .await;
}

/// Without the volume the job fails and says so in the log, creates nothing
/// where it should be, and a retry finishes it.
#[tokio::test]
async fn a_missing_volume_fails_the_job_and_a_retry_after_mounting_finishes_it() {
    with_app(|_router, ctx| async move {
        let volume = volume(&ctx, true);
        let root = &volume.settings().root;
        std::fs::remove_dir(root).expect("unmount the root");
        let (log, guard) = Log::capture();
        let error = run(&ctx).await.expect_err("no root").to_string();
        drop(guard);
        assert!(error.contains("GenerateSitemap did not finish"), "{error}");
        assert!(error.contains("settings.media.root"), "{error}");
        assert!(error.contains("jobs retry"), "{error}");
        assert!(!root.exists() && !volume.settings().tmp_dir.exists());
        // Loco logs the failed job at `DEBUG` only.
        let (level, fields) = line(&log);
        assert_eq!(level, "ERROR");
        let reason = fields["error"].as_str().expect("the reason");
        assert!(reason.contains("settings.media.root"), "{reason}");

        std::fs::create_dir(root).expect("mount the root");
        run(&ctx).await.expect("the retry succeeds");
        assert_eq!(listed(&volume).len(), 4);
    })
    .await;
}

/// The two steps that write can each fail; neither leaves a staging file.
#[tokio::test]
async fn a_run_that_cannot_write_leaves_no_file_behind() {
    with_app(|_router, ctx| async move {
        // The rename: a folder has the sitemap's name.
        let volume = volume(&ctx, true);
        let kept = file(&volume).join("kept.txt");
        std::fs::create_dir(file(&volume)).expect("create");
        std::fs::write(&kept, "an editor's").expect("write");
        let error = run(&ctx).await.expect_err("a folder").to_string();
        assert!(error.contains("removes no folder"), "{error}");
        assert!(error.contains(SITEMAP), "{error}");
        assert_eq!(std::fs::read_to_string(&kept).expect("read"), "an editor's");
        assert_nothing_staged(&volume);

        // The staging: `tmp_dir` is a file.
        std::fs::remove_dir_all(file(&volume)).expect("remove");
        std::fs::write(file(&volume), OLD).expect("write");
        std::fs::remove_dir(&volume.settings().tmp_dir).expect("remove");
        std::fs::write(&volume.settings().tmp_dir, "").expect("write");
        let error = run(&ctx).await.expect_err("no folder").to_string();
        assert!(error.contains("settings.media.tmp_dir"), "{error}");
        assert_eq!(std::fs::read_to_string(file(&volume)).expect("read"), OLD);
    })
    .await;
}

/// A run that waited reads what was committed while it waited, not what
/// stood when it was queued: the content is read under the lock, by
/// statements that each see the last commit. The run sets that isolation
/// level itself, so it holds on a database with a stricter default too.
#[tokio::test]
async fn a_run_that_waited_for_another_writes_the_last_state() {
    with_app(|_router, ctx| async move {
        // Under this level alone, the run would read the state from before
        // its wait.
        default_isolation_level(&ctx.db, "repeatable read").await;
        let uri = ctx.config.database.uri.clone();
        with_second_pool(&uri, 2, |pool| async move {
            let control = pool.begin().await.expect("begin");
            assert_eq!(isolation_level(&control).await, "repeatable read");
            control.rollback().await.expect("rollback");

            let volume = volume(&ctx, true);
            let other = hold_the_lock(&ctx.db).await;
            let on_pool = on_pool(&ctx, &pool);
            let job = run(&on_pool);
            tokio::pin!(job);
            tokio::select! {
                outcome = &mut job => panic!("the job did not wait: {outcome:?}"),
                () = wait_for_lock_request(&ctx.db, LockRequest::Advisory) => {}
            }
            assert!(!file(&volume).exists());
            publish_page(&ctx, "meanwhile").await;
            other.commit().await.expect("release");
            job.await.expect("the job succeeds");
            let listed = listed(&volume);
            assert!(listed.contains_key(&page_url(&site(), "meanwhile")));
            assert_nothing_staged(&volume);
        })
        .await;
    })
    .await;
}

/// The lock is lost with its session, so the run switches the server's
/// timeouts off for its transaction: here it waits for longer than the
/// database lets a transaction last. The two statements that do this are the
/// task lock's, which `tests/models/task_lock.rs` tests one by one.
#[tokio::test]
async fn a_run_outlives_the_servers_transaction_timeout() {
    with_app(|_router, ctx| async move {
        // Begun before the default is set, which would end this one too.
        let other = hold_the_lock(&ctx.db).await;
        // Long enough for the statements that come before the run switches it
        // off, on a slow machine too.
        database_default(&ctx.db, "transaction_timeout", "1s").await;
        let uri = ctx.config.database.uri.clone();
        with_second_pool(&uri, 2, |pool| async move {
            let volume = volume(&ctx, true);
            let on_pool = on_pool(&ctx, &pool);
            let job = run(&on_pool);
            tokio::pin!(job);
            // The ordinary transaction begins after the run's, so a run under
            // the same timeout would have ended before it.
            let longer_than_the_timeout = async {
                wait_for_lock_request(&ctx.db, LockRequest::Advisory).await;
                idle_until_the_server_ends_it(&pool, &ctx.db).await;
            };
            tokio::select! {
                outcome = &mut job => panic!("the job did not wait: {outcome:?}"),
                () = longer_than_the_timeout => {}
            }
            other.commit().await.expect("release");
            job.await.expect("the job succeeds");
            assert_eq!(listed(&volume).len(), 4);
        })
        .await;
    })
    .await;
}

/// Every change is followed by a run of its own (ADR 0019 §4), all of them at
/// once and in no order, and the file is the last state.
#[tokio::test]
async fn many_runs_at_once_end_with_the_last_state() {
    with_app(|_router, ctx| async move {
        // The runs flush the volume one after the other, so the last one waits
        // for all of them. On a slow disk that takes longer than the five
        // seconds after which the test configuration's pool gives up.
        let mut options = ConnectOptions::new(ctx.config.database.uri.clone());
        options
            .max_connections(4)
            .acquire_timeout(time_limit(Duration::from_secs(60)));
        with_pool(options, |pool| async move {
            let volume = volume(&ctx, true);
            let on_pool = on_pool(&ctx, &pool);
            let slugs: Vec<String> = (0..6).map(|number| format!("oldal-{number}")).collect();
            let outcomes = join_all(slugs.iter().map(|slug| async {
                publish_page(&on_pool, slug).await;
                run(&on_pool).await
            }))
            .await;
            for outcome in outcomes {
                outcome.expect("every run succeeds");
            }
            let listed = listed(&volume);
            for slug in &slugs {
                assert!(listed.contains_key(&page_url(&site(), slug)), "{slug}");
            }
            assert_eq!(listed.len(), 4 + slugs.len());
            assert_nothing_staged(&volume);
            assert_eq!(
                TempMedia::files(&volume.settings().root),
                [Path::new(SITEMAP)]
            );
        })
        .await;
    })
    .await;
}

/// The lock ends with its session. A run that lost it fails, writes nothing
/// and leaves the file that is there.
#[tokio::test]
async fn a_run_whose_session_ends_writes_nothing() {
    with_app(|_router, ctx| async move {
        let uri = ctx.config.database.uri.clone();
        // A pool of the test's own holds the lock and watches the job, whose
        // pool has only two connections.
        with_second_pool(&uri, 2, |pool| async move {
            let volume = volume(&ctx, true);
            std::fs::write(file(&volume), OLD).expect("write");
            // The run takes its lock and then waits for the pages.
            let blocker = pool.begin().await.expect("begin");
            blocker
                .execute_unprepared("LOCK TABLE pages IN ACCESS EXCLUSIVE MODE")
                .await
                .expect("the table lock");
            let job = run(&ctx);
            tokio::pin!(job);
            let waits = LockRequest::Table {
                table: "pages",
                mode: "AccessShareLock",
            };
            tokio::select! {
                outcome = &mut job => panic!("the job did not wait: {outcome:?}"),
                () = wait_for_lock_request(&pool, waits) => {}
            }
            let ended = pool
                .query_all_raw(Statement::from_string(
                    DbBackend::Postgres,
                    format!(
                        "SELECT pg_terminate_backend(pid) FROM pg_locks WHERE granted \
                         AND locktype = 'advisory' AND classid = {} AND objid = {} AND database = \
                         (SELECT oid FROM pg_database WHERE datname = current_database())",
                        WRITE_LOCK.0, WRITE_LOCK.1
                    ),
                ))
                .await
                .expect("terminate");
            assert_eq!(ended.len(), 1);
            let error = job.await.expect_err("the session is gone").to_string();
            assert!(error.contains("under the sitemap's lock"), "{error}");
            blocker.rollback().await.expect("release");
            assert_eq!(std::fs::read_to_string(file(&volume)).expect("read"), OLD);

            run(&ctx).await.expect("the retry succeeds");
            assert_eq!(listed(&volume).len(), 4);
        })
        .await;
    })
    .await;
}

/// The protocol's limit fails the job loudly, and the last file that was
/// whole stays: a list is never cut.
#[tokio::test]
async fn a_site_with_too_many_addresses_fails_the_job_and_keeps_the_last_sitemap() {
    with_app(|_router, ctx| async move {
        let volume = volume(&ctx, true);
        let most = MAX_ADDRESSES - 4;
        ctx.db
            .execute_unprepared(&format!(
                "INSERT INTO pages (title, slug, published) \
                 SELECT 'Egy oldal', 'oldal-' || number, true \
                 FROM generate_series(1, {most}) AS number"
            ))
            .await
            .expect("insert");
        run(&ctx).await.expect("exactly as many as allowed");
        assert_eq!(listed(&volume).len(), MAX_ADDRESSES);
        let whole = std::fs::read(file(&volume)).expect("read");

        publish_page(&ctx, "egy-tobb").await;
        let (log, guard) = Log::capture();
        let error = run(&ctx).await.expect_err("one too many").to_string();
        drop(guard);
        assert!(error.contains("50001 addresses"), "{error}");
        assert_eq!(line(&log).0, "ERROR");
        // Compared without `assert_eq!`, which would print megabytes.
        let kept = std::fs::read(file(&volume)).expect("read") == whole;
        assert!(kept, "the last sitemap changed");
        assert_nothing_staged(&volume);
    })
    .await;
}
