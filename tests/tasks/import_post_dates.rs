//! D1 and D5, the defects of a legacy post's date (data-migration.md §8.1,
//! parity POS-H15 and POS-H14), as the posts step of the `import_mysql` task
//! resolves them, run as Loco runs the task from synthetic legacy rows into
//! the test's own database.
//!
//! The rows are the shapes of public-api.md §17.2: a published post created
//! on 2021-10-01 at 10:00 UTC and dated 2021-09-30, one day early (D1); a
//! draft dated 1970-01-01, the sentinel (D5); a published post dated
//! 1970-01-01, which D5 lists too and which keeps the date that its entry
//! gives (research: DECISIONS R53 (D233)); and a draft without a date,
//! which neither rule finds. Beside them, a post created at D1's cut-off,
//! which keeps its day. The tests cover:
//!
//! - a dry run and `apply` with a signed entry for each instance: the
//!   resolved days in the rows, the `import` revisions and V4, the
//!   activity entry's resolved ids, the sign-off sheet's date columns and,
//!   through the admin API, the dates as the editors see them and the next
//!   save of an undated draft, which needs a date (ADR 0018 §1.3);
//! - the same rows without an entry: a dry run applies each default, lists
//!   the posts (the published D5 post without a default, which keeps its
//!   source date in the rolled-back rows) and fails at its end; `apply`
//!   stops at the first instance without one, D1's, then the D5 draft's,
//!   then the published D5 post's, and writes nothing;
//! - entries whose precondition no longer holds: a changed date, a post
//!   created after the cut-off, a draft that has no date, and a draft's
//!   entry for a post that has been published since the sign-off.
//!
//! The public post endpoints, which §17.2 also names, are not part of this
//! slice; the admin API reads the same rows. Every name is invented.

use std::fs;

use axum::http::{Method, StatusCode};
use backend3::{
    domain::{import_mysql::signoff::EDITORS_DECIDE, posts::PostRevision},
    models::{activity_log, posts, revisions},
};
use chrono::{DateTime, NaiveDate, Utc};
use loco_rs::app::AppContext;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use serde_json::{Value, json};

use super::{
    import_mysql::{
        CHECKED_DEFECTS, Paths, Run, run_reported, start, target_row_counts, with_source,
    },
    legacy_rows::with_legacy_rows,
};
use crate::{
    requests::admin_posts_write::{send, writer},
    support::{trash::call, with_app_at, with_server_at},
};

/// An index image file name: 32 lower-case hex digits of `digit`, `.jpg`.
fn image(digit: char) -> String {
    format!("{}.jpg", digit.to_string().repeat(32))
}

/// The legacy rows: the author 4 and the five posts of the module
/// documentation, each with a body, so that D4 lists none.
///
/// - 21: published, created 2021-10-01 10:00 UTC, dated 2021-09-30 (D1).
/// - 24: published, created at D1's cut-off, 2022-01-21 00:00 UTC, which
///   keeps its day.
/// - 65: a draft with an index image, dated 1970-01-01 (D5).
/// - 66: a draft without a date or an index image, which neither rule finds.
/// - 80: published, created 2023-08-01 08:00 UTC, dated 1970-01-01 (D5),
///   with the author and the index image that a published post has.
fn rows() -> String {
    format!(
        "INSERT INTO posts_authors (id, name) VALUES (4, 'Próba Író'); \
         INSERT INTO posts_data (id, title, color, index_image, author_id, images, date, \
         created_at, updated_at, featured, published, content) VALUES \
         (21, 'Őszi hír', '#111111', 'index/{e}', 4, '[]', '2021-09-30', \
         '2021-10-01 10:00:00', '2021-10-01 10:00:00', 0, 1, '<p>Hír</p>'), \
         (24, 'Téli hír', '#111111', 'index/{e}', 4, '[]', '2022-01-21', \
         '2022-01-21 00:00:00', '2022-01-21 00:00:00', 0, 1, '<p>Hír</p>'), \
         (65, 'Régi piszkozat', '#111111', 'index/{f}', NULL, '[]', '1970-01-01', \
         '2023-05-01 08:00:00', '2023-05-01 08:00:00', 0, 0, '<p>Hír</p>'), \
         (66, 'Másik piszkozat', '#111111', NULL, NULL, '[]', NULL, \
         '2020-05-01 08:00:00', '2020-05-01 08:00:00', 0, 0, '<p>Hír</p>'), \
         (80, 'Nyári hír', '#111111', 'index/{e}', 4, '[]', '1970-01-01', \
         '2023-08-01 08:00:00', '2023-08-01 08:00:00', 0, 1, '<p>Hír</p>');",
        e = image('e'),
        f = image('f'),
    )
}

