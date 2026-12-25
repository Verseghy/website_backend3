//! `GET /api/v1/archive`, the months that have published posts, and
//! `GET /api/v1/archive/{year}/{month}`, the posts of one of them
//! (public-api.md §6.5, §7.6, §7.7; parity POS-H03, PUB-06, PUB-07), one
//! test per rule.
//!
//! §7.6's tests: the counts per month; a post in the trash or unpublished
//! is not counted; the order across a year boundary; the empty database
//! gives `[]`. §7.7's: the first and the last day of a month are inside
//! and the first day of the next month is outside, December rolling over
//! into January of the next year (§17.1: `Month edges`); `year=0`,
//! `year=10000`, `month=0`, `month=13` and `month=ab` give `400`; `year=1`
//! and `year=9999` give `200`. Beyond those: posts of one day by id, the
//! highest first; a month longer than the list's longest page is listed
//! whole; the two operations agree on every month; the items are the list's
//! items; which of the two parameters a `400` names; the `500` without a
//! handle and without a database (§8); and the number of queries, which does
//! not depend on the number of posts.
//!
//! The months of days around the clock changes, and of the two firsts of a
//! month whose midnight came twice, are `tests/models/posts.rs`'s.
//!
//! Every `200` is checked against the schema that the served OpenAPI
//! document declares, for the headers of §16.2 and for twins; a month of
//! the index has no id, so its count is what shows that no twin was
//! counted. The rules that every public route shares (trailing slash,
//! methods, unknown and repeated parameters, `304`) are the global suite's,
//! `tests/requests/public_global.rs`. Every value is invented.

use std::{
    future::Future,
    sync::{Arc, Mutex},
};

use axum::http::{
    StatusCode,
    header::{CACHE_CONTROL, CONTENT_TYPE, ETAG},
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    controllers::{
        row_warnings::{RowWarnings, row_warnings},
        v1::{
            archive::{INDEX_ROUTE, MONTH_ROUTE},
            media::{PublicMedia, public_media},
            posts::LIST_ROUTE,
        },
    },
    domain::{etag::weak_etag, v1_params::Limit},
};
use loco_rs::app::AppContext;
use sea_orm::Statement;
use serde_json::{Value, json};

use super::admin_posts_write::write;
use crate::support::{
    admin_probe::probe_server,
    assert_public_cors,
    concurrent::with_second_pool,
    fixtures::{
        self,
        posts::{
            BACKDATED, BACKDATED_NEWER, GALLERY, INDEX_IMAGE, MONTH_EDGE_IDS, POST_COLOR,
            SAME_DAY_AUTHOR, SAME_DAY_IDS,
        },
        twin_ids_in,
    },
    header_text,
    openapi_schema::{assert_matches_operation, served_document},
    public_get, with_server,
};

/// Every post fixture of §17.1 that the routes read, drafts and posts in the
/// trash included, so that a count that took one in is wrong.
const POST_FIXTURES: [&str; 11] = [
    "Backdated post",
    "Same-day posts",
    "Featured posts",
    "Month edges",
    "Empty body",
    "No description",
    "Gallery",
    "Label counts",
    "Trashed label",
    "Trashed posts",
    "Draft with legacy token",
];

/// The path of the month `year`/`month`, the segments as given.
fn month_path(year: &str, month: &str) -> String {
    MONTH_ROUTE
        .replace("{year}", year)
        .replace("{month}", month)
}

/// Asserts what every cacheable `200` of a public route carries
/// (public-api.md §9, §16.2): JSON, `no-cache`, the weak `ETag` of exactly
/// its body and the CORS header, and a body that matches the operation's
/// declared schema with no twin in it; and returns the body. The tests of the
/// search use it too, and those of the author and label routes through
/// `public_record_routes`.
///
/// - `server`: the test server.
/// - `response`: the answer.
/// - `route`: the route's template, which names its operation.
/// - `context`: what a failure names.
pub(super) async fn assert_cacheable(
    server: &TestServer,
    response: &TestResponse,
    route: &str,
    context: &str,
) -> Value {
    assert_eq!(
        response.status_code(),
        StatusCode::OK,
        "{context}: {}",
        response.text()
    );
    assert_eq!(
        header_text(response, &CONTENT_TYPE).as_deref(),
        Some("application/json"),
        "{context}"
    );
    assert_eq!(
        header_text(response, &CACHE_CONTROL).as_deref(),
        Some("no-cache"),
        "{context}"
    );
    assert_eq!(
        header_text(response, &ETAG),
        Some(weak_etag(response.as_bytes())),
        "{context}"
    );
    assert_public_cors(response, context);
    let body: Value = response.json();
    let document = served_document(server).await;
    assert_matches_operation(&document, route, StatusCode::OK, &body, context);
    assert_eq!(twin_ids_in(&body), Vec::<String>::new(), "{context}");
    body
}

