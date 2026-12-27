//! The authors step of the `import_mysql` task (data-migration.md §6.4), run
//! as Loco runs the task, from a legacy MySQL database with synthetic rows
//! into the test's own database: the imported authors with their revisions,
//! activity entry and sequence, the refused author, and V7, which looks for
//! every author's photo below `storage_root` (§10).
//!
//! V7 is the shared table writer's, and the authors are the first table whose
//! rows name files, so its tests are here. Every name is invented.

use std::{fs, os::unix::fs::symlink, path::Path};

use backend3::{
    domain::{
        authors::AuthorRevision, import_mysql::files::FileProblem, media_rules::EntityImageFolder,
        owned_files::OwnedPath,
    },
    models::{activity_log, authors, revisions},
    tasks::import_mysql::files::look_up,
};
use loco_rs::app::AppContext;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use serde_json::{Value, json};

use super::{
    import_mysql::{Paths, Run, run_reported, start, target_row_counts, with_source},
    legacy_rows::with_legacy_rows,
};
use crate::support::with_app_at;

/// Runs the task in `mode` with the photos `photos` in
/// `storage_root/authors_images/`.
async fn import(ctx: &AppContext, mode: &str, photos: &[&str]) -> Run {
    let paths = Paths::new();
    write_photos(&paths.storage_root(), photos);
    run_reported(ctx, mode, &paths).await
}

/// Writes the files `photos` into `storage_root/authors_images/`.
fn write_photos(storage_root: &Path, photos: &[&str]) {
    let folder = storage_root.join("authors_images");
    fs::create_dir(&folder).expect("authors_images");
    for photo in photos {
        fs::write(folder.join(photo), b"a photo").expect(photo);
    }
}

/// Checks what every imported author shares: both instants are `snapshot_at`,
/// the audit columns are empty, and the one revision is the `import` one, with
/// the author's whole state.
async fn assert_import_state(ctx: &AppContext, author: &authors::Model) {
    assert_eq!(author.created_at.to_rfc3339(), "2026-10-23T17:01:02+00:00");
    assert_eq!(author.updated_at, author.created_at);
    assert_eq!((author.created_by, author.updated_by), (None, None));
    assert_eq!((author.deleted_at, author.deleted_by), (None, None));
    let history = revisions::Model::for_record(&ctx.db, "authors", author.id)
        .await
        .expect("revisions");
    assert_eq!(history.len(), 1, "author {}", author.id);
    assert_eq!(
        (history[0].reason.as_str(), history[0].schema_version),
        ("import", 1)
    );
    assert_eq!(
        history[0].read_snapshot::<AuthorRevision>(),
        Ok(author.revision_snapshot())
    );
}

