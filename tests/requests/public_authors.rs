//! `GET /api/v1/authors/{id}`, one author, and
//! `GET /api/v1/authors/{id}/posts`, the author's published posts a page at a
//! time (public-api.md §5, §6.3, §6.4, §7.4; parity AUT-05, PUB-04), one test
//! per rule.
//!
//! §7.4's tests: an author with more than `limit` posts pages completely
//! (§17.1: `Busy author and label`); the page info is computed within the
//! author, while other authors have newer and older posts; posts of one day
//! are ordered by id, the highest first; and an author in the trash, whose
//! only post is in the trash too, is `404` on both paths (`Trashed author`).
//! Beyond those: a trashed author stays `404` while posts still name it, and
//! its answer is that of a missing author, byte for byte; an author without a
//! published post is `200` with the empty page; a cursor of another author's
//! post, or of a post that is hidden or has moved, is a position; the author
//! is its four public fields, and the by-line of its posts agrees with it; the
//! items are the post list's; the refused parameters and their order; the
//! `500` without a handle and without a database (§8); and the number of
//! queries, which does not depend on `limit`.
//!
//! Every `200` is checked against the schema that the served OpenAPI
//! document declares, for the headers of §16.2 and for twins. The rules
//! that every public route shares (trailing slash, methods, unknown and
//! repeated parameters, `304`) are the global suite's,
//! `tests/requests/public_global.rs`. Every value is invented.

use axum::http::{
    StatusCode,
    header::{CACHE_CONTROL, ETAG},
};
use axum_test::{TestResponse, TestServer};
use backend3::controllers::{
    row_warnings::{RowWarnings, row_warnings},
    v1::{
        authors::{POSTS_ROUTE, ROUTE},
        media::{PublicMedia, public_media},
        posts::{LIST_ROUTE, ROUTE as POST_ROUTE},
    },
};
use serde_json::{Value, json};

use super::{
    admin_posts_write::write,
    public_archive::{assert_cacheable, assert_internal_error, statements_of, with_counted_server},
    public_posts_list::{encoded, ids_of},
    request_log::Log,
};
use crate::support::{
    assert_public_cors, assert_public_not_found,
    fixtures::{
        self,
        posts::{
            BACKDATED, BACKDATED_AUTHOR, BACKDATED_NEWER, BUSY_AUTHOR, BUSY_DATES, BUSY_DRAFT,
            BUSY_DRAFT_DATE, BUSY_IDS, BUSY_LABEL, GALLERY, GALLERY_AUTHOR,
            GALLERY_AUTHOR_DESCRIPTION, IDLE_AUTHOR, INDEX_IMAGE, LEGACY_DRAFT_AUTHOR, POST_COLOR,
            SAME_DAY_AUTHOR, SAME_DAY_DATE, SAME_DAY_IDS, TRASHED_AUTHOR, TRASHED_AUTHOR_POST,
            TRASHED_POSTS_AUTHOR, author_name,
        },
        twin_id,
    },
    header_text,
    openapi_schema::{assert_matches_operation, served_document},
    public_get, with_server,
};

/// The post fixtures of other authors, whose posts are newer than, older than
/// and on the same days as those of [`BUSY_AUTHOR`], so that a page or a flag
/// that counted them is wrong.
const OTHER_AUTHORS: [&str; 5] = [
    "Backdated post",
    "Same-day posts",
    "Featured posts",
    "Month edges",
    "Gallery",
];

/// The path of the author `id`, the segment as given.
fn author_path(id: &str) -> String {
    ROUTE.replace("{id}", id)
}

/// The path of the posts of the author `id`, with `query`, a query string, or
/// without one.
fn posts_path(id: &str, query: &str) -> String {
    let path = POSTS_ROUTE.replace("{id}", id);
    if query.is_empty() {
        path
    } else {
        format!("{path}?{query}")
    }
}

/// The author `id`, checked by [`assert_cacheable`].
async fn author(server: &TestServer, id: i64) -> Value {
    let path = author_path(&id.to_string());
    let response = public_get(server, &path).await;
    assert_cacheable(server, &response, ROUTE, &format!("GET {path}")).await
}

