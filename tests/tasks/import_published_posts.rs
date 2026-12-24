//! D2 and D3, a published legacy post without an author or without an index
//! image (data-migration.md §8.1, parity POS-H12 and POS-H13), as the
//! `import_mysql` task resolves them, run as Loco runs the task from
//! synthetic legacy rows into the test's own database.
//!
//! The rows are the shapes of public-api.md §17.2: two published posts
//! without an author, a published post whose index image is missing or has
//! been set in the source, a draft that has neither, and a complete post.
//! The tests cover:
//!
//! - signed entries, in a dry run and in `apply`: the named author and the
//!   generic one in the rows, the `import` revisions, V4 and the public API;
//!   the generic author that the import adds, with its id from the sequence
//!   (§5.1), its revision, its activity entry and its place in V1, V2 and the
//!   report; the image that the editors set, in V7 and in the public API; and
//!   the draft, which stays as it is;
//! - a source that has the generic author already, which gets no second one;
//! - the same rows without an entry: a dry run gives the generic author,
//!   leaves the post without an image out, counts every fault once and fails
//!   at its end; `apply` stops at the first, naming the post and what to
//!   write into the file, and writes nothing;
//! - entries that no longer hold, and one that names an author whom the
//!   source does not have;
//! - a signed index image without its file, which V7 finds.
//!
//! Every name is invented.

use std::fs;

use axum::http::StatusCode;
use backend3::{
    domain::{
        authors::AuthorRevision,
        import_mysql::{published_posts::INDEX_IMAGE_CHECK, signoff::EDITORS_DECIDE},
        posts::PostRevision,
    },
    models::{activity_log, authors, posts, revisions},
};
use loco_rs::app::AppContext;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, QueryOrder, Statement,
};
use serde_json::{Value, json};

use super::{
    import_mysql::{Paths, Run, run_reported, start, target_row_counts, with_source},
    legacy_rows::with_legacy_rows,
};
use crate::support::{public_get, with_app_at, with_server_at};

/// The index image of every post that has one, and the one that the editors
/// set on post 70.
const IMAGE: &str = "index/0123456789abcdef0123456789abcdef.jpg";

/// An author whose name is nearly the generic one's: a space follows it.
const NAMESAKE: &str = "(31, 'Szerkesztőség ')";

/// The legacy rows: the authors 4, 12 and `third`, and five posts, all
/// created after D1's cut-off, with a body and a date.
///
/// - 2: published and complete, by author 4.
/// - 55 and 61: published, without an author (D2). The normaliser rewrites
///   the body of 55, so that post has an `import_original` revision too.
/// - 70: published, by author 4, with `image` as its index image; `None` is
///   D3. It has the label 1.
/// - 75: a draft without an author and an index image.
///
/// MySQL issued the author ids up to 57, whose rows are gone, so the next one
/// is 58.
fn rows(third: &str, image: Option<&str>) -> String {
    let image = image.map_or_else(|| "NULL".to_owned(), |path| format!("'{path}'"));
    format!(
        "INSERT INTO posts_authors (id, name) VALUES (4, 'Próba Író'), (12, 'Minta Szerző'), \
         {third}; ALTER TABLE posts_authors AUTO_INCREMENT = 58; \
         INSERT INTO posts_labels (id, name, color) VALUES (1, 'Hírek', '#111111'); \
         INSERT INTO posts_data (id, title, color, index_image, author_id, images, date, \
         created_at, updated_at, featured, published, content) VALUES \
         (2, 'Rendben', '#111111', '{IMAGE}', 4, '[]', '2022-09-01', \
         '2022-09-01 08:00:00', '2022-09-01 08:00:00', 0, 1, '<p>Hír</p>'), \
         (55, 'Egyik hír', '#111111', '{IMAGE}', NULL, '[]', '2022-05-01', \
         '2022-05-01 08:00:00', '2022-05-01 08:00:00', 0, 1, '<p>K&ouml;nyv</p>'), \
         (61, 'Másik hír', '#111111', '{IMAGE}', NULL, '[]', '2022-06-01', \
         '2022-06-01 08:00:00', '2022-06-01 08:00:00', 0, 1, '<p>Hír</p>'), \
         (70, 'Képes hír', '#111111', {image}, 4, '[]', '2022-07-01', \
         '2022-07-01 08:00:00', '2022-07-01 08:00:00', 0, 1, '<p>Hír</p>'), \
         (75, 'Piszkozat', '#111111', NULL, NULL, '[]', '2022-08-01', \
         '2022-08-01 08:00:00', '2022-08-01 08:00:00', 0, 0, '<p>Hír</p>'); \
         INSERT INTO posts_pivot_labels_data (labels_id, posts_id) VALUES (1, 70);"
    )
}