/// A signed entry for each instance of [`rows`], with the source date as
/// its precondition; the published post's gives the date it keeps.
const SIGNED: &str = "version = 1
[[post_date_shift]]
post_id = 21
expect_date = 2021-09-30

[[post_sentinel_date]]
post_id = 65
expect_date = 1970-01-01

[[post_sentinel_date]]
post_id = 80
expect_date = 1970-01-01
set_date = 2023-08-01
";

/// The scratch files of a run, with `resolutions` as the resolution file
/// and the index images of [`rows`] below `storage_root`, so that V7 finds
/// them.
fn paths(resolutions: &str) -> Paths {
    let paths = Paths::new();
    fs::write(paths.resolutions(), resolutions).expect("the resolution file");
    let index = paths.storage_root().join("posts_images").join("index");
    fs::create_dir_all(&index).expect("posts_images/index");
    for name in [image('e'), image('f')] {
        fs::write(index.join(name), b"an image").expect("an index image");
    }
    paths
}

/// Runs the task in `mode` with [`paths`] of `resolutions`, over the source
/// `url`.
async fn import(ctx: &AppContext, url: &str, mode: &str, resolutions: &str) -> Run {
    run_reported(&with_source(ctx, url), mode, &paths(resolutions)).await
}

fn instant(text: &str) -> DateTime<Utc> {
    text.parse().expect("RFC 3339")
}

fn day(text: &str) -> NaiveDate {
    NaiveDate::parse_from_str(text, "%Y-%m-%d").expect("a date")
}

/// Asserts that the run left the target empty.
async fn assert_nothing_written(ctx: &AppContext, case: &str) {
    for (table, rows) in target_row_counts(&ctx.db).await {
        assert_eq!(rows, 0, "{case}: {table}");
    }
}

/// The D1 to D5 sections of the sign-off sheet of [`rows`], of which D2 and
/// D3 find none, whose
/// instances propose `d1` (post 21), `d5` (draft 65) and `published`
/// (post 80), as the sheet words them.
fn sheet_sections(d1: &str, d5: &str, published: &str) -> String {
    format!(
        "\n## D1: Bejegyzések egy nappal korábbi dátummal\n\n| Azonosítók | Megnyitás az élő \
         honlapon | Dátum a jelenlegi adatbázisban | Javasolt megoldás |\n|---|---|---|---|\n\
         | 21 | /posts/21 | 2021-09-30 | {d1} |\n\n\
         ## D2: Közzétett bejegyzések szerző nélkül\n\nAz import nem talált ilyen esetet.\n\n\
         ## D3: Közzétett bejegyzések indexkép nélkül\n\nAz import nem talált ilyen esetet.\n\n\
         ## D4: Bejegyzések törzsszöveg nélkül\n\nAz import nem talált ilyen esetet.\n\n\
         ## D5: Bejegyzések helykitöltő dátummal (1970-01-01)\n\n| Azonosítók | Megnyitás az élő \
         honlapon | Dátum a jelenlegi adatbázisban | Javasolt megoldás |\n|---|---|---|---|\n\
         | 65 | - | 1970-01-01 | {d5} |\n\
         | 80 | /posts/80 | 1970-01-01 | {published} |\n\n"
    )
}

