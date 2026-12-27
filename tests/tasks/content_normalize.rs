//! Tests of the `content_normalize` task (editor.md §8.3, data-migration.md
//! §7.3, ADR 0013 §6, ADR 0011 §4, §5, ADR 0016 §4), on a per-test
//! database.
//!
//! Beside P7 (e): trashed rows are normalised like live ones and stay in
//! the trash, a rewrite clears the last editor while a new tag alone keeps
//! it, the run's entries for the new tags, one per table and found by the
//! activity log's type filter (research: DECISIONS R71 (D339)), are written
//! after an error stopped the run (and a failed entry is named beside that
//! error, without keeping the other table's from being written), the
//! summary lists the images without alt text and the wide ones, and a run
//! without a `report` is refused before the lock and before any row is read
//! (research: DECISIONS R71 (D337)).
//!
//! P7 (e) of editor.md §13.6: the task selects exactly the rows of (b) a
//! stale tag, (c) a tag copied from another row, another entity or another
//! policy, and (d) a tag of a key that the ring does not hold, beside the
//! rows without a tag or under an older policy, and never (a) a row whose
//! tag verifies under the current key and policy over bytes at the fixed
//! point, or a NULL body; it writes only the tag of a body at the fixed
//! point, with one entry per table for the run, and a new body with its
//! revision and entry otherwise. Its compare-and-set against a save that comes in between
//! is `tests/models/content_normalize.rs`'s.
//!
//! Most tests call `tasks::content_normalize::normalize`, the run that the
//! task makes under its lock, with a buffer for its output; the lock, the
//! arguments and the task's exit go through `loco_rs::boot::run_task` with
//! the app's own registry, as the CLI runs it. Every row is invented.

use std::{
    collections::BTreeSet,
    fmt::Write as _,
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
};

use backend3::{
    app::App,
    controllers::admin::content_sanitising,
    domain::{
        content_normalize::{Mode, NormalizeOptions, SUMMARY_FILE, TASK_NAME, sha256_hex},
        history::LOG,
        list_query,
        rich_text::{
            POLICY_VERSION,
            integrity::{
                ContentEntity, ContentIntegrity, MacKey, PUBLISHED_LOCAL_KEY, Unverified, Verdict,
                verify,
            },
        },
    },
    models::{
        _entities::{activity_log, pages, posts, revisions},
        history::log_page,
    },
    settings::Settings,
    tasks::content_normalize::normalize,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use chrono::{DateTime, TimeZone as _, Utc};
use hmac::{Hmac, KeyInit as _, Mac as _};
use loco_rs::{Result, app::AppContext, boot::run_task, task::Vars};
use sea_orm::{ConnectionTrait, DbBackend, EntityTrait, QueryOrder, Statement};
use serde_json::{Value, json};
use sha2::Sha256;

use crate::support::{
    ScratchDir, create_queue_table, hold_task_lock,
    queued::{queued_context, queued_jobs},
    with_app,
};

/// A policy other than the current one, for the rows written under an
/// older policy: never the current `POLICY_VERSION`, whatever it is.
const OLDER_POLICY: &str = "content-older-test";

/// A body at the fixed point of the normaliser and the sanitiser.
const FIXED: &str = "<p>Kész <strong>szöveg</strong></p>";

/// A body off the fixed point: the normaliser writes `<b>` as `<strong>`,
/// and the sanitiser drops the class.
const LEGACY: &str = r#"<p class="régi"><b>vastag</b></p>"#;

/// What the normaliser and the sanitiser make of [`LEGACY`].
const NORMALISED: &str = "<p><strong>vastag</strong></p>";

/// The start of every run, on no clock: the summary records it.
fn started_at() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 20, 21, 5, 3)
        .single()
        .expect("a valid instant")
}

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

/// Runs one run of the task as it runs under its lock, in `mode`, with its
/// report in `report`, as the `report` argument names it, and returns its
/// output and its result.
async fn normalize_into(ctx: &AppContext, mode: Mode, report: &Path) -> (String, Result<()>) {
    let options = NormalizeOptions {
        mode,
        report: report.to_path_buf(),
    };
    let sanitising = content_sanitising(ctx).expect("App::after_context stores it");
    let settings = Settings::from_section(ctx.config.settings.as_ref()).expect("settings");
    let mut out = Vec::new();
    let result = normalize(
        &ctx.db,
        &sanitising,
        &options,
        started_at(),
        &settings.media.root,
        &mut out,
    )
    .await
    .map(|_| ());
    (String::from_utf8(out).expect("UTF-8"), result)
}

/// The app's key ring.
fn app_ring(ctx: &AppContext) -> ContentIntegrity {
    content_sanitising(ctx)
        .expect("App::after_context stores it")
        .integrity()
        .as_ref()
        .clone()
}

/// The tag of `content` in row `id` of `entity` under `policy`, made with
/// the app's key (config/test.yaml's public throwaway key) as
/// `integrity::ContentIntegrity::tag` makes it for the current policy:
/// what a row that backend3 wrote under an older policy holds.
fn tag_under(policy: &str, entity: ContentEntity, id: i64, content: &str) -> String {
    let key = MacKey::from_base64(PUBLISHED_LOCAL_KEY).expect("valid");
    let bytes = STANDARD.decode(PUBLISHED_LOCAL_KEY).expect("base64");
    let mut mac = Hmac::<Sha256>::new_from_slice(&bytes).expect("any length");
    for part in [policy, entity.as_str(), &id.to_string()] {
        mac.update(part.as_bytes());
        mac.update(&[0]);
    }
    mac.update(content.as_bytes());
    let digest = mac
        .finalize()
        .into_bytes()
        .iter()
        .fold(String::new(), |mut digest, byte| {
            write!(digest, "{byte:02x}").expect("a String takes any text");
            digest
        });
    format!("k{}:{digest}", key.id())
}

/// The SQL literal of `text`, or `NULL`.
fn literal(text: Option<&str>) -> String {
    text.map_or_else(
        || "NULL".to_owned(),
        |text| format!("'{}'", text.replace('\'', "''")),
    )
}