/// A `[[post_author]]` entry that gives `post` the author `set_author`, as
/// TOML writes it.
fn author_entry(post: u32, set_author: &str) -> String {
    format!(
        "[[post_author]]\npost_id = {post}\nexpect_author_id = \"none\"\nset_author = \
         {set_author}\n"
    )
}

/// The `[[post_index_image]]` entry that pins `image` on post 70.
fn image_entry(image: &str) -> String {
    format!("[[post_index_image]]\npost_id = 70\nexpect_index_image = \"{image}\"\n")
}

/// The resolution file of the given entries.
fn file(entries: &[String]) -> String {
    format!("version = 1\n{}", entries.concat())
}

/// A signed entry for every defect of [`rows`]: author 12 for post 55, the
/// generic author for post 61, and [`IMAGE`], as set in the source, for post
/// 70.
fn signed() -> String {
    file(&[
        author_entry(55, "12"),
        author_entry(61, "\"generic\""),
        image_entry(IMAGE),
    ])
}

/// Runs the task in `mode` over the source `url`, with `resolutions` as the
/// resolution file and [`IMAGE`] below `storage_root`, so that V7 finds it.
async fn import(ctx: &AppContext, url: &str, mode: &str, resolutions: &str) -> Run {
    let paths = Paths::new();
    fs::write(paths.resolutions(), resolutions).expect("the resolution file");
    let folder = paths.storage_root().join("posts_images");
    fs::create_dir_all(folder.join("index")).expect("posts_images/index");
    fs::write(folder.join(IMAGE), b"an image").expect("the index image");
    run_reported(&with_source(ctx, url), mode, &paths).await
}

/// D3's problem with post 70 while it has no index image and no entry.
const NO_IMAGE: &str = "D3 post 70 is not covered by the resolution file (its source value is none): \
                        the editors fix it in the current admin before the final dump, then add a \
                        post_index_image entry with the fixed value once they have signed it \
                        (data-migration.md §8.1, §8.2)";

/// D2's problem with `post` while it has no entry.
fn no_author(post: u32) -> String {
    format!(
        "D2 post {post} is not covered by the resolution file (its source value is none): add a \
         post_author entry for it once the editors have signed it (data-migration.md §8.2)"
    )
}

/// Asserts that the run left the target empty.
async fn assert_nothing_written(ctx: &AppContext, case: &str) {
    for (table, rows) in target_row_counts(&ctx.db).await {
        assert_eq!(rows, 0, "{case}: {table}");
    }
}

/// The imported posts, as id, author and index image.
async fn imported_posts(ctx: &AppContext) -> Vec<(i64, Option<i64>, Option<String>)> {
    posts::Entity::find()
        .order_by_asc(posts::Column::Id)
        .all(&ctx.db)
        .await
        .expect("the posts")
        .into_iter()
        .map(|post| (post.id, post.author_id, post.index_image))
        .collect()
}

/// The posts of [`rows`] with an index image on post 70, as
/// [`imported_posts`] gives them, once D2 gave post 55 the author `first` and
/// post 61 the author `second`.
fn posts_by(first: i64, second: i64) -> [(i64, Option<i64>, Option<String>); 5] {
    let image = || Some(IMAGE.to_owned());
    [
        (2, Some(4), image()),
        (55, Some(first), image()),
        (61, Some(second), image()),
        (70, Some(4), image()),
        (75, None, None),
    ]
}

