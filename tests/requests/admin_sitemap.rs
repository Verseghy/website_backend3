//! What the writes of the posts and the pages do to the sitemap (parity
//! SITE-01; ADR 0019 §4, ADR 0136, ADR 0016 §3): each step that changes what
//! the file says queues exactly one `GenerateSitemap` job, after its commit,
//! and no other step queues one.
//!
//! The steps go through the routes, on production's queue mode
//! (`support::queued`), so the job stays in the queue as the request leaves
//! it. The last tests go the whole way: a save, the queue and the file. The
//! rule itself is `src/domain/sitemap.rs`'s, the job
//! `tests/workers/generate_sitemap.rs`'s, and
//! `tests/architecture/sitemap_writes.rs` finds a write path that is missing
//! here. Every account and record is invented, and every test has a media
//! volume of its own.

use std::{fs, time::Duration};

use axum::{Router, http::Method, http::StatusCode};
use axum_test::{TestResponse, TestServer};
use backend3::{
    app::App,
    domain::{
        authz::Role,
        base_url::BaseUrl,
        public_urls::{page_url, post_url},
        storage_rules::SITEMAP,
    },
    models::users::Model as User,
    workers::generate_sitemap::Sitemap,
};
use loco_rs::app::{AppContext, Hooks as _};
use sea_orm::{ConnectionTrait as _, TransactionTrait as _};
use serde_json::{Value, json};
use tokio::time::{sleep, timeout};

use super::{
    admin_authors_write, admin_media_upload,
    admin_media_upload::post_parts,
    admin_pages_write,
    admin_posts_image::still_gif,
    admin_posts_write::{self, LINKS, fields, flagged, write},
    request_log::Log,
};
use crate::support::{
    TempMedia,
    admin_probe::account_with,
    concurrent::{commit_once_one_waits, with_second_pool},
    create_queue_table,
    queued::{queued_context, queued_jobs},
    sitemap_xml, test_server, time_limit,
    trash::{bulk_step, call, post_json},
    with_app, with_server,
};

const POSTS: &str = admin_posts_write::LIST;
const PAGES: &str = admin_pages_write::LIST;

/// The public site of the test configuration.
fn site() -> BaseUrl {
    BaseUrl::parse("http://localhost").expect("a base URL")
}

/// The application's routes in production's queue mode, with an admin, who
/// may take every step, and a volume of the test's own for the images.
struct Admin {
    server: TestServer,
    ctx: AppContext,
    user: User,
    _volume: TempMedia,
}

impl Admin {
    /// Creates the queue's table and builds the routes on `ctx`, queueing.
    async fn new(ctx: &AppContext) -> Self {
        create_queue_table(ctx).await;
        Self::without_a_queue_table(ctx).await
    }

    /// [`Admin::new`] on a database whose queue takes no job.
    async fn without_a_queue_table(ctx: &AppContext) -> Self {
        let volume = admin_media_upload::use_volume(ctx, 0);
        let ctx = queued_context(ctx);
        let router = App::routes(&ctx)
            .to_router::<App>(ctx.clone(), Router::new())
            .expect("Loco's middleware stack");
        let user = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        write(&ctx, LINKS).await;
        Self {
            server: test_server(router),
            ctx,
            user,
            _volume: volume,
        }
    }

    /// How many sitemap jobs wait since the last call. It empties the queue,
    /// so that the next step is counted alone: with a job in the queue, no
    /// step would add one.
    async fn queued(&self) -> usize {
        let jobs = queued_jobs(&self.ctx).await;
        write(&self.ctx, "DELETE FROM pg_loco_queue").await;
        jobs.iter()
            .filter(|(name, status, arguments)| {
                name == "GenerateSitemap" && status == "queued" && *arguments == json!({})
            })
            .count()
    }

