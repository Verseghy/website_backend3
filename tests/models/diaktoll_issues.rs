//! The `diaktoll_issues` model (parity NEW-04; ADR 0010, ADR 0011 §3, ADR
//! 0019 §5, ADR 0020): the live and trash finders keep the two sides apart;
//! a page of the list comes by date, the latest first, with the id
//! tie-break, filtered, searched and windowed as the checked query asks,
//! with the total of the whole list; the public site's read takes the
//! published live issues in the order of public-api.md §7.17, up to its cap;
//! a stored midnight reads back as its day; the PDF check reads the file from
//! the media library; and `App::truncate` empties the table. Rows are written
//! in SQL, as the importer of a seed would write them; the writes and their safety net have
//! their own tests (`diaktoll_issues_write.rs`). Every title and file is
//! invented.

use std::{fs, os::unix::fs::symlink};

use backend3::{
    app::App,
    domain::{
        diaktoll::{DiaktollInput, LIST, PDF_FIELD},
        input::{FieldError, FieldRule},
        list_query::{self, ListQuery},
        public_diaktoll::{MAX_ISSUES, StoredIssue},
    },
    models::{
        diaktoll_issues::{Entity, Model, check_pdf_file},
        revisions::refused_field,
    },
};
use chrono::NaiveDate;
use loco_rs::{app::Hooks, model::ModelError};
use sea_orm::{ConnectionTrait, DatabaseConnection, EntityTrait, PaginatorTrait};

use crate::support::{TempMedia, with_app};

/// The instant these tests write to `deleted_at`: only whether it is NULL
/// matters, so a fixed instant keeps the tests off the database's clock.
const TRASHED_AT: &str = "TIMESTAMPTZ '2026-11-15 08:00:00+00'";

/// Inserts a live issue with an explicit id.
///
/// - `db`: the test's database.
/// - `id`: the issue's id.
/// - `title`: its title, without a quote.
/// - `day`: its calendar day, `YYYY-MM-DD`; stored as its Budapest midnight.
async fn issue(db: &DatabaseConnection, id: i64, title: &str, day: &str) {
    db.execute_unprepared(&format!(
        "INSERT INTO diaktoll_issues (id, title, date, pdf) VALUES \
         ({id}, '{title}', TIMESTAMP '{day} 00:00:00' AT TIME ZONE 'Europe/Budapest', \
         'uploads/diaktoll/{id}.pdf')"
    ))
    .await
    .unwrap_or_else(|error| panic!("{title}: {error}"));
}

/// Moves the issue `id` to the trash, straight in the table.
async fn trash(db: &DatabaseConnection, id: i64) {
    db.execute_unprepared(&format!(
        "UPDATE diaktoll_issues SET deleted_at = {TRASHED_AT} WHERE id = {id}"
    ))
    .await
    .expect("trash");
}

/// The issues' list query of `raw`.
fn query(raw: &str) -> ListQuery {
    list_query::parse(&LIST, Some(raw)).unwrap_or_else(|error| panic!("{raw}: {error}"))
}

/// The ids of a page of the live issues for `raw`, and the total.
async fn page(db: &DatabaseConnection, raw: &str) -> (Vec<i64>, u64) {
    let page = Model::list_live_page(db, &query(raw))
        .await
        .expect("a page");
    (page.rows.iter().map(|row| row.id).collect(), page.total)
}

/// The calendar day `text`.
fn day(text: &str) -> NaiveDate {
    text.parse().expect("a day")
}