/// The imported authors, as id and name.
async fn imported_authors(ctx: &AppContext) -> Vec<(i64, String)> {
    authors::Entity::find()
        .order_by_asc(authors::Column::Id)
        .all(&ctx.db)
        .await
        .expect("the authors")
        .into_iter()
        .map(|author| (author.id, author.name))
        .collect()
}

/// The history of a row, whose `reasons` are asserted, in their order.
async fn history(
    ctx: &AppContext,
    table: &str,
    id: i64,
    reasons: &[&str],
) -> Vec<revisions::Model> {
    let history = revisions::Model::for_record(&ctx.db, table, id)
        .await
        .expect("revisions");
    let found: Vec<&str> = history
        .iter()
        .map(|revision| revision.reason.as_str())
        .collect();
    assert_eq!(found, reasons, "{table} {id}");
    history
}

/// The details of the `import` activity entry of `table`.
async fn activity(ctx: &AppContext, table: &str) -> Value {
    let mut entries = activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq(table))
        .all(&ctx.db)
        .await
        .expect("entries");
    assert_eq!(entries.len(), 1, "one entry for {table}");
    entries.remove(0).details.expect("details")
}

/// The first column of the one row of `sql`.
async fn scalar(ctx: &AppContext, sql: &str) -> i64 {
    ctx.db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
        .expect("one row")
        .try_get_by_index(0)
        .expect("a number")
}

/// A D2 or D3 record of `summary.json` whose source value is NULL.
fn record(defect: &str, post: u32, entry: Option<&str>, proposed: &Value) -> Value {
    json!({
        "defect": defect, "subject": format!("post {post}"),
        "outcome": if entry.is_some() { "covered" } else { "uncovered" }, "rows": [post],
        "paths": [format!("/posts/{post}")], "entry": entry,
        "expected": entry.map(|_| "none"), "found": "none", "proposed": proposed,
    })
}

/// The D3 record of post 70 once the source has the signed image.
fn fixed_record() -> Value {
    json!({
        "defect": "D3", "subject": "post 70", "outcome": "fixed_in_source", "rows": [70],
        "paths": ["/posts/70"], "entry": "post_index_image[1]", "expected": IMAGE,
        "found": IMAGE, "proposed": null,
    })
}

/// The section of the sign-off sheet under `heading`, without the heading.
fn section<'a>(sheet: &'a str, heading: &str) -> &'a str {
    let (_, rest) = sheet
        .split_once(&format!("\n## {heading}"))
        .unwrap_or_else(|| panic!("no {heading} in {sheet}"));
    rest.split_once("\n## ")
        .map_or(rest, |(section, _)| section)
}

/// Asserts the records beside the rows after `apply` with [`signed`]: the posts'
/// authors in every revision, the one with the legacy body included, because
/// the two differ in the body alone (data-migration.md §5.4); the added
/// author's own revision, the activity entries of both tables, and the next
/// author id, which it takes.
async fn assert_recorded(ctx: &AppContext) {
    let rewritten: &[&str] = &["import_original", "import"];
    for (post, reasons, author) in [
        (55, rewritten, Some(12)),
        (61, &["import"], Some(58)),
        (75, &["import"], None),
    ] {
        for revision in history(ctx, "posts", post, reasons).await {
            let snapshot = revision
                .read_snapshot::<PostRevision>()
                .expect("a post snapshot");
            assert_eq!(
                snapshot.author_id, author,
                "post {post}, {}",
                revision.reason
            );
        }
    }
    assert_eq!(
        history(ctx, "authors", 58, &["import"]).await[0]
            .read_snapshot::<AuthorRevision>()
            .expect("an author snapshot"),
        AuthorRevision {
            name: "Szerkesztőség".to_owned(),
            description: None,
            image: None,
        }
    );
    let entry = activity(ctx, "authors").await;
    assert_eq!(
        (&entry["source_rows"], &entry["rows"], &entry["resolved"]),
        (&json!(3), &json!(4), &json!({ "D2": [58] }))
    );
    assert_eq!(
        activity(ctx, "posts").await["resolved"],
        json!({ "D2": [55, 61] })
    );
    let next = "SELECT nextval(pg_get_serial_sequence('authors', 'id'))";
    assert_eq!(scalar(ctx, next).await, 59);
}

