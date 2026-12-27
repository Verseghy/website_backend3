//! The whole import (data-migration.md §12), on two or three fresh databases:
//! a dry run and an `apply` of one source with a row in every table that the
//! import writes and with every known data shape (ADR 0019 §2) but the one
//! that it refuses. V1 to V11 and V15 pass, `content_normalize` finds nothing to do
//! after the first `apply` (V13), no word of a body stands in an output but the
//! diffs, a second `apply` into the same database is
//! refused, and V12 (§10, §11.2) holds: two imports of one source write the
//! same data, and their reports say so.
//!
//! **A shape without a row is caught here.** The first test counts the shapes
//! that the report names and fails for one that [`legacy_rows`] does not have.
//!
//! **A new value of the run is caught here.** The test compares every column
//! of every table that the import writes, the history included, between two
//! databases, and the columns that differ must be exactly those that
//! `domain::import_mysql::digests::RUN_COLUMNS` lists (and
//! `tests/domain/import_run_values.rs` holds that list to the table of
//! §11.2). So a step that starts to store a random or real-time value fails
//! this test until the value is listed, and a listed one that no longer
//! differs fails it too. A table that gains a value of the run adds a row
//! with it to [`legacy_rows`].
//!
//! The rows are invented.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    num::NonZeroUsize,
    path::Path,
    time::Duration,
};

use backend3::{
    app::App,
    domain::{
        import_mysql::{
            authors::GENERIC_AUTHOR_NAME,
            digests::{RUN_COLUMNS, RunValue},
            target::IMPORT_TARGET_TABLES,
        },
        rich_text::{
            SanitizePolicy, Sanitizer,
            integrity::{ContentIntegrity, MIN_KEY_LEN, MacKey},
        },
    },
    models::content::{CanaryMetrics, ContentSanitising},
};
use bcrypt::Version;
use loco_rs::{app::AppContext, boot::run_task, task::Vars};
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement};
use serde_json::{Value, json};

use super::{
    import_inline_images::{PIXEL, SQUARE, base64},
    import_mysql::{Paths, passed_checks, run, start, with_source},
    import_post_bodies::assert_content_normalize_finds_nothing,
    legacy_rows::with_legacy_rows,
};
use crate::support::with_app_at;

/// The index image of every published post.
const INDEX_IMAGE: &str = "0123456789abcdef0123456789abcdef.jpg";

/// The gallery of post 11: an image, and a file that is none.
const GALLERY: [&str; 2] = [
    "1123456789abcdef0123456789abcdef.png",
    "2123456789abcdef0123456789abcdef.pdf",
];

