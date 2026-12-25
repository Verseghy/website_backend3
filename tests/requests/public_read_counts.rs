//! What the public API counts as a read (ADR 0019 §6, public-api.md §15,
//! parity NEW-13), through the application's whole middleware stack:
//!
//! - **Counted**: a `GET` of one published post or one published page whose
//!   final answer is `200` or `304`, on the Budapest day of the request, a
//!   page under its id.
//! - **Not counted**: `HEAD`, a preview, a refused token, an unknown or
//!   refused address, a page whose body gets no turn (`503`), every list,
//!   search and archive, and the admin's reads.
//! - **No answer changes**: each is header for header and byte for byte that
//!   of the same stack without the counter.
//!
//! The rule itself is `domain::read_count`'s, with its table of cases there.
//! The statement and its failures are in `tests/models/public_read_counts.rs`,
//! the loop beside the servers in `tests/workers/read_count_flush.rs`, with a
//! client that closes its connection before the answer.

use std::time::Duration;

use axum::http::{
    Method, StatusCode,
    header::{ETAG, IF_NONE_MATCH, ORIGIN},
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    app::App,
    controllers::{request_id::without_client_request_id, v1::pages},
    domain::authz::Role,
    models::{
        content_serve::{ContentServing, ReadMetrics},
        public_read_counts::Flushed,
    },
};
use chrono::{DateTime, Utc};
use loco_rs::app::Hooks;

use super::{
    admin_posts_body::{DIRTY, held_run},
    admin_posts_content::one_permit,
    public_pages::out_of_band,
    public_post_preview::{preview_path, whole},
    public_posts::path_of,
};
use crate::support::{
    SITE_ORIGIN,
    admin_probe::account_with,
    fixtures::{
        self,
        pages::{HIDDEN_SLUG, TRASHED_SLUG, VISIBLE, VISIBLE_SLUG},
        posts::{GALLERY, NEW_DRAFT, NEW_DRAFT_TOKEN, TRASHED_PUBLISHED},
    },
    header_text, public_get,
    read_counts::{count_rows, flush_counts},
    test_server,
    trash::call,
    with_app, with_server, with_server_at,
};

/// The fixtures with a post, a draft, and pages of every state.
const FIXTURES: [&str; 6] = [
    "Gallery",
    "Draft with new token",
    "Trashed posts",
    "Visible page",
    "Hidden page",
    "Trashed page",
];

/// The path of the page `slug`.
fn page_path(slug: &str) -> String {
    pages::ROUTE.replace("{slug}", slug)
}

/// `method path` as the public site's code sends it, with the `ETag` that it
/// has, if any.
async fn send(
    server: &TestServer,
    method: &Method,
    path: &str,
    etag: Option<&str>,
) -> TestResponse {
    let mut request = server
        .method(method.clone(), path)
        .add_header(ORIGIN, SITE_ORIGIN);
    if let Some(etag) = etag {
        request = request.add_header(IF_NONE_MATCH, etag);
    }
    request.await
}

/// The `ETag` of a read of `path`, whose answer has to be a `200`.
async fn read(server: &TestServer, path: &str) -> String {
    let response = public_get(server, path).await;
    assert_eq!(response.status_code(), StatusCode::OK, "{path}");
    header_text(&response, &ETAG).expect("an ETag")
}