/// Asserts what the report of the run with [`signed`] says of both tables: the
/// row that the import added, the counts, the checks and the files.
fn assert_reported(run: &Run) {
    let table = run.table("authors");
    assert_eq!(table["created"], json!([{ "id": 58, "by": "D2" }]));
    assert_eq!(
        (&table["source_rows"], &table["rows"], &table["next_id"]),
        (&json!(3), &json!(4), &json!(59))
    );
    for name in ["authors", "posts"] {
        let checks = run.table(name)["checks"].clone();
        for check in ["V1", "V2", "V3", "V4", "V7"] {
            assert_eq!(checks[check], "passed", "{name}: {checks}");
        }
    }
    assert!(
        run.markdown.contains(
            "| Table | Created row | Created by |\n|---|---|---|\n| authors | id 58 | D2 |\n"
        ),
        "{}",
        run.markdown
    );
    // V7 looked for the image of each published post.
    assert_eq!(
        run.table("posts")["files"],
        json!({ "checked": 4, "missing": [] })
    );
}

/// public-api.md §17.2, data-migration.md §5.1, §5.4, §6.4, §8.1, §8.2, §10:
/// with a signed entry for each defect, a dry run passes and writes nothing,
/// and `apply` gives post 55 the named author and post 61 the generic one,
/// which it adds because no author has exactly that name: „Szerkesztőség ”
/// with a space is another author and stays. The added author has the first
/// id that MySQL did not issue, a revision and its place in the activity log
/// and in V1 to V4, and the next id follows it. Post 70 has the image that its
/// entry pins, and the draft keeps lacking both. The public API shows the
/// authors and the image.
#[tokio::test]
async fn signed_entries_give_the_named_and_the_generic_author_and_accept_the_set_image() {
    with_legacy_rows(&rows(NAMESAKE, Some(IMAGE)), |url| async move {
        with_server_at(start(), |server, ctx, _clock| async move {
            let dry_run = import(&ctx, &url, "dry-run", &signed()).await;
            assert_eq!(dry_run.error, None);
            assert_nothing_written(&ctx, "the dry run").await;

            let run = import(&ctx, &url, "apply", &signed()).await;
            assert_eq!(run.error, None);
            // The dry run took no id: both runs added author 58.
            assert_eq!(run.summary["defects"], dry_run.summary["defects"]);
            assert_eq!(run.summary["tables"], dry_run.summary["tables"]);
            assert_eq!(run.sheet, dry_run.sheet);
            assert_eq!(
                run.summary["defects"]["records"],
                json!([
                    record("D2", 55, Some("post_author[1]"), &json!("12")),
                    record("D2", 61, Some("post_author[2]"), &json!("generic")),
                    fixed_record(),
                ])
            );

            assert_eq!(imported_posts(&ctx).await, posts_by(12, 58));
            assert_eq!(
                imported_authors(&ctx).await,
                [
                    (4, "Próba Író".to_owned()),
                    (12, "Minta Szerző".to_owned()),
                    (31, "Szerkesztőség ".to_owned()),
                    (58, "Szerkesztőség".to_owned()),
                ]
            );
            assert_recorded(&ctx).await;
            assert_reported(&run);

            // The sheet shows ids and addresses, never a name.
            let missing_authors = section(&run.sheet, "D2");
            for row in [
                "| 55 | /posts/55 | 12 |\n",
                "| 61 | /posts/61 | Szerkesztőség |\n",
            ] {
                assert!(missing_authors.contains(row), "{row} in {missing_authors}");
            }
            assert!(
                section(&run.sheet, "D3").contains(
                    "| 70 | /posts/70 | a jelenlegi adatbázisban már javítva, a jóváhagyott \
                     módon |\n"
                ),
                "{}",
                run.sheet
            );
            assert!(!run.sheet.contains("Minta Szerző"), "{}", run.sheet);

            // What a visitor gets.
            for (post, author) in [
                (55, "Minta Szerző"),
                (61, "Szerkesztőség"),
                (70, "Próba Író"),
            ] {
                let response = public_get(&server, &format!("/api/v1/posts/{post}")).await;
                assert_eq!(response.status_code(), StatusCode::OK, "post {post}");
                let body = response.json::<Value>();
                assert_eq!(body["author"]["name"], author, "post {post}");
                assert_eq!(
                    body["indexImage"],
                    format!("http://localhost/storage/posts_images/{IMAGE}"),
                    "post {post}"
                );
            }
        })
        .await;
    })
    .await;
}