/// A page of the posts of the author `id`, checked by [`assert_cacheable`].
async fn page_of(server: &TestServer, id: i64, query: &str) -> Value {
    let path = posts_path(&id.to_string(), query);
    let response = public_get(server, &path).await;
    assert_cacheable(server, &response, POSTS_ROUTE, &format!("GET {path}")).await
}

/// The ids of the posts of the author `id` below the cursor `before`, on one
/// page of 100.
async fn ids_below(server: &TestServer, id: i64, before: &str) -> Vec<i64> {
    let query = format!("limit=100&before={}", encoded(before));
    ids_of(&page_of(server, id, &query).await)
}

/// The envelope of a page without posts (public-api.md §5.4).
fn empty_page() -> Value {
    json!({ "items": [], "pageInfo": { "endCursor": null, "hasPreviousPage": false } })
}

/// Asserts that both routes of the author `id` answer the public `404`, with
/// the CORS header, without an `ETag`, and with a body that each operation
/// declares; and returns the two answers' bytes.
///
/// - `server`: the test server.
/// - `id`: the author's id.
/// - `context`: what a failure names.
async fn assert_both_not_found(server: &TestServer, id: i64, context: &str) -> [Vec<u8>; 2] {
    let document = served_document(server).await;
    let mut bodies = [Vec::new(), Vec::new()];
    let id = id.to_string();
    let requests = [
        (ROUTE, author_path(&id)),
        (POSTS_ROUTE, posts_path(&id, "limit=2")),
    ];
    for (body, (route, path)) in bodies.iter_mut().zip(requests) {
        let response = public_get(server, &path).await;
        let context = format!("{context}: GET {path}");
        assert_public_not_found(&response, &context);
        assert_public_cors(&response, &context);
        assert_eq!(header_text(&response, &ETAG), None, "{context}");
        assert_matches_operation(
            &document,
            route,
            StatusCode::NOT_FOUND,
            &response.json(),
            &context,
        );
        *body = response.as_bytes().to_vec();
    }
    bodies
}

#[tokio::test]
async fn an_author_is_its_four_public_fields_and_agrees_with_the_by_line_of_its_posts() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Gallery", "Author without posts"]).await;
        // Exactly §6.4's members, so no audit column, no trash state and no
        // stored path is on the wire. Each byte of the picture's space and
        // accents is percent-encoded (§2.3).
        let picture =
            "http://localhost/storage/authors_images/di%C3%A1k%20szerkeszt%C5%91s%C3%A9g.png";
        let answered = author(&server, GALLERY_AUTHOR).await;
        assert_eq!(
            answered,
            json!({
                "id": GALLERY_AUTHOR,
                "name": author_name(GALLERY_AUTHOR),
                "description": GALLERY_AUTHOR_DESCRIPTION,
                "image": picture,
            })
        );
        // AUT-05: the post's by-line is the same author, and a list item's
        // the same without the introduction.
        let post = public_get(&server, &POST_ROUTE.replace("{id}", &GALLERY.to_string())).await;
        assert_eq!(post.json::<Value>()["author"], answered);
        let page = page_of(&server, GALLERY_AUTHOR, "").await;
        assert_eq!(ids_of(&page), [GALLERY]);
        assert_eq!(
            page["items"][0]["author"],
            json!({
                "id": GALLERY_AUTHOR,
                "name": author_name(GALLERY_AUTHOR),
                "image": picture,
            })
        );
        // Every field is present, `null` when there is none (§2.1). The author
        // has no post, and is answered all the same.
        assert_eq!(
            author(&server, IDLE_AUTHOR).await,
            json!({
                "id": IDLE_AUTHOR,
                "name": author_name(IDLE_AUTHOR),
                "description": null,
                "image": null,
            })
        );
        // Leading zeros name the same author (§2.5).
        let zeros = public_get(&server, &author_path(&format!("000{IDLE_AUTHOR}"))).await;
        assert_eq!(zeros.json::<Value>()["id"], IDLE_AUTHOR);
    })
    .await;
}