#[tokio::test]
async fn a_200_and_a_304_count_on_the_budapest_day_of_the_request() {
    // The last second of 2027-01-14 in Budapest.
    let start: DateTime<Utc> = "2027-01-14T22:59:59Z".parse().expect("an instant");
    with_server_at(start, |server, ctx, clock| async move {
        fixtures::load(&ctx.db, &FIXTURES).await;
        let (post, page) = (path_of(GALLERY), page_path(VISIBLE_SLUG));
        let post_etag = read(&server, &post).await;
        // The same page under another spelling of its address.
        read(&server, &format!("{page}/?utm_source=hirlevel")).await;

        // The first second of the next day: the browser asks again and gets
        // `304`s, which are as much a view (ADR 0019 §6).
        clock.advance(chrono::TimeDelta::seconds(1));
        for _ in 0..2 {
            let again = send(&server, &Method::GET, &post, Some(&post_etag)).await;
            assert_eq!(again.status_code(), StatusCode::NOT_MODIFIED);
            assert_eq!(again.as_bytes().len(), 0);
        }
        let page_etag = read(&server, &page).await;
        let again = send(&server, &Method::GET, &page, Some(&page_etag)).await;
        assert_eq!(again.status_code(), StatusCode::NOT_MODIFIED);

        // Nothing is written before a flush, and one flush writes both days,
        // although it runs on a later one.
        assert_eq!(count_rows(&ctx.db).await, Vec::<String>::new());
        clock.advance(chrono::TimeDelta::days(3));
        assert_eq!(
            flush_counts(&ctx).await,
            Flushed {
                keys: 4,
                reads: 6,
                left_out: 0
            }
        );
        assert_eq!(
            count_rows(&ctx.db).await,
            [
                format!("2027-01-14 page {VISIBLE} 1"),
                format!("2027-01-14 post {GALLERY} 1"),
                format!("2027-01-15 page {VISIBLE} 2"),
                format!("2027-01-15 post {GALLERY} 2"),
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn nothing_else_that_a_client_asks_for_counts() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &FIXTURES).await;
        let (post, page) = (path_of(GALLERY), page_path(VISIBLE_SLUG));
        // The one read of this test, for its `ETag`.
        let etag = read(&server, &post).await;
        assert_eq!(flush_counts(&ctx).await.reads, 1);

        for (method, path, etag, status) in [
            // The headers alone, also those of a `304`.
            (Method::HEAD, post.clone(), None, 200),
            (Method::HEAD, post.clone(), Some(etag.as_str()), 304),
            (Method::HEAD, page.clone(), None, 200),
            // A preview, and a token that opens nothing, a published post
            // among it.
            (
                Method::GET,
                preview_path(NEW_DRAFT, NEW_DRAFT_TOKEN),
                None,
                200,
            ),
            (Method::GET, preview_path(NEW_DRAFT, "wrong"), None, 404),
            (Method::GET, preview_path(GALLERY, "wrong"), None, 404),
            (Method::GET, format!("{post}?token="), None, 404),
            // No such record for the public, and no such address.
            (Method::GET, path_of(NEW_DRAFT), None, 404),
            (Method::GET, path_of(TRASHED_PUBLISHED), None, 404),
            (Method::GET, path_of(999_999), None, 404),
            (Method::GET, "/api/v1/posts/nulla".to_owned(), None, 400),
            (Method::GET, page_path(HIDDEN_SLUG), None, 404),
            (Method::GET, page_path(TRASHED_SLUG), None, 404),
            (Method::GET, page_path("nincs-ilyen"), None, 404),
            (Method::POST, post.clone(), None, 405),
            // The answers with several records, and the other single ones.
            (Method::GET, "/api/v1/posts".to_owned(), None, 200),
            (
                Method::GET,
                "/api/v1/posts/search?q=kir%C3%A1ndul%C3%A1s".to_owned(),
                None,
                200,
            ),
            (Method::GET, "/api/v1/archive".to_owned(), None, 200),
            (Method::GET, "/api/v1/archive/2026/8".to_owned(), None, 200),
            (Method::GET, "/api/v1/menu".to_owned(), None, 200),
            (Method::GET, "/api/v1/settings".to_owned(), None, 200),
            (Method::GET, "/api/v1/openapi.json".to_owned(), None, 200),
        ] {
            let response = send(&server, &method, &path, etag).await;
            assert_eq!(response.status_code(), status, "{method} {path}");
            assert_eq!(
                flush_counts(&ctx).await,
                Flushed::default(),
                "{method} {path}"
            );
        }
        assert_eq!(count_rows(&ctx.db).await.len(), 1);
    })
    .await;
}

#[tokio::test]
async fn an_editor_who_reads_a_record_in_the_admin_counts_nothing() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &FIXTURES).await;
        let admin = account_with(&ctx, "reads@example.org", &[Role::Admin], &[], |_| {}).await;
        for path in [
            format!("/api/admin/posts/{GALLERY}"),
            format!("/api/admin/posts/{GALLERY}/content"),
            format!("/api/admin/pages/{VISIBLE}"),
            format!("/api/admin/pages/{VISIBLE}/content"),
        ] {
            let response = call(&server, &ctx, Method::GET, &path, Some(&admin)).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{path}");
        }
        assert_eq!(flush_counts(&ctx).await, Flushed::default());
    })
    .await;
}