/// Rows for every table that the import writes, with a row for each value of
/// the run: an account and a menu item without timestamps, a post without a
/// preview token, and a post and a page with a body. A body of each is
/// rewritten, so that a post and a page have both import revisions; two
/// labels have one name, which D8 merges, and two menu items have no place,
/// which D9 orders. Post 9 has no author, so that D2 adds the generic one, a
/// row that both runs must create alike, and post 5 has the index image that
/// its D3 entry pins.
///
/// The posts 11 to 15, the event 8, the canteen days 21 to 24, the colleague
/// 10, the page 14 and the role of the account 99, which does not exist, bring
/// the other shapes of data-migration.md §12: an object gallery, the 1970
/// sentinel on a draft and on a published post, a date that D1 moves, a body
/// with everything that the normaliser rewrites ([`legacy_body`]), a time in
/// the hour that the autumn change repeats, two canteen days on one date, a
/// day in a week 53, one with a single dish, and a page that nothing links.
fn legacy_rows() -> String {
    let hash = bcrypt::hash_with_result("egy jelszó 2026", 10)
        .expect("bcrypt hash")
        .format_for_version(Version::TwoY);
    let token = |unit: &str| unit.chars().cycle().take(80).collect::<String>();
    let (first, second, third) = (token("Ab3x9Z"), token("Cd4y8W"), token("Ef5z7V"));
    let [picture, document] = GALLERY;
    let body = legacy_body();
    format!(
        "INSERT INTO users (id, name, email, password, created_at, updated_at) VALUES \
         (5, 'Próba Elek', 'elek@example.test', '{hash}', NULL, NULL), \
         (30, 'Próba Éva', 'eva@example.test', '{hash}', '2021-07-01 10:00:00', \
         '2022-07-01 10:00:00'); \
         INSERT INTO model_has_roles (role_id, model_type, model_id) VALUES \
         (4, 'App\\\\User', 5), (2, 'App\\\\User', 30), (3, 'App\\\\User', 99); \
         INSERT INTO model_has_permissions (permission_id, model_type, model_id) VALUES \
         (1, 'App\\\\User', 30); \
         INSERT INTO posts_authors (id, name) VALUES (4, 'Próba Író'); \
         INSERT INTO posts_labels (id, name, color) VALUES (1, 'Hírek', '#111111'), \
         (2, 'hirek', '#222222'), (3, 'Sport', '#333333'); \
         INSERT INTO posts_data (id, title, color, description, content, index_image, author_id, \
         images, date, created_at, updated_at, featured, published, previewToken) VALUES \
         (3, 'Kész', '#00aaFF', NULL, '<p>Szöveg</p>', 'index/{INDEX_IMAGE}', 4, '[]', \
         '2023-01-15', '2023-01-14 09:00:00', '2023-01-16 10:30:00', 0, 1, '{first}'), \
         (5, 'Betűk', '#A0b1C2', 'Leírás', '<p>K&ouml;nyv</p>', 'index/{INDEX_IMAGE}', 4, '[]', \
         '2022-05-03', '2022-05-03 08:15:00', '2022-05-04 09:00:30', 1, 1, '{second}'), \
         (8, 'Vázlat', '#123456', NULL, NULL, NULL, 4, '[]', '2022-03-10', \
         '2022-03-10 12:00:00', '2022-03-10 12:00:00', 0, 0, NULL), \
         (9, 'Szerző nélkül', '#123456', NULL, NULL, 'index/{INDEX_IMAGE}', NULL, '[]', \
         '2022-04-11', '2022-04-11 12:00:00', '2022-04-11 12:00:00', 0, 1, '{third}'), \
         (11, 'Képek', '#123456', NULL, '<p>Szöveg</p>', 'index/{INDEX_IMAGE}', 4, \
         '{{\"10\": \"{document}\", \"2\": \"{picture}\"}}', '2022-06-01', \
         '2022-06-01 12:00:00', '2022-06-01 12:00:00', 0, 1, NULL), \
         (12, 'Dátum nélküli vázlat', '#123456', NULL, '<p>Szöveg</p>', NULL, NULL, '[]', \
         '1970-01-01', '2022-06-02 12:00:00', '2022-06-02 12:00:00', 0, 0, NULL), \
         (13, 'Dátum nélkül', '#123456', NULL, '<p>Szöveg</p>', 'index/{INDEX_IMAGE}', 4, '[]', \
         '1970-01-01', '2022-06-03 12:00:00', '2022-06-03 12:00:00', 0, 1, NULL), \
         (14, 'Egy nappal korábban', '#123456', NULL, '<p>Szöveg</p>', 'index/{INDEX_IMAGE}', 4, \
         '[]', '2019-05-02', '2019-05-03 12:00:00', '2019-05-03 12:00:00', 0, 1, NULL), \
         (15, 'Minden', '#123456', NULL, '{body}', 'index/{INDEX_IMAGE}', 4, '[]', '2022-06-05', \
         '2022-06-05 12:00:00', '2022-06-05 12:00:00', 0, 1, NULL); \
         INSERT INTO posts_pivot_labels_data (labels_id, posts_id) VALUES (1, 3), (2, 3), (3, 5); \
         INSERT INTO canteen_menus (id, menu, type, created_at, updated_at) VALUES \
         (1, 'Gulyásleves', 0, '2019-08-29 06:00:00', '2019-08-29 06:00:30'), \
         (2, 'Rántott sajt', 1, '2019-08-29 06:01:00', '2019-08-29 06:01:00'); \
         INSERT INTO canteen_data (id, date, created_at, updated_at) VALUES \
         (11, '2019-09-02', '2019-08-30 08:15:00', '2019-08-30 08:15:30'), \
         (21, '2021-11-24', '2021-11-19 08:15:00', '2021-11-19 08:15:30'), \
         (22, '2021-11-24', '2021-11-20 08:15:00', '2021-11-20 08:15:30'), \
         (23, '2020-12-28', '2020-12-18 08:15:00', '2020-12-18 08:15:30'), \
         (24, '2022-03-01', '2022-02-25 08:15:00', '2022-02-25 08:15:30'); \
         INSERT INTO canteen_pivot_menus_data (data_id, menu_id) VALUES (11, 1), (11, 2), \
         (21, 1), (21, 2), (22, 2), (22, 1), (23, 1), (23, 2), (24, 1); \
         INSERT INTO events_data (id, date_from, date_to, title, description, color, created_at, \
         updated_at) VALUES (7, '2026-06-14 10:00:00', '2026-06-14 12:00:00', 'Évzáró', NULL, \
         '#444444', '2026-05-01 10:00:00', '2026-05-01 10:00:00'), \
         (8, '2026-10-25 02:30:07', '2026-10-25 23:59:00', 'Óraátállítás', NULL, '#444444', \
         '2026-05-01 10:00:00', '2026-05-01 10:00:00'); \
         INSERT INTO colleagues_data (id, name, jobs, category) VALUES \
         (9, 'Próba Tanár', 'magyar', 1), (10, 'Dr. Próba Tanár', 'ének', 1); \
         INSERT INTO pages (id, template, name, title, slug, content, extras, created_at, \
         updated_at) VALUES (13, 'page', 'Házirend <-- új', 'Házirend', 'hazirend', \
         '<p>H&aacute;zirend: v&aacute;lt&oacute;cipő</p>', '{{\"meta_title\": null, \"meta_keywords\": null, \
         \"meta_description\": null}}', '2020-01-08 09:00:00', '2023-05-04 10:20:30'), \
         (14, 'page', 'Szabályzat', 'Szabályzat', 'szabalyzat', '<p>Szöveg</p>', \
         '{{\"meta_title\": null, \"meta_keywords\": null, \"meta_description\": null}}', \
         '2020-01-08 09:00:00', '2023-05-04 10:20:30'); \
         INSERT INTO menu_items (id, name, type, link, page_id, parent_id, lft, created_at, \
         updated_at) VALUES (4, 'Csoport', 'page_link', NULL, 13, NULL, 1, \
         '2020-01-08 09:00:00', '2023-05-04 10:20:30'), (9, 'Később', 'internal_link', '/kesobb', \
         1, 4, NULL, NULL, NULL), (7, 'Még később', 'internal_link', '/meg-kesobb', NULL, 4, \
         NULL, '2023-06-01 08:00:00', '2023-06-01 08:00:00');"
    )
}