/// Runs `sql`, panicking with it on an error.
async fn execute(db: &impl ConnectionTrait, sql: &str) {
    db.execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// Inserts post `id` with its body, policy and tag as given, as a write
/// outside the content write service would leave it.
async fn insert_post(
    ctx: &AppContext,
    id: i64,
    content: Option<&str>,
    policy: Option<&str>,
    mac: Option<&str>,
) {
    let sql = format!(
        "INSERT INTO posts (id, title, color, preview_token, content, content_policy, \
         content_mac) VALUES ({id}, 'Bejegyzés {id}', '#123456', 'token-{id}', {}, {}, {})",
        literal(content),
        literal(policy),
        literal(mac)
    );
    execute(&ctx.db, &sql).await;
}

/// Inserts page `id` with its body, policy and tag as given.
async fn insert_page(
    ctx: &AppContext,
    id: i64,
    content: &str,
    policy: Option<&str>,
    mac: Option<&str>,
) {
    let sql = format!(
        "INSERT INTO pages (id, title, slug, content, content_policy, content_mac) VALUES \
         ({id}, 'Oldal {id}', 'oldal-{id}', {}, {}, {})",
        literal(Some(content)),
        literal(policy),
        literal(mac)
    );
    execute(&ctx.db, &sql).await;
}

/// Inserts an invented account, as an admin who saved or trashed a record,
/// and returns its id.
async fn insert_account(ctx: &AppContext) -> i64 {
    let sql = "INSERT INTO users (pid, name, email) VALUES (gen_random_uuid(), 'Próba \
               Szerkesztő', 'szerkeszto@example.test') RETURNING id";
    ctx.db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .expect(sql)
        .expect("one row")
        .try_get_by_index(0)
        .expect("an id")
}

/// The audit columns of row `id` of `table` that a save or a trash step
/// sets, as text: `updated_by`, `deleted_at` and `deleted_by`.
async fn audit(ctx: &AppContext, table: &str, id: i64) -> [Option<String>; 3] {
    let sql = format!(
        "SELECT updated_by::text AS updated_by, deleted_at::text AS deleted_at, \
         deleted_by::text AS deleted_by FROM {table} WHERE id = {id}"
    );
    let row = ctx
        .db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql.clone()))
        .await
        .expect(&sql)
        .expect("the row");
    ["updated_by", "deleted_at", "deleted_by"]
        .map(|name| row.try_get::<Option<String>>("", name).expect(name))
}

/// Every post, by id.
async fn all_posts(ctx: &AppContext) -> Vec<posts::Model> {
    posts::Entity::find()
        .order_by_asc(posts::Column::Id)
        .all(&ctx.db)
        .await
        .expect("the posts")
}

/// Every page, by id.
async fn all_pages(ctx: &AppContext) -> Vec<pages::Model> {
    pages::Entity::find()
        .order_by_asc(pages::Column::Id)
        .all(&ctx.db)
        .await
        .expect("the pages")
}

/// Every revision, in the order written.
async fn all_revisions(ctx: &AppContext) -> Vec<revisions::Model> {
    revisions::Entity::find()
        .order_by_asc(revisions::Column::Id)
        .all(&ctx.db)
        .await
        .expect("the revisions")
}

/// Every activity entry, in the order written.
async fn all_entries(ctx: &AppContext) -> Vec<activity_log::Model> {
    activity_log::Entity::find()
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("the entries")
}

/// How many revisions and activity entries the database holds.
async fn history(ctx: &AppContext) -> (usize, usize) {
    (all_revisions(ctx).await.len(), all_entries(ctx).await.len())
}

/// The rows that the output names, as `<table> <id>`, from its row lines.
fn named_rows(output: &str) -> BTreeSet<String> {
    output
        .lines()
        .filter(|line| line.contains(" (tag "))
        .filter_map(|line| line.split(" (tag ").next())
        .map(str::to_owned)
        .collect()
}

/// The report directory's files, by name.
fn report_files(report: &Path) -> BTreeSet<String> {
    std::fs::read_dir(report)
        .expect("the report directory")
        .map(|entry| {
            entry
                .expect("an entry")
                .file_name()
                .into_string()
                .expect("a UTF-8 name")
        })
        .collect()
}

/// The summary that a run wrote into `report`.
fn summary(report: &Path) -> Value {
    let text = std::fs::read_to_string(report.join(SUMMARY_FILE)).expect("the summary");
    serde_json::from_str(&text).expect("JSON")
}

/// The rows of P7 (a) to (d), with the rows without a tag, under an older
/// policy and without a body: posts 1 to 8 and page 1 (the module
/// documentation).
async fn p7_rows(ctx: &AppContext) {
    let ring = app_ring(ctx);
    let posts = ContentEntity::Posts;
    // (a) written by the write service: the current key and policy.
    let valid = ring.tag(posts, 1, FIXED);
    insert_post(ctx, 1, Some(FIXED), Some(POLICY_VERSION), Some(&valid)).await;
    // (b) a body that direct SQL changed after its tag was made.
    let stale = ring.tag(posts, 2, "<p>Eredeti szöveg</p>");
    insert_post(ctx, 2, Some(FIXED), Some(POLICY_VERSION), Some(&stale)).await;
    // (c) the tag of post 1 copied to another post with the same bytes, to
    // the page with post 1's id, and over to another policy.
    insert_post(ctx, 3, Some(FIXED), Some(POLICY_VERSION), Some(&valid)).await;
    insert_page(ctx, 1, FIXED, Some(POLICY_VERSION), Some(&valid)).await;
    let current_tag = ring.tag(posts, 4, FIXED);
    insert_post(ctx, 4, Some(FIXED), Some(OLDER_POLICY), Some(&current_tag)).await;
    // (d) a key that the ring does not hold.
    let other = ContentIntegrity::new(vec![MacKey::new(vec![0x6e; 32]).expect("32 bytes")])
        .expect("one key");
    let unknown = other.tag(posts, 5, FIXED);
    insert_post(ctx, 5, Some(FIXED), Some(POLICY_VERSION), Some(&unknown)).await;
    // An authentic tag under an older policy, and no tag at all.
    let older = tag_under(OLDER_POLICY, posts, 6, FIXED);
    insert_post(ctx, 6, Some(FIXED), Some(OLDER_POLICY), Some(&older)).await;
    insert_post(ctx, 7, Some(FIXED), None, None).await;
    // A post that never had a body.
    insert_post(ctx, 8, None, None, None).await;
}

/// The rows of [`p7_rows`] that a run selects, as its lines name them.
fn p7_selected() -> BTreeSet<String> {
    [
        "posts 2", "posts 3", "posts 4", "posts 5", "posts 6", "posts 7", "pages 1",
    ]
    .map(str::to_owned)
    .into()
}

/// The verdict on each post's tag under the app's key ring.
///
/// - `ctx`: the test app.
/// - `posts`: the posts, as read.
fn verdicts(ctx: &AppContext, posts: &[posts::Model]) -> Vec<Verdict> {
    let ring = app_ring(ctx);
    posts
        .iter()
        .map(|post| verify(&post.stored_body(), &ring))
        .collect()
}

/// Checks that `entry` is a run's entry for the new tags alone of `table`:
/// an `update` by the system about the whole table, without a record, a
/// revision or a label, which counts them (research: DECISIONS R71 (D339)).
///
/// - `entry`: the entry.
/// - `table`: the table that it is about.
/// - `count`: the new tags of that table that it counts.
fn assert_retag_entry(entry: &activity_log::Model, table: &str, count: usize) {
    assert_eq!(
        (
            entry.actor_kind.as_str(),
            entry.actor_id,
            entry.action.as_str()
        ),
        ("system", None, "update")
    );
    assert_eq!(
        (
            entry.entity_type.as_deref(),
            entry.entity_id,
            entry.revision_id
        ),
        (Some(table), None, None)
    );
    assert_eq!(entry.label, None);
    assert_eq!(
        entry.details,
        Some(json!({
            "task": "content_normalize",
            "retagged": count,
            "policy": POLICY_VERSION,
        }))
    );
}