/// data-migration.md §8.1: an author of exactly the generic name takes the
/// posts, also as a dry run's default, and no second one is added. Where
/// every entry names an author, none is needed and none is added.
#[tokio::test]
async fn an_existing_generic_author_is_used_and_no_author_is_added_without_a_need() {
    let exact = "(31, 'Szerkesztőség')";
    with_legacy_rows(&rows(exact, Some(IMAGE)), |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            // Post 61 without an entry: the default is the same author.
            let dry_run = import(
                &ctx,
                &url,
                "dry-run",
                &file(&[author_entry(55, "12"), image_entry(IMAGE)]),
            )
            .await;
            let message = dry_run.error.clone().expect("post 61 has no entry");
            assert!(
                message.starts_with("the run found 1 defect problem"),
                "{message}"
            );
            assert_eq!(dry_run.table("posts")["rows"], 5);

            let run = import(&ctx, &url, "apply", &signed()).await;
            assert_eq!(run.error, None);
            assert_eq!(imported_posts(&ctx).await, posts_by(12, 31));
            assert_eq!(imported_authors(&ctx).await.len(), 3);
            assert_eq!(activity(&ctx, "authors").await["resolved"], json!({}));
            for table in [run.table("authors"), dry_run.table("authors")] {
                assert_eq!(
                    (table.get("created"), &table["rows"], &table["next_id"]),
                    (None, &json!(3), &json!(58)),
                    "{table}"
                );
            }
        })
        .await;
    })
    .await;

    with_legacy_rows(&rows(NAMESAKE, Some(IMAGE)), |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let named = file(&[
                author_entry(55, "12"),
                author_entry(61, "4"),
                image_entry(IMAGE),
            ]);
            let run = import(&ctx, &url, "apply", &named).await;
            assert_eq!(run.error, None);
            assert_eq!(imported_posts(&ctx).await, posts_by(12, 4));
            assert_eq!(imported_authors(&ctx).await.len(), 3);
            assert_eq!(run.table("authors").get("created"), None);
        })
        .await;
    })
    .await;
}

