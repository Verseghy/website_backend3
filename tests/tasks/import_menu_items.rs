//! The Információk menü, as the `import_mysql` task imports it
//! (data-migration.md §6.11, §8.1 D9, §10 V9; ADR 0018 §3.6; parity MENU-02,
//! MENU-03), run as Loco runs the task from synthetic legacy rows into the
//! test's own database.
//!
//! - A dry run and `apply` over a menu whose table does not store its rows in
//!   the order of the ids: the positions, the other columns, the revisions, the
//!   activity entry, the report, and D9 on the sign-off sheet.
//! - What editors and visitors then see: the menu through the tree route of
//!   the admin, and the page of a `page_link` in the public API.
//! - D9's entries: another order than the source's, no entry, an entry for
//!   another list of items, for a level that has every place now, and for a
//!   parent that is not there.
//! - Every rule about the shape of the menu, which stops both modes before the
//!   first table.
//! - An item that points at nothing (a missing parent, a missing page, a page
//!   beside a link; ADR 0139): a dry run lists it with the items under it and
//!   every other fault of the night, goes on and fails at its end, and `apply`
//!   stops before the first table and names every one. The order of the others,
//!   D9, D10 and the sign-off sheet without it.
//! - A kind, a name and a link that a save refuses, each with its row alone and
//!   the items under it, and an entry that hides a page of the menu.
//! - V9 over a stored menu whose items stand in another order.
//!
//! Every name, slug and path is invented.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    num::NonZeroU32,
};

use axum::http::{Method, StatusCode};
use backend3::{
    domain::{
        authz::Permission,
        import_mysql::{
            defects::{DefectDetector, DefectsPart},
            menu_items::{
                EXTERNAL_LINK_FORM, INTERNAL_LINK_FORM, KIND_CHECK, LINK_CHECK, LegacyMenuItem,
                Menu, MenuPart, PAGE_CHECK, PAGE_KEY, PARENT_KEY, Unpositioned,
            },
            options::Mode,
            resolutions::ResolutionFile,
            signoff,
            tables::CheckOutcome,
        },
        menu::MenuItemRevision,
    },
    models::{activity_log, menu_items, revisions},
    tasks::import_mysql::menu_items::check_order,
};
use chrono::{DateTime, Utc};
use loco_rs::app::AppContext;
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder};
use serde_json::{Value, json};

use super::{
    import_mysql::{Paths, Run, run_reported, start, with_source},
    import_post_bodies::assert_nothing_written,
    legacy_rows::with_legacy_rows,
};
use crate::support::{
    admin_probe::account_with,
    public_get,
    trash::{call, post_json},
    with_app, with_app_at, with_server,
};

/// The run's `snapshot_at` ([`Paths::arguments`]).
const SNAPSHOT_AT: &str = "2026-10-23T17:01:02Z";

/// The entries that sign the order in which [`legacy_rows`] is stored.
const SIGNED: &str = "[[menu_unpositioned]]\nparent_id = \"none\"\nexpect_null_lft = [25]\n\
                      served_order = [25]\n\
                      [[menu_unpositioned]]\nparent_id = 20\nexpect_null_lft = [31, 35, 37]\n\
                      served_order = [35, 37, 31]\n";

/// The SQL of the pages `(id, slug)`, titled `Oldal <id>`.
fn pages_sql(pages: &[(u32, &str)]) -> String {
    let rows: Vec<String> = pages
        .iter()
        .map(|(id, slug)| {
            format!(
                "INSERT INTO pages (id, template, name, title, slug, content, extras, created_at, \
                 updated_at) VALUES ({id}, 'page', 'Oldal {id}', 'Oldal {id}', '{slug}', \
                 '<p>Szöveg</p>', '{{\"meta_title\": null, \"meta_keywords\": null, \
                 \"meta_description\": null}}', '2020-01-08 09:00:00', '2020-01-08 09:00:00'); "
            )
        })
        .collect();
    rows.concat()
}

/// The SQL of a menu item, whose times are the ones of [`times`]:
/// `target` holds its `type`, `link` and `page_id` and `place` its
/// `parent_id` and `lft`, as SQL.
fn item_sql(id: u32, target: &str, place: &str) -> String {
    format!(
        "INSERT INTO menu_items (id, name, type, link, page_id, parent_id, lft, rgt, depth, \
         created_at, updated_at) VALUES ({id}, 'Pont {id}', {target}, {place}, 99, 1, \
         '2019-02-03 04:05:{second:02}', '2021-03-28 01:30:{second:02}'); ",
        second = id % 60
    )
}

/// The instants of an item's times. The second one is a UTC wall time that a
/// Budapest clock skips.
fn times(id: i64) -> [DateTime<Utc>; 2] {
    let second = id % 60;
    [
        format!("2019-02-03T04:05:{second:02}Z"),
        format!("2021-03-28T01:30:{second:02}Z"),
    ]
    .map(|time| time.parse().expect("RFC 3339"))
}