/// The three records of [`rows`] in `summary.json`, with the entry of each
/// (`None` for an uncovered one) and its outcome: D1's post 21, D5's draft
/// 65 and D5's published post 80, which proposes nothing without an entry.
fn records(d1: Option<&str>, d5: Option<&str>, published: Option<&str>) -> Value {
    let outcome = |entry: Option<&str>| {
        if entry.is_some() {
            "covered"
        } else {
            "uncovered"
        }
    };
    json!([
        {
            "defect": "D1", "subject": "post 21", "outcome": outcome(d1), "rows": [21],
            "paths": ["/posts/21"], "entry": d1, "expected": d1.map(|_| "2021-09-30"),
            "found": "2021-09-30", "proposed": "2021-10-01",
        },
        {
            "defect": "D5", "subject": "post 65", "outcome": outcome(d5), "rows": [65],
            "paths": [], "entry": d5, "expected": d5.map(|_| "1970-01-01 on a draft"),
            "found": "1970-01-01 on a draft", "proposed": "none",
        },
        {
            "defect": "D5", "subject": "post 80", "outcome": outcome(published), "rows": [80],
            "paths": ["/posts/80"], "entry": published,
            "expected": published.map(|_| "1970-01-01 on a published post"),
            "found": "1970-01-01 on a published post",
            "proposed": published.map(|_| "2023-08-01"),
        },
    ])
}

/// The posts that `apply` wrote, in id order.
async fn imported(ctx: &AppContext) -> Vec<posts::Model> {
    posts::Entity::find()
        .order_by_asc(posts::Column::Id)
        .all(&ctx.db)
        .await
        .expect("the posts")
}

/// The calendar day of the `import` revision of the post `id`.
async fn snapshot_day(ctx: &AppContext, id: i64) -> Option<NaiveDate> {
    let history = revisions::Model::for_record(&ctx.db, "posts", id)
        .await
        .expect("revisions");
    assert_eq!(history.len(), 1, "post {id}");
    assert_eq!(history[0].reason, "import", "post {id}");
    history[0]
        .read_snapshot::<PostRevision>()
        .expect("a post snapshot")
        .date
}

/// The details of the posts' `import` activity entry.
async fn posts_entry(ctx: &AppContext) -> Value {
    let mut entries = activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("posts"))
        .all(&ctx.db)
        .await
        .expect("entries");
    assert_eq!(entries.len(), 1, "one entry per table");
    entries.remove(0).details.expect("details")
}

/// The `date_required` exemptions (data-migration.md §4.3) in the report of
/// the posts table `table`.
fn date_exemptions(table: &Value) -> Vec<Value> {
    table["exempted"]
        .as_array()
        .expect("a list")
        .iter()
        .filter(|row| row["exemption"] == "date_required")
        .cloned()
        .collect()
}

/// The `date_required` exemptions of [`rows`] once D5's draft has lost its
/// date: it and the draft that had none, alike.
fn undated_drafts() -> Vec<Value> {
    [65, 66]
        .into_iter()
        .map(|id| {
            json!({
                "row": format!("id {id}"), "field": "date", "exemption": "date_required",
                "detail": "a draft without a date; its next save sets one",
            })
        })
        .collect()
}

/// Asserts what `apply` with [`SIGNED`] wrote: D1's post one day later in
/// its row (the Budapest midnight), its revision and V4, D5's draft and the
/// draft without a date without one and exempted alike, D5's published post
/// with the date that its entry gives and not exempted, the post created at
/// the cut-off unchanged, and the resolved ids in the activity entry.
async fn assert_resolved_rows(ctx: &AppContext, run: &Run) {
    let posts = imported(ctx).await;
    let dates: Vec<(i64, Option<DateTime<Utc>>)> = posts
        .iter()
        .map(|post| (post.id, post.date.map(|date| date.to_utc())))
        .collect();
    assert_eq!(
        dates,
        [
            // The Budapest midnight of 2021-10-01, in summer time.
            (21, Some(instant("2021-09-30T22:00:00Z"))),
            // The Budapest midnight of 2022-01-21, in winter time.
            (24, Some(instant("2022-01-20T23:00:00Z"))),
            (65, None),
            (66, None),
            // The Budapest midnight of 2023-08-01, the date that the entry
            // gives, in summer time.
            (80, Some(instant("2023-07-31T22:00:00Z"))),
        ]
    );
    for (id, expected) in [
        (21, Some(day("2021-10-01"))),
        (24, Some(day("2022-01-21"))),
        (65, None),
        (66, None),
        (80, Some(day("2023-08-01"))),
    ] {
        assert_eq!(snapshot_day(ctx, id).await, expected, "post {id}");
    }
    assert_eq!(
        posts_entry(ctx).await["resolved"],
        json!({ "D1": [21], "D5": [65, 80] })
    );

    let table = run.table("posts");
    assert_eq!(table["checks"]["V4"], "passed", "{table}");
    assert_eq!(table["checks"]["V7"], "passed", "{table}");
    // The index images of posts 21, 24, 65 and 80, which [`paths`] wrote.
    assert_eq!(
        table["files"],
        json!({ "checked": 4, "missing": [] }),
        "{table}"
    );
    assert_eq!(date_exemptions(&table), undated_drafts(), "{table}");
}

