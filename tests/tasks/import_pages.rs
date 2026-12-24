//! The information pages, as the `import_mysql` task imports them
//! (data-migration.md §6.10, §7, §8.1 D10; parity PAGE-02, PUB-11), run as
//! Loco runs the task from synthetic legacy rows into the test's own
//! database.
//!
//! - A dry run and `apply` over a page whose body holds HTML entities, one at
//!   its fixed point with a note in its name, one that a signed entry hides,
//!   with links to the dead host and inline images, one that nothing links
//!   and no entry hides, as large as the largest legacy page, one with an
//!   empty body, and one that only the website's own templates link, with an
//!   image without alternative text: the stored columns with their integrity
//!   tag, the revisions, the activity entry, the report, D10 and the lists of
//!   the bodies on the sign-off sheet, whose numbers are the report's, and
//!   `content_normalize`, which has nothing left to do (V13).
//! - What visitors and editors then see: the public page and its absence for
//!   a hidden one, the admin's record and body, and the history of a page
//!   whose legacy body had an inline image.
//! - The assertions on the three columns that the import drops, which stop
//!   both modes before the first table.
//! - The rows that a rule refuses: a title, a slug that is no address, a slug
//!   that two pages have, and a body that the normaliser refuses.
//! - D10's entries, for a page that changed, is linked now, by the menu or by
//!   the website's templates, or is gone: `apply` stops between the posts'
//!   bodies and the pages', and the sheet has no table of the pages.
//! - A run that stops at the pages, after the posts: the Files part of the
//!   report says that V7 has not run over all of it, and the next run finds
//!   the files of the posts and goes through.
//!
//! Every name, title, slug and body is invented, but for the slugs of
//! `SITE_LINKED_SLUGS`, which public-api.md §3 names.

use std::{collections::BTreeMap, fmt::Write as _, fs, path::Path};

use axum::http::{Method, StatusCode};
use axum_test::TestServer;
use backend3::{
    controllers::admin::content_sanitising,
    domain::{
        authz::Permission,
        content_normalize::sha256_hex,
        import_mysql::signoff,
        pages::PageRevision,
        rich_text::{
            POLICY_VERSION,
            integrity::{Verdict, verify},
        },
    },
    models::{activity_log, pages, revisions, users},
};
use chrono::{DateTime, Utc};
use loco_rs::app::AppContext;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use serde_json::{Value, json};

use super::{
    import_inline_images::{SQUARE, STRIPE, base64},
    import_mysql::{Paths, Run, run_reported, start, with_source},
    import_post_bodies::{
        DEAD_HOST, INDEX_IMAGE, assert_content_normalize_finds_nothing, assert_nothing_written,
        posts_sql,
    },
    legacy_rows::with_legacy_rows,
};
use crate::support::{
    admin_probe::account_with, public_get, trash::call, with_app_at, with_server,
};

/// The `extras` of every legacy page, in the key order of MySQL's JSON type.
const EXTRAS: &str = r#"{"meta_title": null, "meta_keywords": null, "meta_description": null}"#;

/// A body as the legacy editor stored it: letters and a space as entities.
const ENTITIES: &str = "<h2>H&aacute;zirend</h2><p>K&ouml;nyvt&aacute;ri&nbsp;<b>rend</b></p>";

/// What is stored for [`ENTITIES`].
const DECODED: &str = "<h2>Házirend</h2><p>Könyvtári&nbsp;<strong>rend</strong></p>";

/// A body at its fixed point.
const FIXED: &str = "<p>Kész <strong>szöveg</strong></p>";

/// A body at its fixed point whose image has no alternative text.
const WITHOUT_ALT: &str = r#"<p><img src="/storage/uploads/a.jpg" style="display: block; height: auto; margin: 0 auto; max-width: 100%"></p>"#;

/// The size of the largest legacy page, in bytes (data-migration.md §6.10).
const LARGEST_BODY: usize = 63_082;

/// What an image has after N5b.
const IMAGE_STYLE: &str = "display: block; height: auto; margin: 0 auto; max-width: 100%";

/// A legacy page. No text may hold an apostrophe or a backslash.
#[derive(Clone, Copy)]
struct Row<'a> {
    id: u32,
    name: &'a str,
    title: &'a str,
    slug: &'a str,
    content: &'a str,
    template: &'a str,
    extras: &'a str,
    trashed: bool,
}

impl<'a> Row<'a> {
    /// Page `id` at `slug`, named and titled `title`, with the body
    /// `content`, as the page manager stores one.
    const fn new(id: u32, title: &'a str, slug: &'a str, content: &'a str) -> Self {
        Self {
            id,
            name: title,
            title,
            slug,
            content,
            template: "page",
            extras: EXTRAS,
            trashed: false,
        }
    }

    /// The legacy `created_at` and `updated_at` of the page, UTC wall times
    /// that no other page of a test has.
    fn times(&self) -> [String; 2] {
        [
            format!("2020-01-08 09:00:{:02}", self.id % 60),
            format!("2023-05-04 10:20:{:02}", self.id % 60),
        ]
    }

    /// The instants of [`Self::times`].
    fn instants(&self) -> [DateTime<Utc>; 2] {
        self.times().map(|time| {
            format!("{}Z", time.replace(' ', "T"))
                .parse()
                .expect("RFC 3339")
        })
    }