/// data-migration.md §4.2, §8.1, ADR 0047: without an entry, a dry run gives
/// both posts the generic author, which it adds, and has no default for the
/// post without an index image, so it leaves that one out. It counts each
/// fault once, among the defects; the Tables part accounts for the row under
/// the CHECK that takes no such post, and for the label link that points at
/// it.
#[tokio::test]
async fn without_entries_a_dry_run_lists_every_post_once_and_fails_at_its_end() {
    with_legacy_rows(&rows(NAMESAKE, None), |url| async move {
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
            for problem in [&no_author(55), &no_author(61), NO_IMAGE] {
                assert_eq!(
                    message.matches(problem).count(),
                    1,
                    "{problem} in {message}"
                );
            }
            assert!(!message.contains("`posts` id"), "{message}");
            assert!(!message.contains(INDEX_IMAGE_CHECK), "{message}");
            assert!(
                message.contains("a rule of the target refuses 1 row ")
                    && message.contains(
                        "`post_labels` labels_id 1, posts_id 70 is refused by FOREIGN KEY \
                         post_labels_post_id_fkey"
                    ),
                "{message}"
            );
            assert_eq!(
                dry_run.summary["defects"]["records"],
                json!([
                    record("D2", 55, None, &json!("generic")),
                    record("D2", 61, None, &json!("generic")),
                    record("D3", 70, None, &Value::Null),
                ])
            );

            let table = dry_run.table("posts");
            assert_eq!(
                (&table["source_rows"], &table["rows"], &table["refused"]),
                (
                    &json!(5),
                    &json!(4),
                    &json!([{
                        "row": "id 70",
                        "rule": format!("CHECK {INDEX_IMAGE_CHECK}: D3 is open (see Defects)"),
                    }])
                )
            );
            let authors = dry_run.table("authors");
            assert_eq!(authors["created"], json!([{ "id": 58, "by": "D2" }]));
            for table in [&table, &authors] {
                for check in ["V1", "V2", "V3", "V4", "V7"] {
                    assert_eq!(table["checks"][check], "passed", "{table}");
                }
            }
            assert!(
                section(&dry_run.sheet, "D3")
                    .contains(&format!("| 70 | /posts/70 | {EDITORS_DECIDE} |\n")),
                "{}",
                dry_run.sheet
            );
            assert_nothing_written(&ctx, "the dry run").await;
        })
        .await;
    })
    .await;
}

/// data-migration.md §4.2, §8.1, §8.2: `apply` stops at the first post of each
/// defect without an entry, names it and says what to write into the file,
/// and writes nothing: D2 before `authors` is written, D3 before `posts`.
#[tokio::test]
async fn apply_stops_at_the_first_post_without_an_entry_and_says_what_to_write() {
    with_legacy_rows(&rows(NAMESAKE, None), |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            for (resolutions, problem, unwritten) in [
                ("version = 1\n".to_owned(), no_author(55), "authors"),
                (file(&[author_entry(55, "12")]), no_author(61), "authors"),
                (
                    file(&[author_entry(55, "12"), author_entry(61, "\"generic\"")]),
                    NO_IMAGE.to_owned(),
                    "posts",
                ),
            ] {
                let stopped = import(&ctx, &url, "apply", &resolutions).await;
                assert_eq!(
                    stopped.error,
                    Some(format!("refusing to import: {problem}")),
                    "{resolutions}"
                );
                assert_eq!(stopped.table(unwritten), Value::Null, "{resolutions}");
                assert_nothing_written(&ctx, &resolutions).await;
            }
        })
        .await;
    })
    .await;
}

/// The report names the rule that takes no post without an index image by the
/// name of the CHECK in the database.
#[tokio::test]
async fn the_check_that_the_report_names_for_d3_exists() {
    with_app_at(start(), |_router, ctx, _clock| async move {
        assert_eq!(
            scalar(
                &ctx,
                &format!(
                    "SELECT count(*) FROM pg_constraint WHERE conname = '{INDEX_IMAGE_CHECK}' \
                     AND contype = 'c' AND conrelid = 'posts'::regclass"
                ),
            )
            .await,
            1
        );
    })
    .await;
}