#[tokio::test]
async fn an_author_in_the_trash_is_the_same_404_as_a_missing_one_on_both_paths() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Trashed author", "Backdated post"]).await;
        // No author ever had this id.
        let missing = assert_both_not_found(&server, 999, "a missing author").await;
        for (id, what) in [
            (TRASHED_AUTHOR, "an author in the trash"),
            (twin_id(BACKDATED_AUTHOR), "an author's trashed twin"),
        ] {
            assert_eq!(
                assert_both_not_found(&server, id, what).await,
                missing,
                "{what} is told apart from a missing one"
            );
        }
        // §17.1: the author's only post, in the trash too, appears nowhere.
        let every = public_get(&server, &format!("{LIST_ROUTE}?limit=100")).await;
        assert_eq!(ids_of(&every.json()), [BACKDATED_NEWER, BACKDATED]);
        let post = POST_ROUTE.replace("{id}", &TRASHED_AUTHOR_POST.to_string());
        assert_public_not_found(&public_get(&server, &post).await, "the trashed post");
    })
    .await;
}

#[tokio::test]
async fn an_author_in_the_trash_is_404_also_while_published_posts_still_name_it() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Backdated post"]).await;
        let missing = assert_both_not_found(&server, 999, "a missing author").await;
        assert_eq!(
            ids_of(&page_of(&server, BACKDATED_AUTHOR, "").await),
            [BACKDATED_NEWER, BACKDATED]
        );
        // Direct SQL: the admin refuses the delete of an author with posts
        // (ADR 0011 §3).
        let set_deleted_at = |value: &str| {
            format!("UPDATE authors SET deleted_at = {value} WHERE id = {BACKDATED_AUTHOR}")
        };
        write(&ctx, &set_deleted_at("CURRENT_TIMESTAMP")).await;
        assert_eq!(
            assert_both_not_found(&server, BACKDATED_AUTHOR, "trashed with posts").await,
            missing
        );
        // The posts themselves stay public, without a by-line, so the site
        // gets no link to an author page that is `404`.
        let every = public_get(&server, LIST_ROUTE).await;
        let every: Value = every.json();
        assert_eq!(ids_of(&every), [BACKDATED_NEWER, BACKDATED]);
        assert_eq!(every["items"][0]["author"], Value::Null);
        // A restore brings the author back on the next request (§9).
        write(&ctx, &set_deleted_at("NULL")).await;
        assert_eq!(
            author(&server, BACKDATED_AUTHOR).await["id"],
            BACKDATED_AUTHOR
        );
        assert_eq!(
            ids_of(&page_of(&server, BACKDATED_AUTHOR, "").await),
            [BACKDATED_NEWER, BACKDATED]
        );
    })
    .await;
}

#[tokio::test]
async fn paging_visits_every_visible_post_of_the_author_once_with_the_author_s_own_page_info() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Busy author and label"]).await;
        fixtures::load(&ctx.db, &OTHER_AUTHORS).await;
        // Other authors have posts newer than the author's newest and older
        // than its oldest, so a flag or a cursor over every post is wrong.
        let every = public_get(&server, &format!("{LIST_ROUTE}?limit=100")).await;
        let every: Value = every.json();
        let dates: Vec<&str> = every["items"]
            .as_array()
            .expect("items")
            .iter()
            .map(|item| item["date"].as_str().expect("a date"))
            .collect();
        assert!(dates.first().is_some_and(|newest| *newest > BUSY_DATES[0]));
        assert!(dates.last().is_some_and(|oldest| *oldest < BUSY_DATES[4]));

        let cursor = |index: usize| format!("{}#{}", BUSY_DATES[index], BUSY_IDS[index]);
        // Five posts in pages of two: §5.3's order, the two of one day by id,
        // the highest first, and the backdated one last. The draft, newer
        // than all of them, and every twin are not among them.
        let mut query = "limit=2".to_owned();
        for (index, (ids, end, more)) in [
            (&BUSY_IDS[..2], cursor(1), true),
            (&BUSY_IDS[2..4], cursor(3), true),
            (&BUSY_IDS[4..], cursor(4), false),
        ]
        .into_iter()
        .enumerate()
        {
            let page = page_of(&server, BUSY_AUTHOR, &query).await;
            assert_eq!(ids_of(&page), ids, "page {index}");
            assert_eq!(
                page["pageInfo"],
                json!({ "endCursor": end, "hasPreviousPage": more }),
                "page {index}"
            );
            query = format!("limit=2&before={}", encoded(&end));
        }
        // Below the last cursor nothing of the author is left, while other
        // authors have older posts.
        assert_eq!(page_of(&server, BUSY_AUTHOR, &query).await, empty_page());
        let others = public_get(&server, &format!("{LIST_ROUTE}?{query}")).await;
        assert_ne!(ids_of(&others.json()), [] as [i64; 0]);
        // A page that ends on the author's oldest post says so, too.
        let whole = page_of(&server, BUSY_AUTHOR, "limit=5").await;
        assert_eq!(ids_of(&whole), BUSY_IDS);
        assert_eq!(whole["pageInfo"]["hasPreviousPage"], false);
        assert_eq!(
            page_of(&server, BUSY_AUTHOR, "limit=4").await["pageInfo"]["hasPreviousPage"],
            true
        );
    })
    .await;
}