    /// The precondition of an entry that hides the page.
    fn updated_at(&self) -> String {
        format!("{}Z", self.times()[1].replace(' ', "T"))
    }
}

/// The SQL of `rows`, and an `AUTO_INCREMENT` above them: page 59 was
/// deleted.
fn pages_sql(rows: &[Row<'_>]) -> String {
    let mut sql = String::new();
    for row in rows {
        let [created_at, updated_at] = row.times();
        let deleted_at = if row.trashed {
            "'2023-06-01 08:00:00'"
        } else {
            "NULL"
        };
        // Writing into a `String` cannot fail.
        let _ = write!(
            sql,
            "INSERT INTO pages (id, template, name, title, slug, content, extras, created_at, \
             updated_at, deleted_at) VALUES ({}, '{}', '{}', '{}', '{}', '{}', '{}', \
             '{created_at}', '{updated_at}', {deleted_at}); ",
            row.id, row.template, row.name, row.title, row.slug, row.content, row.extras
        );
    }
    sql.push_str("ALTER TABLE pages AUTO_INCREMENT = 60; ");
    sql
}

/// The SQL of top-level menu items: a `page_link` to each page of `ids`, and
/// an `internal_link` to each path of `paths`, which still names the page 1
/// that the old edit form left there (data-migration.md §6.11). Each has a
/// place, `lft`, so D9 has nothing to ask.
fn menu_sql(ids: &[u32], paths: &[&str]) -> String {
    let mut sql = String::new();
    let mut place = 0;
    for id in ids {
        place += 1;
        let _ = write!(
            sql,
            "INSERT INTO menu_items (name, type, page_id, lft) VALUES \
             ('Menüpont', 'page_link', {id}, {place}); "
        );
    }
    for path in paths {
        place += 1;
        let _ = write!(
            sql,
            "INSERT INTO menu_items (name, type, link, page_id, lft) VALUES \
             ('Menüpont', 'internal_link', '{path}', 1, {place}); "
        );
    }
    sql
}

/// The signed entry that hides `row`.
fn hide(row: &Row<'_>) -> String {
    format!(
        "[[page_hidden]]\npage_id = {}\nexpect_updated_at = {}\n",
        row.id,
        row.updated_at()
    )
}

/// Runs the task in `mode` over the source `url` with `resolutions` as the
/// resolution file, the storage root of `paths` with the posts' index image
/// in it, and an empty report directory.
async fn import(ctx: &AppContext, url: &str, mode: &str, resolutions: &str, paths: &Paths) -> Run {
    fs::write(paths.resolutions(), format!("version = 1\n{resolutions}")).expect("resolutions");
    let index = paths.storage_root().join("posts_images").join("index");
    fs::create_dir_all(&index).expect("posts_images/index");
    fs::write(index.join(INDEX_IMAGE), b"an image").expect("the index image");
    fs::remove_dir_all(paths.report()).expect("the old report");
    fs::create_dir(paths.report()).expect("a new report directory");
    run_reported(&with_source(ctx, url), mode, paths).await
}

/// The part of `summary.json` about the bodies of `table`, `null` when the
/// run stopped before it.
fn bodies_of(run: &Run, table: &str) -> Value {
    run.summary["bodies"]
        .as_array()
        .expect("a list")
        .iter()
        .find(|part| part["table"] == table)
        .cloned()
        .unwrap_or_default()
}

/// The body of page 7: two links to the dead host, a picture beside a word with
/// entities, and one alone.
fn body_with_images() -> String {
    format!(
        r#"{DEAD_HOST}{DEAD_HOST}<p>K&eacute;p <img src="data:image/png;base64,{}" alt="Négyzet"></p><p><img src="data:image/png;base64,{}" alt="Csík"></p>"#,
        base64(SQUARE),
        base64(STRIPE)
    )
}

/// What is stored for [`body_with_images`]: each picture in a paragraph of its
/// own (N5b).
fn stored_with_images() -> String {
    format!(
        r#"{DEAD_HOST}{DEAD_HOST}<p>Kép</p><p><img src="/storage/uploads/pages/7/inline-1.png" alt="Négyzet" style="{IMAGE_STYLE}"></p><p><img src="/storage/uploads/pages/7/inline-2.png" alt="Csík" style="{IMAGE_STYLE}"></p>"#
    )
}

/// A body of at least [`LARGEST_BODY`] bytes, its letters as entities, and
/// what is stored for it.
fn largest_body() -> (String, String) {
    let (mut legacy, mut stored) = (String::new(), String::new());
    let mut number = 0;
    while legacy.len() < LARGEST_BODY {
        number += 1;
        let _ = write!(
            legacy,
            "<p>{number}. &aacute;tdolgozott <b>p&oacute;tl&aacute;s</b>: ő és ű</p>"
        );
        let _ = write!(
            stored,
            "<p>{number}. átdolgozott <strong>pótlás</strong>: ő és ű</p>"
        );
    }
    // The limit of the legacy column, a TEXT.
    assert!(legacy.len() < 65_536, "{}", legacy.len());
    (legacy, stored)
}

/// The rows of the whole import, with `images` as page 7's body and `largest`
/// as page 8's: pages 3 and 11 are linked by a `page_link`, 5 by its path, 13
/// by the footer of the website alone, and 7 and 8 by nothing.
fn whole_rows<'a>(images: &'a str, largest: &'a str) -> [Row<'a>; 6] {
    [
        Row::new(3, "Házirend", "hazirend", ENTITIES),
        Row {
            name: "Szakkörök <-- feltöltendő ",
            ..Row::new(5, "Szakkörök", "szakkorok-2020", FIXED)
        },
        // A name of white space is no note.
        Row {
            name: " ",
            ..Row::new(7, "Régi oldal", "regi-oldal", images)
        },
        Row::new(8, "Szabályzat &amp; pótlás", "-szabalyzat--", largest),
        Row::new(11, "Üres oldal", "ures", ""),
        Row::new(
            13,
            "Nyilatkozat",
            "akadalymentesitesi-nyilatkozat",
            WITHOUT_ALT,
        ),
    ]
}