    /// Asserts that `response`, the answer to `step`, was a success and that
    /// the step queued `jobs` jobs.
    async fn assert_step(&self, step: &str, response: &TestResponse, jobs: usize) {
        let status = response.status_code();
        assert!(status.is_success(), "{step}: {status} {}", response.text());
        assert_eq!(self.queued().await, jobs, "{step}");
    }

    /// Creates a post by the author 900, and returns its id.
    async fn create_post(&self, published: bool) -> (TestResponse, i64) {
        let body = flagged("Hír", published, false);
        let parts = [fields(&body.to_string()), still_gif()];
        let app = (&self.server, &self.ctx);
        let response = post_parts(app, Some(&self.user), POSTS, &parts).await;
        let id = id_of(&response);
        (response, id)
    }

    /// Creates a page with `slug`, and returns its id.
    async fn create_page(&self, slug: &str, published: bool) -> (TestResponse, i64) {
        let response = self
            .save_page(&Method::POST, PAGES, &page(slug, published))
            .await;
        let id = id_of(&response);
        (response, id)
    }

    /// Saves post `id` with `body`.
    async fn save_post(&self, id: i64, body: &Value) -> TestResponse {
        let path = format!("{POSTS}/{id}");
        let (server, ctx) = (&self.server, &self.ctx);
        admin_posts_write::send(server, ctx, &Method::PUT, &path, &self.user, body).await
    }

    /// Sends a page's `body`.
    async fn save_page(&self, method: &Method, path: &str, body: &Value) -> TestResponse {
        let (server, ctx) = (&self.server, &self.ctx);
        admin_authors_write::send(server, ctx, method, path, &self.user, body).await
    }

    /// Uploads an image for post `id`, to `index_image` or to `images`.
    async fn upload(&self, id: i64, route: &str) -> TestResponse {
        let path = format!("{POSTS}/{id}/{route}");
        let app = (&self.server, &self.ctx);
        post_parts(app, Some(&self.user), &path, &[still_gif()]).await
    }

    /// Takes a step without a body: `delete`, or the last segment of a `POST`.
    async fn step(&self, list: &str, id: i64, step: &str) -> TestResponse {
        let record = format!("{list}/{id}");
        let (method, path) = match step {
            "delete" => (Method::DELETE, record),
            step => (Method::POST, format!("{record}/{step}")),
        };
        call(&self.server, &self.ctx, method, &path, Some(&self.user)).await
    }

    /// Takes a bulk step of a list, and asserts that no record refused it.
    async fn bulk(&self, list: &str, step: &str, ids: &[i64]) -> TestResponse {
        let path = format!("{list}/{step}");
        let body = json!({ "ids": ids });
        let response = post_json(&self.server, &self.ctx, &path, &self.user, &body).await;
        assert_none_refused(&response);
        response
    }

    /// Takes a step of the global trash with posts and pages, and asserts that
    /// no record refused it.
    async fn global(&self, step: &str, posts: &[i64], pages: &[i64]) -> TestResponse {
        let of = |resource, ids: &[i64]| -> Vec<Value> {
            ids.iter()
                .map(|id| json!({"resource": resource, "id": id}))
                .collect()
        };
        let records = [of("posts", posts), of("pages", pages)].concat();
        let body = json!({ "records": records });
        let response = bulk_step(&self.server, &self.ctx, step, &self.user, &body).await;
        assert_none_refused(&response);
        response
    }
}

/// The id in a saved record's answer.
fn id_of(response: &TestResponse) -> i64 {
    let body = response.json::<Value>();
    body["id"]
        .as_i64()
        .unwrap_or_else(|| panic!("no id: {body}"))
}

/// Asserts that a bulk step was done with every record.
fn assert_none_refused(response: &TestResponse) {
    let answer = response.json::<Value>();
    let results = answer["results"].as_array().expect("results");
    assert!(
        !results.is_empty() && results.iter().all(|result| result["refusal"].is_null()),
        "{answer}"
    );
}