/// The ids of the entries that the activity log lists, newest first, when
/// its type filter asks for `table`, as `GET /api/admin/activity
/// ?entity_type=<table>` reads them.
///
/// - `ctx`: the test app.
/// - `table`: the filter's value.
async fn filtered_by_type(ctx: &AppContext, table: &str) -> Vec<i64> {
    let query =
        list_query::parse(&LOG, Some(&format!("entity_type={table}"))).expect("a valid filter");
    let page = log_page(&ctx.db, &query).await.expect("the log");
    for listed in &page.rows {
        assert_eq!(listed.entity_type.as_deref(), Some(table));
    }
    assert_eq!(page.total, u64::try_from(page.rows.len()).expect("small"));
    page.rows.iter().map(|listed| listed.entry.id).collect()
}

#[tokio::test]
async fn the_task_selects_exactly_the_rows_whose_tag_needs_it_and_writes_only_their_tags() {
    with_app(|_router, ctx| async move {
        p7_rows(&ctx).await;
        let before = all_posts(&ctx).await;
        assert_eq!(
            verdicts(&ctx, &before),
            [
                Verdict::Current,
                Verdict::Unverified(Unverified::Mismatch),
                Verdict::Unverified(Unverified::Mismatch),
                Verdict::Unverified(Unverified::Mismatch),
                Verdict::Unverified(Unverified::UnknownKey),
                Verdict::Unverified(Unverified::OlderPolicy),
                Verdict::Unverified(Unverified::MissingTag),
                Verdict::NoBody,
            ]
        );
        let pages_before = all_pages(&ctx).await;

        // The dry run names exactly those rows and writes nothing.
        let dry = ScratchDir::new("content-normalize-dry");
        let (output, result) = normalize_into(&ctx, Mode::DryRun, dry.path()).await;
        result.expect("a dry run");
        assert_eq!(named_rows(&output), p7_selected(), "{output}");
        assert!(
            output.contains("posts 2 (tag mismatch): would get a new tag"),
            "{output}"
        );
        assert!(output.contains("posts 5 (tag unknown_key): "), "{output}");
        assert!(output.contains("posts 6 (tag older_policy): "), "{output}");
        assert!(
            output.contains("nothing was written to the database"),
            "{output}"
        );
        assert_eq!(all_posts(&ctx).await, before);
        assert_eq!(all_pages(&ctx).await, pages_before);
        assert_eq!(history(&ctx).await, (0, 0));
        assert_eq!(
            report_files(dry.path()),
            BTreeSet::from([SUMMARY_FILE.to_owned()])
        );
        let dry_summary = summary(dry.path());
        assert_eq!(dry_summary["mode"], "dry-run");
        assert_eq!(dry_summary["totals"]["posts"]["read"], 7);
        assert_eq!(dry_summary["totals"]["posts"]["retag"], 6);
        assert_eq!(dry_summary["totals"]["posts"]["left"], 1);
        assert_eq!(dry_summary["totals"]["pages"]["retag"], 1);

        // The applying run writes their tags and nothing else.
        let applied = ScratchDir::new("content-normalize-apply");
        let (output, result) = normalize_into(&ctx, Mode::Apply, applied.path()).await;
        result.expect("an applying run");
        assert_eq!(named_rows(&output), p7_selected(), "{output}");
        assert!(
            output.contains(
                "the activity entries that count the new tags, one per table: posts written; \
                 pages written"
            ),
            "{output}"
        );
        let after = all_posts(&ctx).await;
        let mut expected = vec![Verdict::Current; 7];
        expected.push(Verdict::NoBody);
        assert_eq!(verdicts(&ctx, &after), expected);
        for (old, new) in before.iter().zip(&after) {
            assert_eq!(new.content, old.content, "post {}", old.id);
            assert_eq!(new.content_text, old.content_text, "post {}", old.id);
            assert_eq!(new.updated_at, old.updated_at, "post {}", old.id);
            assert_eq!(new.updated_by, old.updated_by, "post {}", old.id);
        }
        // (a) and the NULL body are as they were, tag and all.
        assert_eq!(after[0], before[0]);
        assert_eq!(after[7], before[7]);
        let page = &all_pages(&ctx).await[0];
        assert_eq!(
            verify(&page.stored_body(), &app_ring(&ctx)),
            Verdict::Current
        );
        assert_eq!(page.updated_at, pages_before[0].updated_at);
        // One entry per table, each with that table's count, which the
        // activity log's type filter finds (research: DECISIONS R71 (D339)).
        assert_eq!(history(&ctx).await, (0, 2));
        let entries = all_entries(&ctx).await;
        assert_retag_entry(&entries[0], "posts", 6);
        assert_retag_entry(&entries[1], "pages", 1);
        assert_eq!(filtered_by_type(&ctx, "posts").await, [entries[0].id]);
        assert_eq!(filtered_by_type(&ctx, "pages").await, [entries[1].id]);
        assert_eq!(
            summary(applied.path())["retag_entries"],
            json!({"posts": "written", "pages": "written"})
        );

        // A second run finds nothing to do and writes no entry.
        let again = ScratchDir::new("content-normalize-again");
        let (output, result) = normalize_into(&ctx, Mode::Apply, again.path()).await;
        result.expect("a second run");
        assert!(named_rows(&output).is_empty(), "{output}");
        assert!(
            output.contains("no tag alone was rewritten, so no entry counts them"),
            "{output}"
        );
        assert_eq!(all_posts(&ctx).await, after);
        assert_eq!(history(&ctx).await, (0, 2));
        assert_eq!(
            summary(again.path())["retag_entries"],
            json!({"posts": "not_needed", "pages": "not_needed"})
        );
    })
    .await;
}

/// Checks the report of a dry run over post 1 and page 2, each holding
/// [`LEGACY`]: the replaced bytes, the diffs and the summary, each readable
/// by the owner only.
///
/// - `report`: the run's report directory.
fn assert_rewrite_report(report: &Path) {
    assert_eq!(
        report_files(report),
        [
            "pages-2.before.html",
            "pages-2.diff",
            "posts-1.before.html",
            "posts-1.diff",
            SUMMARY_FILE,
        ]
        .map(str::to_owned)
        .into()
    );
    let before = std::fs::read_to_string(report.join("posts-1.before.html")).expect("read");
    assert_eq!(before, LEGACY);
    let diff = std::fs::read_to_string(report.join("posts-1.diff")).expect("read");
    assert!(
        diff.starts_with("--- posts/1 stored\n+++ posts/1 normalised\n@@ "),
        "{diff}"
    );
    assert!(diff.contains("\n-<p class=\"régi\">\n"), "{diff}");
    assert!(diff.contains("\n+<strong>vastag\n"), "{diff}");
    for name in report_files(report) {
        let mode = std::fs::metadata(report.join(&name))
            .expect("a report file")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "{name}: {mode:o}");
    }
}

