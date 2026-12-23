//! The labels step of the `import_mysql` task (data-migration.md §6.2), run
//! as Loco runs the task, from a legacy MySQL database with synthetic rows
//! into the test's own database: the imported labels with their revisions,
//! activity entry and sequence, D8's merge of the labels with equal names
//! (§8.1), the problems that a dry run collects and at which `apply` stops,
//! and a legacy value that stops both.
//!
//! These are the import's first runs over rows, so they also cover what the
//! empty compose source cannot: the refusal of a second run by the imported
//! table itself. `posts_labels` has no write-instant columns, so the refusal
//! of an early `snapshot_at` waits for a table that has them.

use std::fs;

use backend3::{
    domain::{
        activity::Actor,
        import_mysql::resolutions::FileDigest,
        labels::{LabelInput, LabelRevision},
    },
    models::{activity_log, labels, revisions},
};
use loco_rs::{app::AppContext, model::ModelError};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder, TransactionTrait};
use serde_json::{Value, json};

use super::{
    import_mysql::{Paths, Run, run_reported, start, target_row_counts, with_source},
    legacy_rows::with_legacy_rows,
};
use crate::support::with_app_at;

/// Runs the task in `mode` with the resolution entries `entries`.
async fn import_with(ctx: &AppContext, mode: &str, entries: &str) -> Run {
    let paths = Paths::new();
    fs::write(paths.resolutions(), format!("version = 1\n{entries}")).expect("resolutions");
    run_reported(ctx, mode, &paths).await
}

/// Runs the task in `mode` with the empty resolution list.
async fn import(ctx: &AppContext, mode: &str) -> Run {
    import_with(ctx, mode, "").await
}

/// The details of the one `import` activity entry of `labels`.
async fn labels_entry(ctx: &AppContext) -> Value {
    let mut entries = activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("labels"))
        .all(&ctx.db)
        .await
        .expect("entries");
    assert_eq!(entries.len(), 1, "one entry per table");
    entries.remove(0).details.expect("details")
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
            let dry_run = import(&ctx, "dry-run").await;
            assert_eq!(dry_run.error, None);
            for (table, rows) in target_row_counts(&ctx.db).await {
                assert_eq!(rows, 0, "the dry run left a row in {table}");
            }
            let run = import(&ctx, "apply").await;
            assert_eq!(run.error, None);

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

            let details = labels_entry(&ctx).await;
            assert_eq!(
                (&details["source_rows"], &details["rows"]),
                (&json!(3), &json!(3))
            );
            assert_eq!(
                details["resolutions_sha256"],
                FileDigest::of(b"version = 1\n").to_string()
            );

            // Both runs report the same tables (data-migration.md §11.2).
            assert_eq!(run.summary["tables"], dry_run.summary["tables"]);
            assert_eq!(
                run.table_without_digests("labels"),
                json!({
                    "table": "labels", "source_table": "posts_labels", "source_rows": 3,
                    "rows": 3, "dropped": [], "dropped_rows": 0, "merged": [], "refused": [],
                    "next_id": 42,
                    "exempted": [{
                        "row": "id 12", "field": "name", "exemption": "length_limit",
                        "detail": "91 characters, over the limit of 64",
                    }],
                    "checks": { "V1": "passed", "V2": "passed", "V3": "passed", "V4": "passed" },
                    "files": null,
                })
            );
            assert!(
                run.markdown.contains(
                    "| labels | posts\\_labels | 3 | 3 | 0 | 0 | 42 | passed | passed | passed | passed | - |"
                ),
                "{}",
                run.markdown
            );

            let message = import(&ctx, "apply").await.error.expect("a second run");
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
///
/// The second is the live-name index's: U+2C60 and U+2C61 are a case pair of
/// Unicode 5.0, which PostgreSQL folds and the older legacy collation tells
/// apart, so D8 does not merge them.
#[tokio::test]
async fn a_dry_run_names_both_refused_labels_and_apply_stops_at_the_first() {
    let rows = "INSERT INTO posts_labels (id, name, color) VALUES (1, '\u{2c60}', '#111111'), \
                (2, 'Sport', 'piros'), (3, '\u{2c61}', '#333333'), (4, 'Versenyek', '#444444');";
    with_legacy_rows(rows, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let ctx = with_source(&ctx, &url);
            let run = import(&ctx, "dry-run").await;
            let message = run.error.clone().expect("a dry run with refused rows fails");
            assert_eq!(
                message,
                "a rule of the target refuses 2 rows (data-migration.md §4.2, §11.1). An apply \
                 run stops at the first; this dry run went on without them, and the Tables part \
                 of the report lists every one:\n\
                 - `labels` id 2 is refused by field rule: color is not a colour of the form \
                 #rrggbb\n\
                 - `labels` id 3 is refused by UNIQUE labels_live_lower_name_key"
            );
            assert_eq!(run.summary["defects"]["records"], json!([]));
            assert_eq!(run.summary["outcome"], "failed");
            assert_eq!(run.summary["error"], message.as_str());
            let table = run.table("labels");
            assert_eq!((&table["source_rows"], &table["rows"]), (&json!(4), &json!(2)));
            assert_eq!(
                table["refused"],
                json!([
                    { "row": "id 2", "rule": "field rule: color is not a colour of the form #rrggbb" },
                    { "row": "id 3", "rule": "UNIQUE labels_live_lower_name_key" },
                ])
            );
            assert!(
                run.markdown
                    .contains("| labels | id 3 | UNIQUE labels\\_live\\_lower\\_name\\_key |"),
                "{}",
                run.markdown
            );

            let run = import(&ctx, "apply").await;
            let message = run.error.clone().expect("apply stops");
            assert!(
                message.starts_with("refusing to import: `labels` id 2 is refused by field rule"),
                "{message}"
            );
            assert!(!message.contains("id 3"), "{message}");
            assert_eq!(run.table("labels")["checks"]["V1"], "not_run");
            for (table, rows) in target_row_counts(&ctx.db).await {
                assert_eq!(rows, 0, "{table}");
            }
        })
        .await;
    })
    .await;
}

