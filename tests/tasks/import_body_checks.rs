//! V5 and V6 of the legacy import, and the files with the diffs of its bodies
//! (`tasks::import_mysql::{body_checks, body_diffs}`, data-migration.md §10,
//! §11.3), against the test's own database and directories.
//!
//! What each check finds in a pair of bodies is tested in
//! `domain::import_mysql`. Here:
//!
//! - the read-back finds a stored body that was changed after its table was
//!   written, one that became NULL, one that nobody wrote and one that is
//!   missing. The writer lets none of them through (V1, V2 and V4 see them
//!   first), so the test changes the rows inside a transaction of its own;
//! - a whole run over an accepted removal that takes a word with it fails V5:
//!   `apply` stops at the table and leaves nothing, a dry run goes on and
//!   fails at its end, and no word of a body stands anywhere but in the diff.
//!   Without the entry the row has N7's problem alone;
//! - the file of the diffs is private, never written over, and what the report
//!   says of it is true.
//!
//! Every body is invented.

use std::{fs, num::NonZeroU32, os::unix::fs::PermissionsExt as _};

use backend3::{
    domain::{
        content_normalize,
        import_mysql::{
            bodies::{BodyOutcome, LegacyBody},
            body_checks::{BodyDifference, BodyFailure, TextDifference},
            body_diffs::{BodyDiffsPart, MAX_DIFF_BYTES, preamble},
            options::Mode,
            report::ReportParts,
            resolutions::{BodyRow, FileDigest},
        },
        normalise::NormaliseReport,
        rich_text::integrity::ContentEntity,
    },
    tasks::import_mysql::{body_checks::BodiesToCheck, body_diffs::BodyDiffs},
};
use sea_orm::{ConnectionTrait, TransactionTrait};
use serde_json::{Value, json};

use super::{
    import_mysql::{Paths, Run, run_reported, start, with_source},
    import_post_bodies::{INDEX_IMAGE, assert_nothing_written, posts_sql},
    legacy_rows::with_legacy_rows,
};
use crate::{
    requests::request_log::Log,
    support::{ScratchDir, with_app, with_app_at},
};

/// Bodies at their fixed point, by the page's id; the fourth is empty.
const PAGES: [(u32, &str); 5] = [
    (1, "<p>Egy ketto</p>"),
    (2, "<p>Harom</p>"),
    (3, "<p>Negy</p>"),
    (4, ""),
    (6, "<p>Hat</p>"),
];

/// A page as the import would have judged its body: nothing changed it.
fn untouched(id: u32, source: &str) -> LegacyBody<'_> {
    LegacyBody {
        row: BodyRow::Page(NonZeroU32::new(id).expect("an id")),
        path: None,
        source: Some(source),
        outcome: BodyOutcome::Normalised {
            changed: false,
            report: NormaliseReport::default(),
        },
    }
}

#[tokio::test]
async fn the_stored_bodies_are_read_back_and_a_changed_one_is_found() {
    with_app(|_router, ctx| async move {
        let txn = ctx.db.begin().await.expect("a transaction");
        for (id, body) in PAGES {
            let insert = format!(
                "INSERT INTO pages (id, title, slug, content, published) OVERRIDING SYSTEM VALUE \
                 VALUES ({id}, 'Oldal', 'oldal-{id}', '{body}', true)"
            );
            txn.execute_unprepared(&insert).await.expect("a page");
        }
        let bodies = PAGES.map(|(id, source)| untouched(id, source));
        let written = |row: BodyRow| {
            let (_, body) = PAGES.iter().find(|(id, _)| *id == row.id().get())?;
            Some(FileDigest::of(body.as_bytes()))
        };
        let to_check = BodiesToCheck::new(ContentEntity::Pages, &bodies, written, &[]);

        let mut parts = ReportParts::default();
        to_check
            .clone()
            .check(&txn, Mode::Apply, &mut parts)
            .await
            .expect("every body is as it was written");
        let part = &parts.body_checks[0];
        assert_eq!(
            (part.table, part.checked, part.empty, part.without_body),
            (ContentEntity::Pages, 5, 1, 0)
        );
        assert_eq!(part.digests.len(), 5);
        // No path: the short bodies are treated as drafts.
        assert!(part.digests.values().all(Option::is_none));

        // A lost word, a leftover, a page that nobody wrote, a missing one.
        txn.execute_unprepared(
            "UPDATE pages SET content = '<p>Egy</p>' WHERE id = 1; \
             UPDATE pages SET content = '<center>Harom</center>' WHERE id = 2; \
             DELETE FROM pages WHERE id = 3; \
             INSERT INTO pages (id, title, slug, content, published) OVERRIDING SYSTEM VALUE \
             VALUES (5, 'Oldal', 'oldal-5', '<p>Ot</p>', true)",
        )
        .await
        .expect("the changes");
        for mode in [Mode::DryRun, Mode::Apply] {
            let mut parts = ReportParts::default();
            let checked = to_check.clone().check(&txn, mode, &mut parts).await;
            let part = &parts.body_checks[0];
            let failure = |id, difference| BodyFailure { id, difference };
            assert_eq!(
                part.failures,
                [
                    failure(1, BodyDifference::StoredBytes),
                    failure(1, BodyDifference::Dom),
                    failure(
                        1,
                        BodyDifference::Text(TextDifference::Words {
                            word: 2,
                            source: 2,
                            target: 1
                        })
                    ),
                    failure(2, BodyDifference::StoredBytes),
                    failure(2, BodyDifference::Dom),
                    failure(5, BodyDifference::StoredBytes),
                ]
            );
            assert_eq!(part.not_stored, [3]);
            let left: Vec<_> = part.legacy.iter().filter(|form| form.found > 0).collect();
            assert_eq!(left.len(), 1);
            assert_eq!(
                (left[0].markup.name(), &left[0].first),
                ("center", &vec![2])
            );
            // A dry run goes on, and fails at its end with the same lines.
            let message = if mode == Mode::Apply {
                checked.expect_err("apply stops").to_string()
            } else {
                checked.expect("a dry run goes on");
                parts
                    .conclude()
                    .expect_err("it fails at its end")
                    .to_string()
            };
            assert!(
                message.starts_with("V5 and V6 failed: 7 problems of the stored bodies"),
                "{message}"
            );
            assert!(
                message.ends_with("\n- V6: pages: center: 1 in 1 body: id 2"),
                "{message}"
            );
        }
        txn.rollback().await.expect("a rollback");
    })
    .await;
}