/// A page's body with `slug`.
fn page(slug: &str, published: bool) -> Value {
    let mut body = admin_pages_write::body("Egy oldal", Some(slug));
    body["published"] = json!(published);
    body
}

/// `body` with `member` set to `value`.
fn with(mut body: Value, member: &str, value: Value) -> Value {
    body[member] = value;
    body
}

/// Every write of a post.
#[tokio::test]
async fn a_post_queues_a_job_when_it_is_published_before_or_after_the_write() {
    with_app(|_router, ctx| async move {
        let admin = Admin::new(&ctx).await;
        let (created, id) = admin.create_post(false).await;
        admin.assert_step("a create of a draft", &created, 0).await;

        let draft = || flagged("Piszkozat", false, false);
        let shown = || flagged("Hír", true, false);
        let html = |text: &str| json!(format!("<p>{text}</p>"));
        for (step, body, jobs) in [
            ("an edit of a draft", draft(), 0),
            (
                "a new body of a draft",
                with(draft(), "content", html("a")),
                0,
            ),
            ("a publish", shown(), 1),
            ("a save without a change", shown(), 1),
            ("a new title", with(shown(), "title", json!("Másik cím")), 1),
            ("a new date", with(shown(), "date", json!("2026-11-02")), 1),
            ("a new body", with(shown(), "content", html("b")), 1),
            ("a revert", with(shown(), "revert_of", json!(1)), 1),
            ("an unpublish", draft(), 1),
            ("an edit of a draft again", draft(), 0),
        ] {
            let saved = admin.save_post(id, &body).await;
            admin.assert_step(step, &saved, jobs).await;
        }

        for route in ["index_image", "images"] {
            let saved = admin.upload(id, route).await;
            admin
                .assert_step(&format!("{route} of a draft"), &saved, 0)
                .await;
        }
        let token = admin.step(POSTS, id, "preview-token").await;
        admin.assert_step("a new preview token", &token, 0).await;
        for step in ["delete", "restore", "delete", "purge"] {
            let done = admin.step(POSTS, id, step).await;
            admin
                .assert_step(&format!("{step} of a draft"), &done, 0)
                .await;
        }

        let (created, id) = admin.create_post(true).await;
        admin
            .assert_step("a create of a published post", &created, 1)
            .await;
        for route in ["index_image", "images"] {
            let saved = admin.upload(id, route).await;
            admin
                .assert_step(&format!("{route} of a published post"), &saved, 1)
                .await;
        }
        for (step, jobs) in [("delete", 1), ("restore", 1), ("delete", 1), ("purge", 0)] {
            let done = admin.step(POSTS, id, step).await;
            admin
                .assert_step(&format!("{step} of a published post"), &done, jobs)
                .await;
        }
    })
    .await;
}

/// Every write of a page.
#[tokio::test]
async fn a_page_queues_a_job_when_it_is_visible_before_or_after_the_write() {
    with_app(|_router, ctx| async move {
        let admin = Admin::new(&ctx).await;
        let (created, id) = admin.create_page("menza", false).await;
        admin
            .assert_step("a create of a hidden page", &created, 0)
            .await;
        let path = format!("{PAGES}/{id}");
        let html = |text: &str| json!(format!("<p>{text}</p>"));
        for (step, body, jobs) in [
            ("a new slug of a hidden page", page("etkezes", false), 0),
            (
                "a new body of a hidden page",
                with(page("etkezes", false), "content", html("a")),
                0,
            ),
            ("showing it", page("etkezes", true), 1),
            ("a new slug", page("etlap", true), 1),
            (
                "a new title",
                with(page("etlap", true), "title", json!("Étlap")),
                1,
            ),
            (
                "a new body",
                with(page("etlap", true), "content", html("b")),
                1,
            ),
            (
                "a revert",
                with(page("etlap", true), "revert_of", json!(1)),
                1,
            ),
            ("hiding it", page("etlap", false), 1),
            ("an edit of a hidden page again", page("etlap", false), 0),
        ] {
            let saved = admin.save_page(&Method::PUT, &path, &body).await;
            admin.assert_step(step, &saved, jobs).await;
        }
        for step in ["delete", "restore", "delete", "purge"] {
            let done = admin.step(PAGES, id, step).await;
            admin
                .assert_step(&format!("{step} of a hidden page"), &done, 0)
                .await;
        }

        let (created, id) = admin.create_page("felveteli", true).await;
        admin
            .assert_step("a create of a visible page", &created, 1)
            .await;
        // ADR 0018 §2.4: a copy is hidden, whatever its source is.
        let copied = admin.step(PAGES, id, "clone").await;
        admin
            .assert_step("a clone of a visible page", &copied, 0)
            .await;
        for (step, jobs) in [("delete", 1), ("restore", 1), ("delete", 1), ("purge", 0)] {
            let done = admin.step(PAGES, id, step).await;
            admin
                .assert_step(&format!("{step} of a visible page"), &done, jobs)
                .await;
        }
    })
    .await;
}

