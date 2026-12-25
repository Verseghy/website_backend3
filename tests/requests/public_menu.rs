//! `GET /api/v1/menu`, the menu of the information pages (public-api.md §6.8,
//! §7.11; parity PUB-10), one test per rule.
//!
//! §7.11's tests: the order of the roots and of their children; `page_link`,
//! `internal_link` and `external_link` items render their fields; a
//! `page_link` to a hidden page and to a trashed page is omitted, with
//! everything under it (DEC-4b); a trashed root hides its children; the
//! answer has no third level. The menu of §17.2, with positions as the
//! import gives them, comes back in the order that the site serves today.
//!
//! Beyond those: a published page that no item links is not in the menu
//! (§17.1, `Unlinked page`); two siblings at one position go by their id; a
//! page's new slug or state is in the next answer, with a new `ETag` (ADR
//! 0016); an empty menu is `[]`. And rows that the admin refuses but a hand
//! could write: a third level and a link in a form that no save accepts are
//! left out and logged once, without their text, and a row that the table's
//! CHECKs refuse is a `500` whose log line names it. Such rows are written
//! with SQL, the last after its CHECK is dropped from the test's own database.
//!
//! Every `200` is checked against the schema that the served OpenAPI document
//! declares and for the headers of §16.2. The rules that every public route
//! shares (trailing slash, methods, unknown parameters, `304`, twins anywhere
//! in the answer) are the global suite's, `tests/requests/public_global.rs`,
//! whose route sample loads `Menu tree`. Every name is invented.

use axum::http::{
    StatusCode,
    header::{CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH, ORIGIN},
};
use axum_test::{TestResponse, TestServer};
use backend3::{controllers::v1::menu::ROUTE, domain::etag::weak_etag};
use serde_json::{Value, json};

use super::{admin_posts_write::write, request_log::Log};
use crate::support::{
    SITE_ORIGIN, assert_public_cors,
    fixtures::{
        self,
        menu_items::{
            HIDDEN_CHILD, INFORMATION, Item, JOURNAL, LINKS, LIVE_CHILD, OPEN_DAYS, ORPHAN, SCHOOL,
            SHOWN_CHILD, STAFF, TRASHED_CHILD, TRASHED_ROOT, Target,
        },
        pages::{
            HARD_CODED, HARD_CODED_SLUG, HIDDEN, HIDDEN_SLUG, UNLINKED_SLUG, VISIBLE, VISIBLE_SLUG,
        },
        twin_ids_in,
    },
    header_text,
    openapi_schema::{assert_matches_operation, served_document},
    public_get, with_server,
};

/// The fixtures of the menu tree, after those of the pages that it links.
const TREE: &[&str] = &["Visible page", "Hard-coded slug", "Menu tree"];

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

/// The menu, checked by [`assert_answer`].
async fn menu(server: &TestServer, context: &str) -> Value {
    let response = public_get(server, ROUTE).await;
    assert_answer(server, &response, context).await
}

/// Asserts the public `500` of the route: exactly Loco's fixed body, which
/// says nothing of what went wrong, in the form that the operation declares.
async fn assert_failure(server: &TestServer, context: &str) {
    let response = public_get(server, ROUTE).await;
    assert_eq!(
        response.status_code(),
        StatusCode::INTERNAL_SERVER_ERROR,
        "{context}"
    );
    let body: Value = response.json();
    // The whole body: the declared schema alone would let a description with
    // the reason through.
    assert_eq!(
        body,
        json!({"error": "internal_server_error", "description": "Internal Server Error"}),
        "{context}"
    );
    assert_eq!(
        header_text(&response, &CACHE_CONTROL).as_deref(),
        Some("no-store"),
        "{context}"
    );
    assert_public_cors(&response, context);
    let document = served_document(server).await;
    assert_matches_operation(
        &document,
        ROUTE,
        StatusCode::INTERNAL_SERVER_ERROR,
        &body,
        context,
    );
}