/// The menu of [`whole_rows`].
fn whole_menu() -> String {
    menu_sql(&[3, 11], &["/information/szakkorok-2020"])
}

/// The stored pages, by id.
async fn stored(ctx: &AppContext) -> BTreeMap<i64, pages::Model> {
    pages::Entity::find()
        .all(&ctx.db)
        .await
        .expect("the pages")
        .into_iter()
        .map(|page| (page.id, page))
        .collect()
}

/// Asserts the columns, the integrity tag and the revisions of every page of
/// [`whole_rows`], given as `rows`, whose bodies page 7 and 8 store as
/// `bodies` says.
async fn assert_stored(ctx: &AppContext, rows: &[Row<'_>], bodies: &BTreeMap<u32, &str>) {
    let sanitising = content_sanitising(ctx).expect("App::after_context stores it");
    let pages = stored(ctx).await;
    assert_eq!(pages.len(), rows.len());
    for row in rows {
        let page = &pages[&i64::from(row.id)];
        let expected = PageRevision {
            title: row.title.to_owned(),
            slug: row.slug.to_owned(),
            internal_note: (row.id == 5).then(|| row.name.to_owned()),
            seo_description: None,
            published: row.id != 7,
            content: bodies
                .get(&row.id)
                .copied()
                .unwrap_or(row.content)
                .to_owned(),
        };
        assert_eq!(page.revision_snapshot(), expected, "page {}", row.id);
        assert_eq!(
            page.content_policy.as_deref(),
            Some(POLICY_VERSION),
            "page {}",
            row.id
        );
        assert_eq!(
            verify(&page.stored_body(), sanitising.integrity()),
            Verdict::Current,
            "page {}",
            row.id
        );
        assert_eq!(
            [page.created_at.to_utc(), page.updated_at.to_utc()],
            row.instants(),
            "page {}",
            row.id
        );
        assert_eq!((page.created_by, page.updated_by), (None, None));
        assert_eq!((page.deleted_at, page.deleted_by), (None, None));

        let mut history = revisions::Model::for_record(&ctx.db, "pages", page.id)
            .await
            .expect("revisions");
        history.sort_by_key(|revision| revision.revision_no);
        let found: Vec<(i32, String, PageRevision)> = history
            .iter()
            .map(|revision| {
                (
                    revision.revision_no,
                    revision.reason.clone(),
                    revision.read_snapshot().expect("a page snapshot"),
                )
            })
            .collect();
        let import = |number| (number, "import".to_owned(), expected.clone());
        if bodies.contains_key(&row.id) {
            let original = PageRevision {
                content: row.content.to_owned(),
                ..expected.clone()
            };
            assert_eq!(
                found,
                [(1, "import_original".to_owned(), original), import(2)],
                "page {}",
                row.id
            );
        } else {
            assert_eq!(found, [import(1)], "page {}", row.id);
        }
    }
}

/// The rows of a list of the sheet that the pages of [`whole_rows`] should
/// have, by what the report says of their bodies.
///
/// - `rows`: the bodies with something to report, from `summary.json`.
/// - `cell`: the list's own cell for one of them, or `None` for a body that
///   is not on the list.
fn listed_pages(rows: &[Value], cell: impl Fn(&Value) -> Option<String>) -> String {
    rows.iter()
        .filter_map(|row| {
            let slug = whole_rows("", "")
                .into_iter()
                .find(|page| row["id"] == page.id)
                .expect("a page of the source")
                .slug;
            Some(format!(
                "| {} | /information/{slug} | {} |\n",
                row["id"],
                cell(row)?
            ))
        })
        .collect()
}

/// Asserts that the two lists of the sheet say of the pages of [`whole_rows`]
/// what the report counts (ADR 0138): of page 7 too, which the entry hides and
/// the live site shows. The source has no post.
///
/// - `sheet`: the run's `signoff.md`.
/// - `rows`: the pages' bodies with something to report, from `summary.json`.
fn assert_sheet_lists(sheet: &str, rows: &[Value]) {
    let dead_host = listed_pages(rows, |row| {
        let seen = row["dead_host"].as_array().expect("a list").iter();
        let count: u64 = seen
            .map(|seen| seen["count"].as_u64().expect("a count"))
            .sum();
        (count > 0).then(|| count.to_string())
    });
    assert_eq!(dead_host, "| 7 | /information/regi-oldal | 2 |\n");
    let without_alt = listed_pages(rows, |row| {
        let images = row["images_without_alt"].as_array().expect("a list").iter();
        let places: Vec<String> = images.map(|image| image["position"].to_string()).collect();
        (!places.is_empty()).then(|| places.join(", "))
    });
    assert_eq!(
        without_alt,
        "| 13 | /information/akadalymentesitesi-nyilatkozat | 1 |\n"
    );
    let list = |heading, text, head, rows| {
        format!(
            "\n## {heading}\n\n{text}\n\n### Bejegyzések\n\n{}\n\n### Oldalak\n\n{head}{rows}",
            signoff::NO_POST
        )
    };
    let lists = [
        list(
            signoff::DEAD_HOST_HEADING,
            signoff::DEAD_HOST_TEXT,
            signoff::DEAD_HOST_TABLE_HEAD,
            dead_host,
        ),
        list(
            signoff::WITHOUT_ALT_HEADING,
            signoff::WITHOUT_ALT_TEXT,
            signoff::WITHOUT_ALT_TABLE_HEAD,
            without_alt,
        ),
    ];
    assert!(sheet.ends_with(&lists.concat()), "{sheet}");
    // No address and no text of a body on the sheet, which leaves staging.
    for private in ["/admin", "Belépés", "uploads"] {
        assert!(!sheet.contains(private), "{private} in {sheet}");
    }
}

/// Asserts what the report and the sheet of [`whole_rows`] say.
fn assert_report(run: &Run, largest: &str) {
    let files = [("inline-1.png", SQUARE), ("inline-2.png", STRIPE)];
    assert_eq!(
        run.table_without_digests("pages"),
        json!({
            "table": "pages", "source_table": "pages", "source_rows": 6, "rows": 6,
            "dropped": [], "dropped_rows": 0, "merged": [], "refused": [],
            // §4.3: the next save asks for the text.
            "exempted": [{
                "row": "id 13", "field": "content", "exemption": "image_alt_required",
                "detail": "1 image without alternative text; the next save that changes the body asks for it",
            }],
            "next_id": 60,
            "checks": {
                "V1": "passed", "V2": "passed", "V3": "passed", "V4": "passed", "V11": "passed",
            },
            "files": null,
        })
    );
    let bodies = bodies_of(run, "pages");
    assert_eq!(
        (
            &bodies["without_body"],
            &bodies["unchanged"],
            &bodies["changed"],
            &bodies["refused"]
        ),
        (&json!(0), &json!(3), &json!(3), &json!(0)),
        "{bodies}"
    );
    assert_eq!(bodies["n7"]["refusals"], json!([]));
    let without_alt: Vec<(&Value, &Value)> = bodies["rows"]
        .as_array()
        .expect("a list")
        .iter()
        .filter(|row| row["images_without_alt"] != json!([]))
        .map(|row| (&row["id"], &row["images_without_alt"]))
        .collect();
    assert_eq!(
        without_alt,
        [(
            &json!(13),
            &json!([{ "position": 1, "src": "/storage/uploads/a.jpg", "alt": "missing" }])
        )]
    );
    assert_eq!(run.summary["inline_images"]["v7"], "passed");
    let listed = run.summary["inline_images"]["files"]
        .as_array()
        .expect("the files");
    assert_eq!(listed.len(), files.len());
    for (file, (name, picture)) in listed.iter().zip(files) {
        assert_eq!(file["path"], format!("uploads/pages/7/{name}"));
        assert_eq!(file["bytes"], picture.len());
    }
    let d10: Vec<&Value> = run.summary["defects"]["records"]
        .as_array()
        .expect("a list")
        .iter()
        .filter(|record| record["defect"] == "D10")
        .collect();
    assert_eq!(
        d10.iter()
            .map(|record| (&record["subject"], &record["outcome"], &record["paths"]))
            .collect::<Vec<_>>(),
        [
            (
                &json!("page 7"),
                &json!("covered"),
                &json!(["/information/regi-oldal"])
            ),
            (
                &json!("page 8"),
                &json!("defaulted"),
                &json!(["/information/-szabalyzat--"])
            ),
        ]
    );
    for line in [
        "\n## D10: Oldalak, amelyekre sehonnan nem mutat hivatkozás\n",
        "\n| 7 | /information/regi-oldal | rejtett |\n",
        "\n| 8 | /information/-szabalyzat-- | közzétéve |\n",
    ] {
        assert!(run.sheet.contains(line), "{line} in {}", run.sheet);
    }
    assert_sheet_lists(&run.sheet, bodies["rows"].as_array().expect("a list"));
    // No title, name or body in a report.
    for text in [&run.summary.to_string(), &run.markdown, &run.sheet] {
        for private in [
            "Házirend",
            "feltöltendő",
            "pótlás",
            "Régi oldal",
            "iVBORw0KGgo",
        ] {
            assert!(!text.contains(private), "{private} in {text}");
        }
        assert!(!text.contains(&largest[..40]), "{text}");
    }
}

/// data-migration.md §6.10, §7, §5.4, §10: the dry run passes and writes
/// nothing; `apply` reports the same and stores every page with its body at
/// the fixed point, tagged, its times and its revisions.
#[tokio::test]
async fn apply_imports_the_pages_with_their_bodies_at_the_fixed_point() {
    let images = body_with_images();
    let (largest, largest_stored) = largest_body();
    let rows = whole_rows(&images, &largest);
    let sql = pages_sql(&rows) + &whole_menu();
    let images_stored = stored_with_images();
    let bodies = BTreeMap::from([
        (3, DECODED),
        (7, images_stored.as_str()),
        (8, largest_stored.as_str()),
    ]);
    let resolutions = hide(&rows[2]);
    let (rows, bodies, largest) = (&rows, &bodies, largest.as_str());
    with_legacy_rows(&sql, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let paths = Paths::new();
            let dry_run = import(&ctx, &url, "dry-run", &resolutions, &paths).await;
            assert_eq!(dry_run.error, None);
            assert_report(&dry_run, largest);
            assert_nothing_written(&ctx, "the dry run").await;
            let uploads = paths.storage_root().join("uploads");
            assert!(!uploads.exists());

            let run = import(&ctx, &url, "apply", &resolutions, &paths).await;
            assert_eq!(run.error, None);
            assert_report(&run, largest);
            for part in ["tables", "defects", "bodies", "inline_images"] {
                assert_eq!(run.summary[part], dry_run.summary[part], "{part}");
            }
            assert_eq!(run.sheet, dry_run.sheet);

            assert_stored(&ctx, rows, bodies).await;
            for (name, picture) in [("inline-1.png", SQUARE), ("inline-2.png", STRIPE)] {
                assert_eq!(
                    fs::read(uploads.join("pages/7").join(name)).expect(name),
                    picture
                );
            }
            let entries = activity_log::Entity::find()
                .filter(activity_log::Column::EntityType.eq("pages"))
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
                // §5.4: the page that the entry hides.
                (&json!("pages"), &json!(6), &json!({ "D10": [7] }))
            );
            Box::pin(assert_content_normalize_finds_nothing(&ctx, 0, 6)).await;
        })
        .await;
    })
    .await;
}