/// data-migration.md §8.1, §8.2, public-api.md §17.2: an entry stops `apply`
/// and is a problem of a dry run when its post has an author now, is a draft,
/// or is gone, and when the post's index image is another than the signed
/// one or still missing. Each message says what to do with the entry.
#[tokio::test]
async fn an_entry_that_no_longer_holds_stops_apply_and_is_listed_by_a_dry_run() {
    let other = "index/fedcba9876543210fedcba9876543210.png";
    with_legacy_rows(&rows(NAMESAKE, Some(IMAGE)), |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let entries = [
                author_entry(55, "12"),
                author_entry(61, "\"generic\""),
                image_entry(other),
            ];
            let image_changed = format!(
                "D3 post 70: the precondition of post_index_image[1], which pins the fix made in \
                 the source, does not hold: expect_index_image is {other}, but the source has \
                 {IMAGE}. The row changed since the sign-off: sign the entry again \
                 (data-migration.md §8.1, §8.2)"
            );
            let stopped = import(&ctx, &url, "apply", &file(&entries)).await;
            assert_eq!(
                stopped.error,
                Some(format!("refusing to import: {image_changed}"))
            );
            assert_eq!(stopped.table("posts"), Value::Null);
            assert_nothing_written(&ctx, "another image").await;

            // Post 2 has an author, 75 is a draft and 99 is gone.
            let [first, second, image] = entries;
            let stale = file(&[
                author_entry(2, "12"),
                first,
                second,
                author_entry(75, "12"),
                author_entry(99, "12"),
                image,
            ]);
            let dry_run = import(&ctx, &url, "dry-run", &stale).await;
            let message = dry_run.error.clone().expect("four entries do not hold");
            assert!(
                message.starts_with(
                    "the run found 4 defect problems (data-migration.md §4.2, §11.1): 0 instances \
                     that the resolution file does not cover, and 4 entries whose precondition \
                     does not hold."
                ),
                "{message}"
            );
            let has_author = "D2 post 2: post_author[1] covers it, but the D2 rule no longer \
                              finds it (expect_author_id is none, the source has 4): the row no \
                              longer has the defect, so remove the entry or sign it again \
                              (data-migration.md §8.2)";
            for problem in [
                has_author,
                "D2 post 75: post_author[4] covers it, but the post is a draft now, which the \
                 import takes without an author: remove the entry (data-migration.md §8.1, §8.2)",
                "D2 post 99: post_author[5] covers it, but the D2 rule no longer finds it \
                 (expect_author_id is none, the source has no such row): the row is gone, so \
                 remove the entry (data-migration.md §8.2)",
                &image_changed,
            ] {
                assert!(message.contains(problem), "{problem} in {message}");
            }
            // A stale entry changes nothing: no row is left out, and post 70
            // keeps the image that it has.
            assert_eq!(dry_run.table("posts")["rows"], 5);
            assert_nothing_written(&ctx, "the dry run").await;

            let stopped = import(&ctx, &url, "apply", &stale).await;
            assert_eq!(
                stopped.error,
                Some(format!("refusing to import: {has_author}"))
            );
            assert_nothing_written(&ctx, "a stale entry").await;
        })
        .await;
    })
    .await;

    // The entry was signed, and the image is not in the source.
    with_legacy_rows(&rows(NAMESAKE, None), |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let problem = format!(
                "D3 post 70: the precondition of post_index_image[1] does not hold: \
                 expect_index_image is {IMAGE}, but the source has none"
            );
            let stopped = import(&ctx, &url, "apply", &signed()).await;
            let message = stopped.error.clone().expect("the image is missing");
            assert!(
                message.starts_with(&format!("refusing to import: {problem}")),
                "{message}"
            );
            assert_nothing_written(&ctx, "a missing image").await;
            let dry_run = import(&ctx, &url, "dry-run", &signed()).await;
            let message = dry_run.error.clone().expect("the image is missing");
            assert!(message.contains(&format!("\n- {problem}")), "{message}");
            assert_eq!(dry_run.table("posts")["rows"], 4);
        })
        .await;
    })
    .await;
}

