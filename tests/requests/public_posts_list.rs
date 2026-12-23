//! `GET /api/v1/posts`, the newest published posts a page at a time
//! (public-api.md §5, §6.1, §7.1; parity PUB-01, POS-H02), one test per
//! rule.
//!
//! §7.1's tests: paging with `limit=2` over the post fixtures visits every
//! visible post exactly once, in order, the backdated post included (§17.1:
//! `Backdated post`, which backend2's deployed keyset `date <= d AND
//! id < i` skips); `hasPreviousPage` is `false` exactly on the last page;
//! with `featured=true` the flag reflects the featured posts only; the empty
//! database gives the empty envelope; and `featured=yes`, `limit=0`,
//! `limit=101` and `limit=+5` give `400`. Beyond those: the `id DESC`
//! tie-break of `Same-day posts` and a cursor inside their day; the default
//! limit of 20 and the range 1 to 100; a cursor's three refusals with
//! backend2's texts and the check order of §8; a stale cursor and one on a
//! day without a Budapest midnight; the fields of each item (§6.1), its
//! author without the introduction and its live labels, the highest id
//! first; an author in the trash answered as `null` with one warning; and
//! the number of queries, which does not depend on `limit` (§7.1, point 4).
//!
//! Every `200` is checked against the schema that the served OpenAPI
//! document declares, for the headers of §16.2 and for twins. The rules
//! that every public route shares (trailing slash, methods, unknown and
//! repeated parameters, `+` decoding, `304`) are the global suite's,
//! `tests/requests/public_global.rs`. Every value is invented.

use std::sync::{Arc, Mutex};

use axum::http::{
    StatusCode,
    header::{CACHE_CONTROL, CONTENT_TYPE, ETAG},
};
use axum_test::{TestResponse, TestServer};
use backend3::{controllers::v1::posts::LIST_ROUTE, domain::etag::weak_etag};
use serde_json::{Value, json};
use url::form_urlencoded;

use super::{admin_posts_write::write, request_log::Log};
use crate::support::{
    admin_probe::probe_server,
    assert_public_cors,
    concurrent::with_second_pool,
    fixtures::{
        self,
        posts::{
            BACKDATED, BACKDATED_AUTHOR, BACKDATED_DATE, BACKDATED_NEWER, BACKDATED_NEWER_DATE,
            DATE, EMPTY_BODY, EMPTY_DESCRIPTION, FEATURED_DATES, FEATURED_IDS, GALLERY,
            GALLERY_AUTHOR, GALLERY_DATE, GALLERY_INDEX_IMAGE, INDEX_IMAGE, KEPT_LABEL,
            NO_DESCRIPTION, NO_LABELS, NULL_BODY, POST_COLOR, SAME_DAY_AUTHOR, SAME_DAY_DATE,
            SAME_DAY_IDS, SIX_LABEL_IDS, SIX_LABELS, TRASHED_LABEL_POST, author_name, label_color,
            label_name, title,
        },
        twin_ids_in,
    },
    header_text,
    openapi_schema::{assert_matches_operation, served_document},
    public_get, with_server,
};

/// `media.public_base_url` of `config/test.yaml`, which every media URL of
/// an answer starts with.
const MEDIA_BASE: &str = "http://localhost/storage";

/// Every post fixture of §17.1 that the route reads, drafts and posts in
/// the trash included, so that a list that let them through shows them.
const POST_FIXTURES: [&str; 10] = [
    "Backdated post",
    "Same-day posts",
    "Featured posts",
    "Empty body",
    "No description",
    "Gallery",
    "Label counts",
    "Trashed label",
    "Trashed posts",
    "Draft with legacy token",
];