/// A body with one of everything that the normaliser rewrites
/// (data-migration.md §7.1): named references, a `center`, two inline images,
/// one of 1×1 px, a link to the retired host, an oEmbed wrapper, a bare
/// iframe, a floated image without alternative text, one wider than the
/// content column and a table of 1000 px. No single quote, which would end the
/// SQL text around it.
fn legacy_body() -> String {
    let (square, pixel) = (base64(SQUARE), base64(PIXEL));
    let video = "https://www.youtube.com/embed/AbCdEfGhIjK";
    format!(
        "<center>K&ouml;z&eacute;pen</center>\
         <p>K&eacute;p <img src=\"data:image/png;base64,{square}\" alt=\"Négyzet\"></p>\
         <p>Pont <img src=\"data:image/gif;base64,{pixel}\"></p>\
         <p><a href=\"https://backend.verseghy-gimnazium.net/storage/uploads/a.pdf\">PDF</a></p>\
         <div data-oembed-url=\"https://youtu.be/AbCdEfGhIjK\"><iframe src=\"{video}\"></iframe>\
         </div>\
         <iframe src=\"{video}\" width=\"560\" height=\"315\"></iframe>\
         <p><img src=\"/storage/uploads/a.jpg\" style=\"float: left; width: 300px\">Sz&ouml;veg</p>\
         <p><img src=\"/storage/uploads/b.jpg\" alt=\"Széles\" style=\"width: 900px\"></p>\
         <table style=\"width: 1000px\"><tbody><tr><td>Cella</td></tr></tbody></table>"
    )
}