/// [`assert_cacheable`] for the two routes here, whose answers are arrays;
/// returns the items.
///
/// - `server`, `response`, `route`, `context`: as there.
async fn assert_answer(
    server: &TestServer,
    response: &TestResponse,
    route: &str,
    context: &str,
) -> Vec<Value> {
    match assert_cacheable(server, response, route, context).await {
        Value::Array(items) => items,
        other => panic!("{context}: not an array: {other}"),
    }
}

/// Asserts that `GET path` is the public `500` of §8: exactly the body without
/// internal details, never stored, without an `ETag`, with the CORS header,
/// and declared by the operation.
///
/// - `server`: the test server.
/// - `path`: the request path.
/// - `route`: the route's template, which names its operation.
/// - `context`: what a failure names.
pub(super) async fn assert_internal_error(
    server: &TestServer,
    path: &str,
    route: &str,
    context: &str,
) {
    let response = public_get(server, path).await;
    assert_eq!(
        response.status_code(),
        StatusCode::INTERNAL_SERVER_ERROR,
        "{context}: {}",
        response.text()
    );
    let body: Value = response.json();
    assert_eq!(
        body,
        json!({ "error": "internal_server_error", "description": "Internal Server Error" }),
        "{context}"
    );
    assert_eq!(
        header_text(&response, &CACHE_CONTROL).as_deref(),
        Some("no-store"),
        "{context}"
    );
    assert_eq!(header_text(&response, &ETAG), None, "{context}");
    assert_public_cors(&response, context);
    let document = served_document(server).await;
    let status = StatusCode::INTERNAL_SERVER_ERROR;
    assert_matches_operation(&document, route, status, &body, context);
}

/// The months of the index, checked by [`assert_answer`], as
/// `(year, month, count)`.
async fn index(server: &TestServer) -> Vec<(i64, i64, i64)> {
    let response = public_get(server, INDEX_ROUTE).await;
    assert_answer(server, &response, INDEX_ROUTE, "the index")
        .await
        .iter()
        .map(|month| {
            let number = |name: &str| month[name].as_i64().expect("a number");
            (number("year"), number("month"), number("count"))
        })
        .collect()
}

/// The posts of the month `year`/`month`, checked by [`assert_answer`].
async fn posts_of(server: &TestServer, year: &str, month: &str) -> Vec<Value> {
    let path = month_path(year, month);
    let response = public_get(server, &path).await;
    assert_answer(server, &response, MONTH_ROUTE, &format!("GET {path}")).await
}

/// The ids of the posts of the month `year`/`month`, in order.
async fn ids_of(server: &TestServer, year: &str, month: &str) -> Vec<i64> {
    posts_of(server, year, month)
        .await
        .iter()
        .map(|post| post["id"].as_i64().expect("an id"))
        .collect()
}

#[tokio::test]
async fn an_empty_database_has_no_months() {
    with_server(|server, _ctx| async move {
        assert_eq!(index(&server).await, []);
        assert_eq!(ids_of(&server, "2026", "10").await, Vec::<i64>::new());
    })
    .await;
}

#[tokio::test]
async fn the_index_counts_the_published_posts_of_each_month_the_newest_month_first() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &POST_FIXTURES).await;
        // Not counted: the featured draft of 2026-09-12, the draft with a
        // token, the two posts in the trash, and every post's twin, which
        // has the post's own date. Counting the twins would double every
        // number.
        let months = [
            (2026, 11, 1),
            (2026, 10, 4),
            (2026, 9, 10),
            (2026, 2, 1),
            (2026, 1, 3),
            (2025, 12, 1),
        ];
        assert_eq!(index(&server).await, months);
        // The two operations agree: a month lists as many posts as it counts.
        for (year, month, count) in months {
            let ids = ids_of(&server, &year.to_string(), &month.to_string()).await;
            assert_eq!(
                i64::try_from(ids.len()).ok(),
                Some(count),
                "{year}/{month}: {ids:?}"
            );
        }
        // The array of §6.5, byte for byte: three numbers in this order.
        let text = public_get(&server, INDEX_ROUTE).await.text();
        assert!(
            text.starts_with(r#"[{"year":2026,"month":11,"count":1},{"year":2026,"month":10,"#),
            "{text}"
        );
    })
    .await;
}

