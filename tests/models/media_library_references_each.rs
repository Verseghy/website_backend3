//! The records that name each of several entries of the media library, from
//! one read (`references_of_each` in `src/models/media_library/references.rs`,
//! which the list of a single entry asks too; ADR 0110 §3): the same lists as
//! PostgreSQL's own `LIKE` finds with a pattern for every spelling and end
//! (`crate::support::library_patterns`), each entry's list its own, a path
//! that is no entry beside the others, and as many statements for a hundred
//! entries as for one, on one connection. What names an entry is tested case
//! by case in `media_library_references.rs` and `media_library_relocate.rs`.
//! Every test has a volume of its own, and every record is invented.

use std::{
    fs,
    sync::{Arc, Mutex},
};

use backend3::{
    domain::{
        media_paths::{RelocationError, UploadsPath},
        media_references::{Held, Named},
    },
    models::media_library::{
        LibraryError,
        references::{Reference, ReferenceTable, references_of, references_of_each},
        relocate::RelocateError,
    },
};
use sea_orm::{ConnectionTrait as _, DatabaseConnection, DbBackend, Statement};

use super::{
    media_library_references::{banner, issue, linking_records},
    media_library_relocate::volume,
};
use crate::support::{
    concurrent::with_second_pool,
    library_patterns::{entries, patterns, texts},
    with_app,
};

/// The checked path `text`.
fn path(text: &str) -> UploadsPath {
    UploadsPath::parse(text).expect(text)
}

/// The tables whose records only link to a file, in the order of the list,
/// each with the column that does, how it holds an address, and the start of
/// the `INSERT` that stores one record for each text of `$1` in the order of
/// `number`: every third one is in the trash.
const LINKING: [(ReferenceTable, &str, &str, Held, &str); 6] = [
    (
        ReferenceTable::Posts,
        "posts",
        "content",
        Held::Body,
        "INSERT INTO posts (title, color, preview_token, content, deleted_at) \
         SELECT 'Hír', '#FDD835', 'jel-' || number, value",
    ),
    (
        ReferenceTable::Pages,
        "pages",
        "content",
        Held::Body,
        "INSERT INTO pages (title, slug, content, deleted_at) \
         SELECT 'Oldal', 'oldal-' || number, value",
    ),
    (
        ReferenceTable::MenuItems,
        "menu_items",
        "link",
        Held::Link,
        "INSERT INTO menu_items (name, kind, position, link, deleted_at) \
         SELECT 'Menü', 'external_link', number, value",
    ),
    (
        ReferenceTable::Notices,
        "notices",
        "link",
        Held::Link,
        "INSERT INTO notices (message, priority, link, deleted_at) SELECT 'Hirdetés', 'low', value",
    ),
    (
        ReferenceTable::Banners,
        "banners",
        "link",
        Held::Link,
        "INSERT INTO banners (image, alt, position, link, deleted_at) \
         SELECT 'uploads/partnerek/a.png', 'Példa Kft.', number, value",
    ),
    (
        ReferenceTable::Events,
        "events",
        "description",
        Held::Text,
        "INSERT INTO events (title, color, starts_at, ends_at, description, deleted_at) \
         SELECT 'Nyílt nap', '#1e88e5', CURRENT_TIMESTAMP(0), CURRENT_TIMESTAMP(0), value",
    ),
];

/// The ids of the records of `table` whose `column` matches one of
/// `patterns` by PostgreSQL's `LIKE`, by id, each with whether it is in the
/// trash.
async fn like_finds(
    db: &DatabaseConnection,
    table: &str,
    column: &str,
    patterns: Vec<String>,
) -> Vec<(i64, bool)> {
    let sql = format!(
        "SELECT id, deleted_at IS NOT NULL FROM {table} WHERE {column} LIKE ANY ($1) ORDER BY id"
    );
    db.query_all_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        &sql,
        [patterns.into()],
    ))
    .await
    .expect(&sql)
    .iter()
    .map(|row| {
        (
            row.try_get_by_index(0).expect("an id"),
            row.try_get_by_index(1).expect("a flag"),
        )
    })
    .collect()
}