#[tokio::test]
async fn the_live_and_trash_finders_keep_the_two_sides_apart() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        issue(db, 1, "2021 ősz", "2021-11-15").await;
        issue(db, 2, "2022 tavasz", "2022-04-20").await;
        trash(db, 2).await;

        let live = Model::find_live().all(db).await.expect("live issues");
        assert_eq!(live.iter().map(|issue| issue.id).collect::<Vec<_>>(), [1]);
        let trashed = Model::find_trashed().all(db).await.expect("trashed");
        assert_eq!(
            trashed.iter().map(|issue| issue.id).collect::<Vec<_>>(),
            [2]
        );
        assert_eq!(Entity::find().count(db).await.expect("count"), 2);

        let found = Model::find_live_by_id(db, 1).await.expect("live");
        assert_eq!((found.id, found.title.as_str()), (1, "2021 ősz"));
        assert_eq!(
            Model::find_trashed_by_id(db, 2).await.expect("trashed").id,
            2
        );
        for (live, missing) in [(true, 2), (false, 1), (true, 3), (false, 3), (true, -1)] {
            let found = if live {
                Model::find_live_by_id(db, missing).await
            } else {
                Model::find_trashed_by_id(db, missing).await
            };
            assert!(
                matches!(found, Err(ModelError::EntityNotFound)),
                "{live} {missing}"
            );
        }
        let trash_page = Model::list_trashed_page(db, &query("trashed=true"))
            .await
            .expect("the trash");
        assert_eq!(trash_page.total, 1);
        assert_eq!(trash_page.rows[0].0.id, 2);
    })
    .await;
}

#[tokio::test]
async fn the_public_read_takes_the_newest_published_live_issues_up_to_the_cap() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let read = || async {
            Model::live_public_issues(db)
                .await
                .expect("the public issues")
        };
        assert_eq!(read().await, []);
        issue(db, 1, "2021 ősz", "2021-11-15").await;
        issue(db, 2, "2026 tavasz", "2026-04-17").await;
        issue(db, 3, "2020 tél", "2020-12-18").await;
        // The two that follow are later than the others: one in the trash,
        // one a draft, as every new row is.
        issue(db, 4, "2026 nyár", "2026-06-12").await;
        issue(db, 5, "2026 ősz", "2026-09-30").await;
        db.execute_unprepared(
            "UPDATE diaktoll_issues SET published = true WHERE id <> 5; \
             UPDATE diaktoll_issues SET cover_image = 'uploads/a.png' WHERE id = 1",
        )
        .await
        .expect("publish");
        trash(db, 4).await;

        // Every value of the rows, without the flag and the audit columns.
        let stored = |id: i64, title: &str, date: &str, cover: Option<&str>| StoredIssue {
            id,
            title: title.to_owned(),
            date: date.parse().expect("an instant"),
            pdf: format!("uploads/diaktoll/{id}.pdf"),
            cover_image: cover.map(str::to_owned),
        };
        assert_eq!(
            read().await,
            [
                stored(2, "2026 tavasz", "2026-04-16T22:00:00Z", None),
                stored(1, "2021 ősz", "2021-11-14T23:00:00Z", Some("uploads/a.png")),
                stored(3, "2020 tél", "2020-12-17T23:00:00Z", None),
            ]
        );

        // As many issues of one later date as the cap, two of them hidden:
        // those that are shown come first, by id, and the two newest of the
        // others fill the list.
        let cap = i64::try_from(MAX_ISSUES).expect("a small cap");
        db.execute_unprepared(&format!(
            "INSERT INTO diaktoll_issues (id, title, date, pdf, published, deleted_at) \
             SELECT id, 'Szám', '2026-10-01 00:00:00+02', 'uploads/diaktoll/a.pdf', id <> 1001, \
             CASE WHEN id = 1002 THEN {TRASHED_AT} END \
             FROM generate_series(1001, {}) AS id",
            1000 + cap
        ))
        .await
        .expect("many issues");
        let ids: Vec<i64> = read().await.iter().map(|issue| issue.id).collect();
        let mut expected: Vec<i64> = (1003..=1000 + cap).rev().collect();
        expected.extend([2, 1]);
        assert_eq!(ids, expected);
        assert_eq!(ids.len(), 100);
    })
    .await;
}