/// The pages 3 and 5, and a menu of two groups and a single link.
///
/// The table stores the rows in the order of the inserts, as it stores those of
/// a dump: 35, 20, 37, 12, 10, 15, 31, 25, 13, 14 and 11, no order of the ids,
/// and children before their parents. The items 25 on the top level and 31, 35
/// and 37 under 20 have no `lft`, and 12, 13 and 15 under 20 have one: the
/// section that public-api.md §17.2 asks for (D9).
fn legacy_rows() -> String {
    pages_sql(&[(3, "rendek"), (5, "bemutato")])
        + &item_sql(35, "'internal_link', '/35', NULL", "20, NULL")
        + &item_sql(20, "'page_link', NULL, 5", "NULL, 6")
        + &item_sql(37, "'page_link', NULL, 3", "20, NULL")
        + &item_sql(
            12,
            "'external_link', 'https://example.org/proba', NULL",
            "20, 9",
        )
        // A page that is not there, left by the old edit form.
        + &item_sql(10, "'internal_link', '/csoport', 1", "NULL, 2")
        + &item_sql(15, "'internal_link', '/tizenot', NULL", "20, 8")
        + "INSERT INTO menu_items (id, name, type, link, parent_id) VALUES \
           (31, ' Pont &amp; 31 ', 'internal_link', '/harmincegy', 20); "
        + &item_sql(25, "'internal_link', '/maganyos', NULL", "NULL, NULL")
        + &item_sql(13, "'internal_link', '/tizenharom', 3", "20, 7")
        + &item_sql(14, "'internal_link', '/tizennegy', NULL", "10, 3")
        + &item_sql(11, "'internal_link', '/tizenegy', NULL", "10, 5")
        + "ALTER TABLE menu_items AUTO_INCREMENT = 120;"
}

/// Every item of [`legacy_rows`] in the order that the live site serves: the
/// top level, then each group, with its parent and its position.
const SERVED: [(i64, Option<i64>, i32); 11] = [
    (25, None, 0),
    (10, None, 1),
    (20, None, 2),
    (14, Some(10), 0),
    (11, Some(10), 1),
    (35, Some(20), 0),
    (37, Some(20), 1),
    (31, Some(20), 2),
    (13, Some(20), 3),
    (15, Some(20), 4),
    (12, Some(20), 5),
];

/// What item `id` of [`legacy_rows`] is once imported.
fn expected_state(id: i64) -> MenuItemRevision {
    let page = |page_id| ("page_link", Some(page_id), None);
    let link = |link| ("internal_link", None, Some(link));
    let (kind, page_id, link) = match id {
        20 => page(5),
        37 => page(3),
        12 => ("external_link", None, Some("https://example.org/proba")),
        10 => link("/csoport"),
        31 => link("/harmincegy"),
        25 => link("/maganyos"),
        13 => link("/tizenharom"),
        14 => link("/tizennegy"),
        15 => link("/tizenot"),
        11 => link("/tizenegy"),
        35 => link("/35"),
        _ => panic!("no item {id}"),
    };
    MenuItemRevision {
        name: match id {
            31 => " Pont &amp; 31 ".to_owned(),
            _ => format!("Pont {id}"),
        },
        kind: kind.to_owned(),
        page_id,
        link: link.map(ToOwned::to_owned),
    }
}

/// Runs the task in `mode` over the source `url` with `resolutions` as the
/// resolution file.
async fn import(ctx: &AppContext, url: &str, mode: &str, resolutions: &str) -> Run {
    let paths = Paths::new();
    fs::write(paths.resolutions(), format!("version = 1\n{resolutions}")).expect("resolutions");
    run_reported(&with_source(ctx, url), mode, &paths).await
}

/// The D9 records of a run, each as its subject, its outcome and its paths.
fn d9_records(run: &Run) -> Vec<(Value, Value, Value)> {
    run.summary["defects"]["records"]
        .as_array()
        .expect("a list")
        .iter()
        .filter(|record| record["defect"] == "D9")
        .map(|record| {
            (
                record["subject"].clone(),
                record["outcome"].clone(),
                record["paths"].clone(),
            )
        })
        .collect()
}

/// Asserts what the report and the sheet of [`legacy_rows`] with [`SIGNED`]
/// say.
fn assert_report(run: &Run) {
    assert_eq!(
        run.table_without_digests("menu_items"),
        json!({
            "table": "menu_items", "source_table": "menu_items", "source_rows": 11, "rows": 11,
            "dropped": [], "dropped_rows": 0, "merged": [], "refused": [], "exempted": [],
            "next_id": 120,
            "checks": {
                "V1": "passed", "V2": "passed", "V3": "passed", "V4": "passed", "V11": "passed",
            },
            "files": null,
        })
    );
    assert_eq!(
        run.summary["menu"],
        json!({
            "unpositioned": [
                { "id": 25, "parent_id": null, "position": 0 },
                { "id": 35, "parent_id": 20, "position": 0 },
                { "id": 37, "parent_id": 20, "position": 1 },
                { "id": 31, "parent_id": 20, "position": 2 },
            ],
            "cleared_page_ids": [10, 13],
            "null_timestamps": 2,
            "v9": "passed",
        })
    );
    assert_eq!(
        d9_records(run),
        [
            (json!("menu root level"), json!("covered"), json!([])),
            (
                json!("menu parent 20"),
                json!("covered"),
                json!(["/information/rendek"])
            ),
        ]
    );
    let section = format!(
        "\n## D9: Menüpontok sorrendi hely nélkül\n\n{}\n\n",
        signoff::UNPOSITIONED_ITEMS_TEXT
    );
    for line in [
        section.as_str(),
        "\n| 25 | - | 25 |\n",
        "\n| 35, 37, 31 | /information/rendek | 35, 37, 31 |\n",
    ] {
        assert!(run.sheet.contains(line), "{line} in {}", run.sheet);
    }
    assert!(
        run.markdown
            .contains("\n| Item | Parent | Position |\n|---|---|---|\n| 25 | top level | 0 |\n"),
        "{}",
        run.markdown
    );
    // No name and no link in a report.
    for text in [&run.summary.to_string(), &run.markdown, &run.sheet] {
        for private in ["Pont", "/csoport", "harmincegy", "example.org"] {
            assert!(!text.contains(private), "{private} in {text}");
        }
    }
}

