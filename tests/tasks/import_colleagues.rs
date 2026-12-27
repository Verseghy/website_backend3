//! The colleagues step of the `import_mysql` task (data-migration.md §6.5),
//! run as Loco runs the task, from a legacy MySQL database with synthetic rows
//! into the test's own database: the imported colleagues with their
//! revisions, activity entry and sequence, the name order that leaves out a
//! leading `Dr. `, in the admin's list and in the answer of the public API
//! (public-api.md §17.2), the refused rows, and V7, which looks for every
//! colleague's photo below `storage_root` (§10).
//!
//! Every name is invented.

use std::{fs, path::Path};

use axum::http::StatusCode;
use backend3::{
    controllers::v1::colleagues::ROUTE,
    domain::{
        colleagues::{ColleagueCategory, ColleagueRevision, LIST},
        import_mysql::colleagues::CATEGORY_CHECK,
        list_query::parse,
    },
    models::{activity_log, colleagues, revisions},
};
use loco_rs::app::AppContext;
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder};
use serde_json::{Value, json};

use super::{
    import_mysql::{Paths, Run, run_reported, start, target_row_counts, with_source},
    legacy_rows::with_legacy_rows,
};
use crate::support::{public_get, test_server, with_app_at};

/// Runs the task in `mode` with the photos `photos` in
/// `storage_root/colleagues_images/`.
async fn import(ctx: &AppContext, mode: &str, photos: &[&str]) -> Run {
    let paths = Paths::new();
    write_photos(&paths.storage_root(), photos);
    run_reported(ctx, mode, &paths).await
}

/// Writes the files `photos` into `storage_root/colleagues_images/`.
fn write_photos(storage_root: &Path, photos: &[&str]) {
    let folder = storage_root.join("colleagues_images");
    fs::create_dir(&folder).expect("colleagues_images");
    for photo in photos {
        fs::write(folder.join(photo), b"a photo").expect(photo);
    }
}

/// Checks what every imported colleague shares: both instants are
/// `snapshot_at`, the audit columns are empty, and the one revision is the
/// `import` one, version 1, with the colleague's whole state.
async fn assert_import_state(ctx: &AppContext, colleague: &colleagues::Model) {
    assert_eq!(
        colleague.created_at.to_rfc3339(),
        "2026-10-23T17:01:02+00:00"
    );
    assert_eq!(colleague.updated_at, colleague.created_at);
    assert_eq!((colleague.created_by, colleague.updated_by), (None, None));
    assert_eq!((colleague.deleted_at, colleague.deleted_by), (None, None));
    let history = revisions::Model::for_record(&ctx.db, "colleagues", colleague.id)
        .await
        .expect("revisions");
    assert_eq!(history.len(), 1, "colleague {}", colleague.id);
    assert_eq!(
        (history[0].reason.as_str(), history[0].schema_version),
        ("import", 1)
    );
    assert_eq!(
        history[0].read_snapshot::<ColleagueRevision>(),
        Ok(colleague.revision_snapshot().expect("a known category"))
    );
}

/// A colleague's imported state.
fn colleague(
    name: &str,
    texts: [Option<&str>; 4],
    category: ColleagueCategory,
    image: Option<&str>,
) -> ColleagueRevision {
    let [jobs, subjects, roles, awards] = texts.map(|text| text.map(ToOwned::to_owned));
    ColleagueRevision {
        name: name.to_owned(),
        jobs,
        subjects,
        roles,
        category,
        awards,
        image: image.map(ToOwned::to_owned),
    }
}

/// The photo of colleague 7 in [`legacy_rows`], named as the old admin's
/// upload named its files.
const PNG: &str = "0123456789abcdef0123456789abcdef.png";

/// The legacy rows of the apply test, with `long` as colleague 7's jobs:
/// ids with gaps, rows out of id order, a doctor whose `Dr. ` the name order
/// leaves out, a name to keep untrimmed, awards with both kinds of line
/// break, an empty free text that becomes NULL (parity SHR-09) and a long
/// one, an entity-like sequence that stays
/// as it is, an upper-case extension as the old admin kept it, a photo that
/// two colleagues share, every category, and an `AUTO_INCREMENT` above every
/// row: colleague 89 was deleted.
fn legacy_rows(long: &str) -> String {
    format!(
        "INSERT INTO colleagues_data (id, name, jobs, subjects, roles, awards, image, category) \
         VALUES \
         (12, 'Dr. Cinege Bálint', 'igazgató', 'matematika, fizika', NULL, \
          'Pro Schola (2019)\r\nKiváló tanár (2023)', 'cinege.JPG', 0), \
         (3, 'Ábrahám Éva ', NULL, NULL, NULL, NULL, NULL, 1), \
         (7, 'Csonka Ilona', '{long}', '', 'DÖK-segítő &amp; mentor', 'Első díj\nMásodik díj\n', \
          '{PNG}', 2), \
         (41, 'Ormos Péter', 'rendszergazda', NULL, NULL, NULL, 'cinege.JPG', 4), \
         (40, 'Zala Ottó', 'titkár', NULL, NULL, NULL, NULL, 3); \
         ALTER TABLE colleagues_data AUTO_INCREMENT = 90;"
    )
}