/// Checks the revisions and entries of an applying run that rewrote post 1,
/// whose tag verified, and page 2, which had none, both from [`LEGACY`].
///
/// - `ctx`: the test app.
async fn assert_rewrite_history(ctx: &AppContext) {
    let revisions = all_revisions(ctx).await;
    let saved: Vec<(&str, i64, i32, &str, Option<i64>)> = revisions
        .iter()
        .map(|revision| {
            (
                revision.entity_type.as_str(),
                revision.entity_id,
                revision.revision_no,
                revision.reason.as_str(),
                revision.created_by,
            )
        })
        .collect();
    assert_eq!(
        saved,
        [
            ("posts", 1, 1, "update", None),
            ("pages", 2, 1, "update", None)
        ]
    );
    // Both revisions hold the new body, the page's too, since its snapshot
    // gained the body (`PageRevision` version 2): the history shows what
    // the run stored for either, and the replaced bytes stay in the run's
    // report.
    assert_eq!(revisions[0].snapshot["content"], NORMALISED);
    assert_eq!(revisions[1].snapshot["content"], NORMALISED);
    assert_eq!(revisions[1].schema_version, 2);
    let entries = all_entries(ctx).await;
    assert_eq!(entries.len(), 2, "{entries:?}");
    let expected = [
        ("posts", 1, "Bejegyzés 1", "current", revisions[0].id),
        ("pages", 2, "Oldal 2", "missing_tag", revisions[1].id),
    ];
    for (entry, (entity, id, label, replaced_tag, revision_id)) in entries.iter().zip(expected) {
        assert_eq!(
            (
                entry.actor_kind.as_str(),
                entry.actor_id,
                entry.action.as_str()
            ),
            ("system", None, "update")
        );
        assert_eq!(
            (
                entry.entity_type.as_deref(),
                entry.entity_id,
                entry.revision_id
            ),
            (Some(entity), Some(id), Some(revision_id))
        );
        assert_eq!(entry.label.as_deref(), Some(label));
        let details = entry.details.as_ref().expect("details");
        assert_eq!(details["task"], "content_normalize");
        assert_eq!(details["replaced_sha256"], sha256_hex(LEGACY));
        assert_eq!(details["replaced_tag"], replaced_tag);
        assert_eq!(details["policy"], POLICY_VERSION);
        assert_eq!(details["rules"], json!({"b_to_strong": 1}));
        assert_eq!(details["removals"], json!({"attribute_not_allowed": 1}));
    }
    for entry in &entries {
        let changed = entry.details.as_ref().expect("details")["changed_fields"].clone();
        assert!(
            changed
                .as_array()
                .expect("names")
                .contains(&json!("content")),
            "{changed}"
        );
    }
}

/// Checks that no revision and no activity entry holds a byte of the
/// replaced body [`LEGACY`]: its class and its `<b>`.
///
/// - `ctx`: the test app.
async fn assert_no_replaced_bytes_stored(ctx: &AppContext) {
    for table in ["revisions", "activity_log"] {
        let sql = format!(
            "SELECT count(*) FROM {table} WHERE row_to_json({table})::text LIKE '%régi%' \
             OR row_to_json({table})::text LIKE '%<b>%'"
        );
        let count: i64 = ctx
            .db
            .query_one_raw(Statement::from_string(DbBackend::Postgres, sql.clone()))
            .await
            .expect(&sql)
            .expect("one row")
            .try_get_by_index(0)
            .expect("a count");
        assert_eq!(count, 0, "{table}");
    }
}

#[tokio::test]
async fn a_body_off_the_fixed_point_is_rewritten_with_its_revision_and_its_report() {
    with_app(|_router, ctx| async move {
        let ring = app_ring(&ctx);
        // A tag that verifies over bytes that are not at the fixed point,
        // and a page without a tag.
        let tag = ring.tag(ContentEntity::Posts, 1, LEGACY);
        insert_post(&ctx, 1, Some(LEGACY), Some(POLICY_VERSION), Some(&tag)).await;
        insert_page(&ctx, 2, LEGACY, None, None).await;
        let post_before = all_posts(&ctx).await.remove(0);
        let page_before = all_pages(&ctx).await.remove(0);

        // The dry run writes the replaced bytes and the diffs into its
        // report, and nothing into the database.
        let dry = ScratchDir::new("content-normalize-rewrite-dry");
        let (output, result) = normalize_into(&ctx, Mode::DryRun, dry.path()).await;
        result.expect("a dry run");
        assert!(
            output.contains("posts 1 (tag current): would be rewritten; diff posts-1.diff"),
            "{output}"
        );
        assert!(
            output.contains("pages 2 (tag missing_tag): would be rewritten; diff pages-2.diff"),
            "{output}"
        );
        assert_rewrite_report(dry.path());
        assert_eq!(all_posts(&ctx).await, std::slice::from_ref(&post_before));
        assert_eq!(all_pages(&ctx).await, std::slice::from_ref(&page_before));
        assert_eq!(history(&ctx).await, (0, 0));

        // The applying run stores the normalised bodies with their tags,
        // revisions and entries by the system.
        let applied = ScratchDir::new("content-normalize-rewrite-apply");
        let (output, result) = normalize_into(&ctx, Mode::Apply, applied.path()).await;
        result.expect("an applying run");
        assert!(
            output.contains("posts 1 (tag current): rewritten as revision 1; diff posts-1.diff"),
            "{output}"
        );
        assert!(output.contains("no entry counts them"), "{output}");
        let post = all_posts(&ctx).await.remove(0);
        assert_eq!(post.content.as_deref(), Some(NORMALISED));
        assert_eq!(post.content_text, "vastag");
        assert_eq!(post.content_policy.as_deref(), Some(POLICY_VERSION));
        assert_eq!(verify(&post.stored_body(), &ring), Verdict::Current);
        assert_eq!(post.updated_by, None);
        assert_ne!(post.updated_at, post_before.updated_at);
        assert_eq!(post.title, post_before.title);
        let page = all_pages(&ctx).await.remove(0);
        assert_eq!(page.content, NORMALISED);
        assert_eq!(verify(&page.stored_body(), &ring), Verdict::Current);
        assert_ne!(page.updated_at, page_before.updated_at);
        assert_rewrite_history(&ctx).await;

        // The replaced bytes are in the report alone.
        assert_no_replaced_bytes_stored(&ctx).await;
        assert_rewrite_report(applied.path());
        let rows = summary(applied.path())["rows"].clone();
        assert_eq!(rows[0]["step"], "written");
        assert_eq!(rows[0]["revision_no"], 1);
        assert_eq!(rows[0]["after_sha256"], sha256_hex(NORMALISED));

        // A second run leaves the new bodies alone.
        let again = ScratchDir::new("content-normalize-rewrite-again");
        let (output, result) = normalize_into(&ctx, Mode::Apply, again.path()).await;
        result.expect("a second run");
        assert!(named_rows(&output).is_empty(), "{output}");
        assert_eq!(history(&ctx).await, (2, 2));
    })
    .await;
}