/// data-migration.md §6.11, §5.4, §10: the dry run passes and writes nothing;
/// `apply` reports the same and stores every item at the place that the live
/// site gives it, with its times and its `import` revision.
#[tokio::test]
async fn apply_imports_the_menu_in_the_order_that_the_source_stores() {
    with_legacy_rows(&legacy_rows(), |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let dry_run = import(&ctx, &url, "dry-run", SIGNED).await;
            assert_eq!(dry_run.error, None);
            assert_report(&dry_run);
            assert_nothing_written(&ctx, "the dry run").await;

            let run = import(&ctx, &url, "apply", SIGNED).await;
            assert_eq!(run.error, None);
            assert_report(&run);
            for part in ["tables", "defects", "menu"] {
                assert_eq!(run.summary[part], dry_run.summary[part], "{part}");
            }
            assert_eq!(run.sheet, dry_run.sheet);

            let stored: BTreeMap<i64, menu_items::Model> = menu_items::Entity::find()
                .all(&ctx.db)
                .await
                .expect("the menu")
                .into_iter()
                .map(|item| (item.id, item))
                .collect();
            assert_eq!(stored.len(), SERVED.len());
            let snapshot_at: DateTime<Utc> = SNAPSHOT_AT.parse().expect("RFC 3339");
            for (id, parent, position) in SERVED {
                let item = &stored[&id];
                assert_eq!((item.parent_id, item.position), (parent, position), "{id}");
                assert_eq!(item.revision_snapshot(), expected_state(id), "{id}");
                // Item 31 has no time in the source (§5.2).
                let instants = if id == 31 {
                    [snapshot_at; 2]
                } else {
                    times(id)
                };
                assert_eq!(
                    [item.created_at.to_utc(), item.updated_at.to_utc()],
                    instants,
                    "{id}"
                );
                assert_eq!((item.created_by, item.updated_by), (None, None));
                assert_eq!((item.deleted_at, item.deleted_by), (None, None));

                let history = revisions::Model::for_record(&ctx.db, "menu_items", id)
                    .await
                    .expect("revisions");
                let history: Vec<(i32, &str, MenuItemRevision)> = history
                    .iter()
                    .map(|revision| {
                        (
                            revision.revision_no,
                            revision.reason.as_str(),
                            revision.read_snapshot().expect("a menu item snapshot"),
                        )
                    })
                    .collect();
                assert_eq!(history, [(1, "import", expected_state(id))], "{id}");
            }

            let entries = activity_log::Entity::find()
                .filter(activity_log::Column::EntityType.eq("menu_items"))
                .order_by_asc(activity_log::Column::Id)
                .all(&ctx.db)
                .await
                .expect("entries");
            assert_eq!(entries.len(), 1, "one entry per table");
            assert_eq!(entries[0].entity_id, None);
            let details = entries[0].details.as_ref().expect("details");
            assert_eq!(
                (
                    &details["source_table"],
                    &details["rows"],
                    &details["resolved"]
                ),
                (
                    &json!("menu_items"),
                    &json!(11),
                    &json!({ "D9": [25, 31, 35, 37] })
                )
            );
        })
        .await;
    })
    .await;
}

/// Parity MENU-02, ADR 0018 §3.4, §3.5: the admin's tree route answers the
/// imported menu in the served order, each `page_link` with its page, which a
/// visitor reads at the slug that the menu links; and a new item goes to the
/// end of its level, after the imported ones, under an id that MySQL never
/// issued.
#[tokio::test]
async fn the_imported_menu_reads_well_in_the_admin_and_its_pages_in_the_public_api() {
    with_legacy_rows(&legacy_rows(), |url| async move {
        // The system clock: Loco's JWT reads it (recipe 7).
        with_server(|server, ctx| async move {
            let run = import(&ctx, &url, "apply", SIGNED).await;
            assert_eq!(run.error, None);
            let editor = account_with(
                &ctx,
                "menu@example.test",
                &[],
                &[Permission::EditMenu],
                |_| {},
            )
            .await;
            let path = "/api/admin/menu-items/tree";
            let response = call(&server, &ctx, Method::GET, path, Some(&editor)).await;
            assert_eq!(response.status_code(), StatusCode::OK);
            let tree: Value = response.json();
            assert_eq!(tree["total"], SERVED.len());
            let items = tree["data"].as_array().expect("a list");
            let mut found = Vec::new();
            for item in items {
                let id = item["id"].as_i64().expect("an id");
                let state = expected_state(id);
                assert_eq!(
                    (
                        &item["name"],
                        &item["kind"],
                        &item["link"],
                        &item["page_id"],
                        &item["page_hidden"]
                    ),
                    (
                        &json!(state.name),
                        &json!(state.kind),
                        &json!(state.link),
                        &json!(state.page_id),
                        &json!(false)
                    ),
                    "{id}"
                );
                let page_title = state.page_id.map(|page| format!("Oldal {page}"));
                assert_eq!(item["page_title"], json!(page_title), "{id}");
                let position = item["position"].as_i64().expect("a position");
                found.push((
                    id,
                    item["parent_id"].as_i64(),
                    i32::try_from(position).expect("small"),
                ));
            }
            assert_eq!(found, SERVED);

            for slug in ["rendek", "bemutato"] {
                let response = public_get(&server, &format!("/api/v1/pages/{slug}")).await;
                assert_eq!(response.status_code(), StatusCode::OK, "{slug}");
            }

            // 20 has six items, at 0 to 5, and the table's AUTO_INCREMENT was
            // 120.
            let body = json!({
                "name": "Új pont", "kind": "internal_link", "page_id": null, "link": "/uj",
                "parent_id": 20,
            });
            let response = post_json(&server, &ctx, "/api/admin/menu-items", &editor, &body).await;
            assert_eq!(response.status_code(), StatusCode::CREATED);
            let created: Value = response.json();
            assert_eq!(
                (&created["id"], &created["parent_id"], &created["position"]),
                (&json!(120), &json!(20), &json!(6))
            );
        })
        .await;
    })
    .await;
}

