//! Tests of the `export_rich_text_bodies` task (editor.md §13.4,
//! data-migration.md §10 V13, ADR 0016 §4), on a per-test database: which
//! rows the file holds and in which order, that the bodies come out byte for
//! byte, that all of them come from one snapshot, the directory and the mode of
//! the file, what a refused, a failed and a skipped run leave behind, and that
//! nothing of a body reaches an error.
//!
//! The last test, [`the_editor_corpus_of_the_importer_s_fixtures_is_exported`],
//! also leaves its export below `target/`, where the Contract CI job's next
//! step runs the editor over it (`npm run editor-corpus` in `admin/`): the
//! task and the program that reads its file meet there. Every row is
//! invented.

use std::{
    collections::BTreeMap,
    fs,
    num::NonZeroU64,
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
};

use backend3::{
    app::App,
    domain::{
        rich_text::POLICY_VERSION,
        rich_text_export::{BODIES_FILE, ExportedRows, TASK_NAME, UNFINISHED_FILE},
    },
    models::content_normalize::ReadBatches,
    settings::Settings,
    tasks::export_rich_text_bodies::{export, snapshot},
};
use loco_rs::{Result, app::AppContext, boot::run_task, task::Vars};
use sea_orm::{ConnectionTrait, DatabaseTransaction, DbBackend, Statement, TransactionTrait as _};
use serde_json::{Value, json};

use crate::support::{
    LockRequest, ScratchDir, concurrent::with_second_pool, hold_task_lock, repository_root,
    wait_for_lock_request, with_app,
};

/// Text that stands in every body of the tests about failures, and that no
/// message may hold.
const MARKER: &str = "Titkos-Piszkozat-7f3a";

/// A body with what a line format can get wrong: every kind of line end
/// that a text column takes, quotes, backslashes, escapes as text, a
/// control character, a character outside the basic plane and the named
/// references that a stored body keeps.
const AWKWARD: &str = "<p>\"a\" 'b' \\ \\u0000 \\ud800 &nbsp;&amp;</p>\n<p>\r\u{2028}\u{2029}\u{85}\t\
                       \u{1}\u{7f}\u{feff}</p>\r\n<p>Árvíztűrő 😀</p>";

/// Runs the task through the app's registry with `key:value` arguments,
/// as the CLI hands them over, repeated keys included.
async fn run(ctx: &AppContext, arguments: &[&str]) -> Result<()> {
    let vars = Vars::from_args(
        arguments
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect(),
    );
    run_task::<App>(ctx, Some(&TASK_NAME.to_owned()), &vars).await
}

/// Runs the task into `dir`.
async fn run_into(ctx: &AppContext, dir: &Path) -> Result<()> {
    run(ctx, &[&format!("dir:{}", dir.display())]).await
}

/// Runs `sql`, panicking with it on an error.
async fn execute(db: &impl ConnectionTrait, sql: &str) {
    db.execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// Inserts row `id` of `table` with its body as given, a draft and, with
/// `trashed`, in the trash. Bound parameters, so that every byte arrives.
async fn insert(ctx: &AppContext, table: &str, id: i64, body: Option<&str>, trashed: bool) {
    let sql = match table {
        "posts" => {
            "INSERT INTO posts (id, title, color, preview_token, content, content_policy, \
             deleted_at) VALUES ($1, 'Cím', '#123456', 'token-' || $1::text, $2, $3, \
             CASE WHEN $4 THEN now() END)"
        }
        "pages" => {
            "INSERT INTO pages (id, title, slug, content, content_policy, deleted_at) VALUES \
             ($1, 'Cím', 'oldal-' || $1::text, $2, $3, CASE WHEN $4 THEN now() END)"
        }
        other => panic!("no table {other}"),
    };
    ctx.db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            sql,
            [
                id.into(),
                body.map(str::to_owned).into(),
                body.map(|_| POLICY_VERSION.to_owned()).into(),
                trashed.into(),
            ],
        ))
        .await
        .unwrap_or_else(|error| panic!("{table} {id}: {error}"));
}

/// The lines of the export in `dir`, each parsed.
fn lines(dir: &Path) -> Vec<Value> {
    let bytes = fs::read(dir.join(BODIES_FILE)).expect("the export");
    assert_eq!(bytes.last(), Some(&b'\n'));
    bytes[..bytes.len() - 1]
        .split(|&byte| byte == b'\n')
        .map(|line| serde_json::from_slice(line).expect("a line of JSON"))
        .collect()
}

