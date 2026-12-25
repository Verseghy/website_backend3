//! The Shapes part of the import's report (data-migration.md §11.3, ADR 0019
//! §2) over real runs: a row that matches no rule of §6 stops `apply` before
//! its first table, and a dry run names it with its other problems (ADR 0047).
//! How each shape is counted is tested in `domain::import_mysql::shapes`, and
//! `import_determinism.rs` has every known shape in one source.
//!
//! The values that no run can read at all stop both modes at once
//! (data-migration.md §5.3); the last tests see that such a run names every
//! row with one, once.
//!
//! The rows are invented.

use std::fs;

use serde_json::{Value, json};

use super::import_mysql::{Paths, run_reported, target_row_counts, with_importable_source};

/// A post whose index image has a name that §6.1 does not describe, though a
/// file of that name is there, so that V7 has nothing to say about it.
const UNKNOWN_ROW: &str = "INSERT INTO posts_authors (id, name) VALUES (4, 'Próba Író'); \
     INSERT INTO posts_data (id, title, color, author_id, images, index_image, date, created_at, \
     updated_at, featured, published) VALUES \
     (3, 'Próba', '#111111', 4, '[]', 'index/titkos-kep.jpg', '2023-01-15', \
     '2023-01-14 09:00:00', '2023-01-16 10:30:00', 0, 1)";

/// The line of [`UNKNOWN_ROW`] in the message.
const UNKNOWN_LINE: &str = "\n- posts_data id 3: index_image is not a path index/<32 lower-case \
                            hexadecimal digits>.<extension>";

/// Writes the file that [`UNKNOWN_ROW`] names.
fn write_named_file(paths: &Paths) {
    let folder = paths.storage_root().join("posts_images/index");
    fs::create_dir_all(&folder).expect("posts_images/index");
    fs::write(folder.join("titkos-kep.jpg"), b"an image").expect("the image");
}

/// Both modes refuse the row, each in its way, and neither shows the value.
#[tokio::test]
async fn a_row_that_matches_no_rule_is_refused_by_both_modes() {
    with_importable_source(UNKNOWN_ROW, |ctx, _url| async move {
        for mode in ["dry-run", "apply"] {
            let paths = Paths::new();
            write_named_file(&paths);
            let run = run_reported(&ctx, mode, &paths).await;
            let message = run.error.expect("an unknown shape");
            assert!(
                message.starts_with("1 legacy row holds a value of a form")
                    && message.ends_with(UNKNOWN_LINE),
                "{mode}: {message}"
            );
            assert_eq!(
                run.summary["shapes"]["unknown"],
                json!([{
                    "table": "posts_data", "id": 3, "column": "index_image",
                    "expected": "a path index/<32 lower-case hexadecimal digits>.<extension>",
                }]),
                "{mode}"
            );
            // `apply` stops before its first table; the dry run goes through
            // every step, with every check, and fails at its end.
            let tables = run.summary["tables"].as_array().expect("a list").len();
            assert_eq!(tables, if mode == "apply" { 0 } else { 14 }, "{mode}");
            let v8 = &run.summary["checks"][7]["outcome"];
            assert_eq!(
                v8,
                if mode == "apply" { "not_run" } else { "passed" },
                "{mode}"
            );
            // Only the dry run read the bodies, so `apply` has no count of
            // their shapes.
            let named_references = &run.summary["shapes"]["known"][0]["rows"];
            let expected = if mode == "apply" {
                Value::Null
            } else {
                json!(0)
            };
            assert_eq!(*named_references, expected, "{mode}");
            for text in [
                &message,
                &run.markdown,
                &run.sheet,
                &run.summary.to_string(),
            ] {
                assert!(!text.contains("titkos"), "{mode}: {text}");
            }
            for (table, rows) in target_row_counts(&ctx.db).await {
                assert_eq!(rows, 0, "{mode}: {table}");
            }
        }
    })
    .await;
}

/// A dry run over the row of [`UNKNOWN_ROW`] and a missing file fails with
/// both, so that one night shows everything.
#[tokio::test]
async fn an_unknown_shape_is_collected_with_the_other_problems() {
    with_importable_source(UNKNOWN_ROW, |ctx, _url| async move {
        // Nobody wrote the file.
        let run = run_reported(&ctx, "dry-run", &Paths::new()).await;
        let message = run.error.expect("two problems");
        assert!(message.starts_with("V7 failed: 1 file"), "{message}");
        assert!(message.ends_with(UNKNOWN_LINE), "{message}");
    })
    .await;
}

