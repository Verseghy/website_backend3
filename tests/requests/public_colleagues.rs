//! `GET /api/v1/colleagues`, the school's staff (public-api.md §6.10, §7.13;
//! parity COL-06, PUB-12), one test per rule.
//!
//! §7.13's tests: the names of `Hungarian order` come back in exactly that
//! order; the `Dr. ` prefix does not count for it and stays in `name`; every
//! category 0 to 4 appears; the awards keep their line breaks; a colleague
//! in the trash is absent.
//!
//! Beyond those: an item is the eight members of §6.10 and nothing else of
//! the row; the order is the admin list's but for the tie of equal names,
//! which goes by the id ascending; an empty text is `null`; a photo's
//! address is absolute and percent-encoded, and `null` with one warning when
//! the stored value names no file, apart from the admin's own warning about
//! the same photo; an edit is in the next answer, with a new `ETag` (ADR
//! 0016); no colleague is `[]`; and the `500`s: a category that the table's
//! CHECK refuses, whose log line names the row, a missing handle, no database
//! and no free connection. Rows that the admin never stores are
//! written with SQL, the one with a wrong category after its CHECK is dropped
//! from the test's own database.
//!
//! Every `200` is checked against the schema that the served OpenAPI document
//! declares and for the headers of §16.2. The rules that every public route
//! shares (`HEAD`, trailing slash, methods, unknown parameters, `304`, twins
//! anywhere in the answer) are the global suite's,
//! `tests/requests/public_global.rs`. Every name is invented.

use std::time::Duration;

use axum::{
    Router,
    http::{
        Method, StatusCode,
        header::{CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH, ORIGIN},
    },
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    app::App,
    controllers::{
        row_warnings::RowWarnings,
        v1::{self, colleagues::ROUTE, media::PublicMedia},
    },
    domain::{colleagues::LIST, etag::weak_etag, list_query},
    models::colleagues::Model,
};
use loco_rs::controller::AppRoutes;
use sea_orm::{ConnectOptions, TransactionTrait};
use serde_json::{Value, json};

use super::{
    admin_colleagues_write::{LIST as ADMIN_LIST, secretary},
    admin_posts_write::write,
    public_archive::assert_internal_error,
    request_log::Log,
};
use crate::support::{
    SITE_ORIGIN, assert_public_cors,
    concurrent::with_pool,
    fixtures::{
        self,
        colleagues::{AWARDS, CATEGORIES, HUNGARIAN_ORDER, PHOTO, PHOTO_PATH, Row, TRASHED},
        twin_id, twin_ids_in,
    },
    header_text,
    openapi_schema::{assert_matches_operation, served_document},
    public_get, test_server, time_limit,
    trash::call,
    with_app, with_server,
};

/// The base of every media URL in the test configuration.
const MEDIA_BASE: &str = "http://localhost/storage";

/// Asserts what every `200` of the route carries (public-api.md §9, §16.2):
/// JSON, `no-cache`, the weak `ETag` of exactly its body and the CORS
/// header, and a body that matches the operation's declared schema with no
/// twin in it; and returns the body.
async fn assert_answer(server: &TestServer, response: &TestResponse, context: &str) -> Value {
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
    assert_matches_operation(&document, ROUTE, StatusCode::OK, &body, context);
    assert_eq!(twin_ids_in(&body), Vec::<String>::new(), "{context}");
    body
}

/// The colleagues, checked by [`assert_answer`].
async fn colleagues(server: &TestServer, context: &str) -> Vec<Value> {
    let response = public_get(server, ROUTE).await;
    let body = assert_answer(server, &response, context).await;
    body.as_array().expect("an array").clone()
}

/// Asserts that the route answers the public `500` of §8.
async fn assert_failure(server: &TestServer, context: &str) {
    assert_internal_error(server, ROUTE, ROUTE, context).await;
}