/// The visible posts of [`POST_FIXTURES`] in the list's order, `date DESC,
/// id DESC`, with their days: the drafts (`Featured posts`' draft, `Draft
/// with legacy token`), the posts in the trash and every twin are not
/// among them.
fn visible_in_order() -> Vec<(i64, &'static str)> {
    let [same_low, same_mid, same_high] = SAME_DAY_IDS;
    let mut order = vec![
        (GALLERY, GALLERY_DATE),
        (BACKDATED_NEWER, BACKDATED_NEWER_DATE),
        (same_high, SAME_DAY_DATE),
        (same_mid, SAME_DAY_DATE),
        (same_low, SAME_DAY_DATE),
    ];
    order.extend(FEATURED_IDS.into_iter().zip(FEATURED_DATES));
    // `DATE`'s posts, the higher id first.
    for id in [
        TRASHED_LABEL_POST,
        SIX_LABELS,
        NO_LABELS,
        EMPTY_DESCRIPTION,
        NO_DESCRIPTION,
        EMPTY_BODY,
        NULL_BODY,
    ] {
        order.push((id, DATE));
    }
    // The backdated post last: the oldest day, with a higher id than
    // every post of `DATE`.
    order.push((BACKDATED, BACKDATED_DATE));
    order
}

/// The path of the list with `query`, an `application/x-www-form-urlencoded`
/// query string, or of the list without one.
fn list_path(query: &str) -> String {
    if query.is_empty() {
        LIST_ROUTE.to_owned()
    } else {
        format!("{LIST_ROUTE}?{query}")
    }
}

/// `value` encoded for a query string, as a client encodes a cursor's `#`
/// (`%23`, public-api.md §5.2).
pub(super) fn encoded(value: &str) -> String {
    form_urlencoded::byte_serialize(value.as_bytes()).collect()
}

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
    assert_matches_operation(&document, LIST_ROUTE, StatusCode::OK, &body, context);
    assert_eq!(twin_ids_in(&body), Vec::<String>::new(), "{context}");
    body
}

/// The answer to the list with `query`, checked by [`assert_answer`].
async fn page_of(server: &TestServer, query: &str) -> Value {
    let response = public_get(server, &list_path(query)).await;
    assert_answer(server, &response, &format!("GET {}", list_path(query))).await
}

/// The ids of a page's items, in order.
pub(super) fn ids_of(page: &Value) -> Vec<i64> {
    page["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["id"].as_i64().expect("an id"))
        .collect()
}

/// Asserts that `response` is the public error `code` with `description`
/// and status `400`, as §8 writes every error: never stored, with the CORS
/// header and a body that the operation declares.
async fn assert_refused(
    server: &TestServer,
    response: &TestResponse,
    code: &str,
    description: &str,
    context: &str,
) {
    assert_eq!(
        response.status_code(),
        StatusCode::BAD_REQUEST,
        "{context}: {}",
        response.text()
    );
    let body: Value = response.json();
    assert_eq!(body["error"], code, "{context}: {body}");
    assert_eq!(body["description"], description, "{context}: {body}");
    assert_eq!(
        header_text(response, &CACHE_CONTROL).as_deref(),
        Some("no-store"),
        "{context}"
    );
    assert_eq!(header_text(response, &ETAG), None, "{context}");
    assert_public_cors(response, context);
    let document = served_document(server).await;
    assert_matches_operation(
        &document,
        LIST_ROUTE,
        StatusCode::BAD_REQUEST,
        &body,
        context,
    );
}

/// Follows a list from its first page to its last with `query` on every
/// request, feeding each page's `endCursor` back as `before`, and returns
/// the pages.
///
/// - `server`: the test server.
/// - `query`: the parameters that every request sends besides `before`.
async fn every_page(server: &TestServer, query: &str) -> Vec<Value> {
    let mut pages = Vec::new();
    let mut before: Option<String> = None;
    loop {
        let request = match &before {
            None => query.to_owned(),
            Some(cursor) => format!("{query}&before={}", encoded(cursor)),
        };
        let page = page_of(server, &request).await;
        let more = page["pageInfo"]["hasPreviousPage"] == true;
        before = page["pageInfo"]["endCursor"].as_str().map(str::to_owned);
        pages.push(page);
        if !more {
            return pages;
        }
        assert!(pages.len() < 100, "the paging does not end: {query}");
    }
}

#[tokio::test]
async fn paging_with_limit_2_visits_every_visible_post_once_in_order_the_backdated_one_included() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &POST_FIXTURES).await;
        let expected = visible_in_order();
        let pages = every_page(&server, "limit=2").await;
        assert_eq!(pages.len(), expected.len().div_ceil(2));
        let mut seen = Vec::new();
        for (index, page) in pages.iter().enumerate() {
            let items = page["items"].as_array().expect("items");
            assert!(
                !items.is_empty() && items.len() <= 2,
                "page {index}: {page}"
            );
            for item in items {
                seen.push((
                    item["id"].as_i64().expect("an id"),
                    item["date"].as_str().expect("a date").to_owned(),
                ));
            }
            // The cursor is the last item's day and id (§5.2).
            let last = items.last().expect("an item");
            assert_eq!(
                page["pageInfo"]["endCursor"],
                json!(format!(
                    "{}#{}",
                    last["date"].as_str().expect("a date"),
                    last["id"]
                )),
                "page {index}"
            );
            // §7.1: `hasPreviousPage` is false exactly on the last page.
            assert_eq!(
                page["pageInfo"]["hasPreviousPage"],
                json!(index + 1 < pages.len()),
                "page {index}"
            );
        }
        let expected: Vec<(i64, String)> = expected
            .into_iter()
            .map(|(id, date)| (id, date.to_owned()))
            .collect();
        assert_eq!(seen, expected);
        // The page boundaries cut the same-day posts (the cursor's
        // `date = d AND id < i` branch) and put the backdated post after
        // `NULL_BODY`, which has a lower id and a later day: the step that
        // backend2's deployed keyset gets wrong.
        assert_eq!(
            pages[1]["pageInfo"]["endCursor"],
            json!(format!("{SAME_DAY_DATE}#{}", SAME_DAY_IDS[1]))
        );
        assert_eq!(ids_of(&pages[7]), [NULL_BODY, BACKDATED]);
    })
    .await;
}