/// data-migration.md §8.1, §6.11: every level with an item without a place
/// needs an entry with exactly the source's items in the source's order.
/// `apply` stops at the first that does not hold, before an item is written;
/// a dry run lists it, imports the source's order and fails at its end.
#[tokio::test]
async fn d9_stops_apply_unless_the_entries_hold_the_source_s_order() {
    let top = "[[menu_unpositioned]]\nparent_id = \"none\"\nexpect_null_lft = [25]\n\
               served_order = [25]\n";
    let under = |parent: u32, order: &str| {
        format!(
            "[[menu_unpositioned]]\nparent_id = {parent}\nexpect_null_lft = [{order}]\n\
             served_order = [{order}]\n"
        )
    };
    let cases = [
        (
            top.to_owned() + &under(20, "37, 31, 35"),
            "menu parent 20",
            "changed",
            "served_order is [37, 31, 35], but the source returns these items in the order [35, \
             37, 31]",
        ),
        (
            under(20, "35, 37, 31"),
            "menu root level",
            "uncovered",
            "is not covered by the resolution file (its source value is [25])",
        ),
        // 13 has a place, and 31 is not listed.
        (
            top.to_owned() + &under(20, "35, 37, 13"),
            "menu parent 20",
            "changed",
            "expect_null_lft is [13, 35, 37], but the items without a position are [31, 35, 37]",
        ),
        // An item that is not there.
        (
            top.to_owned() + &under(20, "35, 37, 31, 77"),
            "menu parent 20",
            "changed",
            "expect_null_lft is [31, 35, 37, 77], but the items without a position are [31, 35, \
             37]",
        ),
        // Every item under 10 has a place.
        (
            SIGNED.to_owned() + &under(10, "14"),
            "menu parent 10",
            "stale",
            "expect_null_lft is [14], and the source has no item without a position there",
        ),
        // No item 77.
        (
            SIGNED.to_owned() + &under(77, "78"),
            "menu parent 77",
            "stale",
            "expect_null_lft is [78], and the source has no such parent",
        ),
    ];
    with_legacy_rows(&legacy_rows(), |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            for (entries, subject, outcome, problem) in &cases {
                let run = import(&ctx, &url, "dry-run", entries).await;
                let message = run.error.clone().expect("the dry run fails at its end");
                assert!(message.contains(&format!("D9 {subject}")), "{message}");
                assert!(message.contains(problem), "{message}");
                assert!(
                    d9_records(&run)
                        .iter()
                        .any(|(found, ended, _)| found == subject && ended == outcome),
                    "{:?}",
                    d9_records(&run)
                );
                // The dry run went on with the source's order.
                assert_eq!(run.table("menu_items")["rows"], 11, "{subject}");
                assert_eq!(run.summary["menu"]["v9"], "passed", "{subject}");
                assert_nothing_written(&ctx, "the dry run").await;

                let run = import(&ctx, &url, "apply", entries).await;
                let message = run.error.clone().expect("apply stops");
                assert!(
                    message.starts_with(&format!("refusing to import: D9 {subject}")),
                    "{message}"
                );
                assert!(message.contains(problem), "{message}");
                assert_eq!(run.table("menu_items"), Value::Null, "{subject}");
                // The report still lists the items with their places.
                assert_eq!(run.summary["menu"]["v9"], "not_run", "{subject}");
                assert_eq!(
                    run.summary["menu"]["unpositioned"].as_array().map(Vec::len),
                    Some(4)
                );
                assert_nothing_written(&ctx, "apply").await;
            }
        })
        .await;
    })
    .await;
}

/// How the message begins of a run that a check of the whole menu stops.
const REFUSED_MENU: &str = "refusing to import: `menu_items` holds rows that the menu cannot take \
                            (data-migration.md §6.11, §4.2). The editors fix the items in the \
                            current admin before the final dump, or the importer gets a rule for \
                            them. Never edit the legacy database (ADR 0017 §4):";