/// ADR 0019 §4: a new body moves the row's `updated_at`, which the sitemap
/// states, so an applying run that wrote one, of a page or of a post, queues
/// one job at its end, however many it wrote, and also when a refused body
/// fails it. A new tag alone, a dry run and a run that finds the lock held
/// queue none.
#[tokio::test]
async fn an_applying_run_that_wrote_a_new_body_queues_one_job_for_the_sitemap() {
    with_app(|_router, ctx| async move {
        create_queue_table(&ctx).await;
        let queued = queued_context(&ctx);
        let scratch = ScratchDir::new("content-normalize-sitemap");
        let report = |name: &str| format!("report:{}", scratch.path().join(name).display());
        let job = ("GenerateSitemap".to_owned(), "queued".to_owned(), json!({}));

        insert_post(&ctx, 1, Some(FIXED), None, None).await;
        run(&queued, &["mode:apply", &report("tag")])
            .await
            .expect("a new tag");
        assert_eq!(history(&ctx).await, (0, 1), "one entry, no new body");
        assert_eq!(queued_jobs(&ctx).await, []);

        insert_page(&ctx, 3, LEGACY, None, None).await;
        run(&queued, &[&report("dry")]).await.expect("a dry run");
        let other_run = hold_task_lock(&ctx.db, TASK_NAME).await;
        run(&queued, &["mode:apply", &report("held")])
            .await
            .expect("exit 0 while the lock is held");
        other_run.rollback().await.expect("release the other run");
        assert_eq!(queued_jobs(&ctx).await, []);
        // Page 3 alone, then a post alone, then one of each.
        for (name, new_posts, new_pages) in [
            ("page", &[][..], &[][..]),
            ("post", &[2][..], &[]),
            ("both", &[6], &[7]),
        ] {
            for &id in new_posts {
                insert_post(&ctx, id, Some(LEGACY), None, None).await;
            }
            for &id in new_pages {
                insert_page(&ctx, id, LEGACY, None, None).await;
            }
            run(&queued, &["mode:apply", &report(name)])
                .await
                .expect("new bodies");
            assert_eq!(
                queued_jobs(&ctx).await,
                std::slice::from_ref(&job),
                "{name}"
            );
            execute(&ctx.db, "DELETE FROM pg_loco_queue").await;
        }

        // Nested deeper than settings.rich_text.max_nesting_depth (256), as in
        // `a_refused_body_is_left_as_it_is_and_fails_the_run_after_the_others`.
        let deep = format!(
            "{}x{}",
            "<blockquote>".repeat(300),
            "</blockquote>".repeat(300)
        );
        insert_post(&ctx, 4, Some(LEGACY), None, None).await;
        insert_post(&ctx, 5, Some(&deep), None, None).await;
        run(&queued, &["mode:apply", &report("refused")])
            .await
            .expect_err("a refused body");
        let rewritten = all_posts(&ctx).await.remove(2);
        assert_eq!(rewritten.content.as_deref(), Some(NORMALISED));
        assert_eq!(queued_jobs(&ctx).await, [job]);
    })
    .await;
}

#[tokio::test]
async fn a_run_that_changes_nothing_writes_no_entry_and_no_revision() {
    with_app(|_router, ctx| async move {
        // An empty database, as production before the cut-over import.
        let empty = ScratchDir::new("content-normalize-empty");
        let (output, result) = normalize_into(&ctx, Mode::Apply, empty.path()).await;
        result.expect("an empty run");
        assert!(output.contains("posts: 0 read"), "{output}");
        assert!(output.contains("no entry counts them"), "{output}");
        assert_eq!(history(&ctx).await, (0, 0));

        // Rows that need nothing: a verified body at the fixed point, and
        // a post without a body.
        let ring = app_ring(&ctx);
        let tag = ring.tag(ContentEntity::Posts, 1, FIXED);
        insert_post(&ctx, 1, Some(FIXED), Some(POLICY_VERSION), Some(&tag)).await;
        insert_post(&ctx, 2, None, None, None).await;
        let before = all_posts(&ctx).await;
        let report = ScratchDir::new("content-normalize-nothing");
        let (output, result) = normalize_into(&ctx, Mode::Apply, report.path()).await;
        result.expect("a run that changes nothing");
        assert!(named_rows(&output).is_empty(), "{output}");
        assert!(output.contains("posts: 1 read, 1 left alone"), "{output}");
        assert_eq!(all_posts(&ctx).await, before);
        assert_eq!(history(&ctx).await, (0, 0));
        let written = summary(report.path());
        assert_eq!(
            written["retag_entries"],
            json!({"posts": "not_needed", "pages": "not_needed"})
        );
        assert_eq!(written["complete"], true);
        assert_eq!(written["rows"], json!([]));
    })
    .await;
}

/// The lock-held test every task has (ADR 0016, Consequences; recipe 6).
#[tokio::test]
async fn the_task_writes_nothing_while_another_run_holds_the_lock() {
    with_app(|_router, ctx| async move {
        insert_post(&ctx, 1, Some(FIXED), None, None).await;
        let before = all_posts(&ctx).await;
        let scratch = ScratchDir::new("content-normalize-lock");
        let report = scratch.path().join("run-1");
        let report_argument = format!("report:{}", report.display());
        let other_run = hold_task_lock(&ctx.db, TASK_NAME).await;
        run(&ctx, &["mode:apply", &report_argument])
            .await
            .expect("exit 0 while the lock is held");
        assert_eq!(all_posts(&ctx).await, before);
        assert_eq!(history(&ctx).await, (0, 0));
        assert!(!report.exists(), "no report for a run that did not run");

        other_run.rollback().await.expect("release the other run");
        run(&ctx, &["mode:apply", &report_argument])
            .await
            .expect("a free lock runs the task");
        let post = all_posts(&ctx).await.remove(0);
        assert_eq!(
            verify(&post.stored_body(), &app_ring(&ctx)),
            Verdict::Current
        );
        assert_eq!(history(&ctx).await, (0, 1));
        assert!(report.join(SUMMARY_FILE).is_file());
    })
    .await;
}