#[tokio::test]
async fn has_previous_page_is_false_exactly_when_no_older_post_is_left() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &POST_FIXTURES).await;
        let total = visible_in_order().len();
        // A page that ends on the oldest post: no older post is left.
        let whole = page_of(&server, &format!("limit={total}")).await;
        assert_eq!(ids_of(&whole).len(), total);
        assert_eq!(whole["pageInfo"]["hasPreviousPage"], false);
        assert_eq!(
            whole["pageInfo"]["endCursor"],
            json!(format!("{BACKDATED_DATE}#{BACKDATED}"))
        );
        // One post fewer: the oldest is left, and the flag says so.
        let short = page_of(&server, &format!("limit={}", total - 1)).await;
        assert_eq!(short["pageInfo"]["hasPreviousPage"], true);
        // Its cursor gives exactly that post, on the last page.
        let cursor = short["pageInfo"]["endCursor"].as_str().expect("a cursor");
        let last = page_of(&server, &format!("before={}", encoded(cursor))).await;
        assert_eq!(ids_of(&last), [BACKDATED]);
        assert_eq!(last["pageInfo"]["hasPreviousPage"], false);
    })
    .await;
}

#[tokio::test]
async fn same_day_posts_are_ordered_by_id_descending_and_a_cursor_inside_the_day_continues_below_it()
 {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Same-day posts"]).await;
        let [low, mid, high] = SAME_DAY_IDS;
        let first = page_of(&server, "limit=2").await;
        assert_eq!(ids_of(&first), [high, mid]);
        assert_eq!(
            first["pageInfo"],
            json!({ "endCursor": format!("{SAME_DAY_DATE}#{mid}"), "hasPreviousPage": true })
        );
        let next = page_of(
            &server,
            &format!(
                "limit=2&before={}",
                encoded(&format!("{SAME_DAY_DATE}#{mid}"))
            ),
        )
        .await;
        assert_eq!(ids_of(&next), [low]);
        assert_eq!(
            next["pageInfo"],
            json!({ "endCursor": format!("{SAME_DAY_DATE}#{low}"), "hasPreviousPage": false })
        );
    })
    .await;
}