/// The imported state of every row of [`legacy_rows`] with the same `long`,
/// in id order.
fn expected_colleagues(long: &str) -> [(i64, ColleagueRevision); 5] {
    [
        (
            3,
            colleague("Ábrahám Éva ", [None; 4], ColleagueCategory::Teachers, None),
        ),
        (
            7,
            colleague(
                "Csonka Ilona",
                [
                    Some(long),
                    None,
                    Some("DÖK-segítő &amp; mentor"),
                    Some("Első díj\nMásodik díj\n"),
                ],
                ColleagueCategory::Lecturers,
                Some(PNG),
            ),
        ),
        (
            12,
            colleague(
                "Dr. Cinege Bálint",
                [
                    Some("igazgató"),
                    Some("matematika, fizika"),
                    None,
                    Some("Pro Schola (2019)\r\nKiváló tanár (2023)"),
                ],
                ColleagueCategory::Management,
                Some("cinege.JPG"),
            ),
        ),
        (
            40,
            colleague(
                "Zala Ottó",
                [Some("titkár"), None, None, None],
                ColleagueCategory::Administration,
                None,
            ),
        ),
        (
            41,
            colleague(
                "Ormos Péter",
                [Some("rendszergazda"), None, None, None],
                ColleagueCategory::Maintenance,
                Some("cinege.JPG"),
            ),
        ),
    ]
}

/// Checks the imported colleagues: their states are `expected`, in id order,
/// with the codes of their categories; each has what every imported
/// colleague shares ([`assert_import_state`]); the name order of ADR 0020 §4
/// over the rows of [`legacy_rows`]; and the table's one activity entry.
async fn assert_imported(ctx: &AppContext, expected: &[(i64, ColleagueRevision)]) {
    let imported = colleagues::Entity::find()
        .order_by_asc(colleagues::Column::Id)
        .all(&ctx.db)
        .await
        .expect("the colleagues");
    assert_eq!(
        imported
            .iter()
            .map(|colleague| (
                colleague.id,
                colleague.revision_snapshot().expect("a known category")
            ))
            .collect::<Vec<_>>(),
        expected
    );
    assert_eq!(
        imported
            .iter()
            .map(|colleague| colleague.category)
            .collect::<Vec<_>>(),
        expected
            .iter()
            .map(|(_, colleague)| colleague.category.code())
            .collect::<Vec<_>>(),
        "the codes of the categories"
    );
    for colleague in &imported {
        assert_import_state(ctx, colleague).await;
    }

    // The doctor stands among the C names, and Cs comes after C.
    let query = parse(&LIST, None).expect("the default order");
    let page = colleagues::Model::list_live_page(&ctx.db, &query)
        .await
        .expect("the list");
    assert_eq!(
        page.rows
            .iter()
            .map(|colleague| colleague.id)
            .collect::<Vec<_>>(),
        [3, 12, 7, 41, 40]
    );

    let entries = activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("colleagues"))
        .all(&ctx.db)
        .await
        .expect("entries");
    assert_eq!(entries.len(), 1, "one entry per table");
    let details = entries[0].details.as_ref().expect("details");
    assert_eq!(
        (
            &details["source_table"],
            &details["source_rows"],
            &details["rows"]
        ),
        (&json!("colleagues_data"), &json!(5), &json!(5))
    );
}

/// The imported colleagues through the public API (public-api.md §7.13,
/// §17.2): whole items in the order of the names, where the doctor stands
/// among the names with C and keeps the `Dr. `. The texts are the legacy
/// ones, the `\r\n` of the old admin's form included, the empty one is
/// `null`, and the photos' URLs keep the case of the extension.
///
/// - `router`: the app's router.
/// - `expected`: the imported states, in id order.
async fn assert_public_list(router: axum::Router, expected: &[(i64, ColleagueRevision)]) {
    let response = public_get(&test_server(router), ROUTE).await;
    assert_eq!(response.status_code(), StatusCode::OK);
    let items = [3, 12, 7, 41, 40].map(|id| {
        let (_, colleague) = expected
            .iter()
            .find(|(expected, _)| *expected == id)
            .expect("an imported colleague");
        // The files' names have nothing to encode.
        let image = colleague
            .image
            .as_ref()
            .map(|file| format!("http://localhost/storage/colleagues_images/{file}"));
        json!({
            "id": id,
            "name": colleague.name,
            "jobs": colleague.jobs,
            "subjects": colleague.subjects,
            "roles": colleague.roles,
            "awards": colleague.awards,
            "image": image,
            "category": colleague.category.code(),
        })
    });
    assert_eq!(items.len(), expected.len(), "every imported colleague");
    assert_eq!(response.json::<Value>(), json!(items));
}