#[tokio::test]
async fn an_author_without_a_published_post_is_200_with_the_empty_page() {
    with_server(|server, ctx| async move {
        fixtures::load(
            &ctx.db,
            &[
                "Author without posts",
                "Trashed posts",
                "Draft with legacy token",
                "Same-day posts",
            ],
        )
        .await;
        for (id, what) in [
            (IDLE_AUTHOR, "no post"),
            (LEGACY_DRAFT_AUTHOR, "only a draft"),
            (TRASHED_POSTS_AUTHOR, "only posts in the trash"),
        ] {
            assert_eq!(page_of(&server, id, "").await, empty_page(), "{what}");
            // The author itself is public, whatever it wrote.
            assert_eq!(author(&server, id).await["id"], id, "{what}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_cursor_is_a_position_whosever_post_it_names_and_whatever_became_of_it() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Busy author and label", "Same-day posts"]).await;
        let [newest, same_day_high, same_day_low, older, backdated] = BUSY_IDS;
        // §5.2: a cursor names no row. Another author's post of the same day:
        // its id is lower than both of the author's, so they are above it.
        let [other, _, _] = SAME_DAY_IDS;
        assert!(other < same_day_low);
        let anothers = format!("{SAME_DAY_DATE}#{other}");
        assert_eq!(
            ids_below(&server, BUSY_AUTHOR, &anothers).await,
            [older, backdated]
        );
        // And it lists no post of that other author.
        assert_eq!(
            ids_below(
                &server,
                SAME_DAY_AUTHOR,
                &format!("{SAME_DAY_DATE}#{same_day_low}")
            )
            .await,
            [SAME_DAY_IDS[2], SAME_DAY_IDS[1], SAME_DAY_IDS[0]]
        );
        // The author's own post, hidden since in each way that a post can
        // leave the list.
        let own = format!("{SAME_DAY_DATE}#{same_day_high}");
        let below = [same_day_low, older, backdated];
        assert_eq!(ids_below(&server, BUSY_AUTHOR, &own).await, below);
        for change in [
            "published = false".to_owned(),
            "published = true, deleted_at = CURRENT_TIMESTAMP".to_owned(),
            format!("deleted_at = NULL, author_id = {SAME_DAY_AUTHOR}"),
        ] {
            write(
                &ctx,
                &format!("UPDATE posts SET {change} WHERE id = {same_day_high}"),
            )
            .await;
            assert_eq!(
                ids_below(&server, BUSY_AUTHOR, &own).await,
                below,
                "after {change}"
            );
            assert_eq!(
                ids_of(&page_of(&server, BUSY_AUTHOR, "").await),
                [newest, same_day_low, older, backdated],
                "after {change}"
            );
        }
        // Given to the other author, the post is in that author's list now.
        assert_eq!(
            ids_of(&page_of(&server, SAME_DAY_AUTHOR, "limit=1").await),
            [same_day_high]
        );
        // The draft of the author is a position as well, and never a post of
        // the list.
        assert_eq!(
            ids_below(
                &server,
                BUSY_AUTHOR,
                &format!("{BUSY_DRAFT_DATE}#{BUSY_DRAFT}")
            )
            .await,
            [newest, same_day_low, older, backdated]
        );
    })
    .await;
}