/// public-api.md §17.2, data-migration.md §8.1, §8.2: with a signed entry
/// for each instance, a dry run passes and writes nothing, and `apply`
/// imports D1's post one day later, D5's draft without a date and D5's
/// published post with the date that its entry gives. The admin shows the
/// dates so, and the next save of either undated draft needs a date (ADR
/// 0018 §1.3); D5's draft then stores the one it is given. Draft 66 is
/// only refused: it has no index image either, which its next save must
/// also bring (parity POS-H13), and that rule is not this slice's.
#[tokio::test]
async fn signed_entries_resolve_both_defects_and_the_next_save_of_a_draft_sets_its_date() {
    with_legacy_rows(&rows(), |url| async move {
        with_server_at(start(), |server, ctx, _clock| async move {
            let dry_run = import(&ctx, &url, "dry-run", SIGNED).await;
            assert_eq!(dry_run.error, None);
            assert_nothing_written(&ctx, "the dry run").await;
            assert_eq!(
                dry_run.summary["defects"]["checked"],
                json!(CHECKED_DEFECTS)
            );
            assert_eq!(
                dry_run.summary["defects"]["records"],
                records(
                    Some("post_date_shift[1]"),
                    Some("post_sentinel_date[1]"),
                    Some("post_sentinel_date[2]")
                )
            );
            assert!(
                dry_run
                    .sheet
                    .contains(&sheet_sections("2021-10-01", "dátum nélkül", "2023-08-01")),
                "{}",
                dry_run.sheet
            );

            let run = import(&ctx, &url, "apply", SIGNED).await;
            assert_eq!(run.error, None);
            assert_eq!(run.summary["defects"], dry_run.summary["defects"]);
            assert_eq!(run.sheet, dry_run.sheet);
            assert_resolved_rows(&ctx, &run).await;

            // The dates as the editors see them in the admin.
            let user = writer(&ctx).await;
            for (id, date) in [
                (21, json!("2021-10-01")),
                (24, json!("2022-01-21")),
                (65, Value::Null),
                (66, Value::Null),
                (80, json!("2023-08-01")),
            ] {
                let path = format!("/api/admin/posts/{id}");
                let response = call(&server, &ctx, Method::GET, &path, Some(&user)).await;
                assert_eq!(response.status_code(), StatusCode::OK, "{path}");
                assert_eq!(response.json::<Value>()["date"], date, "{path}");
            }

            // The next save of either undated draft, as the form sends it,
            // needs a date. The date is the first field checked, so draft
            // 66's missing index image does not come first.
            let undated_save = |title: &str| {
                json!({
                    "title": title,
                    "description": null,
                    "date": null,
                    "label_ids": [],
                    "author_id": null,
                    "color": "#111111",
                    "featured": false,
                    "published": false,
                })
            };
            for (id, title) in [(65, "Régi piszkozat"), (66, "Másik piszkozat")] {
                let path = format!("/api/admin/posts/{id}");
                let body = undated_save(title);
                let refused = send(&server, &ctx, &Method::PUT, &path, &user, &body).await;
                assert_eq!(
                    refused.status_code(),
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "{path}"
                );
                let envelope = refused.json::<Value>();
                assert_eq!(
                    (&envelope["error"], &envelope["field"]),
                    (&json!("post.date_required"), &json!("date")),
                    "{path}: {envelope}"
                );
                assert_eq!(snapshot_day(&ctx, id).await, None, "{path}: nothing saved");
            }

            // With a date, D5's draft stores it.
            let path = "/api/admin/posts/65";
            let mut body = undated_save("Régi piszkozat");
            body["date"] = json!("2026-12-10");
            let saved = send(&server, &ctx, &Method::PUT, path, &user, &body).await;
            assert_eq!(saved.status_code(), StatusCode::OK, "{}", saved.text());
            assert_eq!(saved.json::<Value>()["date"], "2026-12-10");
            let stored = posts::Entity::find_by_id(65)
                .one(&ctx.db)
                .await
                .expect("read the draft")
                .expect("the draft");
            assert_eq!(
                stored.date.map(|date| date.to_utc()),
                Some(instant("2026-12-09T23:00:00Z"))
            );
        })
        .await;
    })
    .await;
}