/// One committed import: its report and what it wrote.
struct Import {
    summary: Value,
    /// Every row of every table that the import writes, by table.
    rows: BTreeMap<&'static str, Vec<Value>>,
}

/// Every row of the tables that the import writes, in the order of their
/// ids, or, for a join table, of all their values.
async fn written_rows(db: &DatabaseConnection) -> BTreeMap<&'static str, Vec<Value>> {
    let mut tables = BTreeMap::new();
    for table in IMPORT_TARGET_TABLES {
        let sql = format!(
            "SELECT to_jsonb(t) FROM \"{table}\" t \
             ORDER BY (to_jsonb(t)->>'id')::bigint, to_jsonb(t)"
        );
        let rows = db
            .query_all_raw(Statement::from_string(DbBackend::Postgres, sql))
            .await
            .unwrap_or_else(|error| panic!("{table}: {error}"));
        let rows = rows
            .iter()
            .map(|row| row.try_get_by_index(0).expect("a JSON value"))
            .collect();
        tables.insert(table, rows);
    }
    tables
}

/// Makes the context tag the bodies with a key of its own, as another
/// deployment does.
fn use_another_key(ctx: &AppContext) {
    let key = MacKey::new(vec![7; MIN_KEY_LEN]).expect("long enough");
    ctx.shared_store.insert(ContentSanitising::new(
        Sanitizer::new(SanitizePolicy::content_v1()).expect("a valid policy"),
        NonZeroUsize::MIN,
        Duration::from_secs(20),
        CanaryMetrics::default(),
        ContentIntegrity::new(vec![key]).expect("one key"),
    ));
}

/// Runs the import in `mode` with the report directory `report`, which goes
/// through.
async fn import(ctx: &AppContext, paths: &Paths, mode: &str, report: &Path, snapshot_at: &str) {
    try_import(ctx, paths, mode, report, snapshot_at)
        .await
        .unwrap_or_else(|error| panic!("{mode}: {error}"));
}

/// Runs the import in `mode` with the report directory `report`.
async fn try_import(
    ctx: &AppContext,
    paths: &Paths,
    mode: &str,
    report: &Path,
    snapshot_at: &str,
) -> loco_rs::Result<()> {
    let mut arguments = paths.arguments();
    for (name, value) in [
        ("mode", mode),
        ("report", &report.to_string_lossy()),
        ("snapshot_at", snapshot_at),
    ] {
        arguments.insert(name.to_owned(), value.to_owned());
    }
    run(ctx, arguments).await
}

/// Commits an import of the source at `url` into a fresh database, with its
/// report in `report`.
///
/// - `snapshot_at`: the run's argument.
/// - `prepare`: what to change in the context before the run.
async fn import_into_a_fresh_database(
    url: &str,
    paths: &Paths,
    report: &Path,
    snapshot_at: &str,
    prepare: impl FnOnce(&AppContext),
) -> Import {
    with_app_at(start(), |_router, ctx, _clock| async move {
        let ctx = with_source(&ctx, url);
        prepare(&ctx);
        import(&ctx, paths, "apply", report, snapshot_at).await;
        Import {
            summary: summary_of(report),
            rows: written_rows(&ctx.db).await,
        }
    })
    .await
}