/// data-migration.md §4.2, §6.11, ADR 0018 §3.6: a row that breaks a rule
/// about the shape of the menu stops both modes before the first table of the
/// run, with the table, the rule and the ids of every such row, and never a
/// value. An item that points at nothing breaks a rule of `apply` alone (ADR
/// 0139), so the message of the dry run does not name it.
#[tokio::test]
async fn a_row_that_breaks_a_rule_of_the_menu_stops_both_modes_before_the_first_table() {
    let internal = "'internal_link', '/titkos', NULL";
    let rows = [
        item_sql(1, internal, "NULL, 1"),
        item_sql(2, internal, "1, 2"),
        // A third level.
        item_sql(3, internal, "2, 3"),
        // Itself as its parent, and a cycle.
        item_sql(7, internal, "7, 13"),
        item_sql(8, internal, "9, 14"),
        item_sql(9, internal, "8, 15"),
        // A parent that is not there, a page that is not there, none, and a link
        // beside the page.
        item_sql(6, internal, "77, 12"),
        item_sql(10, "'page_link', NULL, 88", "NULL, 16"),
        item_sql(11, "'page_link', NULL, NULL", "NULL, 17"),
        item_sql(12, "'page_link', '/titkos', 3", "NULL, 18"),
        // Two siblings at one place.
        item_sql(17, internal, "NULL, 23"),
        item_sql(18, internal, "NULL, 23"),
        // In the trash.
        "INSERT INTO menu_items (id, name, type, link, lft, deleted_at) VALUES (19, 'Pont 19', \
         'internal_link', '/titkos', 24, '2023-06-01 08:00:00'); "
            .to_owned(),
    ]
    .concat();
    let sql = pages_sql(&[(3, "rendek")]) + &rows;
    with_legacy_rows(&sql, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            for mode in ["dry-run", "apply"] {
                let run = import(&ctx, &url, mode, "").await;
                let of_apply = "\n\
                     - `parent_id` names no menu item (FOREIGN KEY menu_items_parent_id_fkey): \
                     `menu_items` id 6\n\
                     - a `page_link` whose `page_id` names no page (FOREIGN KEY \
                     menu_items_page_id_fkey): `menu_items` id 10\n\
                     - a `page_link` without a `page_id` (CHECK menu_items_page_link_has_page): \
                     `menu_items` id 11\n\
                     - a `page_link` with a `link` (CHECK menu_items_other_kinds_have_link): \
                     `menu_items` id 12";
                assert_eq!(
                    run.error.clone().expect(mode),
                    format!(
                        "{REFUSED_MENU}\n\
                         - `deleted_at` is not NULL: `menu_items` id 19\n\
                         - the item is its own parent or stands under itself: `menu_items` id 7, \
                         8, 9\n\
                         - the item is on a level below the 2 that the menu has: `menu_items` id \
                         3\n\
                         - `lft` is also the `lft` of another item under the same parent, so the \
                         order of the two is not known: `menu_items` id 17, 18{}",
                        if mode == "apply" { of_apply } else { "" }
                    ),
                    "{mode}"
                );
                assert_eq!(run.summary["tables"], json!([]), "{mode}");
                assert_eq!(run.summary["menu"], Value::Null, "{mode}");
                for text in [&run.summary.to_string(), &run.markdown, &run.sheet] {
                    assert!(!text.contains("titkos"), "{mode}: {text}");
                    assert!(!text.contains("Pont"), "{mode}: {text}");
                }
                assert_nothing_written(&ctx, mode).await;
            }
        })
        .await;
    })
    .await;
}

/// The refused rows of the table `name`, each with its rule, in the order of
/// the report.
fn refused_rows(run: &Run, name: &str) -> Vec<(String, String)> {
    let text = |value: &Value| value.as_str().expect("a text").to_owned();
    run.table(name)["refused"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|row| (text(&row["row"]), text(&row["rule"])))
        .collect()
}

/// The entry that signs `order` for the top level, and the one of [`SIGNED`]
/// for the items under 20.
fn signed_top(order: &str) -> String {
    let (_, under_20) = SIGNED
        .split_once("served_order = [25]\n")
        .expect("the entry of the top level comes first");
    format!(
        "[[menu_unpositioned]]\nparent_id = \"none\"\nexpect_null_lft = [{order}]\n\
         served_order = [{order}]\n{under_20}"
    )
}

/// Checks that a dry run over [`legacy_rows`] with a broken item 40 and an item
/// 41 under it left out these two and nothing else: every other row is there,
/// in the order of the live site, and the sheet asks nobody to order item 40.
///
/// - `rule`: the rule that refused item 40, which a failure names.
fn assert_the_rest_is_there(run: &Run, rule: &str) {
    assert_eq!(run.table("pages")["rows"], 2, "{rule}");
    let table = run.table("menu_items");
    assert_eq!(
        (&table["source_rows"], &table["rows"], &table["checks"]),
        (
            &json!(13),
            &json!(11),
            &json!({
                "V1": "passed", "V2": "passed", "V3": "passed", "V4": "passed",
                "V11": "passed",
            })
        ),
        "{rule}"
    );
    assert_eq!(
        run.summary["menu"],
        json!({
            "unpositioned": [
                { "id": 25, "parent_id": null, "position": 0 },
                { "id": 35, "parent_id": 20, "position": 0 },
                { "id": 37, "parent_id": 20, "position": 1 },
                { "id": 31, "parent_id": 20, "position": 2 },
            ],
            "cleared_page_ids": [10, 13],
            "null_timestamps": 2,
            "v9": "passed",
        }),
        "{rule}"
    );
    for line in [
        "\n| 25 | - | 25 |\n",
        "\n| 35, 37, 31 | /information/rendek | 35, 37, 31 |\n",
    ] {
        assert!(run.sheet.contains(line), "{line} in {}", run.sheet);
    }
    assert!(!run.sheet.contains("40"), "{rule}: {}", run.sheet);
}