/// Rows with a value that nothing can read, in tables of several steps, in
/// several tables of one step (the accounts, the canteen, the pages with the
/// menu), and two in the menu, which two steps read. The dish 5 has a second
/// such value, in `created_at`, and the post 5 has none.
const UNREADABLE_ROWS: &str = "SET SESSION sql_mode = ''; \
     INSERT INTO users (id, name, email, password) VALUES \
     (6, CONCAT('Tit', CHAR(0), 'kos'), 'elek@example.test', 'x'); \
     INSERT INTO model_has_roles (role_id, model_type, model_id) VALUES \
     (2, CONCAT('Tit', CHAR(0), 'kos'), 30); \
     INSERT INTO model_has_permissions (permission_id, model_type, model_id) VALUES \
     (1, CONCAT('Tit', CHAR(0), 'kos'), 31); \
     INSERT INTO posts_labels (id, name, color) VALUES \
     (4, CONCAT('Tit', CHAR(0), 'kos'), '#111111'); \
     INSERT INTO posts_data (id, title, color, images, created_at, updated_at, featured, \
     published) VALUES \
     (3, 'Próba', '#111111', '[]', '2023-01-14 09:00:00', '2023-01-16 10:30:00', 2, 0), \
     (5, 'Jó', '#111111', '[]', '2023-01-14 09:00:00', '2023-01-16 10:30:00', 0, 0), \
     (8, 'Próba', '#111111', '[]', '2023-01-14 09:00:00', '2023-01-16 10:30:00', 0, 7); \
     INSERT INTO canteen_menus (id, menu, type, created_at, updated_at) VALUES \
     (5, CONCAT('Tit', CHAR(0), 'kos'), 0, '0000-00-00 00:00:00', '2019-08-29 06:00:30'); \
     INSERT INTO canteen_data (id, date, created_at, updated_at) VALUES \
     (9, '0000-00-00', '2019-08-30 08:15:00', '2019-08-30 08:15:30'); \
     INSERT INTO events_data (id, date_from, date_to, title, color, created_at, updated_at) \
     VALUES (7, '2026-06-14 10:00:00', '0000-00-00 00:00:00', 'Évzáró', '#444444', \
     '2026-05-01 10:00:00', '2026-05-01 10:00:00'); \
     INSERT INTO pages (id, template, name, title, slug, content, extras, created_at, \
     updated_at) VALUES (13, 'page', 'Házirend', CONCAT('Tit', CHAR(0), 'kos'), 'hazirend', \
     '', '{}', '2020-01-08 09:00:00', '2023-05-04 10:20:30'); \
     INSERT INTO menu_items (id, name, type, link, lft) VALUES \
     (4, CONCAT('Tit', CHAR(0), 'kos'), 'internal_link', '/a', 1), \
     (9, 'Menza', 'internal_link', CONCAT('Tit', CHAR(0), 'kos'), 3)";

/// The rows of [`UNREADABLE_ROWS`], each with the column that names it, in the
/// order in which the run decodes the tables.
const UNREADABLE: [(&str, &str); 12] = [
    ("`users`, id 6", "`name`"),
    ("`model_has_roles`, role_id 2, model_id 30", "`model_type`"),
    (
        "`model_has_permissions`, permission_id 1, model_id 31",
        "`model_type`",
    ),
    ("`posts_labels`, id 4", "`name`"),
    ("`posts_data`, id 3", "`featured`"),
    ("`posts_data`, id 8", "`published`"),
    ("`canteen_menus`, id 5", "`menu`"),
    ("`canteen_data`, id 9", "`date`"),
    ("`events_data`, id 7", "`date_to`"),
    ("`pages`, id 13", "`title`"),
    ("`menu_items`, id 4", "`name`"),
    ("`menu_items`, id 9", "`link`"),
];

/// Values that nothing can read stop both modes before the first table, as
/// §5.3 has it, and one run names every row with one, whatever step or table it
/// belongs to: once, by its first such column, and without the value.
#[tokio::test]
async fn one_run_names_every_row_that_cannot_be_read_once() {
    with_importable_source(UNREADABLE_ROWS, |ctx, _url| async move {
        for mode in ["dry-run", "apply"] {
            let run = run_reported(&ctx, mode, &Paths::new()).await;
            let message = run.error.expect("rows that cannot be read");
            assert_eq!(
                message.lines().count(),
                UNREADABLE.len(),
                "{mode}: {message}"
            );
            for (line, (row, column)) in message.lines().zip(UNREADABLE) {
                let named = format!("the legacy table {row}, column {column}: ");
                assert!(line.contains(&named), "{mode}: {named} in {line}");
            }
            assert!(!message.contains("kos"), "{mode}: {message}");
            assert_eq!(run.summary["tables"], json!([]), "{mode}");
            assert_eq!(run.summary["shapes"], Value::Null, "{mode}");
        }
    })
    .await;
}

/// The error of a dry run over the page 13, whose `template` breaks a rule of
/// §6.10, and `rows`.
async fn error_beside_a_broken_page(rows: &str) -> String {
    let rows = format!(
        "INSERT INTO pages (id, template, name, title, slug, content, extras, created_at, \
         updated_at) VALUES (13, 'other', 'Házirend', 'Házirend', 'hazirend', '', \
         '{{\"meta_title\": null, \"meta_keywords\": null, \"meta_description\": null}}', \
         '2020-01-08 09:00:00', '2023-05-04 10:20:30'); {rows}"
    );
    with_importable_source(&rows, |ctx, _url| async move {
        let run = run_reported(&ctx, "dry-run", &Paths::new()).await;
        run.error.expect("a broken page")
    })
    .await
}

/// A page that breaks a rule about the dropped columns (§6.10) is named beside
/// a row of another table that cannot be read. While a page itself cannot be
/// read, the rule waits (§4.2): the message names that page alone.
#[tokio::test]
async fn a_broken_page_is_named_once_every_page_can_be_read() {
    const BROKEN: &str = "\n- `template` is not `page`: `pages` id 13";
    let message = error_beside_a_broken_page(
        "INSERT INTO menu_items (id, name, type, link, lft) VALUES \
         (4, CONCAT('Tit', CHAR(0), 'kos'), 'internal_link', '/a', 1)",
    )
    .await;
    assert!(message.contains(BROKEN), "{message}");
    assert!(message.contains("`menu_items`, id 4"), "{message}");

    let message = error_beside_a_broken_page(
        "INSERT INTO pages (id, template, name, title, slug, content, extras, created_at, \
         updated_at) VALUES (14, 'page', 'Menza', CONCAT('Tit', CHAR(0), 'kos'), 'menza', '', \
         '{}', '2020-01-08 09:00:00', '2023-05-04 10:20:30')",
    )
    .await;
    assert!(
        message.starts_with(
            "refusing to import: the legacy table `pages`, id 14, column `title`: the text holds"
        ) && message.lines().count() == 1,
        "{message}"
    );
}