/// data-migration.md §8.1, §8.2, ADR 0047: without an entry, a dry run
/// applies each default, lists the three posts in the report and on the
/// sign-off sheet, and fails at its end. D5's published post has no default
/// (a published post keeps a date, which only its entry gives): the dry run
/// keeps its source date in the rows it rolls back and the sheet leaves its
/// date to the editors. `apply` stops at the first instance without an
/// entry, D1's while D1 has none, then the D5 draft's, then the published
/// post's, and writes nothing (research: DECISIONS R53 (D233)).
#[tokio::test]
async fn without_entries_a_dry_run_lists_every_instance_and_apply_stops_at_the_first() {
    with_legacy_rows(&rows(), |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let dry_run = import(&ctx, &url, "dry-run", "version = 1\n").await;
            let message = dry_run.error.clone().expect("the dry run fails at its end");
            assert!(
                message.starts_with(
                    "the run found 3 defect problems (data-migration.md §4.2, §11.1): 3 instances \
                     that the resolution file does not cover, and 0 entries whose precondition \
                     does not hold."
                ),
                "{message}"
            );
            for problem in [
                "\n- D1 post 21 is not covered by the resolution file (its source value is \
                 2021-09-30): add a post_date_shift entry for it once the editors have signed it \
                 (data-migration.md §8.2)",
                "\n- D5 post 65 is not covered by the resolution file (its source value is \
                 1970-01-01 on a draft): add a post_sentinel_date entry for it once the editors \
                 have signed it (data-migration.md §8.2)",
                "\n- D5 post 80 is not covered by the resolution file (its source value is \
                 1970-01-01 on a published post): add a post_sentinel_date entry for it once the \
                 editors have signed it (data-migration.md §8.2)",
            ] {
                assert!(message.contains(problem), "{problem} in {message}");
            }
            assert_eq!(
                dry_run.summary["defects"]["records"],
                records(None, None, None)
            );
            // The dry run wrote D5's default: draft 65 went in without a
            // date, so it is exempted from the date rule like draft 66, as
            // after `apply` with entries. The published post kept its source
            // date, which satisfies every rule of the target, so it is not
            // exempted. D1's default leaves no mark outside the rolled-back
            // rows (V4 compares them with cells built from the same day), so
            // the domain tests of `post_dates` and `posts` pin the day it
            // writes.
            let table = dry_run.table("posts");
            assert_eq!(date_exemptions(&table), undated_drafts(), "{table}");
            assert_eq!(table["checks"]["V4"], "passed", "{table}");
            assert!(
                dry_run.sheet.contains(&sheet_sections(
                    "2021-10-01",
                    "dátum nélkül",
                    EDITORS_DECIDE
                )),
                "{}",
                dry_run.sheet
            );
            assert_nothing_written(&ctx, "the dry run").await;

            let stopped = import(&ctx, &url, "apply", "version = 1\n").await;
            assert_eq!(
                stopped.error.as_deref(),
                Some(
                    "refusing to import: D1 post 21 is not covered by the resolution file (its \
                     source value is 2021-09-30): add a post_date_shift entry for it once the \
                     editors have signed it (data-migration.md §8.2)"
                )
            );
            // Stopped before `posts` was written.
            assert_eq!(stopped.table("posts"), Value::Null);
            assert_nothing_written(&ctx, "apply without D1's entry").await;

            let d1_only = "version = 1\n[[post_date_shift]]\npost_id = 21\nexpect_date = \
                           2021-09-30\n";
            let stopped = import(&ctx, &url, "apply", d1_only).await;
            assert_eq!(
                stopped.error.as_deref(),
                Some(
                    "refusing to import: D5 post 65 is not covered by the resolution file (its \
                     source value is 1970-01-01 on a draft): add a post_sentinel_date entry for \
                     it once the editors have signed it (data-migration.md §8.2)"
                )
            );
            assert_eq!(stopped.table("posts"), Value::Null);
            assert_nothing_written(&ctx, "apply without the D5 draft's entry").await;

            // With the draft signed, `apply` still stops at the published
            // post: it is never imported with the placeholder.
            let drafts_signed = format!(
                "{d1_only}[[post_sentinel_date]]\npost_id = 65\nexpect_date = 1970-01-01\n"
            );
            let stopped = import(&ctx, &url, "apply", &drafts_signed).await;
            assert_eq!(
                stopped.error.as_deref(),
                Some(
                    "refusing to import: D5 post 80 is not covered by the resolution file (its \
                     source value is 1970-01-01 on a published post): add a post_sentinel_date \
                     entry for it once the editors have signed it (data-migration.md §8.2)"
                )
            );
            assert_eq!(stopped.table("posts"), Value::Null);
            assert_nothing_written(&ctx, "apply without the published post's entry").await;
        })
        .await;
    })
    .await;
}