/// Two groups of labels with equal names under the legacy collation, which
/// ignores case, accents and trailing spaces, and a label of its own. Label 9
/// has the most posts of its group; 5 and 31 tie in theirs, above 22. The
/// posts are drafts with a body, which no rule of the posts lists.
const DUPLICATES: &str = "INSERT INTO posts_data (id, title, color, content, images, created_at, \
    updated_at, featured, published) VALUES \
    (1, 'Egy', '#111111', '<p>Hír</p>', '[]', '2020-01-01', '2020-01-01', 0, 0), \
    (2, 'Kettő', '#111111', '<p>Hír</p>', '[]', '2020-01-01', '2020-01-01', 0, 0), \
    (3, 'Három', '#111111', '<p>Hír</p>', '[]', '2020-01-01', '2020-01-01', 0, 0), \
    (4, 'Négy', '#111111', '<p>Hír</p>', '[]', '2020-01-01', '2020-01-01', 0, 0); \
    INSERT INTO posts_labels (id, name, color) VALUES \
    (4, 'Filozófia', '#111111'), (9, 'filozofia ', '#222222'), \
    (5, 'környezetvédelem', '#333333'), (22, 'Környezetvédelem', '#444444'), \
    (31, 'KORNYEZETVEDELEM', '#555555'), (20, 'Sport', '#666666'); \
    INSERT INTO posts_pivot_labels_data (labels_id, posts_id) VALUES \
    (4, 1), (9, 1), (9, 2), (5, 1), (5, 3), (31, 2), (31, 3), (22, 4), \
    (20, 1), (20, 2), (20, 3);";

/// The committed labels: id, name and colour, in id order.
async fn imported_labels(ctx: &AppContext) -> Vec<(i64, String, String)> {
    labels::Entity::find()
        .order_by_asc(labels::Column::Id)
        .all(&ctx.db)
        .await
        .expect("the labels")
        .into_iter()
        .map(|label| (label.id, label.name, label.color))
        .collect()
}

/// data-migration.md §8.1, D8, and parity LBL-03: each group becomes the
/// label that its signed entry keeps, here never the proposed one, with its
/// name and colour. The merge map is in the report, no merged id is issued
/// again, and a name is unique from then on.
#[tokio::test]
async fn apply_merges_the_duplicate_names_as_signed() {
    let entries = "[[label_duplicate]]\nexpect_ids = [9, 4]\nkeep = 4\n\
                   [[label_duplicate]]\nexpect_ids = [5, 22, 31]\nkeep = 22\n";
    with_legacy_rows(DUPLICATES, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let ctx = with_source(&ctx, &url);
            let run = import_with(&ctx, "apply", entries).await;
            assert_eq!(run.error, None);
            let label = |id, name: &str, color: &str| (id, name.to_owned(), color.to_owned());
            assert_eq!(
                imported_labels(&ctx).await,
                [
                    label(4, "Filozófia", "#111111"),
                    label(20, "Sport", "#666666"),
                    label(22, "Környezetvédelem", "#444444"),
                ]
            );

            assert_eq!(
                run.table_without_digests("labels"),
                json!({
                    "table": "labels", "source_table": "posts_labels", "source_rows": 6,
                    "rows": 3, "dropped": [5, 9, 31], "dropped_rows": 3,
                    "merged": [
                        { "id": 5, "into": 22 }, { "id": 9, "into": 4 },
                        { "id": 31, "into": 22 },
                    ],
                    "refused": [], "exempted": [], "next_id": 32, "files": null,
                    "checks": { "V1": "passed", "V2": "passed", "V3": "passed", "V4": "passed" },
                })
            );
            assert!(
                run.markdown.contains(
                    "\n| Table | Merged row | Kept row |\n|---|---|---|\n\
                     | labels | id 5 | id 22 |\n| labels | id 9 | id 4 |\n\
                     | labels | id 31 | id 22 |\n"
                ),
                "{}",
                run.markdown
            );
            let outcomes: Vec<&Value> = run.summary["defects"]["records"]
                .as_array()
                .expect("a list")
                .iter()
                .map(|record| &record["outcome"])
                .collect();
            assert_eq!(outcomes, ["covered", "covered"]);
            assert_eq!(
                run.summary["defects"]["records"][0]["paths"],
                json!(["/search/label/4", "/search/label/9"])
            );
            assert_eq!(
                labels_entry(&ctx).await["resolved"],
                json!({ "D8": [4, 5, 9, 22, 31] })
            );

            // The sheet shows the groups, the public page of each label (ADR
            // 0052) and the kept labels, never a name.
            assert!(
                run.sheet.contains(
                    "\n## D8: Többször szereplő címkenevek\n\n\
                     | Azonosítók | Megnyitás az élő honlapon | Javasolt megoldás |\n\
                     |---|---|---|\n| 4, 9 | /search/label/4, /search/label/9 | 4 |\n\
                     | 5, 22, 31 | /search/label/5, /search/label/22, /search/label/31 | 22 |\n\n"
                ),
                "{}",
                run.sheet
            );
            for text in [&run.sheet, &run.markdown] {
                assert!(!text.to_lowercase().contains("filoz"), "{text}");
            }

            let txn = ctx.db.begin().await.expect("a transaction");
            let again = LabelInput::check("FILOZÓFIA", "#777777").expect("valid");
            let refused = labels::Model::create(&txn, Actor::System, &again, None).await;
            assert!(
                matches!(refused, Err(ModelError::EntityAlreadyExists)),
                "{refused:?}"
            );
        })
        .await;
    })
    .await;
}