#[tokio::test]
async fn every_refused_argument_is_named_and_nothing_is_read_or_written() {
    with_app(|_router, ctx| async move {
        insert_post(&ctx, 1, Some(FIXED), None, None).await;
        let before = all_posts(&ctx).await;
        let scratch = ScratchDir::new("content-normalize-arguments");
        let full = scratch.path().join("full");
        std::fs::create_dir_all(&full).expect("a directory");
        std::fs::write(full.join("other-run.txt"), "x").expect("a file");
        let root = Settings::from_section(ctx.config.settings.as_ref())
            .expect("settings")
            .media
            .root;
        let inside_root: PathBuf = std::path::absolute(&root)
            .expect("absolute")
            .join("content-normalize-report");
        let fresh = scratch.path().join("fresh");
        let fresh_report = format!("report:{}", fresh.display());
        // The refusals of the arguments themselves, a missing `report`
        // among them (research: DECISIONS R71 (D337)).
        let argument_cases = [
            (vec!["apply:yes".to_owned()], "no argument \"apply\""),
            (
                vec![
                    "mode:apply".to_owned(),
                    "mode:dry-run".to_owned(),
                    fresh_report.clone(),
                ],
                "`mode` is given more than once",
            ),
            (
                vec!["mode:write".to_owned(), fresh_report.clone()],
                "not \"write\"",
            ),
            (Vec::new(), "the argument `report` is missing"),
            (
                vec!["mode:apply".to_owned()],
                "the argument `report` is missing",
            ),
            (
                vec!["report:relative/dir".to_owned()],
                "must be an absolute path",
            ),
        ];
        // The refusals of the directory, which the run checks once it holds
        // its lock, before any row is read.
        let directory_cases = [
            (
                vec![format!("report:{}", full.display())],
                "which is not empty",
            ),
            (
                vec![format!("report:{}", inside_root.display())],
                "inside settings.media.root",
            ),
        ];
        for (arguments, words) in argument_cases.iter().chain(&directory_cases) {
            let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
            let message = run(&ctx, &arguments)
                .await
                .expect_err("refused")
                .to_string();
            assert!(message.contains(words), "{arguments:?}: {message}");
            assert!(
                message.ends_with("Nothing was read or written."),
                "{arguments:?}: {message}"
            );
        }
        let missing = run(&ctx, &["mode:apply"])
            .await
            .expect_err("refused")
            .to_string();
        assert!(
            missing.contains("report:<directory>")
                && missing.contains(
                    "copy it on the server afterwards, over the volume's mount there, not out of the pod"
                ),
            "{missing}"
        );

        // The argument refusals come before the lock, so before any row is
        // read: while another run holds it, a run whose arguments are
        // refused fails with its refusal rather than returning as skipped.
        let other_run = hold_task_lock(&ctx.db, TASK_NAME).await;
        for (arguments, words) in &argument_cases {
            let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
            let message = run(&ctx, &arguments)
                .await
                .expect_err("refused before the lock")
                .to_string();
            assert!(message.contains(words), "{arguments:?}: {message}");
        }
        other_run.rollback().await.expect("release the other run");

        assert!(!inside_root.exists());
        assert!(!fresh.exists(), "no report for a refused run");
        assert_eq!(
            report_files(&full),
            BTreeSet::from(["other-run.txt".to_owned()])
        );
        assert_eq!(all_posts(&ctx).await, before);
        assert_eq!(history(&ctx).await, (0, 0));
    })
    .await;
}

#[tokio::test]
async fn a_refused_body_is_left_as_it_is_and_fails_the_run_after_the_others() {
    with_app(|_router, ctx| async move {
        // Nested deeper than settings.rich_text.max_nesting_depth (256).
        let deep = format!(
            "{}x{}",
            "<blockquote>".repeat(300),
            "</blockquote>".repeat(300)
        );
        insert_post(&ctx, 1, Some(&deep), None, None).await;
        insert_post(&ctx, 2, Some(FIXED), None, None).await;
        let deep_before = all_posts(&ctx).await.remove(0);
        let report = ScratchDir::new("content-normalize-refused");
        let (output, result) = normalize_into(&ctx, Mode::Apply, report.path()).await;
        let message = result.expect_err("a refused body").to_string();
        assert!(message.contains("bodies refused: 1"), "{message}");
        assert!(message.contains(SUMMARY_FILE), "{message}");
        assert!(
            output.contains("posts 1 (tag missing_tag): refused, content_too_deep: "),
            "{output}"
        );
        assert!(
            output.contains("posts 2 (tag missing_tag): new tag written"),
            "{output}"
        );
        let posts = all_posts(&ctx).await;
        assert_eq!(posts[0], deep_before);
        assert_eq!(
            verify(&posts[1].stored_body(), &app_ring(&ctx)),
            Verdict::Current
        );
        let entries = all_entries(&ctx).await;
        assert_eq!(entries.len(), 1);
        assert_retag_entry(&entries[0], "posts", 1);
        let written = summary(report.path());
        assert_eq!(written["totals"]["posts"]["refused"], 1);
        assert_eq!(written["rows"][0]["refusal"]["reason"], "content_too_deep");
        assert_eq!(written["rows"][0]["plan"], "refuse");
        assert!(!report.path().join("posts-1.before.html").exists());
    })
    .await;
}

/// data-migration.md §7.4: only the import turns inline images into files.
/// No admin save can store one, so a body that holds one is for a person to
/// look at: it stays, the run fails, and neither the output nor the report
/// shows the data.
#[tokio::test]
async fn a_stored_inline_image_is_refused_and_no_file_is_written() {
    with_app(|_router, ctx| async move {
        // The header of a GIF of 2×1 px.
        let body = r#"<p>Kép: <img src="data:image/gif;base64,R0lGODlhAgABAAAAAA=="></p>"#;
        insert_post(&ctx, 1, Some(body), None, None).await;
        let before = all_posts(&ctx).await;
        let report = ScratchDir::new("content-normalize-inline-image");
        let (output, result) = normalize_into(&ctx, Mode::Apply, report.path()).await;
        let message = result.expect_err("a refused body").to_string();
        assert!(message.contains("bodies refused: 1"), "{message}");
        assert!(
            output.contains("posts 1 (tag missing_tag): refused, content_not_normalisable: ")
                && output.contains("`data:` address"),
            "{output}"
        );
        assert!(!output.contains("R0lGOD"), "{output}");
        assert_eq!(all_posts(&ctx).await, before);
        assert_eq!(history(&ctx).await, (0, 0));
        assert_eq!(
            report_files(report.path()),
            BTreeSet::from([SUMMARY_FILE.to_owned()])
        );
        let written = summary(report.path());
        assert_eq!(
            written["rows"][0]["refusal"]["reason"],
            "content_not_normalisable"
        );
        assert!(!written.to_string().contains("R0lGOD"), "{written}");
    })
    .await;
}

/// The trashed rows of
/// [`trashed_rows_are_normalised_like_live_ones_and_stay_in_the_trash`].
const TRASHED: [(&str, i64); 3] = [("posts", 1), ("posts", 2), ("pages", 3)];

/// The rows of
/// [`trashed_rows_are_normalised_like_live_ones_and_stay_in_the_trash`]: in
/// the trash, a post at the fixed point without a tag, and a post and a page
/// off it ([`TRASHED`]); live, a post off it, and one at it whose tag is
/// stale. `editor` saved each last, and trashed the first three a day ago.
/// Returns the audit columns of the trashed rows.
async fn trash_rows(ctx: &AppContext, editor: i64) -> Vec<[Option<String>; 3]> {
    insert_post(ctx, 1, Some(FIXED), None, None).await;
    insert_post(ctx, 2, Some(LEGACY), None, None).await;
    insert_page(ctx, 3, LEGACY, None, None).await;
    insert_post(ctx, 4, Some(LEGACY), None, None).await;
    let stale = app_ring(ctx).tag(ContentEntity::Posts, 5, "<p>Más szöveg</p>");
    insert_post(ctx, 5, Some(FIXED), Some(POLICY_VERSION), Some(&stale)).await;
    for (table, id) in TRASHED {
        execute(
            &ctx.db,
            &format!(
                "UPDATE {table} SET updated_by = {editor}, deleted_by = {editor}, \
                 deleted_at = CURRENT_TIMESTAMP - interval '1 day' WHERE id = {id}"
            ),
        )
        .await;
    }
    execute(
        &ctx.db,
        &format!("UPDATE posts SET updated_by = {editor} WHERE id IN (4, 5)"),
    )
    .await;
    let mut before = Vec::new();
    for (table, id) in TRASHED {
        before.push(audit(ctx, table, id).await);
    }
    before
}