/// The columns in which the rows of two imports differ, as `table.column`.
/// Both imports wrote the same number of rows into every table.
fn differing_columns(a: &Import, b: &Import) -> BTreeSet<String> {
    let mut differing = BTreeSet::new();
    for (table, rows) in &a.rows {
        let others = &b.rows[table];
        assert_eq!(rows.len(), others.len(), "{table}");
        for (row, other) in rows.iter().zip(others) {
            let columns = row.as_object().expect("a row");
            differing.extend(
                columns
                    .iter()
                    .filter(|(column, value)| other[column.as_str()] != **value)
                    .map(|(column, _)| format!("{table}.{column}")),
            );
        }
    }
    differing
}

/// The columns of `RUN_COLUMNS` whose kind of value `kinds` picks.
fn run_columns(kinds: impl Fn(RunValue) -> bool) -> BTreeSet<String> {
    RUN_COLUMNS
        .iter()
        .filter(|run| kinds(run.value))
        .map(|run| format!("{}.{}", run.table, run.column))
        .collect()
}

/// Runs `compare_import_reports` on two report directories.
async fn compare(a: &Path, b: &Path) -> Result<(), String> {
    with_app_at(start(), |_router, ctx, _clock| async move {
        let argument = |name: &str, path: &Path| (name.to_owned(), path.display().to_string());
        let vars = Vars::from_cli_args(vec![argument("a", a), argument("b", b)]);
        run_task::<App>(&ctx, Some(&"compare_import_reports".to_owned()), &vars)
            .await
            .map_err(|error| error.to_string())
    })
    .await
}

const SNAPSHOT_AT: &str = "2026-10-23T17:01:02Z";

/// `summary.json` of the run that wrote into `report`.
fn summary_of(report: &Path) -> Value {
    let summary = fs::read_to_string(report.join("summary.json")).expect("summary.json");
    serde_json::from_str(&summary).expect("JSON")
}

/// Words of [`legacy_body`] and of the body of page 13 that no title, label or
/// other row holds, each with the one file of the report that may hold it.
const BODY_WORDS: [(&str, &str); 5] = [
    ("Közép", "posts.diff"),
    ("Négyzet", "posts.diff"),
    ("Széles", "posts.diff"),
    ("Cella", "posts.diff"),
    ("váltócipő", "pages.diff"),
];

/// Asserts that the report directory `report` holds the diffs of the changed
/// bodies, and the words of the bodies in no other file.
fn assert_only_the_diffs_hold_words(report: &Path) {
    let mut files = Vec::new();
    for entry in fs::read_dir(report).expect("the report") {
        let path = entry.expect("a file").path();
        let name = path
            .file_name()
            .expect("a name")
            .to_string_lossy()
            .into_owned();
        let text = fs::read_to_string(&path).expect("text");
        for (word, diff) in BODY_WORDS {
            assert_eq!(text.contains(word), name == diff, "{word} in {name}");
        }
        files.push(name);
    }
    files.sort_unstable();
    assert_eq!(
        files,
        [
            "pages.diff",
            "posts.diff",
            "report.md",
            "signoff.md",
            "summary.json"
        ]
    );
    // The bodies are cut into their elements, both sides.
    let diff = fs::read_to_string(report.join("posts.diff")).expect("the diff");
    for line in [
        "\n--- posts/15 stored\n+++ posts/15 normalised\n",
        "\n-<center>K&ouml;z&eacute;pen\n",
        "\n+<p style=\"text-align: center\">Középen\n",
    ] {
        assert!(diff.contains(line), "{line} in {diff}");
    }
}

/// Asserts that the run of `summary` passed every check that this build has,
/// saw a row of every known shape but the one that it refuses, and none of an
/// unknown one.
fn assert_everything_was_checked(summary: &Value) {
    assert_eq!(summary["outcome"], "completed");
    assert_eq!(summary["checks"], passed_checks());
    let known = summary["shapes"]["known"].as_array().expect("the shapes");
    let missing: Vec<&Value> = known
        .iter()
        .filter(|shape| shape["rows"].as_u64().expect("a count") == 0)
        .map(|shape| &shape["shape"])
        .collect();
    assert_eq!(
        missing,
        ["Published post without an index image"],
        "every shape needs a row in legacy_rows but this one, which the import refuses \
         (D3, tests/tasks/import_published_posts.rs)"
    );
    assert_eq!(summary["shapes"]["unknown"], json!([]));
}