/// A fixture's item as §6.8 writes it: all six members, `slug` set exactly
/// for a `page_link` and `link` for the others.
///
/// - `item`: the item, whose page, if any, is the one of `Visible page` or
///   of `Hard-coded slug`.
/// - `children`: the items under it, written the same way.
fn listed(item: &Item, children: &[Value]) -> Value {
    let (kind, link, slug) = match item.target {
        Target::Page(VISIBLE) => ("page_link", None, Some(VISIBLE_SLUG)),
        Target::Page(HARD_CODED) => ("page_link", None, Some(HARD_CODED_SLUG)),
        Target::Page(HIDDEN) => ("page_link", None, Some(HIDDEN_SLUG)),
        Target::Page(other) => panic!("no slug is known of page {other}"),
        Target::Internal(link) => ("internal_link", Some(link), None),
        Target::External(link) => ("external_link", Some(link), None),
    };
    json!({
        "id": item.id,
        "name": item.name,
        "type": kind,
        "link": link,
        "slug": slug,
        "children": children,
    })
}

/// The whole `Menu tree`, in the order of its positions.
fn whole_tree() -> Value {
    json!([
        listed(&SCHOOL, &[listed(&STAFF, &[]), listed(&OPEN_DAYS, &[])]),
        listed(&INFORMATION, &[listed(&JOURNAL, &[])]),
    ])
}

/// The ids of an answer: each root with its children.
fn ids(answer: &Value) -> Vec<(i64, Vec<i64>)> {
    let id = |item: &Value| item["id"].as_i64().expect("an id");
    let list = |value: &Value| value.as_array().expect("an array").clone();
    list(answer)
        .iter()
        .map(|root| (id(root), list(&root["children"]).iter().map(id).collect()))
        .collect()
}

/// The warnings and errors among the lines that `log` took.
fn complaints(log: &Log) -> Vec<(String, Value)> {
    log.take()
        .into_iter()
        .filter(|(_, line)| line["level"] == "WARN" || line["level"] == "ERROR")
        .collect()
}

#[tokio::test]
async fn the_menu_answers_every_field_of_every_kind_by_position() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, TREE).await;
        // A published page that no item links is served by its slug but is
        // not in the menu (§17.1, `Unlinked page`; ADR 0019 §2, shape 16).
        fixtures::load(&ctx.db, &["Unlinked page"]).await;
        // Neither the roots nor the items under them are in id order, and
        // every item has a twin in the trash at its own place.
        let answer = menu(&server, "the tree").await;
        assert_eq!(answer, whole_tree());
        assert!(!answer.to_string().contains(UNLINKED_SLUG), "{answer}");
    })
    .await;
}

#[tokio::test]
async fn an_item_that_is_not_shown_is_left_out_with_everything_under_it() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Visible page", "Hidden page", "Menu edge cases"]).await;
        let (log, guard) = Log::capture();
        // Gone: the child in the trash, the `page_link` to the hidden page,
        // and the root in the trash with the live item under it.
        assert_eq!(
            menu(&server, "the edge cases").await,
            json!([listed(
                &LINKS,
                &[listed(&LIVE_CHILD, &[]), listed(&SHOWN_CHILD, &[])]
            )])
        );
        // What an editor hides is no fault to report.
        assert_eq!(complaints(&log), []);
        drop(guard);

        // Each case is hidden for its own reason alone: without it, the item
        // is shown at its place.
        write(
            &ctx,
            &format!(
                "UPDATE pages SET published = true WHERE id = {HIDDEN}; \
                 UPDATE menu_items SET deleted_at = NULL WHERE id IN ({}, {})",
                TRASHED_CHILD.id, TRASHED_ROOT.id
            ),
        )
        .await;
        assert_eq!(
            menu(&server, "nothing hidden").await,
            json!([
                listed(
                    &LINKS,
                    &[
                        listed(&LIVE_CHILD, &[]),
                        listed(&TRASHED_CHILD, &[]),
                        listed(&HIDDEN_CHILD, &[]),
                        listed(&SHOWN_CHILD, &[])
                    ]
                ),
                listed(&TRASHED_ROOT, &[listed(&ORPHAN, &[])]),
            ])
        );
    })
    .await;
}