#[tokio::test]
async fn a_stored_midnight_reads_back_as_its_day_in_the_snapshot() {
    // ADR 0010 point 2: winter and summer time, and the days on which the
    // clocks change.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for (id, text) in [
            (1, "2021-11-15"),
            (2, "2026-07-14"),
            (3, "2026-03-29"),
            (4, "2026-10-25"),
        ] {
            issue(db, id, "Próba", text).await;
            let stored = Model::find_live_by_id(db, id).await.expect("live");
            assert_eq!(stored.day().expect("a day"), day(text));
            let snapshot = stored.revision_snapshot().expect("a snapshot");
            assert_eq!(snapshot.date, day(text));
            assert_eq!(snapshot.pdf, format!("uploads/diaktoll/{id}.pdf"));
            assert_eq!(snapshot.cover_image, None);
            assert!(!snapshot.published);
        }
    })
    .await;
}

#[test]
fn a_stored_instant_that_is_no_midnight_is_an_error() {
    // The CHECK keeps such a row out of the table, so the model is given one
    // that never was stored.
    let stored = Model {
        created_at: "2026-12-11T08:00:00Z".parse().expect("RFC 3339"),
        updated_at: "2026-12-11T08:00:00Z".parse().expect("RFC 3339"),
        id: 9,
        title: "Próba".to_owned(),
        date: "2026-12-11T00:00:00Z".parse().expect("RFC 3339"),
        pdf: "uploads/diaktoll/a.pdf".to_owned(),
        cover_image: None,
        published: false,
        created_by: None,
        updated_by: None,
        deleted_at: None,
        deleted_by: None,
    };
    assert!(matches!(stored.day(), Err(ModelError::Any(_))));
    assert!(matches!(
        stored.revision_snapshot(),
        Err(ModelError::Any(_))
    ));
}

#[tokio::test]
async fn issues_come_by_date_the_latest_first_then_by_id_descending() {
    // public-api.md §7.17's order, SHR-03's tie-break in both directions.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        issue(db, 1, "Ősz", "2021-11-15").await;
        issue(db, 2, "Tavasz", "2022-04-20").await;
        issue(db, 3, "Különszám", "2021-11-15").await;
        issue(db, 4, "Nyár", "2020-06-01").await;
        assert_eq!(page(db, "").await, (vec![2, 3, 1, 4], 4));
        assert_eq!(page(db, "sort=date&order=ASC").await.0, [4, 3, 1, 2]);
        // The titles in the Hungarian alphabet (ADR 0020 §4).
        assert_eq!(page(db, "sort=title&order=ASC").await.0, [3, 4, 1, 2]);
        assert_eq!(page(db, "sort=id&order=ASC").await.0, [1, 2, 3, 4]);
        db.execute_unprepared("UPDATE diaktoll_issues SET published = true WHERE id IN (1, 4)")
            .await
            .expect("publish");
        assert_eq!(page(db, "sort=published&order=DESC").await.0, [4, 1, 3, 2]);
    })
    .await;
}

#[tokio::test]
async fn the_search_finds_titles_without_regard_to_case_and_accents() {
    // ADR 0020 §3, SHR-04: the search box over the title.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        issue(db, 1, "2021 ősz", "2021-11-15").await;
        issue(db, 2, "2022 tavasz", "2022-04-20").await;
        issue(db, 3, "ŐSZI különszám", "2021-12-01").await;
        issue(db, 4, "2020 ősz", "2020-11-15").await;
        trash(db, 4).await;
        assert_eq!(page(db, "q=osz").await, (vec![3, 1], 2));
        assert_eq!(page(db, "q=TAVASZ").await, (vec![2], 1));
        assert_eq!(page(db, "q=nyar").await, (Vec::new(), 0));
        assert_eq!(page(db, "q=").await, (vec![2, 3, 1], 3));
    })
    .await;
}

#[tokio::test]
async fn a_page_is_a_window_of_the_order_and_the_id_filter_reads_live_issues() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // 27 issues whose dates fall with the id.
        for id in 1..=27 {
            issue(
                db,
                id,
                &format!("Szám {id:02}"),
                &format!("2026-01-{:02}", 28 - id),
            )
            .await;
        }
        trash(db, 27).await;
        let all: Vec<i64> = (1..=26).collect();
        assert_eq!(page(db, "").await, (all[..25].to_vec(), 26));
        assert_eq!(page(db, "page=2").await, (all[25..].to_vec(), 26));
        assert_eq!(page(db, "id=27&id=5&id=3&id=99").await, (vec![3, 5], 2));
    })
    .await;
}

