//! V12 (data-migration.md §10, §11.2, §12): two imports of one source write
//! the same data, and their reports say so. The runs here cover every table
//! that the import writes, on two or three fresh databases.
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
use serde_json::Value;

use super::{
    import_mysql::{Paths, run, start, with_source},
    legacy_rows::with_legacy_rows,
};
use crate::support::with_app_at;

/// The index image of every published post.
const INDEX_IMAGE: &str = "0123456789abcdef0123456789abcdef.jpg";

/// Rows for every table that the import writes, with a row for each value of
/// the run: an account and a menu item without timestamps, a post without a
/// preview token, and a post and a page with a body. A body of each is
/// rewritten, so that a post and a page have both import revisions; two
/// labels have one name, which D8 merges, and two menu items have no place,
/// which D9 orders. Post 9 has no author, so that D2 adds the generic one, a
/// row that both runs must create alike, and post 5 has the index image that
/// its D3 entry pins.
fn legacy_rows() -> String {
    let hash = bcrypt::hash_with_result("egy jelszó 2026", 10)
        .expect("bcrypt hash")
        .format_for_version(Version::TwoY);
    let token = |unit: &str| unit.chars().cycle().take(80).collect::<String>();
    let (first, second, third) = (token("Ab3x9Z"), token("Cd4y8W"), token("Ef5z7V"));
    format!(
        "INSERT INTO users (id, name, email, password, created_at, updated_at) VALUES \
         (5, 'Próba Elek', 'elek@example.test', '{hash}', NULL, NULL), \
         (30, 'Próba Éva', 'eva@example.test', '{hash}', '2021-07-01 10:00:00', \
         '2022-07-01 10:00:00'); \
         INSERT INTO model_has_roles (role_id, model_type, model_id) VALUES \
         (4, 'App\\\\User', 5), (2, 'App\\\\User', 30); \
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
         '2022-04-11', '2022-04-11 12:00:00', '2022-04-11 12:00:00', 0, 1, '{third}'); \
         INSERT INTO posts_pivot_labels_data (labels_id, posts_id) VALUES (1, 3), (2, 3), (3, 5); \
         INSERT INTO canteen_menus (id, menu, type, created_at, updated_at) VALUES \
         (1, 'Gulyásleves', 0, '2019-08-29 06:00:00', '2019-08-29 06:00:30'), \
         (2, 'Rántott sajt', 1, '2019-08-29 06:01:00', '2019-08-29 06:01:00'); \
         INSERT INTO canteen_data (id, date, created_at, updated_at) VALUES \
         (11, '2019-09-02', '2019-08-30 08:15:00', '2019-08-30 08:15:30'); \
         INSERT INTO canteen_pivot_menus_data (data_id, menu_id) VALUES (11, 1), (11, 2); \
         INSERT INTO events_data (id, date_from, date_to, title, description, color, created_at, \
         updated_at) VALUES (7, '2026-06-14 10:00:00', '2026-06-14 12:00:00', 'Évzáró', NULL, \
         '#444444', '2026-05-01 10:00:00', '2026-05-01 10:00:00'); \
         INSERT INTO colleagues_data (id, name, jobs, category) VALUES \
         (9, 'Próba Tanár', 'magyar', 1); \
         INSERT INTO pages (id, template, name, title, slug, content, extras, created_at, \
         updated_at) VALUES (13, 'page', 'Házirend <-- új', 'Házirend', 'hazirend', \
         '<p>H&aacute;zirend</p>', '{{\"meta_title\": null, \"meta_keywords\": null, \
         \"meta_description\": null}}', '2020-01-08 09:00:00', '2023-05-04 10:20:30'); \
         INSERT INTO menu_items (id, name, type, link, page_id, parent_id, lft, created_at, \
         updated_at) VALUES (4, 'Csoport', 'page_link', NULL, 13, NULL, 1, \
         '2020-01-08 09:00:00', '2023-05-04 10:20:30'), (9, 'Később', 'internal_link', '/kesobb', \
         1, 4, NULL, NULL, NULL), (7, 'Még később', 'internal_link', '/meg-kesobb', NULL, 4, \
         NULL, '2023-06-01 08:00:00', '2023-06-01 08:00:00');"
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

/// Runs the import in `mode` with the report directory `report`.
async fn import(ctx: &AppContext, paths: &Paths, mode: &str, report: &Path, snapshot_at: &str) {
    let mut arguments = paths.arguments();
    for (name, value) in [
        ("mode", mode),
        ("report", &report.to_string_lossy()),
        ("snapshot_at", snapshot_at),
    ] {
        arguments.insert(name.to_owned(), value.to_owned());
    }
    run(ctx, arguments)
        .await
        .unwrap_or_else(|error| panic!("{mode}: {error}"));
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
        let summary = fs::read_to_string(report.join("summary.json")).expect("summary.json");
        Import {
            summary: serde_json::from_str(&summary).expect("JSON"),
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

/// V12: a dry run and then `apply` on one database, and `apply` on another
/// fresh one, over one source, resolution file and `snapshot_at`. The three
/// reports are equal by `compare_import_reports`, and the two databases hold
/// the same but for the values of the run.
#[tokio::test]
async fn two_imports_of_one_source_differ_only_in_the_listed_values_of_the_run() {
    with_legacy_rows(&legacy_rows(), |url| async move {
        let paths = Paths::new();
        write_index_image(&paths);
        write_resolutions(&paths);
        let [dry_run, first, second] =
            ["dry-run", "first", "second"].map(|name| paths.new_report(name));
        let files = (&paths, &url, &dry_run, &first);

        let one = with_app_at(start(), |_router, ctx, _clock| async move {
            let (paths, url, dry_run, first) = files;
            let ctx = with_source(&ctx, url);
            import(&ctx, paths, "dry-run", dry_run, SNAPSHOT_AT).await;
            for (table, rows) in written_rows(&ctx.db).await {
                assert_eq!(rows, Vec::<Value>::new(), "the dry run wrote into {table}");
            }
            import(&ctx, paths, "apply", first, SNAPSHOT_AT).await;
            let summary = fs::read_to_string(first.join("summary.json")).expect("summary.json");
            Import {
                summary: serde_json::from_str(&summary).expect("JSON"),
                rows: written_rows(&ctx.db).await,
            }
        })
        .await;
        let two = import_into_a_fresh_database(&url, &paths, &second, SNAPSHOT_AT, |_| {}).await;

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
    write_index_image(&paths);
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

/// Writes the posts' index image below `storage_root`, for V7.
fn write_index_image(paths: &Paths) {
    let folder = paths.storage_root().join("posts_images/index");
    fs::create_dir_all(&folder).expect("posts_images/index");
    fs::write(folder.join(INDEX_IMAGE), b"an image").expect("an index image");
}

/// Writes the resolution file with D2's generic author, D3's signed image,
/// D8's merge of the two equal names and D9's order of the two menu items
/// without a place.
fn write_resolutions(paths: &Paths) {
    fs::write(
        paths.resolutions(),
        format!(
            "version = 1\n[[post_author]]\npost_id = 9\nexpect_author_id = \"none\"\nset_author = \
             \"generic\"\n[[post_index_image]]\npost_id = 5\nexpect_index_image = \
             \"index/{INDEX_IMAGE}\"\n[[label_duplicate]]\nexpect_ids = [1, 2]\nkeep = 1\n\
             [[menu_unpositioned]]\nparent_id = 4\nexpect_null_lft = [7, 9]\nserved_order = [9, \
             7]\n"
        ),
    )
    .expect("resolutions.toml");
}