/// The names in `dir`, sorted; empty when it does not exist.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir).map_or_else(
        |_| Vec::new(),
        |entries| {
            entries
                .map(|entry| {
                    let name = entry.expect("an entry").file_name();
                    name.into_string().expect("UTF-8")
                })
                .collect()
        },
    );
    names.sort();
    names
}

/// The permission bits of `path`.
fn mode(path: &Path) -> u32 {
    fs::metadata(path).expect("exists").permissions().mode() & 0o777
}

/// How many revisions and activity entries the database holds.
async fn history(ctx: &AppContext) -> i64 {
    let sql = "SELECT (SELECT count(*) FROM revisions) + (SELECT count(*) FROM activity_log)";
    ctx.db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .expect(sql)
        .expect("one row")
        .try_get_by_index(0)
        .expect("a count")
}

/// `settings.media.root` of the test configuration.
fn media_root(ctx: &AppContext) -> PathBuf {
    Settings::from_section(ctx.config.settings.as_ref())
        .expect("settings")
        .media
        .root
}

/// Exports into `dir` and runs `meanwhile` when the export has read the posts
/// and waits for the pages. Their table is locked by another transaction,
/// which `meanwhile` gets and which commits after it, so the export goes on
/// only then.
///
/// - `ctx`: the application context.
/// - `dir`: the directory of the export.
/// - `meanwhile`: what happens during the export.
async fn export_interrupted<F>(ctx: &AppContext, dir: &Path, meanwhile: F) -> Result<ExportedRows>
where
    F: AsyncFnOnce(&DatabaseTransaction),
{
    let mut outcome = None;
    // The application's pool has two sessions; the lock and the poll for the
    // export that waits need two more.
    with_second_pool(&ctx.config.database.uri, 2, async |pool| {
        let other = pool.begin().await.expect("a transaction");
        execute(&other, "LOCK TABLE pages IN ACCESS EXCLUSIVE MODE").await;
        let media_root = media_root(ctx);
        let interruption = async {
            let request = LockRequest::Table {
                table: "pages",
                mode: "AccessShareLock",
            };
            wait_for_lock_request(&pool, request).await;
            meanwhile(&other).await;
            other.commit().await.expect("committed");
        };
        let (exported, ()) = tokio::join!(
            export(&ctx.db, dir, &media_root, ReadBatches::TASK),
            interruption
        );
        outcome = Some(exported);
    })
    .await;
    outcome.expect("the export ended")
}

/// Sets the permission bits of `path`.
fn set_mode(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("chmod");
}

#[tokio::test]
async fn every_row_is_in_the_file_once_the_posts_first_each_table_by_id() {
    with_app(|_router, ctx| async move {
        let scratch = ScratchDir::new("export-bodies");
        // Written out of order, so that the file's order is the query's.
        insert(&ctx, "pages", 7, Some("<p>Oldal</p>"), false).await;
        insert(&ctx, "posts", 30, Some(AWKWARD), true).await;
        insert(&ctx, "posts", 4, None, false).await;
        insert(&ctx, "pages", 2, Some(""), true).await;
        insert(&ctx, "posts", 5, Some("<p>Hír</p>"), false).await;
        let dir = scratch.path().join("new/run-1");
        run_into(&ctx, &dir).await.expect("an export");

        let row = |resource: &str, id: i64, body: Option<&str>| {
            json!({
                "resource": resource,
                "id": id,
                "policy": body.map(|_| POLICY_VERSION),
                "body": body,
            })
        };
        assert_eq!(
            lines(&dir),
            [
                row("posts", 4, None),
                row("posts", 5, Some("<p>Hír</p>")),
                row("posts", 30, Some(AWKWARD)),
                row("pages", 2, Some("")),
                row("pages", 7, Some("<p>Oldal</p>")),
                json!({"end": {"posts": 3, "pages": 2}}),
            ]
        );
        assert_eq!(names(&dir), [BODIES_FILE]);
        assert_eq!(mode(&dir.join(BODIES_FILE)), 0o600);
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(history(&ctx).await, 0, "the task writes nothing");
    })
    .await;
}