#[tokio::test]
async fn a_page_link_follows_its_page_on_the_next_request_with_a_new_etag() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, TREE).await;
        let before = public_get(&server, ROUTE).await;
        assert_eq!(
            assert_answer(&server, &before, "the tree").await,
            whole_tree()
        );
        let old_tag = header_text(&before, &ETAG).expect("a tag");

        // The page of `INFORMATION` and of `OPEN_DAYS`, hidden or in the
        // trash, takes the root with the external link under it, and the
        // child from the other root (DEC-4b).
        for (hide, show) in [
            ("published = false", "published = true"),
            ("deleted_at = CURRENT_TIMESTAMP", "deleted_at = NULL"),
        ] {
            let set = |change: &str| format!("UPDATE pages SET {change} WHERE id = {VISIBLE}");
            write(&ctx, &set(hide)).await;
            assert_eq!(
                menu(&server, hide).await,
                json!([listed(&SCHOOL, &[listed(&STAFF, &[])])])
            );
            write(&ctx, &set(show)).await;
            assert_eq!(menu(&server, show).await, whole_tree());
        }

        // A new slug is the menu's too, in both items that link the page.
        write(
            &ctx,
            &format!("UPDATE pages SET slug = 'nyilt-het' WHERE id = {VISIBLE}"),
        )
        .await;
        let stale = server
            .get(ROUTE)
            .add_header(ORIGIN, SITE_ORIGIN)
            .add_header(IF_NONE_MATCH, old_tag.as_str())
            .await;
        let after = assert_answer(&server, &stale, "the new slug").await;
        assert_eq!(after[1]["slug"], "nyilt-het");
        assert_eq!(after[0]["children"][1]["slug"], "nyilt-het");
        let new_tag = header_text(&stale, &ETAG).expect("a tag");
        assert_ne!(new_tag, old_tag);
        let fresh = server
            .get(ROUTE)
            .add_header(ORIGIN, SITE_ORIGIN)
            .add_header(IF_NONE_MATCH, new_tag.as_str())
            .await;
        assert_eq!(fresh.status_code(), StatusCode::NOT_MODIFIED);
    })
    .await;
}

#[tokio::test]
async fn the_imported_menu_answers_in_the_order_of_section_17_2() {
    with_server(|server, ctx| async move {
        // The two roots of ADR 0018 §3.6 with the items under them, by their
        // legacy ids, in the order that the site serves today: the five
        // without a legacy position, 25 under the first and 26, 30, 29 and 31
        // under the second, come first. The import numbers each list from 0
        // in this order.
        let order: [(i64, &[i64]); 2] = [
            (7, &[25, 8, 14, 13, 12, 11, 10, 9]),
            (15, &[26, 30, 29, 31, 17, 23, 22, 21, 20, 19, 24, 18, 16]),
        ];
        let mut rows = Vec::new();
        for (index, (root, children)) in order.into_iter().enumerate() {
            rows.push((root, "NULL".to_owned(), index));
            rows.extend(
                children
                    .iter()
                    .enumerate()
                    .map(|(position, child)| (*child, root.to_string(), position)),
            );
        }
        assert_eq!(rows.len(), 23);
        // Written by id, so that neither the order of the rows in the table
        // nor the ids give the answer.
        rows.sort_unstable();
        let values: Vec<String> = rows
            .iter()
            .map(|(id, parent, position)| {
                format!("({id}, 'Menüpont {id}', 'internal_link', '/m/{id}', {parent}, {position})")
            })
            .collect();
        write(
            &ctx,
            &format!(
                "INSERT INTO menu_items (id, name, kind, link, parent_id, position) VALUES {}",
                values.join(", ")
            ),
        )
        .await;
        assert_eq!(
            ids(&menu(&server, "the imported menu").await),
            order.map(|(root, children)| (root, children.to_vec()))
        );
    })
    .await;
}