/// A delete that waits for the save that publishes the page takes the
/// published page away: it goes by the row that it deleted, and not by the
/// hidden one that it read before the wait.
#[tokio::test]
async fn a_delete_goes_by_the_page_as_it_was_deleted() {
    with_app(|_router, ctx| async move {
        let admin = Admin::new(&ctx).await;
        let (_, id) = admin.create_page("menza", false).await;
        assert_eq!(admin.queued().await, 0);
        // A second pool, for the save that holds the row and for the wait.
        let uri = ctx.config.database.uri.clone();
        with_second_pool(&uri, 2, |pool| async move {
            let publish = pool.begin().await.expect("begin");
            publish
                .execute_unprepared(&format!(
                    "UPDATE pages SET published = true WHERE id = {id}"
                ))
                .await
                .expect("published");
            let (deleted, ()) = tokio::join!(
                admin.step(PAGES, id, "delete"),
                commit_once_one_waits(&pool, publish)
            );
            admin.assert_step("the delete", &deleted, 1).await;
        })
        .await;
    })
    .await;
}

/// ADR 0056, ADR 0011 §8: a bulk step is one transaction per record, and all
/// of them share one waiting job.
#[tokio::test]
async fn a_bulk_step_and_the_global_trash_leave_one_job_for_all_their_records() {
    with_app(|_router, ctx| async move {
        let admin = Admin::new(&ctx).await;
        let mut posts = Vec::new();
        let mut pages = Vec::new();
        for number in 0..3 {
            posts.push(admin.create_post(true).await.1);
            pages.push(admin.create_page(&format!("oldal-{number}"), true).await.1);
        }
        let drafts = [
            admin.create_post(false).await.1,
            admin.create_post(false).await.1,
        ];
        let hidden = [admin.create_page("rejtett", false).await.1];
        assert_eq!(admin.queued().await, 1, "all the creates together");

        for step in ["delete", "restore"] {
            for (list, listed, unlisted) in
                [(POSTS, &posts, &drafts[..]), (PAGES, &pages, &hidden[..])]
            {
                let done = admin.bulk(list, step, listed).await;
                admin
                    .assert_step(&format!("{step} in {list}"), &done, 1)
                    .await;
                let done = admin.bulk(list, step, unlisted).await;
                admin
                    .assert_step(&format!("{step} of drafts in {list}"), &done, 0)
                    .await;
            }
        }

        admin
            .bulk(POSTS, "delete", &[&posts[..], &drafts[..]].concat())
            .await;
        admin
            .bulk(PAGES, "delete", &[&pages[..], &hidden[..]].concat())
            .await;
        assert_eq!(admin.queued().await, 1);
        let done = admin.global("restore", &drafts, &hidden).await;
        admin
            .assert_step("a global restore of drafts", &done, 0)
            .await;
        let done = admin.global("restore", &posts[..2], &pages[..2]).await;
        admin.assert_step("a global restore", &done, 1).await;
        let done = admin.global("purge", &posts[2..], &pages[2..]).await;
        admin.assert_step("a global purge", &done, 0).await;
    })
    .await;
}