/// A fixture's colleague as §6.10 writes it: all eight members.
///
/// - `row`: the colleague.
/// - `image`: the URL of the photo, whose path the fixture's file name does
///   not say in its encoded form.
fn listed(row: &Row, image: Option<&str>) -> Value {
    assert_eq!(row.image.is_some(), image.is_some(), "{}", row.name);
    json!({
        "id": row.id,
        "name": row.name,
        "jobs": row.jobs,
        "subjects": row.subjects,
        "roles": row.roles,
        "awards": row.awards,
        "image": image,
        "category": row.category.code(),
    })
}

/// The value of `member` of each item, in the answer's order.
fn each(answer: &[Value], member: &str) -> Vec<Value> {
    answer.iter().map(|item| item[member].clone()).collect()
}

/// The warnings and errors among the lines that `log` took.
fn complaints(log: &Log) -> Vec<(String, Value)> {
    log.take()
        .into_iter()
        .filter(|(_, line)| line["level"] == "WARN" || line["level"] == "ERROR")
        .collect()
}

#[tokio::test]
async fn the_names_come_in_hungarian_order_and_keep_their_dr() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Hungarian order"]).await;
        // §7.13's names in its order, whole items: nothing but the name and
        // the category is stored of these, so every other member is `null`.
        // Each has a twin in the trash of the same name.
        assert_eq!(
            colleagues(&server, "the order").await,
            HUNGARIAN_ORDER.map(|row| listed(&row, None))
        );
        // The fixture shuffles: the ids go neither up nor down.
        let ids = HUNGARIAN_ORDER.map(|row| row.id);
        assert!(!ids.is_sorted());
        assert!(!ids.iter().rev().is_sorted());
        // The doctor stands among the names with C, with the title.
        assert_eq!(HUNGARIAN_ORDER[2].name, "Dr. Cinege Bálint");
    })
    .await;
}

#[tokio::test]
async fn every_category_is_answered_by_its_code_and_a_colleague_by_eight_members() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Categories"]).await;
        let answer = colleagues(&server, "the categories").await;
        // One flat list by name, not grouped by the category.
        assert_eq!(
            answer,
            CATEGORIES.map(|row| {
                let image = row
                    .image
                    .map(|file| format!("{MEDIA_BASE}/colleagues_images/{file}"));
                listed(&row, image.as_deref())
            })
        );
        let mut codes: Vec<i64> = each(&answer, "category")
            .iter()
            .map(|code| code.as_i64().expect("a code"))
            .collect();
        assert_ne!(codes, [0, 1, 2, 3, 4], "by name");
        codes.sort_unstable();
        assert_eq!(codes, [0, 1, 2, 3, 4]);
        // Personal data (ADR 0005): exactly the members of §6.10, for the
        // colleague with every text as for the ones with none. No audit
        // column, version or trash state.
        for item in &answer {
            let mut members: Vec<&str> = item
                .as_object()
                .expect("an object")
                .keys()
                .map(String::as_str)
                .collect();
            members.sort_unstable();
            assert_eq!(
                members,
                [
                    "awards", "category", "id", "image", "jobs", "name", "roles", "subjects"
                ],
                "{item}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn the_texts_are_answered_as_stored_with_their_line_breaks_and_an_empty_one_as_null() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Awards"]).await;
        let answer = colleagues(&server, "two lines").await;
        assert_eq!(answer, [listed(&AWARDS, None)]);
        // As the page reads them: one award on each side of the `\n`.
        let awards = answer[0]["awards"].as_str().expect("awards");
        assert_eq!(
            awards.split('\n').collect::<Vec<_>>(),
            ["Első próbadíj (2019)", "Második próbadíj (2023)"]
        );

        // An imported text can hold the `\r\n` of the old admin's form
        // (data-migration.md §6.5): it is not rewritten, and a split on `\n`
        // still finds the lines. The admin and the import store no empty
        // text, so SQL writes these.
        write(
            &ctx,
            &format!(
                "UPDATE colleagues SET awards = E'Egy\\r\\nKettő', jobs = '', subjects = '', \
                 roles = E'a\\nb' WHERE id = {}",
                AWARDS.id
            ),
        )
        .await;
        let answer = colleagues(&server, "other texts").await;
        assert_eq!(answer[0]["awards"], "Egy\r\nKettő");
        assert_eq!(answer[0]["roles"], "a\nb");
        assert_eq!(answer[0]["jobs"], Value::Null, "§2.1");
        assert_eq!(answer[0]["subjects"], Value::Null, "§2.1");
        write(
            &ctx,
            &format!(
                "UPDATE colleagues SET awards = '', roles = '' WHERE id = {}",
                AWARDS.id
            ),
        )
        .await;
        assert_eq!(
            colleagues(&server, "no texts").await,
            [listed(
                &Row {
                    awards: None,
                    ..AWARDS
                },
                None
            )]
        );
    })
    .await;
}