#[tokio::test]
async fn featured_true_lists_only_the_featured_posts_with_the_page_info_of_their_list() {
    with_server(|server, ctx| async move {
        // Non-featured posts newer and older than every featured one, and a
        // featured draft newer than all of them.
        fixtures::load(
            &ctx.db,
            &["Featured posts", "Backdated post", "Same-day posts"],
        )
        .await;
        let [newest, middle, oldest] = FEATURED_IDS;
        let pages = every_page(&server, "featured=true&limit=2").await;
        assert_eq!(pages.len(), 2);
        assert_eq!(ids_of(&pages[0]), [newest, middle]);
        assert_eq!(
            pages[0]["pageInfo"],
            json!({
                "endCursor": format!("{}#{middle}", FEATURED_DATES[1]),
                "hasPreviousPage": true,
            })
        );
        // The last featured post: older posts exist, but none is featured,
        // so the flag is false (§5.4: within the same filter).
        assert_eq!(ids_of(&pages[1]), [oldest]);
        assert_eq!(pages[1]["pageInfo"]["hasPreviousPage"], false);
        // `featured=false` and no `featured` are no filter: every visible
        // post, the featured ones among them (backend2's meaning).
        let every: Vec<i64> = {
            let page = page_of(&server, "limit=100").await;
            ids_of(&page)
        };
        let [same_low, same_mid, same_high] = SAME_DAY_IDS;
        assert_eq!(
            every,
            [
                BACKDATED_NEWER,
                same_high,
                same_mid,
                same_low,
                newest,
                middle,
                oldest,
                BACKDATED
            ]
        );
        assert_eq!(
            ids_of(&page_of(&server, "limit=100&featured=false").await),
            every
        );
    })
    .await;
}

#[tokio::test]
async fn an_empty_list_gives_the_empty_envelope() {
    with_server(|server, ctx| async move {
        let empty =
            json!({ "items": [], "pageInfo": { "endCursor": null, "hasPreviousPage": false } });
        // No post at all.
        assert_eq!(page_of(&server, "").await, empty);
        assert_eq!(page_of(&server, "featured=true").await, empty);
        // Only drafts, posts in the trash and twins.
        fixtures::load(&ctx.db, &["Trashed posts", "Draft with legacy token"]).await;
        assert_eq!(page_of(&server, "").await, empty);
        // Posts, but none older than the cursor, or none featured.
        fixtures::load(&ctx.db, &["Same-day posts"]).await;
        assert_eq!(
            page_of(&server, &format!("before={}", encoded("2000-01-01#1"))).await,
            empty
        );
        assert_eq!(page_of(&server, "featured=true").await, empty);
    })
    .await;
}

#[tokio::test]
async fn the_limit_defaults_to_20_and_takes_1_to_100() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Same-day posts"]).await;
        // 22 more published posts of the same author, one a day, older than
        // the fixture's: 25 in all.
        write(
            &ctx,
            &format!(
                "INSERT INTO posts (id, title, color, index_image, author_id, date, published, \
                 preview_token) \
                 SELECT 900 + n, 'Tömeges ' || n, '{POST_COLOR}', '{INDEX_IMAGE}', \
                 {SAME_DAY_AUTHOR}, \
                 (DATE '2025-05-01' - n)::timestamp AT TIME ZONE 'Europe/Budapest', true, \
                 'BulkPost' || n \
                 FROM generate_series(1, 22) AS n"
            ),
        )
        .await;
        let default = page_of(&server, "").await;
        assert_eq!(ids_of(&default).len(), 20);
        assert_eq!(default["pageInfo"]["hasPreviousPage"], true);
        let one = page_of(&server, "limit=1").await;
        assert_eq!(ids_of(&one), [SAME_DAY_IDS[2]]);
        assert_eq!(one["pageInfo"]["hasPreviousPage"], true);
        let all = page_of(&server, "limit=100").await;
        assert_eq!(ids_of(&all).len(), 25);
        assert_eq!(all["pageInfo"]["hasPreviousPage"], false);
        // Leading zeros are digits (§2.5).
        assert_eq!(ids_of(&page_of(&server, "limit=003").await).len(), 3);
        // The first value counts (§2.1).
        assert_eq!(ids_of(&page_of(&server, "limit=4&limit=0").await).len(), 4);
    })
    .await;
}