/// The checked input of an issue whose PDF is `pdf`.
fn input(pdf: &str) -> DiaktollInput {
    DiaktollInput::check("Próba", Some(day("2026-01-14")), pdf, None, false).expect("valid")
}

/// The field error inside a refused check, if any.
fn refusal(error: &ModelError) -> Option<FieldError> {
    refused_field(error)
}

#[tokio::test]
async fn the_pdf_check_reads_the_file_from_the_media_library() {
    let media = TempMedia::new();
    let root = media.settings().root.clone();
    let folder = root.join("uploads/diaktoll");
    fs::create_dir_all(folder.join("regi")).expect("the folders");
    fs::write(folder.join("szam.pdf"), b"%PDF-1.7\n%\xe2\xe3").expect("a PDF");
    fs::write(folder.join("regi/szam.pdf"), b"%PDF-1.4").expect("a PDF below");
    fs::write(folder.join("kep.pdf"), b"\xff\xd8\xff\xe0 a JPEG").expect("no PDF");
    fs::write(folder.join("ures.pdf"), b"").expect("an empty file");
    fs::create_dir(folder.join("mappa.pdf")).expect("a folder");
    symlink(folder.join("szam.pdf"), folder.join("link.pdf")).expect("a link to a PDF");
    symlink(folder.join("regi"), folder.join("athelyezett")).expect("a link to a folder");
    // A named pipe would block a read that waits for a writer: it is no file.
    rustix::fs::mknodat(
        rustix::fs::CWD,
        folder.join("cso.pdf"),
        rustix::fs::FileType::Fifo,
        rustix::fs::Mode::from_raw_mode(0o644),
        0,
    )
    .expect("a named pipe");

    let settings = media.settings();
    for path in [
        "uploads/diaktoll/szam.pdf",
        "uploads/diaktoll/regi/szam.pdf",
    ] {
        check_pdf_file(settings, &input(path))
            .await
            .unwrap_or_else(|error| panic!("{path}: {error}"));
    }
    for (path, rule) in [
        ("uploads/diaktoll/kep.pdf", FieldRule::NotPdf),
        ("uploads/diaktoll/ures.pdf", FieldRule::NotPdf),
        ("uploads/diaktoll/nincs.pdf", FieldRule::MissingLibraryFile),
        ("uploads/diaktoll/mappa.pdf", FieldRule::MissingLibraryFile),
        ("uploads/diaktoll/link.pdf", FieldRule::MissingLibraryFile),
        ("uploads/diaktoll/cso.pdf", FieldRule::MissingLibraryFile),
        (
            "uploads/diaktoll/nincs/szam.pdf",
            FieldRule::MissingLibraryFile,
        ),
        (
            "uploads/diaktoll/athelyezett/szam.pdf",
            FieldRule::MissingLibraryFile,
        ),
    ] {
        let error = check_pdf_file(settings, &input(path))
            .await
            .expect_err(path);
        assert_eq!(
            refusal(&error),
            Some(FieldError::new(PDF_FIELD, rule)),
            "{path}: {error}"
        );
    }
}

#[tokio::test]
async fn a_missing_media_root_is_no_refusal_of_the_request() {
    // The volume is not mounted: the operator's to fix, never the editor's.
    let media = TempMedia::new();
    let mut settings = media.settings().clone();
    settings.root = settings.root.join("nincs");
    let error = check_pdf_file(&settings, &input("uploads/diaktoll/szam.pdf"))
        .await
        .expect_err("no root");
    assert_eq!(refusal(&error), None, "{error}");
    assert!(error.to_string().contains("media"), "{error}");
}

#[tokio::test]
async fn truncate_empties_the_issues() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        issue(db, 1, "Ősz", "2021-11-15").await;
        issue(db, 2, "Tavasz", "2022-04-20").await;
        trash(db, 2).await;
        App::truncate(&ctx).await.expect("truncate");
        assert_eq!(Entity::find().count(db).await.expect("count"), 0);
    })
    .await;
}