#[tokio::test]
async fn a_colleague_in_the_trash_is_absent_and_stands_in_its_place_once_restored() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Hungarian order", "Trashed colleague"]).await;
        let mut expected = HUNGARIAN_ORDER.map(|row| json!(row.name)).to_vec();
        let answer = colleagues(&server, "in the trash").await;
        assert_eq!(each(&answer, "name"), expected);

        // The trash alone hid it: restored, the doctor stands between the
        // last Cukor and Csonka, `cs` being a letter after `c`.
        write(
            &ctx,
            &format!(
                "UPDATE colleagues SET deleted_at = NULL WHERE id = {}",
                TRASHED.id
            ),
        )
        .await;
        expected.insert(4, json!(TRASHED.name));
        let answer = colleagues(&server, "restored").await;
        assert_eq!(each(&answer, "name"), expected);
        assert_eq!(answer[3]["name"], "Cukor Dénes");
        assert_eq!(answer[5]["name"], "Csonka Ilona");
    })
    .await;
}

#[tokio::test]
async fn the_order_is_the_admin_lists_and_equal_names_go_by_id() {
    with_server(|server, ctx| async move {
        // Titles that only look like `Dr. ` count (ADR 0020 §4), and two
        // colleagues of one name, one of them a doctor, in both id orders.
        write(
            &ctx,
            "INSERT INTO colleagues (id, name, category) VALUES \
             (1, 'Próba Géza', 1), \
             (2, 'Dr. Próba Géza', 1), \
             (3, 'Dr. Azonos Név', 1), \
             (4, 'Azonos Név', 1), \
             (5, 'dr. Alma Lili', 1), \
             (6, 'Dr.Alma Lili', 1), \
             (7, 'Dr. Dr. Alma Lili', 1), \
             (8, 'Azonos Név', 1), \
             (9, 'Egres Lili', 1)",
        )
        .await;
        let answer = colleagues(&server, "titles").await;
        let ids: Vec<i64> = each(&answer, "id")
            .iter()
            .map(|id| id.as_i64().expect("an id"))
            .collect();
        // The names with a D stand between A and E; those that are equal
        // without one `Dr. ` go by id, ascending.
        assert_eq!(ids[..3], [3, 4, 8]);
        let mut with_d = ids[3..6].to_vec();
        with_d.sort_unstable();
        assert_eq!(with_d, [5, 6, 7]);
        assert_eq!(ids[6..], [9, 1, 2]);

        // The admin's default list puts the names in the same places, and
        // breaks each tie the other way round (D157).
        let query = list_query::parse(&LIST, None).expect("the default list");
        let admin = Model::list_live_page(&ctx.db, &query)
            .await
            .expect("the admin's list");
        let admin: Vec<i64> = admin.rows.iter().map(|row| row.id).collect();
        assert_eq!(admin[3..6], ids[3..6]);
        assert_eq!(admin[..3], [8, 4, 3]);
        assert_eq!(admin[6..], [9, 2, 1]);
    })
    .await;
}

#[tokio::test]
async fn a_photo_is_an_absolute_url_with_every_segment_encoded() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Colleague photo"]).await;
        // No file is on the volume: the answer names it all the same (§2.3).
        let url = format!("{MEDIA_BASE}/{PHOTO_PATH}");
        assert_eq!(
            colleagues(&server, "the photo").await,
            [listed(&PHOTO, Some(&url))]
        );
    })
    .await;
}