/// The answer of `GET path` to `user`.
async fn admin_get(
    server: &TestServer,
    ctx: &AppContext,
    user: &users::Model,
    path: &str,
) -> Value {
    let path = format!("/api/admin/pages/{path}");
    let response = call(server, ctx, Method::GET, &path, Some(user)).await;
    assert_eq!(response.status_code(), StatusCode::OK, "{path}");
    response.json()
}

/// Parity PAGE-02 and PUB-11: a visitor reads an imported page at its legacy
/// slug, with its title as `name` and never the note, and finds no page that
/// an entry hid; an editor reads both, and the history of a page shows its
/// legacy body through the normaliser, with the page's own files in the
/// place of its inline images (editor.md §12.4).
#[tokio::test]
async fn the_imported_pages_read_well_in_the_public_api_and_in_the_admin() {
    let images = body_with_images();
    let rows = whole_rows(&images, FIXED);
    let sql = pages_sql(&rows) + &whole_menu();
    let resolutions = hide(&rows[2]);
    with_legacy_rows(&sql, |url| async move {
        // The system clock: Loco's JWT reads it (recipe 7).
        with_server(|server, ctx| async move {
            let paths = Paths::new();
            let run = import(&ctx, &url, "apply", &resolutions, &paths).await;
            assert_eq!(run.error, None);

            for (id, title, slug, content) in [
                (3, "Házirend", "hazirend", DECODED),
                (5, "Szakkörök", "szakkorok-2020", FIXED),
                (8, "Szabályzat &amp; pótlás", "-szabalyzat--", FIXED),
                (11, "Üres oldal", "ures", ""),
                (
                    13,
                    "Nyilatkozat",
                    "akadalymentesitesi-nyilatkozat",
                    WITHOUT_ALT,
                ),
            ] {
                let response = public_get(&server, &format!("/api/v1/pages/{slug}")).await;
                assert_eq!(response.status_code(), StatusCode::OK, "{slug}");
                assert_eq!(
                    response.json::<Value>(),
                    json!({
                        "id": id, "template": "page", "name": title, "title": title,
                        "slug": slug, "content": content, "extras": {}, "seoDescription": null,
                    }),
                    "{slug}"
                );
            }
            let response = public_get(&server, "/api/v1/pages/regi-oldal").await;
            assert_eq!(response.status_code(), StatusCode::NOT_FOUND);
            assert!(!response.text().contains("Régi oldal"));

            let editor = account_with(
                &ctx,
                "oldalak@example.test",
                &[],
                &[Permission::EditPages],
                |_| {},
            )
            .await;
            for (row, note, published, content) in [
                (&rows[1], json!(rows[1].name), true, FIXED.to_owned()),
                (&rows[2], Value::Null, false, stored_with_images()),
            ] {
                let record = admin_get(&server, &ctx, &editor, &row.id.to_string()).await;
                assert_eq!(record["title"], row.title);
                assert_eq!(record["slug"], row.slug);
                assert_eq!(record["internal_note"], note);
                assert_eq!(record["seo_description"], Value::Null);
                assert_eq!(record["published"], published);
                let updated_at: DateTime<Utc> = record["updated_at"]
                    .as_str()
                    .and_then(|text| text.parse().ok())
                    .expect("an instant");
                assert_eq!(updated_at, row.instants()[1]);
                assert_eq!(
                    admin_get(&server, &ctx, &editor, &format!("{}/content", row.id)).await,
                    json!({ "content": content })
                );
            }

            // Revision 1 of page 7 holds the legacy bytes and is shown as the
            // body that the import made of them, revision 2.
            for number in [1, 2] {
                let path = format!("7/revisions/{number}");
                let revision = admin_get(&server, &ctx, &editor, &path).await;
                let body = revision["fields"]
                    .as_array()
                    .expect("fields")
                    .iter()
                    .find(|field| field["name"] == "content")
                    .expect("the body")
                    .clone();
                assert_eq!(body["value"], stored_with_images(), "revision {number}");
                assert_eq!(body.get("refusal"), None, "revision {number}");
            }
        })
        .await;
    })
    .await;
}