/// One group that no entry covers, and one whose entry was signed before
/// label 31 joined it: a dry run merges both as proposed (the most posts, on
/// a tie the lowest id), lists both and fails at its end; `apply` stops at
/// the first. Neither leaves a row.
#[tokio::test]
async fn an_uncovered_and_a_changed_group_fail_a_dry_run_and_stop_apply() {
    let changed = "[[label_duplicate]]\nexpect_ids = [5, 22]\nkeep = 22\n";
    let uncovered = "D8 label group 4 is not covered by the resolution file (its source value is \
                     [4, 9]): add a label_duplicate entry for it once the editors have signed it \
                     (data-migration.md §8.2)";
    let mismatch = "D8 label group 5: the precondition of label_duplicate[1] does not hold: \
                    expect_ids is [5, 22], but the source has [5, 22, 31]. The row changed since \
                    the sign-off: sign the entry again (data-migration.md §8.2)";
    with_legacy_rows(DUPLICATES, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let ctx = with_source(&ctx, &url);
            let run = import_with(&ctx, "dry-run", changed).await;
            let message = run.error.clone().expect("the dry run fails at its end");
            assert!(
                message.starts_with("the run found 2 defect problems"),
                "{message}"
            );
            assert!(
                message.ends_with(&format!("\n- {uncovered}\n- {mismatch}")),
                "{message}"
            );
            let table = run.table("labels");
            assert_eq!((&table["rows"], &table["refused"]), (&json!(3), &json!([])));
            assert_eq!(
                table["merged"],
                json!([
                    { "id": 4, "into": 9 }, { "id": 22, "into": 5 }, { "id": 31, "into": 5 },
                ])
            );
            assert!(
                run.sheet.contains(
                    "\n| 4, 9 | /search/label/4, /search/label/9 | 9 |\n\
                     | 5, 22, 31 | /search/label/5, /search/label/22, /search/label/31 | 5 |\n\n"
                ),
                "{}",
                run.sheet
            );

            // Each problem stops `apply` on its own, before a label is written.
            let covering = "[[label_duplicate]]\nexpect_ids = [4, 9]\nkeep = 9\n";
            for (entries, problem) in [
                (changed.to_owned(), uncovered.to_owned()),
                (
                    format!("{covering}{changed}"),
                    mismatch.replace("[1]", "[2]"),
                ),
            ] {
                let run = import_with(&ctx, "apply", &entries).await;
                assert_eq!(run.error, Some(format!("refusing to import: {problem}")));
                assert_eq!(run.table("labels"), Value::Null);
            }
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
                let run = import(&ctx, mode).await;
                let message = run.error.expect(mode);
                assert!(
                    message.starts_with(
                        "refusing to import: the legacy table `posts_labels`, id 5, column \
                         `name`: the text holds the character U+0000"
                    ),
                    "{message}"
                );
                assert!(!message.contains("Titok"), "{message}");
                // The session ended, and no table was written.
                assert_eq!(run.summary["source"]["fingerprint"], "matched", "{mode}");
                assert_eq!(run.summary["tables"], json!([]), "{mode}");
                assert!(
                    run.markdown
                        .contains("The run stopped before it wrote a table"),
                    "{}",
                    run.markdown
                );
            }
        })
        .await;
    })
    .await;
}