#[tokio::test]
async fn the_size_of_the_batches_does_not_change_the_file() {
    with_app(|_router, ctx| async move {
        let scratch = ScratchDir::new("export-batches");
        for id in 1..=7 {
            let body = (id % 3 != 0).then(|| format!("<p>Hír {id}</p>"));
            insert(&ctx, "posts", id, body.as_deref(), id % 2 == 0).await;
            insert(&ctx, "pages", id, Some(AWKWARD), false).await;
        }
        let one = NonZeroU64::new(1).expect("positive");
        let two = NonZeroU64::new(2).expect("positive");
        let mut files = Vec::new();
        for (name, batches) in [
            ("task", ReadBatches::TASK),
            (
                "one-row",
                ReadBatches {
                    rows: one,
                    bytes: 1 << 20,
                },
            ),
            (
                "two-rows-one-byte",
                ReadBatches {
                    rows: two,
                    bytes: 1,
                },
            ),
        ] {
            let dir = scratch.path().join(name);
            let rows = export(&ctx.db, &dir, &media_root(&ctx), batches)
                .await
                .expect("an export");
            assert_eq!(rows, ExportedRows { posts: 7, pages: 7 }, "{name}");
            files.push(fs::read(dir.join(BODIES_FILE)).expect("the export"));
        }
        assert_eq!(files[0], files[1]);
        assert_eq!(files[0], files[2]);
    })
    .await;
}

#[tokio::test]
async fn an_empty_database_gives_a_file_that_counts_nothing() {
    with_app(|_router, ctx| async move {
        let scratch = ScratchDir::new("export-empty");
        let dir = scratch.path().join("run");
        run_into(&ctx, &dir).await.expect("an export");
        assert_eq!(lines(&dir), [json!({"end": {"posts": 0, "pages": 0}})]);
    })
    .await;
}

#[tokio::test]
async fn a_directory_in_use_or_in_the_media_root_and_every_bad_argument_are_refused() {
    with_app(|_router, ctx| async move {
        let scratch = ScratchDir::new("export-refused");
        insert(&ctx, "posts", 1, Some(&format!("<p>{MARKER}</p>")), false).await;
        let used = scratch.path().join("used");
        run_into(&ctx, &used).await.expect("the first export");
        let before = fs::read(used.join(BODIES_FILE)).expect("the export");
        insert(&ctx, "posts", 2, Some("<p>új</p>"), false).await;

        let public = media_root(&ctx).join("uploads/corpus");
        let used_dir = format!("dir:{}", used.display());
        let public_dir = format!("dir:{}", public.display());
        let absolute_public = std::path::absolute(&public).expect("a path");
        let public_absolute_dir = format!("dir:{}", absolute_public.display());
        for (arguments, words) in [
            (vec![used_dir.as_str()], "which is not empty"),
            (
                vec![public_absolute_dir.as_str()],
                "inside settings.media.root",
            ),
            (vec![], "the argument `dir` is missing or empty"),
            (vec!["dir:"], "the argument `dir` is missing or empty"),
            (vec!["dir:corpus"], "must be an absolute path"),
            (
                vec![used_dir.as_str(), public_dir.as_str()],
                "given more than once",
            ),
            (
                vec!["report:/x", used_dir.as_str()],
                "takes no argument \"report\"",
            ),
        ] {
            let message = run(&ctx, &arguments)
                .await
                .expect_err("refused")
                .to_string();
            assert!(message.contains(words), "{arguments:?}: {message}");
            assert!(
                message.contains("Nothing was read or written."),
                "{arguments:?}: {message}"
            );
            assert!(!message.contains(MARKER), "{arguments:?}");
        }
        assert_eq!(names(&used), [BODIES_FILE]);
        assert_eq!(
            fs::read(used.join(BODIES_FILE)).expect("the export"),
            before,
            "the older export is as it was"
        );
        assert!(!absolute_public.exists());
    })
    .await;
}

#[tokio::test]
async fn a_failed_run_leaves_an_empty_directory_that_the_next_one_takes() {
    with_app(|_router, ctx| async move {
        let scratch = ScratchDir::new("export-failed");
        insert(&ctx, "posts", 1, Some(&format!("<p>{MARKER}</p>")), false).await;
        // The posts are read and written before the pages fail.
        execute(&ctx.db, "ALTER TABLE pages RENAME TO pages_elsewhere").await;
        let dir = scratch.path().join("run");
        let message = run_into(&ctx, &dir).await.expect_err("fails").to_string();
        assert!(!message.contains(MARKER), "{message}");
        assert!(dir.is_dir());
        assert_eq!(names(&dir), Vec::<String>::new());

        execute(&ctx.db, "ALTER TABLE pages_elsewhere RENAME TO pages").await;
        run_into(&ctx, &dir).await.expect("the same directory");
        assert_eq!(names(&dir), [BODIES_FILE]);
    })
    .await;
}