/// data-migration.md §8.1, §8.2: an entry whose precondition no longer
/// holds names the expected and the found value. Post 21's date was changed
/// after the sign-off; post 24 was created at the cut-off, so D1 does not
/// find it; draft 66 has no date; post 30 is gone; and post 80 was signed
/// as a draft but has been published since, so its entry, which gives no
/// date, no longer holds (research: DECISIONS R53 (D233)). A dry run lists
/// them all and fails at its end; `apply` stops at the first, post 21.
#[tokio::test]
async fn an_entry_that_no_longer_matches_names_the_expected_and_the_found_value() {
    let resolutions = "version = 1
[[post_date_shift]]
post_id = 21
expect_date = 2021-09-29

[[post_date_shift]]
post_id = 24
expect_date = 2022-01-21

[[post_date_shift]]
post_id = 30
expect_date = 2020-01-01

[[post_sentinel_date]]
post_id = 65
expect_date = 1970-01-01

[[post_sentinel_date]]
post_id = 66
expect_date = 1970-01-01

[[post_sentinel_date]]
post_id = 80
expect_date = 1970-01-01
";
    with_legacy_rows(&rows(), |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let dry_run = import(&ctx, &url, "dry-run", resolutions).await;
            let message = dry_run.error.clone().expect("the dry run fails at its end");
            assert!(
                message.starts_with(
                    "the run found 5 defect problems (data-migration.md §4.2, §11.1): 0 instances \
                     that the resolution file does not cover, and 5 entries whose precondition \
                     does not hold."
                ),
                "{message}"
            );
            for problem in [
                "\n- D1 post 21: the precondition of post_date_shift[1] does not hold: \
                 expect_date is 2021-09-29, but the source has 2021-09-30. The row changed since \
                 the sign-off: sign the entry again (data-migration.md §8.2)",
                "\n- D1 post 24: post_date_shift[2] covers it, but the D1 rule no longer finds it \
                 (expect_date is 2022-01-21, the source has 2022-01-21): the row no longer has the \
                 defect, so remove the entry or sign it again (data-migration.md §8.2)",
                "\n- D1 post 30: post_date_shift[3] covers it, but the D1 rule no longer finds it \
                 (expect_date is 2020-01-01, the source has no such row): the row is gone, so \
                 remove the entry (data-migration.md §8.2)",
                "\n- D5 post 66: post_sentinel_date[2] covers it, but the D5 rule no longer finds \
                 it (expect_date is 1970-01-01 on a draft, the source has none on a draft): the \
                 row no longer has the defect, so remove the entry or sign it again \
                 (data-migration.md §8.2)",
                "\n- D5 post 80: the precondition of post_sentinel_date[3] does not hold: the \
                 entry has no set_date, which states a draft, but the post is published \
                 (expect_date is 1970-01-01 on a draft, the source has 1970-01-01 on a published \
                 post): the post was published after the sign-off, or the entry lacks its \
                 set_date. A published post keeps a date: sign the entry again with the date it \
                 gets in set_date (data-migration.md §8.1, §8.2)",
            ] {
                assert!(message.contains(problem), "{problem} in {message}");
            }
            let outcomes: Vec<(&Value, &Value)> = dry_run.summary["defects"]["records"]
                .as_array()
                .expect("records")
                .iter()
                .map(|record| (&record["subject"], &record["outcome"]))
                .collect();
            assert_eq!(
                outcomes,
                [
                    (&json!("post 21"), &json!("changed")),
                    (&json!("post 24"), &json!("stale")),
                    (&json!("post 30"), &json!("stale")),
                    (&json!("post 65"), &json!("covered")),
                    (&json!("post 66"), &json!("stale")),
                    (&json!("post 80"), &json!("changed")),
                ]
            );
            // The sheet lists the instances with what the run proposes: the
            // default for the changed post, and nothing for the published
            // post, whose date the editors give; the stale entries are the
            // maintainer's to fix, so only the report lists them.
            assert!(
                dry_run.sheet.contains(&sheet_sections(
                    "2021-10-01",
                    "dátum nélkül",
                    EDITORS_DECIDE
                )),
                "{}",
                dry_run.sheet
            );
            for post in ["| 24 |", "| 30 |", "| 66 |"] {
                assert!(!dry_run.sheet.contains(post), "{post} in {}", dry_run.sheet);
            }
            assert_nothing_written(&ctx, "the dry run").await;

            let stopped = import(&ctx, &url, "apply", resolutions).await;
            assert_eq!(
                stopped.error.as_deref(),
                Some(
                    "refusing to import: D1 post 21: the precondition of post_date_shift[1] does \
                     not hold: expect_date is 2021-09-29, but the source has 2021-09-30. The row \
                     changed since the sign-off: sign the entry again (data-migration.md §8.2)"
                )
            );
            assert_nothing_written(&ctx, "apply").await;
        })
        .await;
    })
    .await;
}