/// A write that is refused or rolled back queues nothing: not one that the
/// handler refuses, not one whose activity entry fails, and not one that the
/// database refuses at the commit itself.
#[tokio::test]
async fn a_write_that_is_not_made_queues_nothing() {
    with_app(|_router, ctx| async move {
        let admin = Admin::new(&ctx).await;
        let (_, post) = admin.create_post(true).await;
        let (_, id) = admin.create_page("menza", true).await;
        admin.create_page("etkezes", true).await;
        assert_eq!(admin.queued().await, 1);

        let path = format!("{PAGES}/{id}");
        let taken = admin
            .save_page(&Method::PUT, &path, &page("etkezes", true))
            .await;
        assert_eq!(taken.status_code(), StatusCode::CONFLICT);
        let stale = with(
            page("menza", true),
            "version",
            json!("2000-01-01T00:00:00Z"),
        );
        let stale = admin.save_page(&Method::PUT, &path, &stale).await;
        assert_eq!(stale.status_code(), StatusCode::CONFLICT);
        let missing = admin.step(POSTS, 999_999, "delete").await;
        assert_eq!(missing.status_code(), StatusCode::NOT_FOUND);
        assert_eq!(admin.queued().await, 0, "refused by the handler");

        let refuse = |table: &str, when: &str| {
            format!(
                "CREATE FUNCTION refuse_{table}() RETURNS trigger LANGUAGE plpgsql AS \
                 $$ BEGIN RAISE EXCEPTION 'refused by the test'; END $$; \
                 CREATE CONSTRAINT TRIGGER refuse_{table} AFTER INSERT OR UPDATE ON {table} \
                 {when} FOR EACH ROW EXECUTE FUNCTION refuse_{table}()"
            )
        };
        let before = admin_posts_write::stored(&ctx, post).await;
        // The last statement of the save first, then the commit.
        for (table, when) in [
            ("activity_log", ""),
            ("posts", "DEFERRABLE INITIALLY DEFERRED"),
        ] {
            write(&ctx, &refuse(table, when)).await;
            for (step, response) in [
                (
                    "edit",
                    admin.save_post(post, &flagged("Új cím", true, false)).await,
                ),
                ("delete", admin.step(POSTS, post, "delete").await),
            ] {
                let status = response.status_code();
                assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{step}, {table}");
                assert_eq!(admin.queued().await, 0, "{step}, {table}");
            }
            write(&ctx, &format!("DROP TRIGGER refuse_{table} ON {table}")).await;
            assert_eq!(
                admin_posts_write::stored(&ctx, post).await,
                before,
                "{table}"
            );
        }
    })
    .await;
}

/// The save is worth more than the file: a queue that takes no job neither
/// fails the save nor takes it back, and the log says what is out of date.
#[tokio::test]
async fn a_queue_that_takes_no_job_does_not_fail_the_save() {
    with_app(|_router, ctx| async move {
        let admin = Admin::without_a_queue_table(&ctx).await;
        let (log, guard) = Log::capture();
        let (created, id) = admin.create_post(true).await;
        drop(guard);
        assert_eq!(created.status_code(), StatusCode::CREATED);
        assert!(admin_posts_write::stored(&ctx, id).await.published);
        let errors: Vec<_> = log
            .take()
            .into_iter()
            .filter(|(_, line)| line["level"] == "ERROR")
            .collect();
        let [(text, _)] = errors.as_slice() else {
            panic!("one error: {errors:?}");
        };
        assert!(
            text.contains("GenerateSitemap could not be queued"),
            "{text}"
        );
        assert!(text.contains("enqueue_sitemap"), "{text}");
    })
    .await;
}