#[tokio::test]
async fn a_run_that_fails_after_the_file_has_its_name_removes_it_too() {
    // Root can open a directory that nobody may read.
    if rustix::process::geteuid().is_root() {
        return;
    }
    with_app(|_router, ctx| async move {
        let scratch = ScratchDir::new("export-named");
        insert(&ctx, "posts", 1, Some(&format!("<p>{MARKER}</p>")), false).await;
        let dir = scratch.path().join("run");
        // Without the permission to read it, the directory takes the file and
        // its new name, but cannot be opened for the sync that comes last.
        let message = export_interrupted(&ctx, &dir, async |_| set_mode(&dir, 0o300))
            .await
            .expect_err("fails")
            .to_string();
        set_mode(&dir, 0o700);
        assert!(message.contains("nothing was exported"), "{message}");
        assert!(!message.contains(MARKER), "{message}");
        assert_eq!(names(&dir), Vec::<String>::new());
        run_into(&ctx, &dir).await.expect("the same directory");
    })
    .await;
}

#[tokio::test]
async fn a_failed_run_that_cannot_remove_its_file_says_where_it_is() {
    // Root can remove a file from a directory that nobody may write to.
    if rustix::process::geteuid().is_root() {
        return;
    }
    with_app(|_router, ctx| async move {
        let scratch = ScratchDir::new("export-stuck");
        insert(&ctx, "posts", 1, Some(&format!("<p>{MARKER}</p>")), false).await;
        let dir = scratch.path().join("run");
        let message = export_interrupted(&ctx, &dir, async |_| set_mode(&dir, 0o500))
            .await
            .expect_err("fails")
            .to_string();
        set_mode(&dir, 0o700);
        let left = format!("what it wrote is still in {:?}", dir.join(UNFINISHED_FILE));
        assert!(message.contains(&left), "{message}");
        assert!(message.ends_with("so remove the directory"), "{message}");
        assert!(!message.contains(MARKER), "{message}");
        assert_eq!(names(&dir), [UNFINISHED_FILE]);
    })
    .await;
}

#[tokio::test]
async fn a_save_during_the_export_is_not_in_the_file() {
    with_app(|_router, ctx| async move {
        let scratch = ScratchDir::new("export-snapshot");
        insert(&ctx, "posts", 1, Some("<p>Hír</p>"), false).await;
        insert(&ctx, "pages", 1, Some("<p>régi</p>"), false).await;
        let dir = scratch.path().join("run");
        // The posts are read, and with them the snapshot is taken.
        let rows = export_interrupted(&ctx, &dir, async |other| {
            execute(other, "UPDATE pages SET content = '<p>új</p>'").await;
            execute(
                other,
                "INSERT INTO pages (id, title, slug) VALUES (2, 'Cím', 'uj-oldal')",
            )
            .await;
        })
        .await
        .expect("an export");
        assert_eq!(rows, ExportedRows { posts: 1, pages: 1 });
        let bodies: Vec<Value> = lines(&dir)
            .iter()
            .map(|line| line["body"].clone())
            .collect();
        assert_eq!(
            bodies,
            [json!("<p>Hír</p>"), json!("<p>régi</p>"), Value::Null]
        );
    })
    .await;
}

#[tokio::test]
async fn the_batches_read_one_snapshot_in_a_transaction_that_cannot_write() {
    with_app(|_router, ctx| async move {
        insert(&ctx, "posts", 1, Some("<p>régi</p>"), false).await;
        let txn = snapshot(&ctx.db).await.expect("a transaction");
        let body = Statement::from_string(DbBackend::Postgres, "SELECT content FROM posts");
        let read = async || -> String {
            txn.query_one_raw(body.clone())
                .await
                .expect("a read")
                .expect("one row")
                .try_get_by_index(0)
                .expect("a body")
        };
        assert_eq!(read().await, "<p>régi</p>");
        execute(&ctx.db, "UPDATE posts SET content = '<p>új</p>'").await;
        assert_eq!(read().await, "<p>régi</p>", "a save during the export");
        let refused = txn
            .execute_unprepared("UPDATE posts SET content = ''")
            .await
            .expect_err("read only")
            .to_string();
        assert!(refused.contains("read-only transaction"), "{refused}");
        txn.rollback().await.expect("rolled back");
    })
    .await;
}