/// A dry run and `apply` over the rows of [`legacy_rows`], then a second
/// `apply`, which the full table refuses. The runs and the checks go into
/// `Box::pin`: a run of the whole task is a large future, which the test's
/// own future would hold otherwise (`clippy::large_futures`).
#[tokio::test]
async fn apply_imports_the_colleagues_and_finds_their_photos() {
    let long = "ű".repeat(2049);
    let rows = legacy_rows(&long);
    let expected = expected_colleagues(&long);
    with_legacy_rows(&rows, |url| async move {
        with_app_at(start(), |router, ctx, _clock| async move {
            let ctx = with_source(&ctx, &url);
            let photos = ["cinege.JPG", PNG];
            let dry_run = Box::pin(import(&ctx, "dry-run", &photos)).await;
            assert_eq!(dry_run.error, None);
            for (table, rows) in target_row_counts(&ctx.db).await {
                assert_eq!(rows, 0, "the dry run left a row in {table}");
            }
            let run = Box::pin(import(&ctx, "apply", &photos)).await;
            assert_eq!(run.error, None);
            Box::pin(assert_imported(&ctx, &expected)).await;
            Box::pin(assert_public_list(router, &expected)).await;

            // Both runs report the same tables (data-migration.md §11.2).
            assert_eq!(run.summary["tables"], dry_run.summary["tables"]);
            assert_eq!(
                run.table_without_digests("colleagues"),
                json!({
                    "table": "colleagues", "source_table": "colleagues_data", "source_rows": 5,
                    "rows": 5, "dropped": [], "dropped_rows": 0, "merged": [], "refused": [],
                    "next_id": 90,
                    "exempted": [{
                        "row": "id 7", "field": "jobs", "exemption": "length_limit",
                        "detail": "2049 characters, over the limit of 2048",
                    }],
                    "checks": {
                        "V1": "passed", "V2": "passed", "V3": "passed", "V4": "passed",
                        "V7": "passed",
                    },
                    "files": { "checked": 3, "missing": [] },
                })
            );

            let again = Box::pin(import(&ctx, "apply", &photos)).await;
            let message = again.error.expect("a second run");
            assert!(
                message.starts_with(
                    "refusing to import: the target table `colleagues` already holds a row."
                ),
                "{message}"
            );
        })
        .await;
    })
    .await;
}

/// data-migration.md §10: both modes go through every table, so that the
/// report names every missing photo, then fail on V7 and leave no row. The
/// stored values stay out of the error and the report.
#[tokio::test]
async fn missing_photos_fail_both_modes_after_the_last_table() {
    let rows = "INSERT INTO colleagues_data (id, name, image, category) VALUES \
                (1, 'Próba Péter', 'van.jpg', 1), (2, 'Másik Mária', 'titkos-nev.jpg', 1), \
                (3, 'Harmadik Hajnal', 'VAN.JPG', 2), (4, 'Negyedik Nándor', '', 3), \
                (5, 'Ötödik Ödön', '../titkos-nev.jpg', 4), (6, 'Hatodik Hanna', NULL, 0); \
                INSERT INTO posts_authors (id, name) VALUES (1, 'Próba Író');";
    let unsafe_path = "is not the name of a file in colleagues_images/: the path is not a safe \
                       path below the media root:";
    let problems = [
        (
            2,
            "names a file that is not in colleagues_images/".to_owned(),
        ),
        // The file is van.jpg: names are compared exactly.
        (
            3,
            "names a file that is not in colleagues_images/".to_owned(),
        ),
        (4, format!("{unsafe_path} the path has an empty segment")),
        (
            5,
            format!("{unsafe_path} a path segment is or starts with a dot"),
        ),
    ];
    with_legacy_rows(rows, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let ctx = with_source(&ctx, &url);
            for mode in ["dry-run", "apply"] {
                let run = import(&ctx, mode, &["van.jpg"]).await;
                let message = run.error.clone().expect(mode);
                assert!(
                    message.starts_with(
                        "V7 failed: 4 files that the imported rows name are not under \
                         storage_root (data-migration.md §10)."
                    ),
                    "{mode}: {message}"
                );
                let lines = problems
                    .iter()
                    .map(|(id, problem)| format!("\n- `colleagues` id {id}: `image` {problem}"))
                    .collect::<Vec<_>>()
                    .concat();
                // V15 names the two values that name no file, which backend2 made an
                // address of and the public API does not.
                let (v7, v15) = message.split_once("\nV15 failed: ").expect("V15 too");
                assert!(v7.ends_with(&lines), "{mode}: {message}");
                assert!(
                    v15.ends_with(":\n- colleagues: image: 2 rows: id 4, 5"),
                    "{mode}: {message}"
                );

                let table = run.table("colleagues");
                assert_eq!(
                    (&table["rows"], &table["checks"]),
                    (
                        &json!(6),
                        &json!({
                            "V1": "passed", "V2": "passed", "V3": "passed", "V4": "passed",
                            "V7": "failed",
                        })
                    ),
                    "{mode}"
                );
                let missing: Vec<Value> = problems
                    .iter()
                    .map(|(id, problem)| {
                        json!({ "row": format!("id {id}"), "field": "image", "problem": problem })
                    })
                    .collect();
                assert_eq!(
                    table["files"],
                    json!({ "checked": 5, "missing": missing }),
                    "{mode}"
                );
                // The earlier tables were written and checked too.
                assert_eq!(run.table("authors")["rows"], 1, "{mode}");
                assert!(
                    run.markdown.contains(
                        "\n| colleagues | id 2 | image | names a file that is not in \
                         colleagues\\_images/ |\n"
                    ),
                    "{}",
                    run.markdown
                );
                for text in [
                    &message,
                    &run.summary.to_string(),
                    &run.markdown,
                    &run.sheet,
                ] {
                    assert!(!text.contains("titkos"), "{mode}: {text}");
                }
                for (table, rows) in target_row_counts(&ctx.db).await {
                    assert_eq!(rows, 0, "{mode}: {table}");
                }
            }
        })
        .await;
    })
    .await;
}