#[tokio::test]
async fn a_refused_parameter_is_its_400_and_the_first_in_the_order_of_section_8_is_reported() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Same-day posts"]).await;
        let limit = "limit must be an integer between 1 and 100";
        let featured = "featured must be true or false";
        for (query, code, description) in [
            // §7.1's cases, and the other spellings that are no integer.
            ("limit=0", "invalid_limit", limit),
            ("limit=101", "invalid_limit", limit),
            ("limit=%2B5", "invalid_limit", limit),
            ("limit=", "invalid_limit", limit),
            ("limit=-1", "invalid_limit", limit),
            ("limit=2.0", "invalid_limit", limit),
            ("limit=%205", "invalid_limit", limit),
            ("featured=yes", "invalid_query", featured),
            ("featured=True", "invalid_query", featured),
            ("featured=1", "invalid_query", featured),
            ("featured=", "invalid_query", featured),
            // A cursor's three refusals, with backend2's texts (§5.2).
            ("before=2026-10-05", "invalid_cursor", "Wrong cursor format"),
            ("before=", "invalid_cursor", "Wrong cursor format"),
            (
                "before=2026-13-05%23182",
                "invalid_cursor",
                "Wrong date format in cursor",
            ),
            (
                "before=2026-10-5%23182",
                "invalid_cursor",
                "Wrong date format in cursor",
            ),
            (
                "before=2026-10-05%23",
                "invalid_cursor",
                "Invalid id in cursor",
            ),
            (
                "before=2026-10-05%230",
                "invalid_cursor",
                "Invalid id in cursor",
            ),
            (
                "before=2026-10-05%23%2B182",
                "invalid_cursor",
                "Invalid id in cursor",
            ),
            (
                "before=2026-10-05%23182%23183",
                "invalid_cursor",
                "Invalid id in cursor",
            ),
            (
                "before=2026-10-05%239007199254740992",
                "invalid_cursor",
                "Invalid id in cursor",
            ),
            // §8: `limit`, then `before`, then `featured`, whatever the order
            // of the query string.
            ("featured=yes&before=x&limit=0", "invalid_limit", limit),
            (
                "featured=yes&before=x&limit=5",
                "invalid_cursor",
                "Wrong cursor format",
            ),
            (
                "featured=yes&before=2026-10-05%23182",
                "invalid_query",
                featured,
            ),
        ] {
            let response = public_get(&server, &list_path(query)).await;
            assert_refused(&server, &response, code, description, query).await;
        }
    })
    .await;
}

