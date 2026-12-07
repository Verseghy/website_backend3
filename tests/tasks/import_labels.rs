//! The labels step of the `import_mysql` task (data-migration.md §6.2), run
//! as Loco runs the task, from a legacy MySQL database with synthetic rows
//! into the test's own database: the imported labels with their revisions,
//! activity entry and sequence, the rows that a dry run collects and at which
//! `apply` stops, and a legacy value that stops both.
//!
//! These are the import's first runs over rows, so they also cover what the
//! empty compose source cannot: the refusal of a second run by the imported
//! table itself. `posts_labels` has no write-instant columns, so the refusal
//! of an early `snapshot_at` waits for a table that has them.

use std::fs;

use backend3::{
    domain::{import_mysql::resolutions::FileDigest, labels::LabelRevision},
    models::{activity_log, labels, revisions},
};
use loco_rs::app::AppContext;
use sea_orm::{EntityTrait, QueryOrder};
use serde_json::{Value, json};

use super::{
    import_mysql::{Paths, run, start, target_row_counts, with_source},
    legacy_rows::with_legacy_rows,
};
use crate::support::with_app_at;

/// Runs the task in `mode`, and returns its error, if any, with the run's
/// `summary.json` and `report.md`.
async fn import(ctx: &AppContext, mode: &str) -> (Option<String>, Value, String) {
    let paths = Paths::new();
    let mut arguments = paths.arguments();
    arguments.insert("mode".to_owned(), mode.to_owned());
    let error = run(ctx, arguments).await.err();
    let read = |file: &str| fs::read_to_string(paths.report().join(file)).expect(file);
    (
        error.map(|error| error.to_string()),
        serde_json::from_str(&read("summary.json")).expect("JSON"),
        read("report.md"),
    )
}

#[tokio::test]
async fn apply_imports_the_labels_verbatim_with_the_snapshot_instant() {
    // Ids with gaps, rows out of id order, a name to keep untrimmed, one over
    // the admin's limit, and an AUTO_INCREMENT above every row: label 41 was
    // deleted.
    let long = "Nagyon hosszú címkenév ".repeat(4);
    let rows = format!(
        "INSERT INTO posts_labels (id, name, color) VALUES (9, ' Őszi  hírek 😀 ', '#1e88E5'), \
         (2, 'Versenyek &amp; sport', '#ABCDEF'), (12, '{long}', '#000000'); \
         ALTER TABLE posts_labels AUTO_INCREMENT = 42;"
    );
    let legacy = [
        (2, "Versenyek &amp; sport", "#ABCDEF"),
        (9, " Őszi  hírek 😀 ", "#1e88E5"),
        (12, long.as_str(), "#000000"),
    ];
    with_legacy_rows(&rows, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let ctx = with_source(&ctx, &url);
            let (error, dry_run, _) = import(&ctx, "dry-run").await;
            assert_eq!(error, None);
            for (table, rows) in target_row_counts(&ctx.db).await {
                assert_eq!(rows, 0, "the dry run left a row in {table}");
            }
            let (error, summary, markdown) = import(&ctx, "apply").await;
            assert_eq!(error, None);

            let imported = labels::Entity::find()
                .order_by_asc(labels::Column::Id)
                .all(&ctx.db)
                .await
                .expect("the labels");
            assert_eq!(
                imported
                    .iter()
                    .map(|label| (label.id, label.name.as_str(), label.color.as_str()))
                    .collect::<Vec<_>>(),
                legacy
            );
            for label in &imported {
                assert_eq!(label.created_at.to_rfc3339(), "2026-10-23T17:01:02+00:00");
                assert_eq!(label.updated_at, label.created_at);
                assert_eq!(
                    (
                        label.created_by,
                        label.updated_by,
                        label.deleted_at,
                        label.deleted_by
                    ),
                    (None, None, None, None)
                );
                let history = revisions::Model::for_record(&ctx.db, "labels", label.id)
                    .await
                    .expect("revisions");
                assert_eq!(history.len(), 1, "label {}", label.id);
                assert_eq!(history[0].reason, "import");
                assert_eq!(
                    history[0].read_snapshot::<LabelRevision>(),
                    Ok(label.revision_snapshot())
                );
            }

            let entries = activity_log::Entity::find()
                .all(&ctx.db)
                .await
                .expect("entries");
            assert_eq!(entries.len(), 1);
            let details = entries[0].details.as_ref().expect("details");
            assert_eq!(
                (&details["source_rows"], &details["rows"]),
                (&json!(3), &json!(3))
            );
            assert_eq!(
                details["resolutions_sha256"],
                FileDigest::of(b"version = 1\n").to_string()
            );

            // Both runs report the same tables (data-migration.md §11.2).
            assert_eq!(summary["tables"], dry_run["tables"]);
            assert_eq!(
                summary["tables"],
                json!([{
                    "table": "labels", "source_table": "posts_labels", "source_rows": 3,
                    "rows": 3, "dropped": [], "refused": [], "next_id": 42,
                    "exempted": [{
                        "row": "id 12", "field": "name", "exemption": "length_limit",
                        "detail": "91 characters, over the limit of 64",
                    }],
                    "checks": { "V1": "passed", "V2": "passed", "V3": "passed" },
                }])
            );
            assert!(
                markdown.contains(
                    "| labels | posts\\_labels | 3 | 3 | 0 | 0 | 42 | passed | passed | passed |"
                ),
                "{markdown}"
            );

            let (error, _, _) = import(&ctx, "apply").await;
            let message = error.expect("a second run");
            assert!(
                message.starts_with(
                    "refusing to import: the target table `labels` already holds a row."
                ),
                "{message}"
            );
        })
        .await;
    })
    .await;
}