#[tokio::test]
async fn the_items_are_the_items_of_the_post_list_by_that_author() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Busy author and label"]).await;
        fixtures::load(&ctx.db, &OTHER_AUTHORS).await;
        // §7.4 and §7.1 answer the same `PostSummary`.
        // tests/requests/public_posts_list.rs checks each field, so here it is
        // enough that each author's items are the list's, in its order.
        let every = public_get(&server, &format!("{LIST_ROUTE}?limit=100")).await;
        let every: Value = every.json();
        for id in [BUSY_AUTHOR, GALLERY_AUTHOR, SAME_DAY_AUTHOR] {
            let expected: Vec<Value> = every["items"]
                .as_array()
                .expect("items")
                .iter()
                .filter(|item| item["author"]["id"] == id)
                .cloned()
                .collect();
            assert!(!expected.is_empty(), "{id}");
            let page = page_of(&server, id, "limit=100").await;
            assert_eq!(page["items"], json!(expected), "{id}");
        }
        // Among them posts with a label.
        let busy = page_of(&server, BUSY_AUTHOR, "limit=1").await;
        assert_eq!(busy["items"][0]["labels"][0]["id"], BUSY_LABEL);
    })
    .await;
}

#[tokio::test]
async fn the_limit_defaults_to_20_and_takes_1_to_100() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Same-day posts"]).await;
        // 101 more published posts of the author, one a day, older than the
        // fixture's three.
        write(
            &ctx,
            &format!(
                "INSERT INTO posts (id, title, color, index_image, author_id, date, published, \
                 preview_token) \
                 SELECT 900 + n, 'Tömeges ' || n, '{POST_COLOR}', '{INDEX_IMAGE}', \
                 {SAME_DAY_AUTHOR}, \
                 (DATE '2025-05-01' - n)::timestamp AT TIME ZONE 'Europe/Budapest', true, \
                 'BulkPost' || n \
                 FROM generate_series(1, 101) AS n"
            ),
        )
        .await;
        for (query, length) in [
            ("", 20),
            ("limit=1", 1),
            ("limit=100", 100),
            ("limit=007", 7),
        ] {
            let page = page_of(&server, SAME_DAY_AUTHOR, query).await;
            assert_eq!(ids_of(&page).len(), length, "{query}");
            assert_eq!(page["pageInfo"]["hasPreviousPage"], true, "{query}");
        }
    })
    .await;
}

/// Asserts that `response` is the `400` with `code` and `description` that
/// §8 writes for a refused parameter: never stored, without an `ETag`, with
/// the CORS header and a body that the operation of `route` declares.
pub(super) async fn assert_refused(
    server: &TestServer,
    response: &TestResponse,
    route: &str,
    (code, description): (&str, &str),
    context: &str,
) {
    assert_eq!(
        response.status_code(),
        StatusCode::BAD_REQUEST,
        "{context}: {}",
        response.text()
    );
    let body: Value = response.json();
    assert_eq!(
        body,
        json!({ "error": code, "description": description }),
        "{context}"
    );
    assert_eq!(
        header_text(response, &CACHE_CONTROL).as_deref(),
        Some("no-store"),
        "{context}"
    );
    assert_eq!(header_text(response, &ETAG), None, "{context}");
    assert_public_cors(response, context);
    let document = served_document(server).await;
    assert_matches_operation(&document, route, StatusCode::BAD_REQUEST, &body, context);
}