#[tokio::test]
async fn a_cursor_is_a_position_that_outlives_its_post() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Same-day posts"]).await;
        let [low, mid, high] = SAME_DAY_IDS;
        let cursor = format!("{SAME_DAY_DATE}#{mid}");
        let query = format!("before={}", encoded(&cursor));
        assert_eq!(ids_of(&page_of(&server, &query).await), [low]);
        // §5.2: the cursor's post unpublished, then trashed; the cursor
        // still selects the posts below its position.
        for change in [
            format!("UPDATE posts SET published = false WHERE id = {mid}"),
            format!(
                "UPDATE posts SET published = true, deleted_at = CURRENT_TIMESTAMP \
                 WHERE id = {mid}"
            ),
        ] {
            write(&ctx, &change).await;
            assert_eq!(
                ids_of(&page_of(&server, &query).await),
                [low],
                "after {change}"
            );
        }
        // Moved to an older day and back from the trash: it is below the
        // position now, after the posts of the cursor's day.
        write(
            &ctx,
            &format!(
                "UPDATE posts SET deleted_at = NULL, \
                 date = DATE '2020-01-01'::timestamp AT TIME ZONE 'Europe/Budapest' \
                 WHERE id = {mid}"
            ),
        )
        .await;
        assert_eq!(ids_of(&page_of(&server, &query).await), [low, mid]);
        // A position that no post ever had: an id above every post of the
        // day takes the whole day.
        let above = format!("before={}", encoded(&format!("{SAME_DAY_DATE}#999")));
        assert_eq!(ids_of(&page_of(&server, &above).await), [high, low, mid]);
        // A day on which the clocks skipped 00:00 (1981-03-29) is a position
        // too, before every post here; the largest cursor is after them.
        let skipped = format!("before={}", encoded("1981-03-29#5"));
        assert_eq!(ids_of(&page_of(&server, &skipped).await), Vec::<i64>::new());
        // The smallest cursor, whose midnight is on the last day of the year
        // 1 BC in UTC, is an instant that PostgreSQL takes as well.
        let smallest = format!("before={}", encoded("0001-01-01#1"));
        assert_eq!(
            ids_of(&page_of(&server, &smallest).await),
            Vec::<i64>::new()
        );
        let largest = format!("before={}", encoded("9999-12-31#9007199254740991"));
        assert_eq!(ids_of(&page_of(&server, &largest).await), [high, low, mid]);
        // Leading zeros in the id are read like a path id's (§2.5).
        let zeros = format!("before={}", encoded(&format!("{SAME_DAY_DATE}#000{high}")));
        assert_eq!(ids_of(&page_of(&server, &zeros).await), [low, mid]);
    })
    .await;
}

#[tokio::test]
async fn each_item_carries_the_card_fields_with_its_author_ref_and_live_labels() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Gallery", "Label counts", "Trashed label"]).await;
        let page = page_of(&server, "limit=100").await;
        let items = page["items"].as_array().expect("items");
        let item = |id: i64| {
            items
                .iter()
                .find(|item| item["id"] == id)
                .unwrap_or_else(|| panic!("post {id} in {page}"))
                .clone()
        };
        // §6.1 field by field (`dtos::v1::posts` pins their order): the
        // body, the gallery and the author's introduction are not in a list,
        // and the picture of `GALLERY_AUTHOR_IMAGE` has each byte of its
        // space and accents percent-encoded (§2.3).
        assert_eq!(
            item(GALLERY),
            json!({
                "id": GALLERY,
                "title": title(GALLERY),
                "description": "Rövid leírás.",
                "color": POST_COLOR,
                "date": GALLERY_DATE,
                "indexImage": format!("{MEDIA_BASE}/posts_images/{GALLERY_INDEX_IMAGE}"),
                "author": {
                    "id": GALLERY_AUTHOR,
                    "name": author_name(GALLERY_AUTHOR),
                    "image": format!(
                        "{MEDIA_BASE}/authors_images/di%C3%A1k%20szerkeszt%C5%91s%C3%A9g.png"
                    ),
                },
                "labels": [],
            })
        );
        // POS-H17: the labels by id, the highest first; each label's twin is
        // linked too and never answered.
        let mut six = SIX_LABEL_IDS.to_vec();
        six.sort_unstable_by(|a, b| b.cmp(a));
        let expected: Vec<Value> = six
            .iter()
            .map(|&id| json!({ "id": id, "name": label_name(id), "color": label_color(id) }))
            .collect();
        assert_eq!(item(SIX_LABELS)["labels"], json!(expected));
        // LBL-04, LBL-05: a label in the trash is left out.
        assert_eq!(
            item(TRASHED_LABEL_POST)["labels"],
            json!([{
                "id": KEPT_LABEL,
                "name": label_name(KEPT_LABEL),
                "color": label_color(KEPT_LABEL),
            }])
        );
    })
    .await;
}