/// ADR 0139 (D402), ADR 0047 §2, data-migration.md §4.2, §6.11: an item that
/// points at nothing, here one without a place on a level that the editors
/// signed, is refused by the target's own constraint. A dry run lists it with
/// the item under it, writes every other row of every table, the others of its
/// level without a gap, and fails at its end with nothing else to say: the
/// entry that was signed with the item still holds. The sheet asks nobody to
/// order the item. `apply` stops before its first table, as ADR 0018 §3.6 has
/// it, and names the item and not the one under it, whose own row is sound.
#[tokio::test]
async fn an_item_that_points_at_nothing_is_listed_by_a_dry_run_and_stops_apply() {
    let no_parent = format!("FOREIGN KEY {PARENT_KEY}");
    let cases = [
        (
            "'internal_link', '/titkos', NULL",
            "77, NULL",
            SIGNED.to_owned(),
            no_parent.clone(),
        ),
        (
            "'page_link', NULL, 88",
            "NULL, NULL",
            signed_top("25, 40"),
            format!("FOREIGN KEY {PAGE_KEY}"),
        ),
        (
            "'page_link', NULL, NULL",
            "NULL, NULL",
            signed_top("25, 40"),
            format!("CHECK {PAGE_CHECK}"),
        ),
        (
            "'page_link', '/titkos', 3",
            "NULL, NULL",
            signed_top("25, 40"),
            format!("CHECK {LINK_CHECK}"),
        ),
    ];
    for (target, place, entries, rule) in cases {
        let sql = legacy_rows()
            + &item_sql(40, target, place)
            + &item_sql(41, "'internal_link', '/titkos', NULL", "40, 1");
        let refused = [
            ("id 40".to_owned(), rule.clone()),
            ("id 41".to_owned(), no_parent.clone()),
        ];
        with_legacy_rows(&sql, |url| async move {
            with_app_at(start(), |_router, ctx, _clock| async move {
                let run = import(&ctx, &url, "dry-run", &entries).await;
                let message = run.error.clone().expect("the dry run fails at its end");
                assert!(
                    message.starts_with("a rule of the target refuses 2 rows"),
                    "{message}"
                );
                for (id, rule) in &refused {
                    let line = format!("\n- `menu_items` {id} is refused by {rule}");
                    assert!(message.contains(&line), "{line} in {message}");
                }
                assert!(!message.contains("D9"), "{rule}: {message}");
                assert_eq!(refused_rows(&run, "menu_items"), refused);

                assert_the_rest_is_there(&run, &rule);
                for text in [
                    &message,
                    &run.summary.to_string(),
                    &run.markdown,
                    &run.sheet,
                ] {
                    assert!(!text.contains("titkos"), "{rule}: {text}");
                }
                assert_nothing_written(&ctx, "the dry run").await;

                let run = import(&ctx, &url, "apply", &entries).await;
                let message = run.error.clone().expect("apply stops");
                let faults = message.strip_prefix(REFUSED_MENU).expect("the pre-check");
                assert_eq!(faults.lines().count(), 2, "{message}");
                assert!(
                    faults.ends_with(&format!(" ({rule}): `menu_items` id 40")),
                    "{message}"
                );
                assert_eq!(run.summary["tables"], json!([]), "{rule}");
                assert_eq!(run.summary["menu"], Value::Null, "{rule}");
                assert!(!message.contains("titkos"), "{message}");
                assert_nothing_written(&ctx, "apply").await;
            })
            .await;
        })
        .await;
    }
}

/// ADR 0139 (D402): one night shows every fault, those of the menu beside those
/// of the other tables and the levels that nobody has signed. D10 reads the
/// links of the menu before the menu step, and a broken item neither disturbs
/// it nor hides a page from it: 5 and 6 are linked, 6 only by an item that is
/// refused for its own link, and 7 by nothing. An item whose page a dry run
/// refused goes with that page, and the sibling after it moves up. The sheet
/// names only the items that are left on a level, and no level of which none
/// is.
#[tokio::test]
async fn one_dry_run_lists_every_broken_item_and_every_other_fault() {
    let internal = "'internal_link', '/titkos', NULL";
    let sql = pages_sql(&[(5, "bemutato"), (6, "rendek"), (7, "arva"), (8, "Titkos")])
        + &item_sql(20, "'page_link', NULL, 5", "NULL, 6")
        // The top level's items without a place. Two of them go, each from
        // between two that stay: 32 because the source has no page 88, and 37
        // because the pages step refuses page 8, which only that step knows.
        + &item_sql(31, internal, "NULL, NULL")
        + &item_sql(32, "'page_link', NULL, 88", "NULL, NULL")
        + &item_sql(33, internal, "NULL, NULL")
        + &item_sql(37, "'page_link', NULL, 8", "NULL, NULL")
        + &item_sql(39, internal, "NULL, NULL")
        // Under 20, the only one without a place.
        + &item_sql(34, "'page_link', '/titkos', 6", "20, NULL")
        + &item_sql(35, internal, "20, 9")
        + &item_sql(36, internal, "77, 1")
        + &item_sql(38, internal, "37, 1");
    let refused = [
        (32, format!("FOREIGN KEY {PAGE_KEY}")),
        (34, format!("CHECK {LINK_CHECK}")),
        (36, format!("FOREIGN KEY {PARENT_KEY}")),
        (37, format!("FOREIGN KEY {PAGE_KEY}")),
        (38, format!("FOREIGN KEY {PARENT_KEY}")),
    ]
    .map(|(id, rule)| (format!("id {id}"), rule));
    with_legacy_rows(&sql, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let run = import(&ctx, &url, "dry-run", "").await;
            let message = run.error.clone().expect("the dry run fails at its end");
            assert!(
                message.contains("a rule of the target refuses 6 rows"),
                "{message}"
            );
            assert!(
                message.contains("\n- `pages` id 8 is refused by legacy form rule: slug"),
                "{message}"
            );
            for (id, rule) in &refused {
                let line = format!("\n- `menu_items` {id} is refused by {rule}");
                assert!(message.contains(&line), "{line} in {message}");
            }
            // What an entry has to sign is the list of the source.
            for level in [
                "D9 menu root level is not covered by the resolution file (its source value is \
                 [31, 32, 33, 37, 39])",
                "D9 menu parent 20 is not covered by the resolution file (its source value is \
                 [34])",
            ] {
                assert!(message.contains(level), "{level} in {message}");
            }
            let mut listed = refused_rows(&run, "menu_items");
            listed.sort();
            assert_eq!(listed, refused);
            assert_eq!(run.table("menu_items")["rows"], 5);
            assert_eq!(run.summary["menu"]["v9"], "passed");
            assert_eq!(
                run.summary["menu"]["unpositioned"],
                json!([
                    { "id": 31, "parent_id": null, "position": 0 },
                    { "id": 33, "parent_id": null, "position": 1 },
                    { "id": 39, "parent_id": null, "position": 2 },
                ])
            );
            // The count is not that of the D9 records, and says why.
            assert!(
                run.markdown
                    .contains("\nItems without a legacy position, less the refused ones: 3. "),
                "{}",
                run.markdown
            );

            let unlinked: Vec<&Value> = run.summary["defects"]["records"]
                .as_array()
                .expect("a list")
                .iter()
                .filter(|record| record["defect"] == "D10")
                .map(|record| &record["subject"])
                .collect();
            assert_eq!(unlinked, [&json!("page 7")]);

            let (_, d9) = run.sheet.split_once("\n## D9: ").expect("a section of D9");
            let (d9, _) = d9.split_once("\n## ").unwrap_or((d9, ""));
            let rows: Vec<&str> = d9.lines().filter(|line| line.starts_with("| 3")).collect();
            assert_eq!(rows, ["| 31, 33, 39 | - | 31, 33, 39 |"], "{d9}");
            for text in [
                &message,
                &run.summary.to_string(),
                &run.markdown,
                &run.sheet,
            ] {
                assert!(!text.contains("titkos"), "{text}");
            }
            assert_nothing_written(&ctx, "the dry run").await;
        })
        .await;
    })
    .await;
}