/// Checks that each rewrite of the run over [`trash_rows`] has its revision
/// and its entry by the system, about its record, trashed or not, that the
/// run's entry counts the two new tags, and that the summary lists every
/// selected row.
///
/// - `ctx`: the test app.
/// - `report`: the run's report directory.
async fn assert_trash_history(ctx: &AppContext, report: &Path) {
    let saved: Vec<(String, i64, i32, Option<i64>)> = all_revisions(ctx)
        .await
        .into_iter()
        .map(|revision| {
            (
                revision.entity_type,
                revision.entity_id,
                revision.revision_no,
                revision.created_by,
            )
        })
        .collect();
    assert_eq!(
        saved,
        [
            ("posts".to_owned(), 2, 1, None),
            ("posts".to_owned(), 4, 1, None),
            ("pages".to_owned(), 3, 1, None),
        ]
    );
    let entries = all_entries(ctx).await;
    let about: Vec<(Option<&str>, Option<i64>, &str)> = entries
        .iter()
        .map(|entry| {
            (
                entry.entity_type.as_deref(),
                entry.entity_id,
                entry.actor_kind.as_str(),
            )
        })
        .collect();
    assert_eq!(
        about,
        [
            (Some("posts"), Some(2), "system"),
            (Some("posts"), Some(4), "system"),
            (Some("pages"), Some(3), "system"),
            (Some("posts"), None, "system"),
        ]
    );
    assert_retag_entry(&entries[3], "posts", 2);
    let listed: Vec<(String, i64)> = summary(report)["rows"]
        .as_array()
        .expect("an array")
        .iter()
        .map(|row| {
            (
                row["entity"].as_str().expect("a table").to_owned(),
                row["id"].as_i64().expect("an id"),
            )
        })
        .collect();
    assert_eq!(
        listed,
        [
            ("posts".to_owned(), 1),
            ("posts".to_owned(), 2),
            ("posts".to_owned(), 4),
            ("posts".to_owned(), 5),
            ("pages".to_owned(), 3),
        ]
    );
}

#[tokio::test]
async fn trashed_rows_are_normalised_like_live_ones_and_stay_in_the_trash() {
    with_app(|_router, ctx| async move {
        let editor = insert_account(&ctx).await;
        let ring = app_ring(&ctx);
        let before = trash_rows(&ctx, editor).await;

        let report = ScratchDir::new("content-normalize-trash");
        let (output, result) = normalize_into(&ctx, Mode::Apply, report.path()).await;
        result.expect("an applying run");
        assert_eq!(
            named_rows(&output),
            ["posts 1", "posts 2", "posts 4", "posts 5", "pages 3"]
                .map(str::to_owned)
                .into()
        );
        assert!(
            output.contains("posts 1 (tag missing_tag): new tag written"),
            "{output}"
        );
        assert!(
            output.contains("posts 2 (tag missing_tag): rewritten as revision 1"),
            "{output}"
        );
        assert!(
            output.contains("pages 3 (tag missing_tag): rewritten as revision 1"),
            "{output}"
        );

        let posts = all_posts(&ctx).await;
        for post in &posts {
            assert_eq!(
                verify(&post.stored_body(), &ring),
                Verdict::Current,
                "post {}",
                post.id
            );
        }
        let bodies: Vec<Option<&str>> = posts.iter().map(|post| post.content.as_deref()).collect();
        assert_eq!(
            bodies,
            [Some(FIXED), Some(NORMALISED), Some(NORMALISED), Some(FIXED)]
        );
        let page = all_pages(&ctx).await.remove(0);
        assert_eq!(page.content, NORMALISED);
        assert_eq!(verify(&page.stored_body(), &ring), Verdict::Current);

        // The trash keeps all three, by the same account and at the same
        // instant. A new tag alone changes no record, so the editor who
        // saved it last stays; a new body is the system's, so it has none.
        assert_eq!(audit(&ctx, "posts", 1).await, before[0]);
        for (index, (table, id)) in TRASHED.into_iter().enumerate().skip(1) {
            let [updated_by, deleted_at, deleted_by] = audit(&ctx, table, id).await;
            assert_eq!(updated_by, None, "{table} {id}");
            assert_eq!(
                [deleted_at, deleted_by],
                [before[index][1].clone(), before[index][2].clone()],
                "{table} {id}"
            );
            assert!(before[index][1].is_some(), "{table} {id} was in the trash");
        }
        assert_eq!(audit(&ctx, "posts", 4).await[0], None);
        assert_eq!(audit(&ctx, "posts", 5).await[0], Some(editor.to_string()));
        assert_trash_history(&ctx, report.path()).await;
    })
    .await;
}

/// Makes every `event` statement on `table` fail in the test's own
/// database, as a statement that the database refuses would, with the
/// message `content-normalize-test: refused`: a trigger that raises.
///
/// - `ctx`: the test app, on a database of its own.
/// - `table`: the table.
/// - `event`: `UPDATE` or `INSERT`.
async fn refuse_statements_on(ctx: &AppContext, table: &str, event: &str) {
    execute(
        &ctx.db,
        "CREATE OR REPLACE FUNCTION content_normalize_test_refuse() RETURNS trigger \
         LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'content-normalize-test: refused'; END $$",
    )
    .await;
    execute(
        &ctx.db,
        &format!(
            "CREATE TRIGGER content_normalize_test_{table} BEFORE {event} ON {table} \
             FOR EACH ROW EXECUTE FUNCTION content_normalize_test_refuse()"
        ),
    )
    .await;
}