#[tokio::test]
async fn an_author_in_the_trash_is_answered_as_null_with_one_warning() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Backdated post"]).await;
        // Direct SQL moves the author of two published posts to the trash,
        // which the admin refuses (ADR 0011 §3).
        write(
            &ctx,
            &format!(
                "UPDATE authors SET deleted_at = CURRENT_TIMESTAMP WHERE id = {BACKDATED_AUTHOR}"
            ),
        )
        .await;
        let (log, guard) = Log::capture();
        let page = page_of(&server, "").await;
        drop(guard);
        assert_eq!(ids_of(&page), [BACKDATED_NEWER, BACKDATED]);
        for item in page["items"].as_array().expect("items") {
            assert_eq!(item["author"], Value::Null, "{item}");
        }
        // One warning per post, each naming the author.
        let warned: Vec<Value> = log
            .take()
            .into_iter()
            .filter(|(_, line)| line["level"] == "WARN")
            .map(|(_, line)| line)
            .collect();
        assert_eq!(warned.len(), 2, "{warned:?}");
        for line in &warned {
            assert_eq!(
                line["fields"]["author_id"],
                json!(BACKDATED_AUTHOR),
                "{line}"
            );
        }
        // Once per process: the next answer is the same, without one.
        let (log, guard) = Log::capture();
        page_of(&server, "").await;
        drop(guard);
        assert!(
            log.take()
                .into_iter()
                .all(|(_, line)| line["level"] != "WARN")
        );
    })
    .await;
}

/// The SQL of each statement that one request of the list sent through the
/// counted pool, which `statements` records; the call empties it first.
///
/// - `server`: the server whose context reads through the counted pool.
/// - `statements`: what the pool's metric callback records.
/// - `query`: the list's query string.
async fn statements_of(
    server: &TestServer,
    statements: &Mutex<Vec<String>>,
    query: &str,
) -> Vec<String> {
    statements.lock().expect("not poisoned").clear();
    let response = public_get(server, &list_path(query)).await;
    assert_eq!(response.status_code(), StatusCode::OK, "{query}");
    std::mem::take(&mut *statements.lock().expect("not poisoned"))
}

#[tokio::test]
async fn the_number_of_queries_does_not_depend_on_the_limit() {
    with_server(|_server, ctx| async move {
        fixtures::load(
            &ctx.db,
            &[
                "Label counts",
                "Trashed label",
                "Same-day posts",
                "Featured posts",
            ],
        )
        .await;
        // A pool of the test's database whose every statement is recorded,
        // under a copy of the context that reads through it. It is closed
        // before the harness drops the database.
        let uri = ctx.config.database.uri.clone();
        with_second_pool(&uri, 1, |mut pool| async move {
            let statements: Arc<Mutex<Vec<String>>> = Arc::default();
            let record = Arc::clone(&statements);
            pool.set_metric_callback(move |info| {
                record
                    .lock()
                    .expect("not poisoned")
                    .push(info.statement.sql.clone());
            });
            let mut counted = ctx.clone();
            counted.db = pool;
            let server = probe_server(&counted, backend3::controllers::v1::routes());
            // §7.1, point 4: the posts, then their authors and their labels,
            // each in one query, for a page of 2 and for every post at once.
            for query in ["limit=2", "limit=100", "featured=true&limit=1"] {
                let sent = statements_of(&server, &statements, query).await;
                assert_eq!(sent.len(), 3, "{query}: {sent:#?}");
                assert!(sent[0].contains(r#"FROM "posts""#), "{query}: {sent:#?}");
                assert!(sent[1].contains(r#"FROM "authors""#), "{query}: {sent:#?}");
                assert!(sent[2].contains(r#"FROM "labels""#), "{query}: {sent:#?}");
            }
            // An empty page reads the posts alone.
            let empty = statements_of(
                &server,
                &statements,
                &format!("before={}", encoded("2000-01-01#1")),
            )
            .await;
            assert_eq!(empty.len(), 1, "{empty:#?}");
            // A refused parameter reads nothing.
            statements.lock().expect("not poisoned").clear();
            let refused = public_get(&server, &list_path("limit=0")).await;
            assert_eq!(refused.status_code(), StatusCode::BAD_REQUEST);
            assert!(statements.lock().expect("not poisoned").is_empty());
        })
        .await;
    })
    .await;
}