/// data-migration.md §8.1, §8.2, research: DECISIONS R53 (D233): every
/// other entry signed, the draft's entry of a post published since the
/// sign-off still stops `apply`, so the post is never imported without a
/// date or with the placeholder. A dry run lists it as changed, with no
/// proposed date, and fails at its end.
#[tokio::test]
async fn a_draft_entry_for_a_post_published_since_stops_apply() {
    let signed_as_draft = SIGNED.replace("set_date = 2023-08-01\n", "");
    with_legacy_rows(&rows(), |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let problem = "D5 post 80: the precondition of post_sentinel_date[2] does not hold: \
                           the entry has no set_date, which states a draft, but the post is \
                           published (expect_date is 1970-01-01 on a draft, the source has \
                           1970-01-01 on a published post): the post was published after the \
                           sign-off, or the entry lacks its set_date. A published post keeps a \
                           date: sign the entry again with the date it gets in set_date \
                           (data-migration.md §8.1, §8.2)";
            let dry_run = import(&ctx, &url, "dry-run", &signed_as_draft).await;
            let message = dry_run.error.clone().expect("the dry run fails at its end");
            assert!(
                message.starts_with(
                    "the run found 1 defect problem (data-migration.md §4.2, §11.1): 0 instances \
                     that the resolution file does not cover, and 1 entry whose precondition \
                     does not hold."
                ),
                "{message}"
            );
            assert!(message.contains(&format!("\n- {problem}")), "{message}");
            let record = &dry_run.summary["defects"]["records"][2];
            assert_eq!(
                (&record["subject"], &record["outcome"], &record["proposed"]),
                (&json!("post 80"), &json!("changed"), &Value::Null),
                "{record}"
            );
            assert_nothing_written(&ctx, "the dry run").await;

            let stopped = import(&ctx, &url, "apply", &signed_as_draft).await;
            assert_eq!(
                stopped.error.as_deref(),
                Some(format!("refusing to import: {problem}").as_str())
            );
            assert_eq!(stopped.table("posts"), Value::Null);
            assert_nothing_written(&ctx, "apply with the draft's entry").await;
        })
        .await;
    })
    .await;
}