/// A colleague without a name or a known category is refused: a dry run
/// leaves the rows out, and their photos with them, and names every one;
/// `apply` stops at the first. The step names the table's own CHECK for an
/// unknown category, which no revision snapshot can hold.
#[tokio::test]
async fn colleagues_without_a_name_or_a_known_category_are_refused() {
    let rows = "INSERT INTO colleagues_data (id, name, image, category) VALUES \
                (1, 'Próba Péter', NULL, 1), (2, NULL, NULL, 1), (3, '  ', 'nincs.jpg', 2), \
                (4, 'Kategória Nélküli', NULL, NULL), (5, 'Ötös Kód', NULL, 5), \
                (6, 'Nagy Kód', NULL, 65535);";
    let refused = [
        (2, "NOT NULL name".to_owned()),
        (
            3,
            "field rule: name is required, but it is empty or only white space".to_owned(),
        ),
        (4, "NOT NULL category".to_owned()),
        (5, format!("CHECK {CATEGORY_CHECK}")),
        (6, format!("CHECK {CATEGORY_CHECK}")),
    ];
    with_legacy_rows(rows, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let ctx = with_source(&ctx, &url);
            let run = import(&ctx, "dry-run", &[]).await;
            let message = run.error.clone().expect("refused rows fail the dry run");
            assert!(
                message.starts_with("a rule of the target refuses 5 rows"),
                "{message}"
            );
            let lines = refused
                .iter()
                .map(|(id, rule)| format!("\n- `colleagues` id {id} is refused by {rule}"))
                .collect::<Vec<_>>()
                .concat();
            assert!(message.ends_with(&lines), "{message}");
            assert!(!message.contains("V7"), "{message}");
            let table = run.table("colleagues");
            let listed: Vec<Value> = refused
                .iter()
                .map(|(id, rule)| json!({ "row": format!("id {id}"), "rule": rule }))
                .collect();
            assert_eq!(
                (&table["rows"], &table["refused"], &table["files"]),
                (
                    &json!(1),
                    &json!(listed),
                    &json!({ "checked": 0, "missing": [] })
                )
            );
            assert_eq!(
                table["checks"]["V1"], "passed",
                "the refused rows are expected"
            );

            let run = import(&ctx, "apply", &[]).await;
            let message = run.error.clone().expect("apply stops");
            assert!(
                message.starts_with(
                    "refusing to import: `colleagues` id 2 is refused by NOT NULL name"
                ),
                "{message}"
            );
            // V7 had not run yet.
            assert_eq!(run.table("colleagues")["checks"]["V7"], "not_run");
            for (table, rows) in target_row_counts(&ctx.db).await {
                assert_eq!(rows, 0, "{table}");
            }

            // The CHECK that the step names is the one that the database
            // would have named.
            let error = ctx
                .db
                .execute_unprepared(
                    "INSERT INTO colleagues (name, category) VALUES ('Ötös Kód', 5)",
                )
                .await
                .expect_err("the CHECK refuses it");
            assert!(error.to_string().contains(CATEGORY_CHECK), "{error}");
        })
        .await;
    })
    .await;
}