#[tokio::test]
async fn a_post_that_is_unpublished_or_trashed_leaves_the_count_and_the_list_of_its_month() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Month edges"]).await;
        let [
            last_of_december,
            first_of_january,
            last_of_january,
            first_of_february,
        ] = MONTH_EDGE_IDS;
        assert_eq!(
            index(&server).await,
            [(2026, 2, 1), (2026, 1, 2), (2025, 12, 1)]
        );
        write(
            &ctx,
            &format!("UPDATE posts SET published = false WHERE id = {first_of_january}"),
        )
        .await;
        // The month keeps its other post.
        assert_eq!(
            index(&server).await,
            [(2026, 2, 1), (2026, 1, 1), (2025, 12, 1)]
        );
        assert_eq!(ids_of(&server, "2026", "1").await, [last_of_january]);
        // A month whose last published post goes is absent, not `count: 0`.
        write(
            &ctx,
            &format!("UPDATE posts SET published = false WHERE id = {first_of_february}"),
        )
        .await;
        write(
            &ctx,
            &format!(
                "UPDATE posts SET deleted_at = CURRENT_TIMESTAMP WHERE id = {last_of_december}"
            ),
        )
        .await;
        assert_eq!(index(&server).await, [(2026, 1, 1)]);
        assert_eq!(ids_of(&server, "2026", "2").await, Vec::<i64>::new());
        assert_eq!(ids_of(&server, "2025", "12").await, Vec::<i64>::new());
    })
    .await;
}

#[tokio::test]
async fn a_month_holds_its_first_and_last_day_and_december_ends_with_the_year() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Month edges"]).await;
        let [
            last_of_december,
            first_of_january,
            last_of_january,
            first_of_february,
        ] = MONTH_EDGE_IDS;
        // January 2026: 01-01 and 01-31 are inside, 2025-12-31 and
        // 2026-02-01 outside. By date, the newest first, although the ids
        // are the other way round.
        assert!(last_of_january < first_of_january);
        let january = posts_of(&server, "2026", "1").await;
        let listed: Vec<(&Value, &Value)> = january
            .iter()
            .map(|post| (&post["id"], &post["date"]))
            .collect();
        assert_eq!(
            listed,
            [
                (&json!(last_of_january), &json!("2026-01-31")),
                (&json!(first_of_january), &json!("2026-01-01")),
            ]
        );
        // December 2025 ends where January 2026 starts.
        assert_eq!(ids_of(&server, "2025", "12").await, [last_of_december]);
        assert_eq!(ids_of(&server, "2026", "2").await, [first_of_february]);
        // Leading zeros name the same month (§2.5).
        assert_eq!(
            ids_of(&server, "02026", "02").await,
            [first_of_february],
            "with leading zeros"
        );
        // The same months of other years, and a month without posts.
        for (year, month) in [
            ("2025", "1"),
            ("2026", "12"),
            ("2024", "12"),
            ("2025", "11"),
        ] {
            assert_eq!(
                ids_of(&server, year, month).await,
                Vec::<i64>::new(),
                "{year}/{month}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn posts_of_one_day_are_ordered_by_id_the_highest_first() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Backdated post", "Same-day posts"]).await;
        let [low, mid, high] = SAME_DAY_IDS;
        // POS-H03: by date first, so the post of 2026-10-20, with the lowest
        // id, comes before the three of 2026-10-05.
        assert_eq!(
            ids_of(&server, "2026", "10").await,
            [BACKDATED_NEWER, high, mid, low]
        );
        assert_eq!(ids_of(&server, "2026", "1").await, [BACKDATED]);
    })
    .await;
}