#[tokio::test]
async fn apply_imports_the_authors_and_finds_their_photos() {
    // Ids with gaps, rows out of id order, a name to keep untrimmed, an
    // upper-case extension as the old admin kept it, an empty description, a
    // description over the admin's limit, and an AUTO_INCREMENT above every
    // row: author 60 was deleted.
    let long = "ű".repeat(1025);
    let rows = format!(
        "INSERT INTO posts_authors (id, name, description, image) VALUES \
         (7, ' Alma  szakkör ', 'Biológia &amp; kémia', '0123456789ABCDEFabcdef0123456789.JPG'), \
         (2, 'Próba Író', '', NULL), (30, 'Közös Szerző', '{long}', 'foto.png'), \
         (31, 'Közös Szerző', NULL, 'foto.png'); \
         ALTER TABLE posts_authors AUTO_INCREMENT = 61;"
    );
    let upper = "0123456789ABCDEFabcdef0123456789.JPG";
    let author = |name: &str, description: Option<&str>, image: Option<&str>| AuthorRevision {
        name: name.to_owned(),
        description: description.map(ToOwned::to_owned),
        image: image.map(ToOwned::to_owned),
    };
    let expected = [
        (2, author("Próba Író", None, None)),
        (
            7,
            author(" Alma  szakkör ", Some("Biológia &amp; kémia"), Some(upper)),
        ),
        (30, author("Közös Szerző", Some(&long), Some("foto.png"))),
        (31, author("Közös Szerző", None, Some("foto.png"))),
    ];
    with_legacy_rows(&rows, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let ctx = with_source(&ctx, &url);
            let photos = [upper, "foto.png"];
            let dry_run = import(&ctx, "dry-run", &photos).await;
            assert_eq!(dry_run.error, None);
            for (table, rows) in target_row_counts(&ctx.db).await {
                assert_eq!(rows, 0, "the dry run left a row in {table}");
            }
            let run = import(&ctx, "apply", &photos).await;
            assert_eq!(run.error, None);

            let imported = authors::Entity::find()
                .order_by_asc(authors::Column::Id)
                .all(&ctx.db)
                .await
                .expect("the authors");
            assert_eq!(
                imported
                    .iter()
                    .map(|author| (author.id, author.revision_snapshot()))
                    .collect::<Vec<_>>(),
                expected
            );
            for author in &imported {
                assert_import_state(&ctx, author).await;
            }

            let entries = activity_log::Entity::find()
                .filter(activity_log::Column::EntityType.eq("authors"))
                .all(&ctx.db)
                .await
                .expect("entries");
            assert_eq!(entries.len(), 1, "one entry per table");
            let details = entries[0].details.as_ref().expect("details");
            assert_eq!(
                (&details["source_table"], &details["rows"]),
                (&json!("posts_authors"), &json!(4))
            );

            // Both runs report the same tables (data-migration.md §11.2).
            assert_eq!(run.summary["tables"], dry_run.summary["tables"]);
            assert_eq!(
                run.table_without_digests("authors"),
                json!({
                    "table": "authors", "source_table": "posts_authors", "source_rows": 4,
                    "rows": 4, "dropped": [], "dropped_rows": 0, "merged": [], "refused": [],
                    "next_id": 61,
                    "exempted": [{
                        "row": "id 30", "field": "description", "exemption": "length_limit",
                        "detail": "1025 characters, over the limit of 1024",
                    }],
                    "checks": {
                        "V1": "passed", "V2": "passed", "V3": "passed", "V4": "passed",
                        "V7": "passed",
                    },
                    "files": { "checked": 3, "missing": [] },
                })
            );

            let again = import(&ctx, "apply", &photos).await;
            let message = again.error.expect("a second run");
            assert!(
                message.starts_with(
                    "refusing to import: the target table `authors` already holds a row."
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
    let rows = "INSERT INTO posts_authors (id, name, image) VALUES (1, 'Próba Író', 'van.jpg'), \
                (2, 'Másik Író', 'titkos-nev.jpg'), (3, 'Harmadik Író', 'VAN.JPG'), \
                (4, 'Negyedik Író', ''), (5, 'Ötödik Író', '../titkos-nev.jpg'), \
                (6, 'Hatodik Író', NULL); \
                INSERT INTO posts_labels (id, name, color) VALUES (1, 'Hírek', '#111111');";
    let unsafe_path = "is not the name of a file in authors_images/: the path is not a safe path \
                       below the media root:";
    let problems = [
        (2, "names a file that is not in authors_images/".to_owned()),
        // The file is van.jpg: names are compared exactly.
        (3, "names a file that is not in authors_images/".to_owned()),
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
                    .map(|(id, problem)| format!("\n- `authors` id {id}: `image` {problem}"))
                    .collect::<Vec<_>>()
                    .concat();
                // V15 names the two values that name no file, which backend2 made an
                // address of and the public API does not.
                let (v7, v15) = message.split_once("\nV15 failed: ").expect("V15 too");
                assert!(v7.ends_with(&lines), "{mode}: {message}");
                assert!(
                    v15.ends_with(":\n- authors: image: 2 rows: id 4, 5"),
                    "{mode}: {message}"
                );

                let table = run.table("authors");
                assert_eq!(
                    table["checks"],
                    json!({
                        "V1": "passed", "V2": "passed", "V3": "passed", "V4": "passed",
                        "V7": "failed",
                    }),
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
                assert_eq!(run.table("labels")["rows"], 1, "{mode}: the later table");
                assert_eq!(run.summary["defects"]["complete"], true, "{mode}");
                assert!(
                    run.markdown.contains(
                        "\n| authors | id 2 | image | names a file that is not in \
                         authors\\_images/ |\n"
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

/// An author without a name is refused by the field rule that every save
/// meets: a dry run leaves the row out, and V7 with it; `apply` stops there.
#[tokio::test]
async fn an_author_with_a_blank_name_is_refused() {
    let rows = "INSERT INTO posts_authors (id, name, image) VALUES (1, 'Próba Író', NULL), \
                (4, '  ', 'nincs.jpg');";
    with_legacy_rows(rows, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let ctx = with_source(&ctx, &url);
            let run = import(&ctx, "dry-run", &[]).await;
            let message = run.error.clone().expect("a refused row fails the dry run");
            assert!(
                message.starts_with("a rule of the target refuses 1 row"),
                "{message}"
            );
            assert!(
                message.contains("\n- `authors` id 4 is refused by field rule: name"),
                "{message}"
            );
            assert!(!message.contains("V7"), "{message}");
            let table = run.table("authors");
            assert_eq!(
                (&table["rows"], &table["files"]),
                (&json!(1), &json!({ "checked": 0, "missing": [] }))
            );

            let run = import(&ctx, "apply", &[]).await;
            let message = run.error.clone().expect("apply stops");
            assert!(
                message.starts_with("refusing to import: `authors` id 4 is refused by field rule"),
                "{message}"
            );
            // V7 had not run yet.
            assert_eq!(run.table("authors")["checks"]["V7"], "not_run");
        })
        .await;
    })
    .await;
}

/// Only a regular file counts, as the media server sees it: below
/// `storage_root` it follows no symbolic link.
#[test]
fn only_a_regular_file_below_the_root_is_found() {
    let paths = Paths::new();
    let root = paths.storage_root();
    let photo = |name: &str| {
        OwnedPath::from_stored_value(EntityImageFolder::AuthorImages, name).expect("a file name")
    };
    assert_eq!(
        look_up(&root, &photo("a.JPG")),
        Err(FileProblem::Missing),
        "no folder yet"
    );
    write_photos(&root, &["a.JPG"]);
    let folder = root.join("authors_images");
    fs::create_dir(folder.join("mappa.jpg")).expect("a folder");
    symlink("a.JPG", folder.join("link.jpg")).expect("a link");
    for (name, expected) in [
        ("a.JPG", Ok(())),
        ("a.jpg", Err(FileProblem::Missing)),
        ("mappa.jpg", Err(FileProblem::NotAFile)),
        ("link.jpg", Err(FileProblem::NotAFile)),
    ] {
        assert_eq!(look_up(&root, &photo(name)), expected, "{name}");
    }

    // The root itself may be a link, as a mount point may; the folder may not.
    let other = Paths::new();
    let linked = other.storage_root().join("public");
    symlink(&root, &linked).expect("a link to the root");
    assert_eq!(look_up(&linked, &photo("a.JPG")), Ok(()));
    symlink(&folder, other.storage_root().join("authors_images")).expect("a linked folder");
    assert_eq!(
        look_up(&other.storage_root(), &photo("a.JPG")),
        Err(FileProblem::NotAFile)
    );

    // A root that is no directory: the operating system's reason, no path.
    assert_eq!(
        look_up(&folder.join("a.JPG"), &photo("a.JPG")),
        Err(FileProblem::Unreadable(
            "Not a directory (os error 20)".to_owned()
        ))
    );
}