/// data-migration.md §4.2, §6.10: a value in a column that the import drops
/// stops both modes before the first table of the run, with every page and
/// rule and without the value, whether the menu links the page or not.
#[tokio::test]
async fn a_value_in_a_dropped_column_stops_both_modes_before_the_first_table() {
    let page = |id, slug| Row::new(id, "Oldal", slug, FIXED);
    let rows = [
        page(1, "a"),
        // The key order and the white space of the JSON text say nothing.
        Row {
            extras: r#"{ "meta_description":null,"meta_title":null, "meta_keywords" :null }"#,
            ..page(2, "b")
        },
        Row {
            template: "titkos_sablon",
            ..page(3, "c")
        },
        Row {
            extras: r#"{"meta_title": "Titkos", "meta_keywords": null, "meta_description": null}"#,
            ..page(4, "d")
        },
        Row {
            extras: r#"{"meta_title": null, "meta_keywords": null}"#,
            ..page(5, "e")
        },
        Row {
            extras: r#"{"meta_title": null, "meta_keywords": null, "meta_description": null, "titkos": null}"#,
            ..page(6, "f")
        },
        Row {
            extras: "null",
            ..page(7, "g")
        },
        Row {
            trashed: true,
            template: "titkos_sablon",
            ..page(8, "h")
        },
    ];
    let sql =
        posts_sql(&[(5, true, "Hír", Some(FIXED))]) + &pages_sql(&rows) + &menu_sql(&[3], &[]);
    with_legacy_rows(&sql, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            for mode in ["dry-run", "apply"] {
                let paths = Paths::new();
                let run = import(&ctx, &url, mode, "", &paths).await;
                let message = run.error.clone().expect(mode);
                assert!(
                    message.starts_with(
                        "refusing to import: `pages` holds values in columns that the import drops"
                    ),
                    "{mode}: {message}"
                );
                assert!(
                    message.ends_with(
                        "\n- `template` is not `page`: `pages` id 3, 8\n\
                         - `extras` is not the object with exactly the keys `meta_title`, \
                         `meta_keywords`, `meta_description`, each null: `pages` id 4, 5, 6, 7\n\
                         - `deleted_at` is not NULL: `pages` id 8"
                    ),
                    "{mode}: {message}"
                );
                assert_eq!(run.summary["tables"], json!([]), "{mode}");
                assert_eq!(run.summary["defects"]["records"], json!([]), "{mode}");
                for text in [
                    &message,
                    &run.summary.to_string(),
                    &run.markdown,
                    &run.sheet,
                ] {
                    assert!(!text.to_lowercase().contains("titkos"), "{mode}: {text}");
                }
                assert_nothing_written(&ctx, mode).await;
            }
        })
        .await;
    })
    .await;
}