#[tokio::test]
async fn a_month_is_listed_whole_however_many_posts_it_has() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Same-day posts"]).await;
        // §7.7: a plain array, not paged. One post more than the longest page
        // of the list, spread over the 31 days of May 2025, so that each day
        // has several, whose ids are not next to each other.
        let posts = i64::from(Limit::MAX.get()) + 1;
        write(
            &ctx,
            &format!(
                "INSERT INTO posts (id, title, color, index_image, author_id, date, published, \
                 preview_token) \
                 SELECT 900 + n, 'Tömeges ' || n, '{POST_COLOR}', '{INDEX_IMAGE}', \
                 {SAME_DAY_AUTHOR}, \
                 (DATE '2025-05-01' + n % 31)::timestamp AT TIME ZONE 'Europe/Budapest', true, \
                 'BulkPost' || n \
                 FROM generate_series(1, {posts}) AS n"
            ),
        )
        .await;
        // By day, then by id, both descending.
        let mut expected: Vec<(i64, i64)> = (1..=posts).map(|n| (n % 31, 900 + n)).collect();
        expected.sort_unstable_by(|a, b| b.cmp(a));
        let expected: Vec<i64> = expected.into_iter().map(|(_, id)| id).collect();
        assert_eq!(ids_of(&server, "2025", "5").await, expected);
        // The index counts the same posts.
        assert_eq!(index(&server).await, [(2026, 10, 3), (2025, 5, posts)]);
    })
    .await;
}

#[tokio::test]
async fn the_items_of_a_month_are_the_items_of_the_post_list() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &POST_FIXTURES).await;
        // §7.7 and §7.1 answer the same `PostSummary`: the card fields with
        // the author as a reference and the live labels, the highest id
        // first, and never the body or the gallery.
        // tests/requests/public_posts_list.rs checks each field, so here it
        // is enough that every item is the list's, in the list's order.
        let list = public_get(&server, &format!("{LIST_ROUTE}?limit=100")).await;
        let list: Value = list.json();
        let items = list["items"].as_array().expect("items");
        let mut months = 0;
        for (year, month, _) in index(&server).await {
            let prefix = format!("{year:04}-{month:02}-");
            let expected: Vec<Value> = items
                .iter()
                .filter(|item| {
                    item["date"]
                        .as_str()
                        .is_some_and(|date| date.starts_with(&prefix))
                })
                .cloned()
                .collect();
            assert!(!expected.is_empty(), "{prefix}");
            assert_eq!(
                posts_of(&server, &year.to_string(), &month.to_string()).await,
                expected,
                "{prefix}"
            );
            months += 1;
        }
        assert_eq!(months, 6);
        // Among them a post with an author's picture and one with six labels.
        assert_eq!(ids_of(&server, "2026", "11").await, [GALLERY]);
        let september = posts_of(&server, "2026", "9").await;
        assert!(
            september
                .iter()
                .any(|post| post["labels"].as_array().map(Vec::len) == Some(6)),
            "{september:?}"
        );
    })
    .await;
}