/// data-migration.md §4.2, §8.2: an entry that names an author whom the
/// source does not have refuses its post, with a message that names the
/// entry's author and says what to write instead, also when the run adds the
/// generic author under exactly that id. A dry run lists the post
/// and goes on without it, as it does with a post whose entry names an
/// author that the run left out, here one with a blank name.
#[tokio::test]
async fn an_entry_that_names_an_author_who_is_not_imported_refuses_its_post() {
    with_legacy_rows(&rows(NAMESAKE, Some(IMAGE)), |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let unknown = file(&[
                author_entry(55, "57"),
                author_entry(61, "4"),
                image_entry(IMAGE),
            ]);
            let refusal = "`posts` id 55 is refused by author rule: its post_author entry sets \
                           author 57, whom posts_authors does not have";
            let dry_run = import(&ctx, &url, "dry-run", &unknown).await;
            let message = dry_run.error.clone().expect("a refused row");
            assert!(
                message.starts_with("a rule of the target refuses 1 row "),
                "{message}"
            );
            assert!(message.contains(&format!("\n- {refusal}")), "{message}");
            let table = dry_run.table("posts");
            assert_eq!(table["rows"], 4, "{table}");
            assert_eq!(table["checks"]["V1"], "passed", "{table}");

            let stopped = import(&ctx, &url, "apply", &unknown).await;
            assert_eq!(
                stopped.error,
                Some(format!(
                    "refusing to import: {refusal} (data-migration.md §4.2, §8.2). Set the \
                     entry's set_author to the id of an existing author, or to \"generic\", and \
                     have the editors sign it again"
                ))
            );
            assert_nothing_written(&ctx, "an unknown author").await;
        })
        .await;
    })
    .await;

    // The next id of `posts_authors`, which the run gives the generic author
    // that post 61 needs. The entry names an author whom the source does not
    // have, so post 55 is refused here too and not given to the generic one.
    with_legacy_rows(&rows(NAMESAKE, Some(IMAGE)), |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let next_id = file(&[
                author_entry(55, "58"),
                author_entry(61, "\"generic\""),
                image_entry(IMAGE),
            ]);
            let refusal = "`posts` id 55 is refused by author rule: its post_author entry sets \
                           author 58, whom posts_authors does not have";
            let dry_run = import(&ctx, &url, "dry-run", &next_id).await;
            let message = dry_run.error.clone().expect("a refused row");
            assert!(message.contains(&format!("\n- {refusal}")), "{message}");
            assert_eq!(
                dry_run.table("authors")["created"],
                json!([{ "id": 58, "by": "D2" }])
            );
            assert_eq!(dry_run.table("posts")["rows"], 4);

            let stopped = import(&ctx, &url, "apply", &next_id).await;
            let message = stopped.error.clone().expect("a refused row");
            assert!(
                message.starts_with(&format!("refusing to import: {refusal}")),
                "{message}"
            );
            assert_nothing_written(&ctx, "the added author's id").await;
        })
        .await;
    })
    .await;

    with_legacy_rows(&rows("(31, ' ')", Some(IMAGE)), |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let left_out = file(&[
                author_entry(55, "31"),
                author_entry(61, "4"),
                image_entry(IMAGE),
            ]);
            let dry_run = import(&ctx, &url, "dry-run", &left_out).await;
            let message = dry_run.error.clone().expect("two refused rows");
            assert!(
                message.starts_with("a rule of the target refuses 2 rows "),
                "{message}"
            );
            for refusal in [
                "\n- `authors` id 31 is refused by field rule: name",
                "\n- `posts` id 55 is refused by author rule: D2 gives it author 31, whose own \
                 row is refused",
            ] {
                assert!(message.contains(refusal), "{refusal} in {message}");
            }
        })
        .await;
    })
    .await;
}

/// data-migration.md §10 V7: the entry holds, because the source has the
/// signed path, but the file is not below `storage_root`, so the run fails.
#[tokio::test]
async fn a_signed_index_image_without_its_file_fails_v7() {
    let gone = "index/fedcba9876543210fedcba9876543210.png";
    with_legacy_rows(&rows(NAMESAKE, Some(gone)), |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let entries = file(&[
                author_entry(55, "12"),
                author_entry(61, "\"generic\""),
                image_entry(gone),
            ]);
            for mode in ["dry-run", "apply"] {
                let run = import(&ctx, &url, mode, &entries).await;
                assert!(run.error.is_some(), "{mode}: the file is missing");
                assert_eq!(
                    run.summary["defects"]["records"][2]["outcome"],
                    "fixed_in_source"
                );
                let table = run.table("posts");
                assert_eq!(table["checks"]["V7"], "failed", "{mode}: {table}");
                assert_eq!(
                    table["files"]["missing"][0]["row"], "id 70",
                    "{mode}: {table}"
                );
                assert_nothing_written(&ctx, mode).await;
            }
        })
        .await;
    })
    .await;
}