/// The nightly rehearsal in small, and V12: a dry run and then `apply` on one
/// database, and `apply` on another fresh one, over one source, resolution
/// file and `snapshot_at`. Every check passes in each, a second `apply` into
/// the first database is refused, the three reports are equal by
/// `compare_import_reports`, and the two databases hold the same but for the
/// values of the run.
#[tokio::test]
async fn two_imports_of_one_source_differ_only_in_the_listed_values_of_the_run() {
    with_legacy_rows(&legacy_rows(), |url| async move {
        let paths = Paths::new();
        write_images(&paths);
        write_resolutions(&paths);
        let [dry_run, first, second, again] =
            ["dry-run", "first", "second", "again"].map(|name| paths.new_report(name));
        let files = (&paths, &url, &dry_run, &first, &again);

        let one = with_app_at(start(), |_router, ctx, _clock| async move {
            let (paths, url, dry_run, first, again) = files;
            let ctx = with_source(&ctx, url);
            import(&ctx, paths, "dry-run", dry_run, SNAPSHOT_AT).await;
            for (table, rows) in written_rows(&ctx.db).await {
                assert_eq!(rows, Vec::<Value>::new(), "the dry run wrote into {table}");
            }
            import(&ctx, paths, "apply", first, SNAPSHOT_AT).await;
            let one = Import {
                summary: summary_of(first),
                rows: written_rows(&ctx.db).await,
            };
            // V13: posts 3, 5 and 11 to 15 and both pages have a body.
            Box::pin(assert_content_normalize_finds_nothing(&ctx, 7, 2)).await;

            let error = try_import(&ctx, paths, "apply", again, SNAPSHOT_AT)
                .await
                .expect_err("the database holds the first import")
                .to_string();
            assert!(
                error.contains("the target table `users` already holds a row"),
                "{error}"
            );
            assert_eq!(
                written_rows(&ctx.db).await,
                one.rows,
                "the refused run changed nothing"
            );
            one
        })
        .await;
        let two = import_into_a_fresh_database(&url, &paths, &second, SNAPSHOT_AT, |_| {}).await;
        for summary in [&summary_of(&dry_run), &one.summary, &two.summary] {
            assert_everything_was_checked(summary);
        }
        for report in [&dry_run, &first, &second] {
            assert_only_the_diffs_hold_words(report);
            for file in ["posts.diff", "pages.diff"] {
                assert_eq!(
                    fs::read(report.join(file)).expect("a diff"),
                    fs::read(dry_run.join(file)).expect("a diff"),
                    "{file}"
                );
            }
        }
        assert_eq!(one.summary["body_checks"], two.summary["body_checks"]);

        // The rows cover every table that has a step, so that no table is
        // compared empty.
        for table in one.summary["tables"].as_array().expect("a list") {
            assert_ne!(table["rows"], 0, "legacy_rows needs a row for {table}");
        }
        let mut run_values =
            run_columns(|value| !matches!(value, RunValue::ContentMac | RunValue::SnapshotAt));
        // The dry run before the first `apply` used ids of the two history
        // tables, and PostgreSQL takes no sequence value back on a rollback.
        // Between two fresh databases these ids are the same (the next test).
        run_values.extend(["activity_log.id", "revisions.id"].map(str::to_owned));
        assert_eq!(
            differing_columns(&one, &two),
            run_values,
            "a value that two runs store differently belongs in RUN_COLUMNS and in \
             data-migration.md §11.2"
        );
        assert_eq!(one.summary["tables"], two.summary["tables"]);
        assert!(
            one.rows["authors"]
                .iter()
                .any(|author| author["name"] == GENERIC_AUTHOR_NAME),
            "both runs added the generic author"
        );
        assert_eq!(one.summary["accounts"], two.summary["accounts"]);
        assert_eq!(one.summary["menu"], two.summary["menu"]);

        // The nightly rehearsal's comparison, and that of two databases.
        compare(&dry_run, &first).await.expect("dry run and apply");
        compare(&first, &second).await.expect("two databases");
    })
    .await;
}