#[tokio::test]
async fn a_photo_that_names_no_file_is_null_with_one_warning_per_colleague() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Colleague photo", "Awards"]).await;
        // Direct SQL: the admin stores no such values.
        write(
            &ctx,
            &format!(
                "UPDATE colleagues SET image = 'titkos/../kep.png' WHERE id = {}; \
                 UPDATE colleagues SET image = '' WHERE id = {}",
                PHOTO.id, AWARDS.id
            ),
        )
        .await;
        let (log, guard) = Log::capture();
        for _ in 0..2 {
            let answer = colleagues(&server, "no file").await;
            assert_eq!(each(&answer, "id"), [json!(AWARDS.id), json!(PHOTO.id)]);
            assert_eq!(each(&answer, "image"), [Value::Null, Value::Null]);
        }
        drop(guard);
        let logged = complaints(&log);
        let named: Vec<(&Value, &Value, &Value)> = logged
            .iter()
            .map(|(text, line)| {
                // The stored value is never repeated, nor the person's name.
                assert!(!text.contains("titkos"), "{text}");
                assert!(!text.contains(PHOTO.name), "{text}");
                assert_eq!(line["fields"].get("post_id"), None, "{text}");
                (
                    &line["level"],
                    &line["fields"]["table"],
                    &line["fields"]["id"],
                )
            })
            .collect();
        assert_eq!(
            json!(named),
            json!([
                ["WARN", "colleagues", AWARDS.id],
                ["WARN", "colleagues", PHOTO.id]
            ])
        );
    })
    .await;
}

#[tokio::test]
async fn the_public_and_the_admins_warning_about_one_photo_are_each_logged_once() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Colleague photo"]).await;
        write(
            &ctx,
            &format!(
                "UPDATE colleagues SET image = 'a/../kep.png' WHERE id = {}",
                PHOTO.id
            ),
        )
        .await;
        let user = secretary(&ctx).await;
        let record = format!("{ADMIN_LIST}/{}", PHOTO.id);
        let (log, guard) = Log::capture();
        // Both APIs note this row in one once-log, each under a kind of its
        // own (`controllers::row_warnings`). Under one kind, the API that
        // answers the photo first would keep the other's line out of the log
        // until the process restarts.
        for _ in 0..2 {
            let answer = colleagues(&server, "no file").await;
            assert_eq!(each(&answer, "image"), [Value::Null]);
            let response = call(&server, &ctx, Method::GET, &record, Some(&user)).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{record}");
            assert_eq!(response.json::<Value>()["image"], Value::Null, "{record}");
        }
        drop(guard);
        let logged = complaints(&log);
        let targets: Vec<&Value> = logged.iter().map(|(_, line)| &line["target"]).collect();
        assert_eq!(
            json!(targets),
            json!([
                // The public list's line comes from the maker of the URLs.
                "backend3::controllers::v1::posts",
                "backend3::controllers::admin::colleagues"
            ]),
            "{logged:?}"
        );
    })
    .await;
}

#[tokio::test]
async fn an_edit_is_in_the_next_answer_with_a_new_etag() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Awards", "Hungarian order"]).await;
        let before = public_get(&server, ROUTE).await;
        assert_answer(&server, &before, "before the edit").await;
        let old_tag = header_text(&before, &ETAG).expect("a tag");
        let revalidate = |tag: String| {
            server
                .get(ROUTE)
                .add_header(ORIGIN, SITE_ORIGIN)
                .add_header(IF_NONE_MATCH, tag)
        };
        // A change of a row that no answer shows leaves the tag alone.
        write(
            &ctx,
            &format!(
                "UPDATE colleagues SET name = 'Más Név' WHERE id = {}; \
                 UPDATE colleagues SET updated_at = updated_at + interval '1 day' WHERE id = {}",
                twin_id(AWARDS.id),
                AWARDS.id
            ),
        )
        .await;
        let same = revalidate(old_tag.clone()).await;
        assert_eq!(same.status_code(), StatusCode::NOT_MODIFIED);

        // A new name moves its colleague at once: no cache on the server.
        write(
            &ctx,
            &format!(
                "UPDATE colleagues SET name = 'Dr. Ács Flóra' WHERE id = {}",
                AWARDS.id
            ),
        )
        .await;
        let changed = revalidate(old_tag.clone()).await;
        let after = assert_answer(&server, &changed, "after the edit").await;
        assert_eq!(after[1]["id"], AWARDS.id);
        assert_eq!(after[1]["name"], "Dr. Ács Flóra");
        let new_tag = header_text(&changed, &ETAG).expect("a tag");
        assert_ne!(new_tag, old_tag);
        let fresh = revalidate(new_tag).await;
        assert_eq!(fresh.status_code(), StatusCode::NOT_MODIFIED);
    })
    .await;
}