#[tokio::test]
async fn a_refused_parameter_is_its_400_the_id_first_then_limit_then_before() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Busy author and label"]).await;
        let id = ("invalid_id", "id must be a positive integer");
        let limit = (
            "invalid_limit",
            "limit must be an integer between 1 and 100",
        );
        // §2.5: anything but digits of the range, on both routes, whether an
        // author has a like id or not. `%FF` is not UTF-8, which axum refuses.
        for segment in [
            "0",
            "-221",
            "%2B221",
            "221%20",
            "221.0",
            "abc",
            "9007199254740992",
            "221%00",
            "%FF",
        ] {
            let path = author_path(segment);
            let response = public_get(&server, &path).await;
            assert_refused(&server, &response, ROUTE, id, &path).await;
            // The id is the first check of §8.
            let path = posts_path(segment, "before=x&limit=0");
            let response = public_get(&server, &path).await;
            assert_refused(&server, &response, POSTS_ROUTE, id, &path).await;
        }
        // The largest id is a missing author, not a refused id.
        assert_both_not_found(&server, 9_007_199_254_740_991, "the largest id").await;
        for (query, expected) in [
            ("limit=0", limit),
            ("limit=101", limit),
            ("limit=%2B5", limit),
            ("limit=", limit),
            ("before=x&limit=0", limit),
            (
                "before=2026-10-05",
                ("invalid_cursor", "Wrong cursor format"),
            ),
            (
                "before=2026-13-05%23221",
                ("invalid_cursor", "Wrong date format in cursor"),
            ),
            (
                "before=2026-10-05%230",
                ("invalid_cursor", "Invalid id in cursor"),
            ),
        ] {
            // A refused parameter is reported for an author that does not
            // exist, too: it is checked before the database is asked (§8).
            for id in [BUSY_AUTHOR, 999] {
                let path = posts_path(&id.to_string(), query);
                let response = public_get(&server, &path).await;
                assert_refused(&server, &response, POSTS_ROUTE, expected, &path).await;
            }
        }
        // DEC-8: no `featured`. A value that `/posts` acts on or refuses is
        // ignored here, like every other unknown parameter (§2.1).
        for query in ["limit=100&featured=true", "limit=100&featured=yes"] {
            let page = page_of(&server, BUSY_AUTHOR, query).await;
            assert_eq!(ids_of(&page), BUSY_IDS, "{query}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_picture_that_names_no_file_is_null_with_one_warning_for_the_author_and_its_posts() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Backdated post"]).await;
        // Direct SQL: the admin stores no such values.
        write(
            &ctx,
            &format!(
                "UPDATE authors SET image = 'titkos/../kep.png', description = '' \
                 WHERE id = {BACKDATED_AUTHOR}"
            ),
        )
        .await;
        let (log, guard) = Log::capture();
        let answered = author(&server, BACKDATED_AUTHOR).await;
        // The second answer and the author's posts meet the same row.
        author(&server, BACKDATED_AUTHOR).await;
        let page = page_of(&server, BACKDATED_AUTHOR, "").await;
        drop(guard);
        assert_eq!(answered["image"], Value::Null);
        assert_eq!(answered["description"], Value::Null, "§2.1");
        assert_eq!(page["items"][0]["author"]["image"], Value::Null);
        let warned: Vec<(String, Value)> = log
            .take()
            .into_iter()
            .filter(|(_, line)| line["level"] == "WARN")
            .collect();
        assert_eq!(warned.len(), 1, "{warned:?}");
        let (text, line) = &warned[0];
        assert_eq!(line["fields"]["table"], "authors", "{line}");
        assert_eq!(line["fields"]["id"], json!(BACKDATED_AUTHOR), "{line}");
        // No post is named in the author's own answer, and the stored value
        // is never repeated.
        assert_eq!(line["fields"].get("post_id"), None, "{line}");
        assert!(!text.contains("titkos"), "{text}");
    })
    .await;
}

#[tokio::test]
async fn a_missing_handle_is_a_500_on_both_paths_whether_the_author_exists_or_not() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Same-day posts", "Author without posts"]).await;
        // Each handle alone, the other one in place.
        let media = public_media(&ctx).expect("App::after_context stores it");
        let warnings = row_warnings(&ctx).expect("App::after_context stores it");
        for missing in ["the media handle", "the once-log"] {
            if missing == "the media handle" {
                assert!(ctx.shared_store.remove::<PublicMedia>().is_some());
            } else {
                assert!(ctx.shared_store.remove::<RowWarnings>().is_some());
            }
            // Also an author without posts and one who does not exist, whose
            // answers would need no handle: the handles are read before the
            // database is asked, so a wrong set-up shows on every request.
            for id in [SAME_DAY_AUTHOR, IDLE_AUTHOR, 999] {
                let id = id.to_string();
                for (route, path) in [
                    (ROUTE, author_path(&id)),
                    (POSTS_ROUTE, posts_path(&id, "")),
                ] {
                    let context = format!("GET {path} without {missing}");
                    assert_internal_error(&server, &path, route, &context).await;
                }
            }
            ctx.shared_store.insert(media.clone());
            ctx.shared_store.insert(warnings.clone());
        }
        // With both back, both answer again.
        assert_eq!(
            author(&server, SAME_DAY_AUTHOR).await["id"],
            SAME_DAY_AUTHOR
        );
        assert_eq!(
            ids_of(&page_of(&server, SAME_DAY_AUTHOR, "").await).len(),
            3
        );
    })
    .await;
}