/// The step refuses a row by the name of the constraint that the database
/// would have named, so a refusal reads the same whoever finds it.
#[tokio::test]
async fn the_constraints_that_the_step_names_are_the_database_s() {
    with_app(|_router, ctx| async move {
        for (constraint, columns, values) in [
            (KIND_CHECK, "link", "'ismeretlen', '/pont'"),
            (
                PARENT_KEY,
                "link, parent_id",
                "'internal_link', '/pont', 77",
            ),
            (PAGE_KEY, "page_id", "'page_link', 88"),
            (PAGE_CHECK, "page_id", "'page_link', NULL"),
            // The page is not there either, and the CHECK comes first.
            (LINK_CHECK, "page_id, link", "'page_link', 88, '/pont'"),
        ] {
            let error = ctx
                .db
                .execute_unprepared(&format!(
                    "INSERT INTO menu_items (name, position, kind, {columns}) \
                     VALUES ('Pont', 0, {values})"
                ))
                .await
                .expect_err(constraint);
            assert!(error.to_string().contains(constraint), "{error}");
        }
    })
    .await;
}

/// The SQL of twelve items, and for the nine that are refused the rule, by id:
/// seven break one by themselves, and two stand under one of those. 3, 4 and
/// 12, which has no place, can be imported.
fn rows_that_a_save_refuses() -> (String, BTreeMap<i64, String>) {
    let sql = "INSERT INTO menu_items (id, name, type, link, lft) VALUES \
               (1, '\u{a0} ', 'internal_link', '/titkos', 1); "
        .to_owned()
        + &item_sql(2, "'internal_link', '/titkos', NULL", "1, 2")
        + &item_sql(3, "'internal_link', '/titkos', NULL", "NULL, 3")
        + &item_sql(4, "'internal_link', '/titkos', NULL", "3, 4")
        + &item_sql(5, "NULL, '/titkos', NULL", "NULL, 5")
        + &item_sql(6, "'titkos_fajta', '/titkos', NULL", "NULL, 6")
        + &item_sql(7, "'internal_link', NULL, NULL", "NULL, 7")
        + &item_sql(8, "'internal_link', 'titkos', NULL", "NULL, 8")
        + &item_sql(9, "'external_link', NULL, NULL", "NULL, 9")
        + &item_sql(10, "'external_link', '/titkos', NULL", "NULL, 10")
        + &item_sql(11, "'internal_link', '/titkos', NULL", "8, 11")
        + &item_sql(12, "'internal_link', '/titkos', NULL", "NULL, NULL");
    let parent = "FOREIGN KEY menu_items_parent_id_fkey".to_owned();
    let required = |field: &str| {
        format!("field rule: {field} is required, but it is empty or only white space")
    };
    let refused = BTreeMap::from([
        (1, required("name")),
        (2, parent.clone()),
        (5, "NOT NULL kind".to_owned()),
        (6, format!("CHECK {KIND_CHECK}")),
        (7, required("link")),
        (
            8,
            format!("legacy form rule: link is not {INTERNAL_LINK_FORM}"),
        ),
        (9, required("link")),
        (
            10,
            format!("legacy form rule: link is not {EXTERNAL_LINK_FORM}"),
        ),
        (11, parent),
    ]);
    (sql, refused)
}