#[tokio::test]
async fn a_run_that_finds_the_lock_held_exports_nothing_and_exits_0() {
    with_app(|_router, ctx| async move {
        let scratch = ScratchDir::new("export-locked");
        insert(&ctx, "posts", 1, Some("<p>Hír</p>"), false).await;
        let used = scratch.path().join("used");
        run_into(&ctx, &used).await.expect("an export");

        let other_run = hold_task_lock(&ctx.db, TASK_NAME).await;
        let dir = scratch.path().join("run");
        run_into(&ctx, &dir)
            .await
            .expect("exit 0 while the lock is held");
        assert_eq!(names(&dir), Vec::<String>::new());
        // An older export would be read as this run's.
        run_into(&ctx, &used)
            .await
            .expect_err("a directory in use, also while the lock is held");
        other_run.rollback().await.expect("release the other run");
    })
    .await;
}

#[tokio::test]
async fn a_part_that_a_killed_run_left_keeps_its_directory_from_being_used() {
    with_app(|_router, ctx| async move {
        let scratch = ScratchDir::new("export-part");
        let dir = scratch.path().join("run");
        fs::create_dir(&dir).expect("a directory");
        fs::write(dir.join(UNFINISHED_FILE), MARKER).expect("a part");
        let message = run_into(&ctx, &dir).await.expect_err("refused").to_string();
        assert!(message.contains("which is not empty"), "{message}");
        assert!(!message.contains(MARKER), "{message}");
        assert_eq!(names(&dir), [UNFINISHED_FILE], "it is the operator's");
    })
    .await;
}

/// The outputs of the importer's fixtures by name, as the import stores
/// them (`tests/fixtures/normalise/README.md`).
fn fixture_outputs() -> BTreeMap<String, String> {
    let dir = repository_root().join("tests/fixtures/normalise");
    fs::read_dir(&dir)
        .expect("the fixtures")
        .map(|entry| entry.expect("an entry").path())
        .filter_map(|path| {
            let name = path.file_name()?.to_str()?.strip_suffix(".out.html")?;
            let body = fs::read_to_string(&path).expect("a fixture");
            Some((name.to_owned(), body))
        })
        .collect()
}

#[tokio::test]
async fn the_editor_corpus_of_the_importer_s_fixtures_is_exported() {
    with_app(|_router, ctx| async move {
        let outputs = fixture_outputs();
        assert!(outputs.len() >= 100, "{} fixtures", outputs.len());
        let mut expected = Vec::new();
        for (table, first) in [("posts", 0), ("pages", 1)] {
            for (id, body) in (1..).zip(outputs.values().skip(first).step_by(2)) {
                insert(&ctx, table, id, Some(body), id % 5 == 0).await;
                expected.push((table, id, Some(body.clone())));
            }
        }
        // The two bodies that no fixture has: none, and the empty one.
        let posts = i64::try_from(expected.iter().filter(|row| row.0 == "posts").count())
            .expect("a small number");
        insert(&ctx, "posts", posts + 1, None, false).await;
        insert(&ctx, "posts", posts + 2, Some(""), false).await;
        let end_of_posts = usize::try_from(posts).expect("a small number");
        expected.insert(end_of_posts, ("posts", posts + 1, None));
        expected.insert(end_of_posts + 1, ("posts", posts + 2, Some(String::new())));

        // A fixed place, which .github/workflows/ci.yml names, and which the
        // task takes only while it is empty.
        let dir = repository_root().join("target/editor-corpus/fixtures");
        if dir.exists() {
            fs::remove_dir_all(&dir).expect("an earlier test run's export");
        }
        run_into(&ctx, &dir).await.expect("an export");

        let mut lines = lines(&dir);
        let end = lines.pop().expect("the last line");
        let exported: Vec<(&str, i64, Option<String>)> = lines
            .iter()
            .map(|line| {
                (
                    line["resource"].as_str().expect("a table"),
                    line["id"].as_i64().expect("an id"),
                    line["body"].as_str().map(str::to_owned),
                )
            })
            .collect();
        assert_eq!(exported, expected);
        let pages = expected.len() - end_of_posts - 2;
        assert_eq!(end, json!({"end": {"posts": posts + 2, "pages": pages}}));
    })
    .await;
}