#[tokio::test]
async fn the_lists_are_what_a_pattern_for_every_spelling_and_end_finds() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        let settings = volume.settings();
        let entries = entries();
        for (path, named) in &entries {
            let place = settings.root.join(path.as_str());
            match named {
                Named::Folder => fs::create_dir_all(&place).expect("create"),
                Named::File => {
                    fs::create_dir_all(place.parent().expect("a folder")).expect("create");
                    fs::write(&place, "fájl").expect("write");
                }
            }
        }
        assert!(uploads.join("storage/uploads").is_dir());
        for (_, _, _, held, insert) in LINKING {
            let sql = format!(
                "{insert}, CASE WHEN number % 3 = 0 THEN CURRENT_TIMESTAMP END \
                 FROM unnest($1::text[]) WITH ORDINALITY AS texts (value, number)"
            );
            ctx.db
                .execute_raw(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    &sql,
                    [texts(held).into()],
                ))
                .await
                .expect(&sql);
        }
        let paths: Vec<UploadsPath> = entries.iter().map(|(path, _)| path.clone()).collect();
        let lists = references_of_each(&ctx.db, settings, &paths)
            .await
            .expect("read");
        assert_eq!(lists.len(), entries.len());
        for ((path, named), list) in entries.iter().zip(lists) {
            let list = list.expect("an entry");
            let mut expected = Vec::new();
            for (table, name, column, held, _) in LINKING {
                let patterns = patterns(held, path, *named);
                let found = like_finds(&ctx.db, name, column, patterns).await;
                assert!(!found.is_empty(), "no text of {name} names {path}");
                expected.extend(found.into_iter().map(|(id, trashed)| (table, id, trashed)));
            }
            let found: Vec<(ReferenceTable, i64, bool)> = list
                .iter()
                .map(|reference| (reference.table, reference.id, reference.trashed))
                .collect();
            assert_eq!(found, expected, "{path}");
            // The list of the entry alone is the same one.
            let alone = references_of(&ctx.db, settings, path).await.expect("read");
            assert_eq!(alone, list, "{path}");
        }
    })
    .await;
}

#[tokio::test]
async fn each_entry_has_its_own_list_and_what_is_no_entry_its_refusal() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        let settings = volume.settings();
        fs::create_dir(uploads.join("logók")).expect("create");
        for file in ["logók/a.png", "logók/b.png", "senki.pdf"] {
            fs::write(uploads.join(file), file).expect("write");
        }
        let shown = "uploads/logók/a.png";
        let kept = issue(&ctx, "Téli szám", "uploads/diaktoll/tel.pdf", shown, false).await;
        let second = banner(&ctx, "Példa Kft.", shown, 0, false).await;
        let other = banner(&ctx, "Minta Bt.", "uploads/logók/b.png", 1, true).await;
        linking_records(&ctx, "/storage/uploads/log%C3%B3k/b.png", 5).await;
        let asked = [
            "uploads/nincs.pdf",
            "uploads/logók/b.png",
            "uploads",
            "uploads/senki.pdf",
            "uploads/logók",
            "uploads/logók/a.png",
            // Asked twice, answered twice.
            "uploads/logók/b.png",
        ]
        .map(path);
        let answers = references_of_each(&ctx.db, settings, &asked)
            .await
            .expect("read");
        assert_eq!(answers.len(), asked.len());
        assert!(
            matches!(
                answers[0],
                Err(RelocateError::Library(LibraryError::NotFound))
            ),
            "{:?}",
            answers[0]
        );
        assert!(
            matches!(
                answers[2],
                Err(RelocateError::Path(RelocationError::TopFolder))
            ),
            "{:?}",
            answers[2]
        );
        let list = |index: usize| -> &Vec<Reference> { answers[index].as_ref().expect("a list") };
        let blocking = |index: usize| -> Vec<(ReferenceTable, i64)> {
            list(index)
                .iter()
                .filter(|reference| reference.blocks)
                .map(|reference| (reference.table, reference.id))
                .collect()
        };
        let (issues, banners) = (ReferenceTable::DiaktollIssues, ReferenceTable::Banners);
        assert_eq!(blocking(1), [(banners, other)]);
        assert_eq!(list(1).len(), 1 + 8);
        assert_eq!(list(3), &[]);
        assert_eq!(
            blocking(4),
            [(issues, kept), (banners, second), (banners, other)]
        );
        assert_eq!(list(4).len(), 3 + 8);
        assert_eq!(blocking(5), [(issues, kept), (banners, second)]);
        assert_eq!(list(5).len(), 2);
        assert_eq!(list(6), list(1));
        for (index, path) in asked.iter().enumerate() {
            match references_of(&ctx.db, settings, path).await {
                Ok(alone) => assert_eq!(&alone, list(index), "{path}"),
                Err(refused) => assert_eq!(
                    format!("{refused:?}"),
                    format!("{:?}", answers[index].as_ref().expect_err("refused")),
                    "{path}"
                ),
            }
        }
    })
    .await;
}