#[tokio::test]
async fn no_colleague_is_an_empty_array_and_no_database_a_500() {
    with_server(|server, ctx| async move {
        assert_eq!(
            colleagues(&server, "an empty table").await,
            Vec::<Value>::new()
        );
        // Only colleagues in the trash are none either.
        fixtures::load(&ctx.db, &["Trashed colleague"]).await;
        assert_eq!(
            colleagues(&server, "all in the trash").await,
            Vec::<Value>::new()
        );
        ctx.db.close_by_ref().await.expect("close the pool");
        assert_failure(&server, "no database").await;
    })
    .await;
}

#[tokio::test]
async fn a_pool_without_a_free_connection_is_a_500_and_the_next_request_is_answered() {
    with_app(|_router, ctx| async move {
        fixtures::load(&ctx.db, &["Awards"]).await;
        // Short, because a request waits it out. `with_pool` opens the pool
        // again when its first connection takes longer.
        let wait = time_limit(Duration::from_secs(2));
        let mut options = ConnectOptions::new(ctx.config.database.uri.clone());
        options.max_connections(1).acquire_timeout(wait);
        Box::pin(with_pool(options, |pool| async move {
            let mut ctx = ctx.clone();
            ctx.db = pool.clone();
            let router = AppRoutes::with_default_routes()
                .add_route(v1::routes())
                .to_router::<App>(ctx, Router::new())
                .expect("build the router");
            let server = test_server(router);
            let other = pool.begin().await.expect("the only connection");
            assert_failure(&server, "no free connection").await;
            other.rollback().await.expect("give the connection back");
            // One connection is all that the route needs.
            assert_eq!(
                colleagues(&server, "a free connection").await,
                [listed(&AWARDS, None)]
            );
        }))
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_missing_handle_is_a_500_whether_or_not_there_is_a_colleague() {
    with_server(|server, ctx| async move {
        let media = ctx.shared_store.remove::<PublicMedia>().expect("stored");
        assert_failure(&server, "without the media handle").await;
        ctx.shared_store.insert(media);
        assert!(ctx.shared_store.remove::<RowWarnings>().is_some());
        assert_failure(&server, "without the once-log").await;
        fixtures::load(&ctx.db, &["Awards"]).await;
        assert_failure(&server, "without the once-log, a colleague").await;
    })
    .await;
}

#[tokio::test]
async fn a_category_that_the_check_refuses_is_a_500_that_names_the_row_in_the_log() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Categories"]).await;
        // The CHECK keeps the value out of the table, so the test's own
        // database loses it first. The site throws on such a category
        // (§6.10), so no answer may hold one.
        write(
            &ctx,
            &format!(
                "ALTER TABLE colleagues DROP CONSTRAINT colleagues_category_known; \
                 UPDATE colleagues SET category = 5 WHERE id = {}",
                CATEGORIES[2].id
            ),
        )
        .await;
        let (log, guard) = Log::capture();
        assert_failure(&server, "category 5").await;
        drop(guard);
        let logged = complaints(&log);
        let named = format!("colleague {} has the category 5", CATEGORIES[2].id);
        assert!(
            logged.iter().any(|(text, line)| line["level"] == "ERROR"
                && text.contains(&named)
                && text.contains("colleagues_category_known")),
            "{logged:?}"
        );
        for (text, _) in &logged {
            assert!(!text.contains(CATEGORIES[2].name), "{text}");
        }
    })
    .await;
}