#[tokio::test]
async fn siblings_at_one_position_go_by_their_id() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, TREE).await;
        // The index of the live siblings keeps this out of the table, so the
        // test's own database loses it first.
        write(
            &ctx,
            "DROP INDEX menu_items_live_sibling_position; UPDATE menu_items SET position = 0",
        )
        .await;
        assert_eq!(
            ids(&menu(&server, "one position").await),
            [
                (INFORMATION.id, vec![JOURNAL.id]),
                (SCHOOL.id, vec![OPEN_DAYS.id, STAFF.id]),
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn an_empty_menu_is_an_empty_array_and_no_404() {
    with_server(|server, ctx| async move {
        assert_eq!(menu(&server, "no menu items").await, json!([]));
        ctx.db.close_by_ref().await.expect("close the pool");
        assert_failure(&server, "no database").await;
    })
    .await;
}

#[tokio::test]
async fn a_row_that_no_save_would_store_is_left_out_and_logged_once_without_its_text() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, TREE).await;
        // No constraint of the table looks at a link's form or at the depth,
        // so SQL can write these: two links that a browser would run as
        // code, the first at the top level with an item under it, and an
        // item on a third level.
        write(
            &ctx,
            &format!(
                "INSERT INTO menu_items (id, name, kind, link, parent_id, position) VALUES \
                 (301, 'Rossz', 'external_link', 'javascript:alert(1)', NULL, 5), \
                 (302, 'Alatta', 'internal_link', '/a', 301, 0), \
                 (303, 'Rossz', 'internal_link', 'javascript:alert(1)', {school}, 5), \
                 (304, 'Mély', 'internal_link', '/b', {staff}, 0)",
                school = SCHOOL.id,
                staff = STAFF.id
            ),
        )
        .await;
        let (log, guard) = Log::capture();
        for _ in 0..2 {
            let response = public_get(&server, ROUTE).await;
            let answer = assert_answer(&server, &response, "wrong rows").await;
            // The rest of the menu is whole, and STAFF still has `[]`.
            assert_eq!(answer, whole_tree());
            assert!(!response.text().contains("javascript"));
        }
        drop(guard);
        let logged = complaints(&log);
        let mut named: Vec<(i64, &str)> = logged
            .iter()
            .map(|(text, line)| {
                assert_eq!(line["level"], "WARN", "{text}");
                assert_eq!(line["fields"]["table"], "menu_items", "{text}");
                assert!(!text.contains("javascript"), "{text}");
                (
                    line["fields"]["id"].as_i64().expect(text),
                    line["fields"]["reason"].as_str().expect(text),
                )
            })
            .collect();
        named.sort_unstable();
        assert_eq!(
            named,
            [
                (301, "unusable_link"),
                (303, "unusable_link"),
                (304, "too_deep")
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn a_row_that_the_checks_refuse_is_a_500_that_names_it_in_the_log() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, TREE).await;
        for (check, change, reported) in [
            (
                "menu_items_kind_known",
                "kind = 'mail_link'",
                "has the kind",
            ),
            (
                "menu_items_other_kinds_have_link",
                "kind = 'internal_link', link = NULL",
                "is a link without a link",
            ),
        ] {
            write(
                &ctx,
                &format!(
                    "ALTER TABLE menu_items DROP CONSTRAINT {check}; \
                     UPDATE menu_items SET {change} WHERE id = {}",
                    STAFF.id
                ),
            )
            .await;
            let (log, guard) = Log::capture();
            assert_failure(&server, check).await;
            drop(guard);
            let logged = complaints(&log);
            let named = format!("menu item {} {reported}", STAFF.id);
            assert!(
                logged.iter().any(|(text, line)| line["level"] == "ERROR"
                    && text.contains(&named)
                    && text.contains(check)),
                "{check}: {logged:?}"
            );
        }
    })
    .await;
}