/// Points the job at a volume of the test's own, and lets it write there.
fn use_sitemap(ctx: &AppContext, volume: &TempMedia) {
    ctx.shared_store.insert(Sitemap {
        media: volume.settings().clone(),
        site: site(),
        allow_without_import: true,
    });
}

/// The addresses of the sitemap on `volume`, below the fixed pages'.
fn addresses(volume: &TempMedia) -> Vec<String> {
    let bytes = fs::read(volume.settings().root.join(SITEMAP)).expect("a sitemap");
    let entries = sitemap_xml::read(&bytes).unwrap_or_else(|error| panic!("{error}"));
    entries
        .into_iter()
        .filter(|entry| entry.lastmod.is_some())
        .map(|entry| entry.loc)
        .collect()
}

/// Runs the server's worker until the queue has done all it holds.
async fn work(ctx: &AppContext) {
    let queue = ctx.queue_provider.clone().expect("a queue");
    App::connect_workers(ctx, &queue).await.expect("registered");
    let until_done = async {
        let done = timeout(time_limit(Duration::from_secs(60)), async {
            while queued_jobs(ctx)
                .await
                .iter()
                .any(|job| job.1 != "completed")
            {
                sleep(Duration::from_millis(50)).await;
            }
        })
        .await;
        // Before any assertion, so that the worker below ends too.
        queue.shutdown().expect("stop the worker");
        done
    };
    let (worked, done) = tokio::join!(queue.run(Vec::new()), until_done);
    worked.expect("the worker ends");
    done.expect("the jobs end in time");
}

/// The whole way: a save through the API, the queue, the worker and the file.
#[tokio::test]
async fn a_save_reaches_the_file_through_the_queue() {
    with_app(|_router, ctx| async move {
        let admin = Admin::new(&ctx).await;
        let volume = TempMedia::new();
        use_sitemap(&ctx, &volume);
        let (_, post) = admin.create_post(true).await;
        let (_, shown) = admin.create_page("menza", true).await;
        admin.create_page("rejtett", false).await;
        assert_eq!(
            TempMedia::files(volume.base()).len(),
            0,
            "the request writes no file"
        );
        work(&admin.ctx).await;
        let post_address = post_url(&site(), post);
        assert_eq!(
            addresses(&volume),
            [page_url(&site(), "menza"), post_address.clone()]
        );

        let path = format!("{PAGES}/{shown}");
        let moved = admin
            .save_page(&Method::PUT, &path, &page("etkezes", true))
            .await;
        assert_eq!(moved.status_code(), StatusCode::OK);
        // A queue that was shut down runs no more jobs, so the next worker is
        // one of a new process.
        work(&queued_context(&ctx)).await;
        assert_eq!(
            addresses(&volume),
            [page_url(&site(), "etkezes"), post_address]
        );
    })
    .await;
}

/// Run inline, the job reads on a connection of its own, so the file lists the
/// post only if the save was committed before the job was started.
#[tokio::test]
async fn the_job_starts_after_the_commit() {
    with_server(|server, ctx| async move {
        let _images = admin_media_upload::use_volume(&ctx, 0);
        let volume = TempMedia::new();
        use_sitemap(&ctx, &volume);
        let user = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        ctx.db.execute_unprepared(LINKS).await.expect("the author");
        let body = flagged("Hír", true, false);
        let parts = [fields(&body.to_string()), still_gif()];
        let created = post_parts((&server, &ctx), Some(&user), POSTS, &parts).await;
        let id = id_of(&created);
        assert_eq!(addresses(&volume), [post_url(&site(), id)]);
        let path = format!("{POSTS}/{id}");
        let deleted = call(&server, &ctx, Method::DELETE, &path, Some(&user)).await;
        assert_eq!(deleted.status_code(), StatusCode::OK);
        assert_eq!(addresses(&volume), Vec::<String>::new());
    })
    .await;
}