/// data-migration.md §4.2, §6.10: a title that a save refuses, a slug that is
/// no address, a slug that several pages have and a body that the normaliser
/// refuses each refuse the row with a message of the import's own, not a
/// constraint's. A dry run lists them all and writes the rest, which every
/// check passes; `apply` stops at the first, and neither leaves a file or a
/// row.
#[tokio::test]
async fn rows_that_a_rule_of_the_target_refuses_are_named_with_their_rule() {
    let mut attributes = String::new();
    for number in 0..300 {
        let _ = write!(attributes, r#" data-a{number}="Titkos""#);
    }
    let too_large = format!("<p{attributes}>Sok</p>");
    let image = format!(
        r#"<p><img src="data:image/png;base64,{}" alt="Kép"></p>"#,
        base64(SQUARE)
    );
    let long = "é".repeat(191);
    let rows = [
        // A legacy title and name have at most 191 characters, below the
        // limits of 255: nothing to exempt.
        Row {
            name: &long,
            ..Row::new(1, "Rendben", "rendben", &image)
        },
        Row::new(2, "Á", "rovid-cim", FIXED),
        Row::new(4, "Titkos nagybetű", "Titkos-Oldal", FIXED),
        Row::new(5, "Iker", "iker", FIXED),
        Row::new(6, "Sok jelölő", "sok", &too_large),
        Row::new(9, "Iker 2", "iker", FIXED),
    ];
    let ids: Vec<u32> = rows.iter().map(|row| row.id).collect();
    let sql = pages_sql(&rows) + &menu_sql(&ids, &[]);
    let refusals = [
        (2, "field rule: title is shorter than 2 characters"),
        (
            4,
            "legacy form rule: slug is not 1 to 191 of the lowercase letters a to z, digits and \
             hyphens",
        ),
        (5, "unique rule: slug is also the slug of id 9"),
        (6, "body rule: "),
        (9, "unique rule: slug is also the slug of id 5"),
    ];
    with_legacy_rows(&sql, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let paths = Paths::new();
            let run = import(&ctx, &url, "dry-run", "", &paths).await;
            let message = run.error.clone().expect("a refused row fails the dry run");
            // The five pages, and the menu item of each: no page is there for
            // its foreign key.
            assert!(
                message.starts_with("a rule of the target refuses 10 rows"),
                "{message}"
            );
            let refused_items: Vec<Value> = run.table("menu_items")["refused"]
                .as_array()
                .expect("a list")
                .iter()
                .map(|refusal| refusal["rule"].clone())
                .collect();
            assert_eq!(
                refused_items,
                vec![json!("FOREIGN KEY menu_items_page_id_fkey"); 5]
            );
            for (id, rule) in refusals {
                let line = format!("\n- `pages` id {id} is refused by {rule}");
                assert!(message.contains(&line), "{line} in {message}");
            }
            let table = run.table("pages");
            assert_eq!(
                (&table["source_rows"], &table["rows"], &table["exempted"]),
                (&json!(6), &json!(1), &json!([]))
            );
            assert_eq!(
                table["checks"],
                json!({
                    "V1": "passed", "V2": "passed", "V3": "passed", "V4": "passed",
                    "V11": "passed",
                })
            );
            assert_eq!(run.summary["inline_images"]["v7"], "passed");
            assert_nothing_written(&ctx, "the dry run").await;

            let stopped = import(&ctx, &url, "apply", "", &paths).await;
            let stop = stopped.error.clone().expect("apply stops");
            assert!(
                stop.starts_with(&format!(
                    "refusing to import: `pages` id 2 is refused by {}",
                    refusals[0].1
                )),
                "{stop}"
            );
            assert_eq!(stopped.summary["inline_images"]["v7"], "not_run");
            assert!(!paths.storage_root().join("uploads").exists());
            assert_nothing_written(&ctx, "apply").await;
            for text in [
                &message,
                &stop,
                &run.summary.to_string(),
                &run.markdown,
                &run.sheet,
            ] {
                assert!(!text.contains("Titkos"), "{text}");
            }
        })
        .await;
    })
    .await;
}