#[tokio::test]
async fn a_page_whose_body_gets_no_turn_counts_only_once_it_is_answered() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Visible page"]).await;
        out_of_band(&ctx, VISIBLE, DIRTY).await;
        // A read path over one permit, for which a read waits 20 ms. The
        // handler has found the page, and noted it, when it waits.
        let sanitising = one_permit(&ctx, Duration::from_millis(20));
        ctx.shared_store.insert(ContentServing::new(
            sanitising.clone(),
            ReadMetrics::default(),
        ));
        let page = page_path(VISIBLE_SLUG);
        let (work, has_started, release) = held_run();
        let (released, ()) = tokio::join!(sanitising.run(work), async {
            has_started.await.expect("the run started");
            let busy = public_get(&server, &page).await;
            assert_eq!(busy.status_code(), StatusCode::SERVICE_UNAVAILABLE);
            release.send(()).expect("the run still holds the permit");
        });
        assert_eq!(released.expect("no panic"), Ok(true));
        assert_eq!(flush_counts(&ctx).await, Flushed::default());
        read(&server, &page).await;
        assert_eq!(flush_counts(&ctx).await.reads, 1);
    })
    .await;
}

#[tokio::test]
async fn every_answer_is_that_of_the_stack_without_the_counter() {
    with_app(|router, ctx| async move {
        fixtures::load(&ctx.db, &FIXTURES).await;
        // The router that `App::after_routes` gets from Loco, with the layer
        // that it puts on before the counter's.
        let plain = App::routes(&ctx)
            .to_router::<App>(ctx.clone(), axum::Router::new())
            .expect("Loco's router");
        let plain = test_server(without_client_request_id(plain));
        let counting = test_server(router);

        let (post, page) = (path_of(GALLERY), page_path(VISIBLE_SLUG));
        let (post_etag, page_etag) = (read(&plain, &post).await, read(&plain, &page).await);
        assert_eq!(flush_counts(&ctx).await, Flushed::default(), "no counter");
        for (method, path, etag, status) in [
            (Method::GET, post.clone(), None, 200),
            (Method::GET, post.clone(), Some(post_etag.as_str()), 304),
            (Method::HEAD, post.clone(), None, 200),
            (Method::GET, page.clone(), None, 200),
            (Method::GET, page.clone(), Some(page_etag.as_str()), 304),
            (Method::HEAD, page.clone(), Some(page_etag.as_str()), 304),
            (
                Method::GET,
                preview_path(NEW_DRAFT, NEW_DRAFT_TOKEN),
                None,
                200,
            ),
            (Method::GET, path_of(NEW_DRAFT), None, 404),
            (Method::GET, "/api/v1/posts/nulla".to_owned(), None, 400),
            (Method::POST, page.clone(), None, 405),
            (Method::GET, "/api/v1/posts".to_owned(), None, 200),
            (Method::GET, "/api/v1/openapi.json".to_owned(), None, 200),
        ] {
            let expected = send(&plain, &method, &path, etag).await;
            assert_eq!(expected.status_code(), status, "{method} {path}");
            let answer = send(&counting, &method, &path, etag).await;
            assert_eq!(whole(&answer), whole(&expected), "{method} {path}");
        }
        // The two reads of each record above, and nothing of the first stack.
        assert_eq!(flush_counts(&ctx).await.reads, 4);
    })
    .await;
}