/// data-migration.md §4.2, §4.3, ADR 0047 §2: a kind, a name or a link that no
/// save would take refuses only its row, and with it the item under it, whose
/// parent is then not there. One dry run lists them all beside a level without
/// a D9 entry and imports the others, over which V9 passes; `apply` stops at
/// the first. No message or report shows a value.
#[tokio::test]
async fn a_refused_item_takes_the_items_under_it() {
    let (sql, refused) = rows_that_a_save_refuses();
    let signed = "[[menu_unpositioned]]\nparent_id = \"none\"\nexpect_null_lft = [12]\n\
                  served_order = [12]\n";
    with_legacy_rows(&sql, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let run = import(&ctx, &url, "dry-run", "").await;
            let message = run.error.clone().expect("a refused row fails the dry run");
            assert!(
                message.contains("a rule of the target refuses 9 rows"),
                "{message}"
            );
            for (id, rule) in &refused {
                let line = format!("\n- `menu_items` id {id} is refused by {rule}");
                assert!(message.contains(&line), "{line} in {message}");
            }
            // The same run judged the level without an entry.
            assert!(
                message.contains("D9 menu root level is not covered"),
                "{message}"
            );
            assert_eq!(
                d9_records(&run),
                [(json!("menu root level"), json!("uncovered"), json!([]))]
            );
            let table = run.table("menu_items");
            assert_eq!(
                (&table["source_rows"], &table["rows"]),
                (&json!(12), &json!(3))
            );
            let listed: BTreeMap<String, String> =
                refused_rows(&run, "menu_items").into_iter().collect();
            let expected: BTreeMap<String, String> = refused
                .iter()
                .map(|(id, rule)| (format!("id {id}"), rule.clone()))
                .collect();
            assert_eq!(listed, expected);
            assert_eq!(run.summary["menu"]["v9"], "passed");
            assert!(!message.contains("titkos"), "{message}");
            for text in [&run.summary.to_string(), &run.markdown, &run.sheet] {
                assert!(!text.contains("titkos"), "{text}");
            }
            assert_nothing_written(&ctx, "the dry run").await;

            let run = import(&ctx, &url, "apply", signed).await;
            let message = run.error.clone().expect("apply stops");
            assert!(
                message.starts_with(&format!(
                    "refusing to import: `menu_items` id 1 is refused by {}",
                    refused[&1]
                )),
                "{message}"
            );
            assert_eq!(run.summary["menu"]["v9"], "not_run");
            assert_nothing_written(&ctx, "apply").await;
        })
        .await;
    })
    .await;
}

/// data-migration.md §10, V9: the step reads the stored menu back and fails
/// when a level stands in another order, whatever the rows hold otherwise, and
/// the report's Menu part says so.
#[tokio::test]
async fn v9_reads_the_stored_positions_back_and_fails_on_another_order() {
    let item = |id: u32, parent_id: Option<i64>, lft: Option<u32>| LegacyMenuItem {
        id: NonZeroU32::new(id).expect("a row id"),
        name: format!("Pont {id}"),
        kind: Some("internal_link".to_owned()),
        link: Some(format!("/{id}")),
        page_id: None,
        parent_id,
        lft,
        created_at: None,
        updated_at: None,
        deleted_at: None,
    };
    let rows = [
        item(1, None, Some(1)),
        item(2, None, None),
        item(3, Some(1), Some(2)),
        item(4, Some(1), Some(3)),
    ];
    let menu = Menu::new(&rows, &BTreeSet::new(), Mode::DryRun).expect("a sound menu");
    let decisions = DefectDetector::new(Mode::DryRun, &ResolutionFile::default())
        .run(
            &Unpositioned::default(),
            &menu.levels(&BTreeMap::new(), &BTreeSet::new()),
            &mut DefectsPart::default(),
        )
        .expect("a dry run goes on");
    with_app(|_router, ctx| async move {
        let execute = async |sql: &str| {
            ctx.db.execute_unprepared(sql).await.expect(sql);
        };
        execute(
            "INSERT INTO menu_items (id, name, kind, link, parent_id, position) VALUES \
             (1, 'Pont 1', 'internal_link', '/1', NULL, 1), \
             (2, 'Pont 2', 'internal_link', '/2', NULL, 0), \
             (3, 'Pont 3', 'internal_link', '/3', 1, 0), \
             (4, 'Pont 4', 'internal_link', '/4', 1, 1)",
        )
        .await;
        let mut part = MenuPart::new(&menu, &BTreeSet::new());
        assert_eq!(part.v9, CheckOutcome::NotRun);
        check_order(&ctx.db, &menu, &decisions, &[], &mut part)
            .await
            .expect("the served order");
        assert_eq!(part.v9, CheckOutcome::Passed);

        // 3 and 4 change places, one step at a time for the unique index of
        // the live positions.
        for step in [
            "UPDATE menu_items SET position = -1 WHERE id = 3",
            "UPDATE menu_items SET position = 0 WHERE id = 4",
            "UPDATE menu_items SET position = 1 WHERE id = 3",
        ] {
            execute(step).await;
        }
        let error = check_order(&ctx.db, &menu, &decisions, &[], &mut part)
            .await
            .expect_err("another order");
        assert_eq!(
            error.to_string(),
            "refusing to import: V9 failed, the stored menu is not in the served order: the items \
             under 1 are 4, 3, expected 3, 4 (data-migration.md §10, §6.11)"
        );
        assert_eq!(part.v9, CheckOutcome::Failed);
    })
    .await;
}

/// ADR 0018 §2.2, §3.5, data-migration.md §8.1 D10: the public menu leaves an
/// item out whose page is hidden, so an entry never hides a page that the menu
/// links. `apply` stops at it, before a page or an item is written; a dry run
/// names it, publishes the page, and the item keeps it.
#[tokio::test]
async fn an_entry_never_hides_the_page_of_a_menu_item() {
    let hide = "[[page_hidden]]\npage_id = 3\nexpect_updated_at = 2020-01-08T09:00:00Z\n";
    let entries = format!("{SIGNED}{hide}");
    with_legacy_rows(&legacy_rows(), |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let run = import(&ctx, &url, "dry-run", &entries).await;
            let message = run.error.clone().expect("the dry run fails at its end");
            assert!(message.contains("D10 page 3"), "{message}");
            assert_eq!(run.table("pages")["rows"], 2);
            assert_eq!(run.table("menu_items")["rows"], 11);
            assert_eq!(run.summary["menu"]["v9"], "passed");

            let run = import(&ctx, &url, "apply", &entries).await;
            let message = run.error.clone().expect("apply stops");
            assert!(
                message.starts_with("refusing to import: D10 page 3: "),
                "{message}"
            );
            assert_eq!(run.table("pages"), Value::Null);
            assert_eq!(run.summary["menu"], Value::Null);
            assert_nothing_written(&ctx, "apply").await;
        })
        .await;
    })
    .await;
}