/// data-migration.md §8.1, §8.2, public-api.md §3: an entry whose page changed
/// since the sign-off, whose page the menu links now or the website's own
/// templates link, or whose page is gone stops `apply` before a page is
/// written; a dry run names each and publishes the page.
#[tokio::test]
async fn an_entry_that_no_longer_fits_its_page_stops_apply() {
    let rows = [
        Row::new(3, "Linkelt", "linkelt", FIXED),
        Row::new(5, "Magányos", "maganyos", FIXED),
        Row::new(8, "Partner", "hatartalanul", FIXED),
        Row::new(9, "Másik címen", "masik-cimen", FIXED),
    ];
    let sql = pages_sql(&rows) + &menu_sql(&[], &["/information/linkelt", "/pages/masik-cimen"]);
    let changed = "[[page_hidden]]\npage_id = 5\nexpect_updated_at = 2023-05-04T10:20:06Z\n";
    let gone = "[[page_hidden]]\npage_id = 6\nexpect_updated_at = 2023-05-04T10:20:06Z\n";
    let cases = [
        (5, "changed", changed.to_owned()),
        (3, "stale", hide(&rows[0])),
        (8, "stale", hide(&rows[2])),
        (9, "stale", hide(&rows[3])),
        (6, "stale", gone.to_owned()),
    ];
    with_legacy_rows(&sql, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            for (id, outcome, entry) in &cases {
                let paths = Paths::new();
                let run = import(&ctx, &url, "dry-run", entry, &paths).await;
                let message = run.error.clone().expect("the dry run fails at its end");
                assert!(message.contains(&format!("D10 page {id}")), "{message}");
                assert_eq!(run.table("pages")["rows"], 4, "page {id}");
                let of_the_pages = format!("\n\n### Oldalak\n\n{}\n", signoff::NO_PAGE);
                assert_eq!(run.sheet.matches(&of_the_pages).count(), 2, "{}", run.sheet);
                let records = run.summary["defects"]["records"]
                    .as_array()
                    .expect("a list")
                    .clone();
                assert!(
                    records.iter().any(|record| {
                        record["subject"] == format!("page {id}") && record["outcome"] == *outcome
                    }),
                    "{records:?}"
                );
                assert_nothing_written(&ctx, "the dry run").await;

                let run = import(&ctx, &url, "apply", entry, &paths).await;
                let message = run.error.clone().expect("apply stops");
                assert!(
                    message.starts_with(&format!("refusing to import: D10 page {id}: ")),
                    "{message}"
                );
                assert_eq!(run.table("pages"), Value::Null, "page {id}");
                // It stopped between the posts' bodies and the pages': the
                // sheet has the lists, says that the run stopped, and does
                // not say that no page is on them (ADR 0138).
                let posts = format!("\n\n### Bejegyzések\n\n{}\n", signoff::NO_POST);
                assert_eq!(run.sheet.matches(&posts).count(), 2, "{}", run.sheet);
                assert!(run.sheet.contains(signoff::INCOMPLETE), "{}", run.sheet);
                for of_the_pages in ["### Oldalak", signoff::NO_PAGE] {
                    assert!(!run.sheet.contains(of_the_pages), "{}", run.sheet);
                }
                assert_nothing_written(&ctx, "apply").await;
            }
        })
        .await;
    })
    .await;
}