#[tokio::test]
async fn every_year_from_1_to_9999_has_its_months() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Month edges"]).await;
        for (year, month) in [
            // §7.7: `year=1` and `year=9999` give `200`. January of year 1
            // starts in the year 1 BC in UTC, and December 9999 ends on the
            // first day of the year 10000, both of which PostgreSQL holds.
            ("1", "1"),
            ("0001", "12"),
            ("9999", "1"),
            ("9999", "12"),
            // After the last day that backend3 stores (ADR 0041 §2).
            ("2100", "7"),
            // The months of the days whose midnight the clocks skipped or
            // gave twice.
            ("1980", "4"),
            ("1945", "11"),
            ("1916", "10"),
        ] {
            assert_eq!(
                ids_of(&server, year, month).await,
                Vec::<i64>::new(),
                "{year}/{month}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn a_refused_year_or_month_is_its_400_and_the_year_is_reported_first() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Month edges"]).await;
        let document = served_document(&server).await;
        let year = "year must be between 1 and 9999";
        let month = "month must be between 1 and 12";
        for (path, description) in [
            // §7.7's cases.
            (month_path("0", "1"), year),
            (month_path("10000", "1"), year),
            (month_path("2026", "0"), month),
            (month_path("2026", "13"), month),
            (month_path("2026", "ab"), month),
            // Other texts that are no number of the range.
            (month_path("ab", "1"), year),
            (month_path("-2026", "1"), year),
            (month_path("%2B2026", "1"), year),
            (month_path("%202026", "1"), year),
            (month_path("2026.0", "1"), year),
            (month_path("4294969322", "1"), year),
            (month_path("2026", "1%00"), month),
            (month_path("2026", "%2B1"), month),
            (month_path("2026", "-1"), month),
            (month_path("2026", "99999999999999999999999"), month),
            // Both are wrong: the year, the first in the path, is reported.
            (month_path("0", "13"), year),
            // Bytes that are not UTF-8, which axum refuses first.
            (month_path("%FF", "1"), year),
            (month_path("2026", "%FF"), month),
        ] {
            let response = public_get(&server, &path).await;
            assert_eq!(
                response.status_code(),
                StatusCode::BAD_REQUEST,
                "{path}: {}",
                response.text()
            );
            let body: Value = response.json();
            assert_eq!(
                body,
                json!({ "error": "invalid_date", "description": description }),
                "{path}"
            );
            assert_eq!(
                header_text(&response, &CACHE_CONTROL).as_deref(),
                Some("no-store"),
                "{path}"
            );
            assert_eq!(header_text(&response, &ETAG), None, "{path}");
            assert_public_cors(&response, &path);
            assert_matches_operation(
                &document,
                MONTH_ROUTE,
                StatusCode::BAD_REQUEST,
                &body,
                &path,
            );
        }
        // A year alone is no route: the public `404` of an unknown path.
        let response = public_get(&server, &format!("{INDEX_ROUTE}/2026")).await;
        assert_eq!(response.status_code(), StatusCode::NOT_FOUND);
        assert_eq!(response.json::<Value>()["error"], "not_found");
    })
    .await;
}

#[tokio::test]
async fn a_missing_handle_is_a_500_for_every_month_and_the_index_needs_none() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Month edges"]).await;
        let months = [(2026, 2, 1), (2026, 1, 2), (2025, 12, 1)];
        // Each handle alone, the other one in place.
        let media = public_media(&ctx).expect("App::after_context stores it");
        let warnings = row_warnings(&ctx).expect("App::after_context stores it");
        for missing in ["the media handle", "the once-log"] {
            if missing == "the media handle" {
                assert!(ctx.shared_store.remove::<PublicMedia>().is_some());
            } else {
                assert!(ctx.shared_store.remove::<RowWarnings>().is_some());
            }
            // Also a month without posts, whose items would need no handle:
            // the handles are read before the database is asked, so a wrong
            // set-up shows on every month and not only on some.
            for month in ["1", "5"] {
                let path = month_path("2026", month);
                let context = format!("GET {path} without {missing}");
                assert_internal_error(&server, &path, MONTH_ROUTE, &context).await;
            }
            // The index makes no media URL and reports no row.
            assert_eq!(index(&server).await, months, "without {missing}");
            ctx.shared_store.insert(media.clone());
            ctx.shared_store.insert(warnings.clone());
        }
        // With both back, the month answers again.
        assert_eq!(ids_of(&server, "2026", "1").await.len(), 2);
    })
    .await;
}

#[tokio::test]
async fn a_database_failure_is_a_500_without_internal_details() {
    with_server(|server, ctx| async move {
        // The app's pool stays closed until the test's end, which closes it
        // again.
        ctx.db.close_by_ref().await.expect("close the pool");
        assert_internal_error(&server, INDEX_ROUTE, INDEX_ROUTE, "the index").await;
        let path = month_path("2026", "1");
        assert_internal_error(&server, &path, MONTH_ROUTE, "a month").await;
        // §8: a refused parameter needs no database, so it stays a `400`.
        let refused = public_get(&server, &month_path("2026", "13")).await;
        assert_eq!(refused.status_code(), StatusCode::BAD_REQUEST);
    })
    .await;
}

/// Runs `test` with a server of the public routes whose context reads
/// through a pool of its own on the test's database, and with the SQL of
/// every statement that this pool sent, which [`statements_of`] reads. The
/// pool is closed before the harness drops the database.
///
/// - `ctx`: the app context of the test's own database.
/// - `test`: the test body; it gets the server and the record.
pub(super) async fn with_counted_server<F, Fut>(ctx: &AppContext, test: F)
where
    F: FnOnce(TestServer, Arc<Mutex<Vec<String>>>) -> Fut,
    Fut: Future<Output = ()>,
{
    with_recorded_server(ctx, |statement| statement.sql.clone(), test).await;
}