#[tokio::test]
async fn the_entry_for_the_new_tags_is_written_after_an_error_stops_the_run() {
    with_app(|_router, ctx| async move {
        // Every write of a page fails; the posts come first.
        refuse_statements_on(&ctx, "pages", "UPDATE").await;
        insert_post(&ctx, 1, Some(FIXED), None, None).await;
        insert_page(&ctx, 2, LEGACY, None, None).await;
        let pages_before = all_pages(&ctx).await;
        let report = ScratchDir::new("content-normalize-stopped");
        let (output, result) = normalize_into(&ctx, Mode::Apply, report.path()).await;
        let message = result.expect_err("the page's write fails").to_string();
        assert!(
            message.contains("content-normalize-test: refused"),
            "{message}"
        );
        assert!(!message.contains("then also"), "{message}");
        // The post's tag, written before the error, stands with its entry.
        let post = all_posts(&ctx).await.remove(0);
        assert_eq!(
            verify(&post.stored_body(), &app_ring(&ctx)),
            Verdict::Current
        );
        assert_eq!(all_pages(&ctx).await, pages_before);
        let entries = all_entries(&ctx).await;
        assert_eq!(entries.len(), 1, "{entries:?}");
        assert_retag_entry(&entries[0], "posts", 1);
        assert!(
            output.contains(
                "the activity entries that count the new tags, one per table: posts written; \
                 pages none needed"
            ),
            "{output}"
        );
        let written = summary(report.path());
        assert_eq!(written["complete"], false);
        assert_eq!(
            written["retag_entries"],
            json!({"posts": "written", "pages": "not_needed"})
        );

        // When the entry fails too, the error names both, the one that
        // stopped the run first, and the output never says that no tag was
        // rewritten.
        refuse_statements_on(&ctx, "activity_log", "INSERT").await;
        insert_post(&ctx, 3, Some(FIXED), None, None).await;
        let again = ScratchDir::new("content-normalize-stopped-again");
        let (output, result) = normalize_into(&ctx, Mode::Apply, again.path()).await;
        let message = result.expect_err("both fail").to_string();
        let (first, then) = message.split_once("; then also: ").expect("two errors");
        assert!(
            first.contains("content-normalize-test: refused"),
            "{message}"
        );
        assert!(
            then.starts_with(
                "content_normalize: the new tags of posts were written, but the activity entry \
                 that counts them was not"
            ),
            "{message}"
        );
        assert!(
            output.contains(
                "one per table: posts could not be written, the error below says why; pages \
                 none needed"
            ),
            "{output}"
        );
        assert!(output.contains("1 got a new tag"), "{output}");
        assert!(!output.contains("no tag alone was rewritten"), "{output}");
        let post = all_posts(&ctx).await.remove(1);
        assert_eq!(
            verify(&post.stored_body(), &app_ring(&ctx)),
            Verdict::Current
        );
        assert_eq!(all_entries(&ctx).await.len(), 1);
        let written = summary(again.path());
        assert_eq!(written["complete"], false);
        assert_eq!(
            written["retag_entries"],
            json!({"posts": "failed", "pages": "not_needed"})
        );
    })
    .await;
}

#[tokio::test]
async fn a_failed_entry_of_one_table_leaves_the_other_table_s_entry() {
    with_app(|_router, ctx| async move {
        // Only an entry about the posts table fails.
        execute(
            &ctx.db,
            "CREATE FUNCTION content_normalize_test_refuse_posts() RETURNS trigger \
             LANGUAGE plpgsql AS $$ BEGIN IF NEW.entity_type = 'posts' THEN \
             RAISE EXCEPTION 'content-normalize-test: refused'; END IF; RETURN NEW; END $$",
        )
        .await;
        execute(
            &ctx.db,
            "CREATE TRIGGER content_normalize_test_posts_entry BEFORE INSERT ON activity_log \
             FOR EACH ROW EXECUTE FUNCTION content_normalize_test_refuse_posts()",
        )
        .await;
        insert_post(&ctx, 1, Some(FIXED), None, None).await;
        insert_page(&ctx, 2, FIXED, None, None).await;
        let report = ScratchDir::new("content-normalize-one-entry");
        let (output, result) = normalize_into(&ctx, Mode::Apply, report.path()).await;
        let message = result.expect_err("the posts' entry fails").to_string();
        assert!(
            message.starts_with(
                "content_normalize: the new tags of posts were written, but the activity entry \
                 that counts them was not"
            ),
            "{message}"
        );
        assert!(!message.contains("then also"), "{message}");
        assert!(
            output.contains(
                "one per table: posts could not be written, the error below says why; pages \
                 written"
            ),
            "{output}"
        );
        // Both tags stand, and the pages' entry was written all the same.
        assert_eq!(
            verify(
                &all_posts(&ctx).await.remove(0).stored_body(),
                &app_ring(&ctx)
            ),
            Verdict::Current
        );
        assert_eq!(
            verify(
                &all_pages(&ctx).await.remove(0).stored_body(),
                &app_ring(&ctx)
            ),
            Verdict::Current
        );
        let entries = all_entries(&ctx).await;
        assert_eq!(entries.len(), 1, "{entries:?}");
        assert_retag_entry(&entries[0], "pages", 1);
        assert_eq!(filtered_by_type(&ctx, "pages").await, [entries[0].id]);
        assert_eq!(filtered_by_type(&ctx, "posts").await, Vec::<i64>::new());
        let written = summary(report.path());
        assert_eq!(written["complete"], true);
        assert_eq!(
            written["retag_entries"],
            json!({"posts": "failed", "pages": "written"})
        );
    })
    .await;
}

/// A body at the fixed point whose first three images have no alt text or
/// a blank one: the normaliser's fixture of that case.
const ALT_MISSING: &str = include_str!("../fixtures/normalise/alt-missing-and-blank.html");

/// A body off the fixed point with one image wider than the bound: the
/// normaliser's fixture of that case.
const WIDE: &str = include_str!("../fixtures/normalise/n5b-image-width-over-bound.html");

#[tokio::test]
async fn the_report_lists_the_images_without_alt_text_and_the_wide_ones() {
    with_app(|_router, ctx| async move {
        insert_post(&ctx, 1, Some(ALT_MISSING), None, None).await;
        insert_page(&ctx, 2, WIDE, None, None).await;
        let report = ScratchDir::new("content-normalize-images");
        let (output, result) = normalize_into(&ctx, Mode::Apply, report.path()).await;
        result.expect("an applying run");
        // Stdout counts them and names no `src`.
        assert!(
            output.contains(
                "posts 1 (tag missing_tag): new tag written; images without alt text: 3\n"
            ),
            "{output}"
        );
        assert!(
            output.contains(
                "pages 2 (tag missing_tag): rewritten as revision 1; diff pages-2.diff; images \
                 over the width bound: 1\n"
            ),
            "{output}"
        );
        assert!(!output.contains("/storage"), "{output}");
        // The summary lists each one where an editor finds it.
        let rows = summary(report.path())["rows"].clone();
        assert_eq!(
            rows[0]["images_without_alt"],
            json!([
                {"position": 1, "src": "/storage/uploads/posts/12/a.jpg", "alt": "missing"},
                {"position": 2, "src": "/storage/uploads/posts/12/b.jpg", "alt": "blank"},
                {"position": 3, "src": "/storage/uploads/posts/12/c.jpg", "alt": "blank"},
            ])
        );
        assert_eq!(rows[0]["wide_images"], json!([]));
        assert_eq!(rows[1]["images_without_alt"], json!([]));
        assert_eq!(
            rows[1]["wide_images"],
            json!([{
                "position": 1,
                "src": "/storage/uploads/posts/31/panorama.jpg",
                "width_px": 2400,
            }])
        );
        // The rewrite's entry counts them, without a path.
        let entries = all_entries(&ctx).await;
        let details = entries[0].details.as_ref().expect("details");
        assert_eq!(entries[0].entity_id, Some(2));
        assert_eq!(details["images_without_alt"], 0);
        assert_eq!(details["wide_images"], 1);
        assert!(!details.to_string().contains("panorama"), "{details}");
    })
    .await;
}