/// The files below `folder`, by path.
fn files_below(folder: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).expect("list a folder") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                folders.push(path);
            } else {
                found.push(path);
            }
        }
    }
    let mut below: Vec<String> = found
        .iter()
        .map(|path| {
            let path = path.strip_prefix(folder).expect("below the folder");
            path.to_str().expect("UTF-8").to_owned()
        })
        .collect();
    below.sort();
    below
}

/// data-migration.md §4.3, §7.4 N4, §10 V7, §11.3: the Files part of the
/// report is one for the posts and the pages. A run that N7 stops at the
/// pages has written the posts' files and rolled the posts back: V7 has not
/// run over all the files, and the report says over which table. The next run
/// accepts the posts' files and goes through.
#[tokio::test]
async fn a_run_that_stops_at_the_pages_has_not_run_v7_over_every_inline_image() {
    let image = |picture| {
        format!(
            r#"<p><img src="data:image/png;base64,{}" alt="Kép"></p>"#,
            base64(picture)
        )
    };
    let (of_the_post, of_the_page) = (image(SQUARE), image(STRIPE));
    let unplanned = format!(r#"<div class="doboz"><p>Doboz</p></div>{of_the_page}"#);
    let sql = posts_sql(&[(5, true, "Hír", Some(&of_the_post))])
        + &pages_sql(&[Row::new(5, "Dobozos", "dobozos", &unplanned)])
        + &menu_sql(&[5], &[]);
    let accept = format!(
        "[[N7-accept]]\npage_id = 5\nexpect_content_sha256 = \"{}\"\n",
        sha256_hex(&unplanned)
    );
    let post_file = "posts/5/inline-1.png".to_owned();
    let page_file = "pages/5/inline-1.png".to_owned();
    with_legacy_rows(&sql, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let paths = Paths::new();
            let uploads = paths.storage_root().join("uploads");
            let stopped = import(&ctx, &url, "apply", "", &paths).await;
            let message = stopped.error.clone().expect("N7 stops the pages");
            assert!(
                message.starts_with("refusing to import: N7, page 5: "),
                "{message}"
            );
            assert_eq!(stopped.table("posts")["rows"], 1);
            assert_eq!(stopped.table("pages"), Value::Null);
            let part = &stopped.summary["inline_images"];
            assert_eq!(part["v7"], "not_run");
            // The planned files of both tables are listed all the same.
            assert_eq!(part["files"].as_array().map(Vec::len), Some(2));
            assert!(
                stopped.markdown.contains(
                    "The run stopped before it had written the files of the bodies of pages, so \
                     V7 has not run over them."
                ),
                "{}",
                stopped.markdown
            );
            assert_nothing_written(&ctx, "the stopped run").await;
            assert_eq!(files_below(&uploads), std::slice::from_ref(&post_file));

            // A dry run lists the problem, checks every file and leaves none.
            let dry_run = import(&ctx, &url, "dry-run", "", &paths).await;
            let message = dry_run.error.clone().expect("it fails at its end");
            assert!(message.contains("N7 page 5"), "{message}");
            // The editors open the page from the report and from the sheet.
            let records: Vec<&Value> = dry_run.summary["defects"]["records"]
                .as_array()
                .expect("a list")
                .iter()
                .filter(|record| record["defect"] == "N7")
                .collect();
            assert_eq!(records.len(), 1, "{records:?}");
            assert_eq!(
                (&records[0]["subject"], &records[0]["paths"]),
                (&json!("page 5"), &json!(["/information/dobozos"]))
            );
            let row = format!(
                "\n| 5 | /information/dobozos | {} |\n",
                signoff::EDITORS_DECIDE
            );
            assert!(dry_run.sheet.contains(&row), "{}", dry_run.sheet);
            assert_eq!(dry_run.summary["inline_images"]["v7"], "passed");
            assert_eq!(files_below(&uploads), std::slice::from_ref(&post_file));

            let run = import(&ctx, &url, "apply", &accept, &paths).await;
            assert_eq!(run.error, None);
            assert_eq!(run.summary["inline_images"]["v7"], "passed");
            assert_eq!(bodies_of(&run, "pages")["n7"]["accepted"], json!([5]));
            assert_eq!(files_below(&uploads), [page_file, post_file]);
            // The post 5 and the page 5 each name the file of their own.
            let body = &stored(&ctx).await[&5].content;
            assert!(
                body.contains("/storage/uploads/pages/5/inline-1.png"),
                "{body}"
            );
        })
        .await;
    })
    .await;
}