/// NULL stays NULL (D4): neither side may have a body alone.
#[tokio::test]
async fn a_null_body_is_checked_on_both_sides() {
    with_app(|_router, ctx| async move {
        let txn = ctx.db.begin().await.expect("a transaction");
        txn.execute_unprepared(
            "INSERT INTO posts (id, title, color, published, preview_token) OVERRIDING SYSTEM \
             VALUE VALUES (1, 'a', '#111111', false, repeat('a', 80)), \
             (2, 'b', '#111111', false, repeat('b', 80)), \
             (3, 'c', '#111111', false, repeat('c', 80)); \
             UPDATE posts SET content = '<p>a</p>', content_policy = 'x', content_mac = 'x' \
             WHERE id = 3",
        )
        .await
        .expect("the posts");
        let post = |id, source, outcome| LegacyBody {
            row: BodyRow::Post(NonZeroU32::new(id).expect("an id")),
            path: None,
            source,
            outcome,
        };
        let settled = BodyOutcome::Normalised {
            changed: false,
            report: NormaliseReport::default(),
        };
        let bodies = [
            post(1, None, BodyOutcome::NoBody),
            post(2, Some("<p>a</p>"), settled),
            post(3, None, BodyOutcome::NoBody),
        ];
        let written = |row: BodyRow| (row.id().get() == 2).then(|| FileDigest::of(b"<p>a</p>"));
        let mut parts = ReportParts::default();
        BodiesToCheck::new(ContentEntity::Posts, &bodies, written, &[])
            .check(&txn, Mode::DryRun, &mut parts)
            .await
            .expect("a dry run goes on");
        let part = &parts.body_checks[0];
        assert_eq!((part.checked, part.without_body), (0, 1));
        assert_eq!(
            part.failures,
            [2, 3].map(|id| BodyFailure {
                id,
                difference: BodyDifference::StoredBytes
            })
        );
        txn.rollback().await.expect("a rollback");
    })
    .await;
}

/// The words of [`LOSES_A_WORD`], which stand nowhere else.
const WORDS: [&str; 2] = ["Latszik", "Titkos"];

/// A body whose picture holds a word. The sanitiser removes the picture whole,
/// which no step plans.
const LOSES_A_WORD: &str = "<p>Latszik <svg><text>Titkos</text></svg></p>";

/// A dry run or an `apply` over post 5, whose body loses nothing, and post 6
/// with [`LOSES_A_WORD`], in a database of its own; asserts that it left no row
/// and no word of a body but in the diff.
async fn run_over_the_loss(mode: &str, resolutions: &str) -> Run {
    let sql = posts_sql(&[
        (5, true, "Ep", Some("<p>Ep&nbsp;sz&ouml;veg</p>")),
        (6, true, "Kep", Some(LOSES_A_WORD)),
    ]);
    with_legacy_rows(&sql, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let paths = Paths::new();
            fs::write(paths.resolutions(), format!("version = 1\n{resolutions}"))
                .expect("resolutions");
            let index = paths.storage_root().join("posts_images").join("index");
            fs::create_dir_all(&index).expect("posts_images/index");
            fs::write(index.join(INDEX_IMAGE), b"an image").expect("the index image");
            let (log, guard) = Log::capture();
            let run = run_reported(&with_source(&ctx, &url), mode, &paths).await;
            drop(guard);
            let log: Vec<String> = log.take().into_iter().map(|(line, _)| line).collect();
            assert!(
                log.iter().any(|line| line.contains("the import run")),
                "{log:?}"
            );
            assert_nothing_written(&ctx, mode).await;
            let diff = fs::read_to_string(paths.report().join("posts.diff")).expect("the diff");
            let error = run.error.clone().unwrap_or_default();
            for word in WORDS {
                assert!(diff.contains(word), "{mode}: {diff}");
                for text in [&log.join("\n"), &error, &run.markdown, &run.sheet] {
                    assert!(!text.contains(word), "{mode}: {word} in {text}");
                }
                assert!(!run.summary.to_string().contains(word), "{mode}");
            }
            run
        })
        .await
    })
    .await
}