/// Two labels that the target refuses: a dry run names both in its error and
/// its report and fails at its end; `apply` stops at the first. Neither
/// leaves a row.
#[tokio::test]
async fn a_dry_run_names_both_refused_labels_and_apply_stops_at_the_first() {
    let rows = "INSERT INTO posts_labels (id, name, color) VALUES (1, 'Hírek', '#111111'), \
                (2, 'Sport', 'piros'), (3, 'hírek', '#333333'), (4, 'Versenyek', '#444444');";
    with_legacy_rows(rows, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let ctx = with_source(&ctx, &url);
            let (error, summary, markdown) = import(&ctx, "dry-run").await;
            let message = error.expect("a dry run with refused rows fails");
            assert_eq!(
                message,
                "a rule of the target refuses 2 rows (data-migration.md §4.2, §11.1). An apply \
                 run stops at the first; this dry run went on without them, and the Tables part \
                 of the report lists every one:\n\
                 - `labels` id 2 is refused by field rule: color is not a colour of the form \
                 #rrggbb\n\
                 - `labels` id 3 is refused by UNIQUE labels_live_lower_name_key"
            );
            assert_eq!(summary["outcome"], "failed");
            assert_eq!(summary["error"], message.as_str());
            let table = &summary["tables"][0];
            assert_eq!((&table["source_rows"], &table["rows"]), (&json!(4), &json!(2)));
            assert_eq!(
                table["refused"],
                json!([
                    { "row": "id 2", "rule": "field rule: color is not a colour of the form #rrggbb" },
                    { "row": "id 3", "rule": "UNIQUE labels_live_lower_name_key" },
                ])
            );
            assert!(
                markdown.contains("| labels | id 3 | UNIQUE labels\\_live\\_lower\\_name\\_key |"),
                "{markdown}"
            );

            let (error, summary, _) = import(&ctx, "apply").await;
            let message = error.expect("apply stops");
            assert!(
                message.starts_with("refusing to import: `labels` id 2 is refused by field rule"),
                "{message}"
            );
            assert!(!message.contains("id 3"), "{message}");
            assert_eq!(summary["tables"][0]["checks"]["V1"], "not_run");
            for (table, rows) in target_row_counts(&ctx.db).await {
                assert_eq!(rows, 0, "{table}");
            }
        })
        .await;
    })
    .await;
}

/// A value that breaks a global rule of data-migration.md §5.3 stops a dry
/// run too, naming table, row and column, and never the value.
#[tokio::test]
async fn a_label_with_u0000_in_its_name_stops_both_modes() {
    let rows = "INSERT INTO posts_labels (id, name, color) VALUES (1, 'Hírek', '#111111'), \
                (5, CONCAT('Titok', CHAR(0)), '#222222');";
    with_legacy_rows(rows, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let ctx = with_source(&ctx, &url);
            for mode in ["dry-run", "apply"] {
                let (error, summary, markdown) = import(&ctx, mode).await;
                let message = error.expect(mode);
                assert!(
                    message.starts_with(
                        "refusing to import: the legacy table `posts_labels`, id 5, column \
                         `name`: the text holds the character U+0000"
                    ),
                    "{message}"
                );
                assert!(!message.contains("Titok"), "{message}");
                // The session ended, and no table was written.
                assert_eq!(summary["source"]["fingerprint"], "matched", "{mode}");
                assert_eq!(summary["tables"], json!([]), "{mode}");
                assert!(
                    markdown.contains("The run stopped before it wrote a table"),
                    "{markdown}"
                );
            }
        })
        .await;
    })
    .await;
}