/// Gate G3's comparison (cutover.md §7): an import of a later dump, with
/// another `snapshot_at` and under another deployment's key, stores exactly
/// the values of the run differently, and its report is equal. An editor's
/// change between the two dumps is found by its row.
#[tokio::test]
async fn another_snapshot_and_key_change_only_the_listed_values() {
    let rows = legacy_rows();
    let changed = rows.replace("'Sport', '#333333'", "'Sport', '#343434'");
    assert_ne!(rows, changed);
    let paths = Paths::new();
    write_images(&paths);
    write_resolutions(&paths);
    let [rehearsal, cutover, edited] =
        ["rehearsal", "cutover", "edited"].map(|name| paths.new_report(name));
    let files = (&paths, &rehearsal, &cutover, &edited);
    let (one, two) = with_legacy_rows(&rows, |url| async move {
        let (paths, rehearsal, cutover, _) = files;
        let one = import_into_a_fresh_database(&url, paths, rehearsal, SNAPSHOT_AT, |_| {}).await;
        let two = import_into_a_fresh_database(
            &url,
            paths,
            cutover,
            "2026-10-24T17:01:02Z",
            use_another_key,
        )
        .await;
        (one, two)
    })
    .await;
    assert_eq!(differing_columns(&one, &two), run_columns(|_| true));
    compare(&rehearsal, &cutover)
        .await
        .expect("equal but for the values of the run");

    with_legacy_rows(&changed, |url| async move {
        let (paths, _, _, edited) = files;
        import_into_a_fresh_database(&url, paths, edited, SNAPSHOT_AT, |_| {}).await;
    })
    .await;
    let error = compare(&rehearsal, &edited).await.expect_err("label 3");
    assert!(
        error.contains("DIFFERENT: 1 rows of 1 tables and 0 other members differ"),
        "{error}"
    );
}

/// Writes the posts' index image and gallery below `storage_root`, for V7.
fn write_images(paths: &Paths) {
    let folder = paths.storage_root().join("posts_images");
    fs::create_dir_all(folder.join("index")).expect("posts_images/index");
    fs::write(folder.join("index").join(INDEX_IMAGE), b"an image").expect("an index image");
    for name in GALLERY {
        fs::write(folder.join(name), b"a file").expect("a gallery file");
    }
}

/// Writes the resolution file with D1's shift, D2's generic author, D3's
/// signed image, D5's sentinels, of which the published post gets a date, D6's
/// day, D8's merge of the two equal names and D9's order of the two menu items
/// without a place.
fn write_resolutions(paths: &Paths) {
    fs::write(
        paths.resolutions(),
        format!(
            "version = 1\n[[post_author]]\npost_id = 9\nexpect_author_id = \"none\"\nset_author = \
             \"generic\"\n[[post_index_image]]\npost_id = 5\nexpect_index_image = \
             \"index/{INDEX_IMAGE}\"\n[[label_duplicate]]\nexpect_ids = [1, 2]\nkeep = 1\n\
             [[post_date_shift]]\npost_id = 14\nexpect_date = 2019-05-02\n\
             [[post_sentinel_date]]\npost_id = 12\nexpect_date = 1970-01-01\n\
             [[post_sentinel_date]]\npost_id = 13\nexpect_date = 1970-01-01\n\
             set_date = 2022-06-03\n\
             [[canteen_duplicate]]\ndate = 2021-11-24\nexpect_ids = [21, 22]\nkeep = 21\n\
             [[menu_unpositioned]]\nparent_id = 4\nexpect_null_lft = [7, 9]\nserved_order = [9, \
             7]\n"
        ),
    )
    .expect("resolutions.toml");
}