/// [`with_counted_server`] with another record of each statement than its
/// SQL, whose values are placeholders.
///
/// - `ctx`, `test`: as there.
/// - `recorded`: what is recorded of a statement; its `to_string()` has the
///   values in their places.
pub(super) async fn with_recorded_server<F, Fut>(
    ctx: &AppContext,
    recorded: fn(&Statement) -> String,
    test: F,
) where
    F: FnOnce(TestServer, Arc<Mutex<Vec<String>>>) -> Fut,
    Fut: Future<Output = ()>,
{
    let uri = ctx.config.database.uri.clone();
    with_second_pool(&uri, 1, |mut pool| async move {
        let statements: Arc<Mutex<Vec<String>>> = Arc::default();
        let record = Arc::clone(&statements);
        pool.set_metric_callback(move |info| {
            record
                .lock()
                .expect("not poisoned")
                .push(recorded(info.statement));
        });
        let mut counted = ctx.clone();
        counted.db = pool;
        let server = probe_server(&counted, backend3::controllers::v1::routes());
        test(server, statements).await;
    })
    .await;
}

/// The SQL of each statement that one `GET` of `path` sent through the
/// counted pool, which `statements` records; the call empties it first.
///
/// - `server`: the server of [`with_counted_server`].
/// - `statements`: the record of [`with_counted_server`].
/// - `path`: the request path.
/// - `status`: the status that the answer must have.
pub(super) async fn statements_of(
    server: &TestServer,
    statements: &Mutex<Vec<String>>,
    path: &str,
    status: StatusCode,
) -> Vec<String> {
    let (response, sent) = answer_and_statements(server, statements, path).await;
    assert_eq!(response.status_code(), status, "{path}");
    sent
}

/// The answer to one `GET` of `path` and what was recorded of each statement
/// that it sent; the call empties the record first.
///
/// - `server`, `statements`, `path`: as for [`statements_of`].
pub(super) async fn answer_and_statements(
    server: &TestServer,
    statements: &Mutex<Vec<String>>,
    path: &str,
) -> (TestResponse, Vec<String>) {
    statements.lock().expect("not poisoned").clear();
    let response = public_get(server, path).await;
    let sent = std::mem::take(&mut *statements.lock().expect("not poisoned"));
    (response, sent)
}

#[tokio::test]
async fn the_number_of_queries_does_not_depend_on_the_number_of_posts() {
    with_server(|_server, ctx| async move {
        fixtures::load(&ctx.db, &POST_FIXTURES).await;
        with_counted_server(&ctx, |server, statements| async move {
            // The index counts in the database, in one query.
            let sent = statements_of(&server, &statements, INDEX_ROUTE, StatusCode::OK).await;
            assert_eq!(sent.len(), 1, "{sent:#?}");
            assert!(sent[0].contains("GROUP BY"), "{sent:#?}");
            // A month reads its posts, then their authors and their labels,
            // each in one query: for the 1 post of November and for the 10
            // of September.
            for month in ["11", "9"] {
                let path = month_path("2026", month);
                let sent = statements_of(&server, &statements, &path, StatusCode::OK).await;
                assert_eq!(sent.len(), 3, "{path}: {sent:#?}");
                assert!(sent[0].contains(r#"FROM "posts""#), "{path}: {sent:#?}");
                assert!(sent[1].contains(r#"FROM "authors""#), "{path}: {sent:#?}");
                assert!(sent[2].contains(r#"FROM "labels""#), "{path}: {sent:#?}");
            }
            // A month without posts reads the posts alone, and a refused one
            // nothing.
            let empty = month_path("2020", "5");
            let sent = statements_of(&server, &statements, &empty, StatusCode::OK).await;
            assert_eq!(sent.len(), 1, "{sent:#?}");
            let refused = month_path("2026", "13");
            let sent = statements_of(&server, &statements, &refused, StatusCode::BAD_REQUEST).await;
            assert_eq!(sent, Vec::<String>::new());
        })
        .await;
    })
    .await;
}