#[tokio::test]
async fn a_database_failure_is_a_500_without_internal_details_on_both_paths() {
    with_server(|server, ctx| async move {
        // The app's pool stays closed until the test's end, which closes it
        // again.
        ctx.db.close_by_ref().await.expect("close the pool");
        let id = BUSY_AUTHOR.to_string();
        assert_internal_error(&server, &author_path(&id), ROUTE, "the author").await;
        assert_internal_error(&server, &posts_path(&id, ""), POSTS_ROUTE, "the posts").await;
        // §8: a refused parameter needs no database, so it stays a `400`.
        for path in [author_path("0"), posts_path(&id, "limit=0")] {
            let refused = public_get(&server, &path).await;
            assert_eq!(refused.status_code(), StatusCode::BAD_REQUEST, "{path}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_failure_after_the_author_was_found_is_a_500_too() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Same-day posts"]).await;
        // The author's own read answers; the read of the posts fails, which
        // must not turn into the empty page or the `404`.
        write(&ctx, "ALTER TABLE posts RENAME COLUMN color TO colour").await;
        let id = SAME_DAY_AUTHOR.to_string();
        assert_eq!(
            author(&server, SAME_DAY_AUTHOR).await["id"],
            SAME_DAY_AUTHOR
        );
        assert_internal_error(&server, &posts_path(&id, ""), POSTS_ROUTE, "the posts").await;
    })
    .await;
}

#[tokio::test]
async fn the_number_of_queries_does_not_depend_on_the_limit() {
    with_server(|_server, ctx| async move {
        fixtures::load(
            &ctx.db,
            &[
                "Busy author and label",
                "Same-day posts",
                "Author without posts",
            ],
        )
        .await;
        with_counted_server(&ctx, |server, statements| async move {
            let busy = BUSY_AUTHOR.to_string();
            // The author, by its id alone.
            let path = author_path(&busy);
            let sent = statements_of(&server, &statements, &path, StatusCode::OK).await;
            assert_eq!(sent.len(), 1, "{sent:#?}");
            assert!(sent[0].contains(r#"FROM "authors""#), "{sent:#?}");
            // The author, then the posts, their authors and their labels,
            // each in one query, for a page of 1 and for every post at once.
            for query in ["limit=1", "limit=100"] {
                let path = posts_path(&busy, query);
                let sent = statements_of(&server, &statements, &path, StatusCode::OK).await;
                assert_eq!(sent.len(), 4, "{path}: {sent:#?}");
                for (statement, table) in sent.iter().zip(["authors", "posts", "authors", "labels"])
                {
                    assert!(
                        statement.contains(&format!(r#"FROM "{table}""#)),
                        "{path}: {sent:#?}"
                    );
                }
            }
            // Without a post, the author and the posts alone; without an
            // author, only that is asked.
            let idle = posts_path(&IDLE_AUTHOR.to_string(), "");
            let sent = statements_of(&server, &statements, &idle, StatusCode::OK).await;
            assert_eq!(sent.len(), 2, "{sent:#?}");
            for path in [author_path("999"), posts_path("999", "")] {
                let sent = statements_of(&server, &statements, &path, StatusCode::NOT_FOUND).await;
                assert_eq!(sent.len(), 1, "{path}: {sent:#?}");
            }
            // A refused parameter reads nothing.
            for path in [author_path("0"), posts_path(&busy, "limit=0")] {
                let sent =
                    statements_of(&server, &statements, &path, StatusCode::BAD_REQUEST).await;
                assert_eq!(sent, Vec::<String>::new(), "{path}");
            }
        })
        .await;
    })
    .await;
}