/// The result of V5 and that of V6 in the report of `run`.
fn results(run: &Run) -> [&Value; 2] {
    [&run.summary["checks"][4], &run.summary["checks"][5]]
}

/// `n7_review`: an entry accepts what the sanitiser removes, and V5 (c) is
/// what shows a word that goes with it.
#[tokio::test]
async fn an_accepted_removal_that_loses_a_word_fails_v5_in_both_modes() {
    let entry = format!(
        "[[N7-accept]]\npost_id = 6\nexpect_content_sha256 = \"{}\"\n",
        content_normalize::sha256_hex(LOSES_A_WORD)
    );
    let line = "- V5: posts 6: (c) the text differs from the source's at word 2 (the source has 2 \
                words, the target 1)";
    let dry_run = run_over_the_loss("dry-run", &entry).await;
    let apply = run_over_the_loss("apply", &entry).await;
    for (mode, run) in [("dry-run", &dry_run), ("apply", &apply)] {
        let message = run.error.as_deref().expect("V5 fails");
        assert!(
            message.starts_with("V5 failed: 1 problem of the stored bodies"),
            "{mode}: {message}"
        );
        assert!(message.ends_with(line), "{mode}: {message}");
        assert_eq!(
            run.summary["body_checks"][0]["failures"],
            json!([{
                "id": 6,
                "difference": "c_text",
                "detail": { "word": 2, "source_words": 2, "target_words": 1 },
            }]),
            "{mode}"
        );
    }
    // The dry run went on to the last table; `apply` stopped at this one.
    assert_eq!(
        results(&dry_run),
        [
            &json!({ "check": "V5", "outcome": "failed", "detail": "posts" }),
            &json!({ "check": "V6", "outcome": "passed", "detail": null }),
        ]
    );
    assert_eq!(dry_run.table("pages")["checks"]["V1"], "passed");
    assert_eq!(
        results(&apply),
        [
            &json!({ "check": "V5", "outcome": "failed", "detail": "posts" }),
            &json!({
                "check": "V6",
                "outcome": "not_run",
                "detail": "the run stopped before it had checked: pages",
            }),
        ]
    );
    assert_eq!(apply.table("pages"), Value::Null);
}

/// The same body without an entry has N7's problem and no second one.
#[tokio::test]
async fn a_removal_that_nobody_accepted_is_no_second_problem_of_v5() {
    let run = run_over_the_loss("dry-run", "").await;
    let message = run.error.as_deref().expect("N7 needs an entry");
    assert!(!message.contains("V5"), "{message}");
    let part = &run.summary["body_checks"][0];
    assert_eq!(part["not_judged"], json!([6]));
    assert_eq!(part["failures"], json!([]));
    assert_eq!(part["checked"], 2);
    // Judged only in part, so V5 did not pass either, and the run did not stop.
    assert_eq!(
        results(&run),
        [
            &json!({
                "check": "V5",
                "outcome": "not_run",
                "detail": "judged only in part: the bodies with N7 removals that no entry accepts",
            }),
            &json!({ "check": "V6", "outcome": "passed", "detail": null }),
        ]
    );
}

#[test]
fn the_file_of_the_diffs_is_private_and_holds_what_the_report_says() {
    let directory = ScratchDir::new("import-diffs");
    let mut diffs = BodyDiffs::create(directory.path(), ContentEntity::Posts).expect("a new file");
    diffs.add(5, "--- posts/5\n+a\n").expect("written");
    diffs
        .add(9, &"+a\n".repeat(MAX_DIFF_BYTES))
        .expect("written");
    let part = diffs.finish().expect("synced");
    let path = directory.path().join("posts.diff");
    let bytes = fs::read(&path).expect("the file");
    assert_eq!(
        part,
        BodyDiffsPart {
            file: "posts.diff",
            bodies: 2,
            shortened: vec![9],
            bytes: bytes.len(),
            sha256: FileDigest::of(&bytes),
        }
    );
    let start = format!("{}--- posts/5\n+a\n+a\n", preamble(ContentEntity::Posts));
    assert!(bytes.starts_with(start.as_bytes()));
    let mode = fs::metadata(&path).expect("the file").permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn a_file_of_diffs_that_is_there_is_never_written_over() {
    let directory = ScratchDir::new("import-diffs-exist");
    let path = directory.path().join("pages.diff");
    fs::write(&path, "kept").expect("a file");
    let refused = BodyDiffs::create(directory.path(), ContentEntity::Pages)
        .expect_err("the file exists")
        .to_string();
    assert!(refused.contains("pages.diff"), "{refused}");
    assert_eq!(fs::read_to_string(&path).expect("the file"), "kept");
}