#[tokio::test]
async fn a_hundred_entries_take_the_statements_and_the_connection_of_one() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        let settings = volume.settings().clone();
        let paths: Vec<UploadsPath> = (0..100)
            .map(|number| {
                fs::write(uploads.join(format!("{number}.pdf")), "lap").expect("write");
                path(&format!("uploads/{number}.pdf"))
            })
            .collect();
        for (number, place) in [(0, 0), (99, 1)] {
            linking_records(&ctx, &format!("/storage/uploads/{number}.pdf"), place).await;
        }
        let uri = ctx.config.database.uri.clone();
        // A read that took a second connection beside its first would wait
        // for it in vain here.
        with_second_pool(&uri, 1, |mut pool| async move {
            let statements: Arc<Mutex<Vec<String>>> = Arc::default();
            let record = Arc::clone(&statements);
            pool.set_metric_callback(move |info| {
                let sql = info.statement.sql.clone();
                record.lock().expect("not poisoned").push(sql);
            });
            let sent = || std::mem::take(&mut *statements.lock().expect("not poisoned"));
            let one = references_of(&pool, &settings, &paths[0])
                .await
                .expect("read");
            assert_eq!(one.len(), 8);
            let tables: Vec<String> = sent()
                .iter()
                .map(|sql| {
                    let (_, from) = sql.split_once(" FROM \"").expect("a table");
                    from.split('"').next().expect("its name").to_owned()
                })
                .collect();
            // The banners are read by their image and by their link.
            let read_from = [
                "diaktoll_issues",
                "banners",
                "posts",
                "pages",
                "menu_items",
                "notices",
                "banners",
                "events",
            ];
            assert_eq!(tables, read_from);
            let lists = references_of_each(&pool, &settings, &paths)
                .await
                .expect("read");
            let named: Vec<usize> = lists
                .iter()
                .enumerate()
                .filter(|(_, list)| !list.as_ref().expect("an entry").is_empty())
                .map(|(index, _)| index)
                .collect();
            assert_eq!(named, [0, 99]);
            assert_eq!(sent().len(), read_from.len());
            // Nothing is read for paths that are no entries.
            let gone = ["uploads", "uploads/nincs.pdf"].map(path);
            let refused = references_of_each(&pool, &settings, &gone)
                .await
                .expect("answered");
            assert!(refused.iter().all(Result::is_err), "{refused:?}");
            let none = references_of_each(&pool, &settings, &[])
                .await
                .expect("answered");
            assert!(none.is_empty(), "{none:?}");
            assert_eq!(sent(), Vec::<String>::new());
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_volume_or_a_database_that_fails_answers_for_no_entry() {
    with_app(|_router, ctx| async move {
        let (volume, _uploads) = volume();
        let mut settings = volume.settings().clone();
        let asked = ["uploads/a.pdf", "uploads/nincs.pdf"].map(path);
        let uri = ctx.config.database.uri.clone();
        with_second_pool(&uri, 1, |closed| async move {
            closed.clone().close().await.expect("close the pool");
            let error = references_of_each(&closed, &settings, &asked)
                .await
                .expect_err("no database");
            assert!(matches!(error, RelocateError::Query(_)), "{error:?}");
            // The volume is looked at first.
            settings.root = settings.root.join("nincs");
            let error = references_of_each(&closed, &settings, &asked)
                .await
                .expect_err("no volume");
            assert!(
                matches!(error, RelocateError::Library(LibraryError::Storage { .. })),
                "{error:?}"
            );
        })
        .await;
    })
    .await;
}
