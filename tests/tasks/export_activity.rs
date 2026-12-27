//! Tests of the `export_activity` task (cutover.md §9.2, the reverse move;
//! ADR 0011 §5, ADR 0016 §4), on a per-test database: which entries the
//! report lists and which it counts, on which side of the instant an entry
//! falls, that no title, name or address reaches either file, that the
//! batches do not change the report and all come from one snapshot, the mode
//! of the files, every refusal of an argument that needs the database or the
//! file system, what a refused, a failed and a skipped run leave behind, and
//! what to do about a record that was restored through the application's own
//! routes.
//!
//! What the report says about an entry is tested without a database in
//! `src/domain/activity_export.rs`, and the built binary on a read-only
//! database in `tests/cli/export_activity.rs`. Every row is invented.

use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
};

use axum::http::{Method, StatusCode};
use backend3::{
    app::App,
    domain::{
        activity::{Action, Actor, media_details},
        activity_export::{CHANGES_FILE, SUMMARY_FILE, TASK_NAME, Totals},
        authz::Role,
    },
    models::{activity_log, users::Model as User},
    settings::{MediaSettings, Settings},
    tasks::export_activity::{BATCH, Export, export},
};
use chrono::{DateTime, TimeDelta, Utc};
use loco_rs::{Result, app::AppContext, boot::run_task, task::Vars};
use sea_orm::{ActiveModelTrait as _, ActiveValue, ConnectionTrait as _, DbBackend, Statement};
use serde_json::{Value, json};

use crate::support::{
    ScratchDir, admin_probe::account_with, hold_task_lock, test_server, trash::call, with_app,
    with_app_at,
};

/// Text that stands wherever the log and an account can hold free text, and
/// that no output may hold.
const MARKER: &str = "Titkos-Cím-7f3a";

/// The client address of a sign-in, which no output may hold.
const CLIENT: &str = "192.0.2.77";

/// The origin of the admin in the reports that a test makes with [`export`].
const ORIGIN: &str = "https://admin.example.test";

/// The instant from which on the tests list, as it is given to the task.
const SINCE: &str = "2027-01-15T21:30:00+01:00";

/// The instant of an RFC 3339 text.
fn at(text: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(text)
        .expect("an instant")
        .to_utc()
}

/// The clock of the tests: a winter night after [`SINCE`].
fn now() -> DateTime<Utc> {
    at("2027-01-18T02:05:11+01:00")
}

/// Runs the task through the app's registry with `key:value` arguments, as
/// the CLI hands them over.
async fn run(ctx: &AppContext, arguments: &[&str]) -> Result<()> {
    let vars = Vars::from_args(
        arguments
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect(),
    );
    run_task::<App>(ctx, Some(&TASK_NAME.to_owned()), &vars).await
}

/// Runs the task from [`SINCE`] on into `dir`.
async fn run_into(ctx: &AppContext, dir: &Path) -> Result<()> {
    let report = format!("report:{}", dir.display());
    run(ctx, &[&format!("since:{SINCE}"), &report]).await
}

/// An administrator whose name and address hold [`MARKER`].
async fn admin(ctx: &AppContext, email: &str) -> User {
    account_with(ctx, email, &[Role::Admin], &[], |user| {
        user.name = ActiveValue::Set(MARKER.to_owned());
    })
    .await
}

/// Writes an entry of `actor` at `instant`, with [`MARKER`] in every place
/// where the table takes free text, and returns its id. The entries of one
/// instant are of one request.
///
/// - `entity`: the record's table and id.
/// - `details`: what the entry holds beside a member with the marker.
async fn entry(
    ctx: &AppContext,
    instant: DateTime<Utc>,
    actor: Actor,
    action: Action,
    entity: Option<(&str, Option<i64>)>,
    details: Value,
) -> i64 {
    let mut details = details;
    if let Some(members) = details.as_object_mut() {
        members.insert("extra".to_owned(), json!(MARKER));
    }
    let titled = entity.is_some_and(|(table, _)| !["users", "media"].contains(&table));
    let sign_in = action == Action::Login;
    activity_log::ActiveModel {
        occurred_at: ActiveValue::Set(instant.into()),
        actor_id: ActiveValue::Set(actor.user_id()),
        actor_kind: ActiveValue::Set(actor.kind().to_owned()),
        action: ActiveValue::Set(action.as_str().to_owned()),
        entity_type: ActiveValue::Set(entity.map(|(table, _)| table.to_owned())),
        entity_id: ActiveValue::Set(entity.and_then(|(_, id)| id)),
        label: ActiveValue::Set(titled.then(|| MARKER.to_owned())),
        details: ActiveValue::Set(Some(details)),
        request_id: ActiveValue::Set(Some(format!("request-{}", instant.timestamp_micros()))),
        ip: ActiveValue::Set(sign_in.then(|| CLIENT.parse().expect("an address"))),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .expect("write the entry")
    .id
}

/// The text of the report's file `name` in `dir`.
fn text(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).expect(name)
}

/// The lines of `changes.jsonl` in `dir`, each parsed.
fn lines(dir: &Path) -> Vec<Value> {
    text(dir, CHANGES_FILE)
        .lines()
        .map(|line| serde_json::from_str(line).expect("a line of JSON"))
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

/// `settings.media` of the test configuration.
fn media(ctx: &AppContext) -> MediaSettings {
    Settings::from_section(ctx.config.settings.as_ref())
        .expect("settings")
        .media
}

/// Fills the log with entries of every kind around [`SINCE`], and returns
/// the account that wrote them and the ids of those that are listed, by time.
async fn fill(ctx: &AppContext) -> (i64, Vec<i64>) {
    let user = admin(ctx, "ismert@example.test").await.id;
    let (person, since) = (Actor::User(user), at(SINCE));
    let after = |seconds| since + TimeDelta::seconds(seconds);
    let nothing = || json!({});
    // The import, and an entry a microsecond before the instant.
    let import = since - TimeDelta::hours(2);
    let posts = Some(("posts", None));
    entry(ctx, import, Actor::Import, Action::Import, posts, nothing()).await;
    let before = since - TimeDelta::microseconds(1);
    let label = |id| Some(("labels", Some(id)));
    entry(ctx, before, person, Action::Update, label(4), nothing()).await;

    let mut listed = Vec::new();
    // The entry of the very instant.
    listed.push(entry(ctx, since, person, Action::Create, label(5), nothing()).await);
    // Two entries of one instant, as one transaction writes them: only their
    // ids tell their order.
    let post = Some(("posts", Some(12)));
    let fields = json!({"changed_fields": ["published", "title"]});
    listed.push(entry(ctx, after(5), person, Action::Update, post, fields).await);
    listed.push(entry(ctx, after(5), person, Action::Publish, post, nothing()).await);
    let moved = json!({"old_parent_id": 3, "new_parent_id": null});
    let item = Some(("menu_items", Some(9)));
    listed.push(entry(ctx, after(6), person, Action::Reorder, item, moved).await);
    // A record that is gone for good.
    let post = Some(("posts", Some(7)));
    listed.push(entry(ctx, after(7), person, Action::Delete, post, nothing()).await);
    listed.push(entry(ctx, after(8), person, Action::Purge, post, nothing()).await);
    // The media library: a rename, and a file that the system's clean-up
    // deleted for good after its delete by a person.
    let paths = |old, new| Value::Object(media_details(old, new, Some(3)));
    let renamed = paths(Some("uploads/a.pdf"), Some("uploads/b.pdf"));
    listed.push(entry(ctx, after(9), person, Action::MediaRename, None, renamed).await);
    let trashed = Some(("media", Some(991)));
    let gone = || paths(Some("uploads/c.pdf"), None);
    listed.push(entry(ctx, after(10), person, Action::MediaDelete, trashed, gone()).await);

    // Counted only: the system's, and what a person did about accounts.
    entry(
        ctx,
        after(11),
        Actor::System,
        Action::MediaPurge,
        trashed,
        gone(),
    )
    .await;
    let table = Some(("posts", None));
    entry(
        ctx,
        after(12),
        Actor::System,
        Action::Update,
        table,
        nothing(),
    )
    .await;
    let account = Some(("users", Some(user)));
    entry(ctx, after(13), person, Action::Login, account, nothing()).await;
    // An account's own record is content, and its entry has no name.
    listed.push(entry(ctx, after(14), person, Action::Delete, account, nothing()).await);
    (user, listed)
}

#[tokio::test]
async fn the_report_lists_what_people_changed_and_counts_the_rest() {
    with_app_at(now(), |_router, ctx, _clock| async move {
        let (user, listed) = fill(&ctx).await;
        let scratch = ScratchDir::new("export-activity");
        let dir = scratch.path().join("new/run-1");
        run_into(&ctx, &dir).await.expect("a report");

        assert_eq!(names(&dir), [CHANGES_FILE, SUMMARY_FILE]);
        for name in [CHANGES_FILE, SUMMARY_FILE] {
            let mode = fs::metadata(dir.join(name)).expect(name).permissions();
            assert_eq!(mode.mode() & 0o777, 0o600, "{name}");
        }

        // Every listed entry by time, the one of the very instant first, and
        // the numbers of the others last.
        let mut lines = lines(&dir);
        let end = lines.pop().expect("a last line");
        assert_eq!(
            end,
            json!({"end": {"listed": 9, "import": 0, "system": 2, "account": 1}})
        );
        let ids: Vec<i64> = lines
            .iter()
            .map(|line| line["entry"].as_i64().expect("an id"))
            .collect();
        assert_eq!(ids, listed);
        assert!(lines.iter().all(|line| line["actor"] == user));
        assert_eq!(lines[0]["at_utc"], "2027-01-15T20:30:00.000000Z");
        assert_eq!(lines[0]["at_budapest"], "2027-01-15T21:30:00.000000+01:00");
        assert_eq!(lines[1]["changed_fields"], json!(["published", "title"]));
        assert_eq!(
            lines[3]["moved"],
            json!({"old_parent_id": 3, "new_parent_id": null})
        );

        // The summary, in the order of the work.
        let summary = text(&dir, SUMMARY_FILE);
        let mut rest = summary.as_str();
        for part in [
            "since 2027-01-15 21:30:00 +01:00 (that instant included)",
            "on 2027-01-18 02:05:11 +01:00: 9 entries",
            "still took writes",
            "\n## Media library\n",
            "`media_delete`. `uploads/c.pdf` was deleted for good later.",
            "`media_rename`. Move `uploads/b.pdf` back to `uploads/a.pdf`.",
            "\n## users\n",
            "- [ ] Delete it in the old admin.\n",
            "\n## labels\n",
            "\n### labels 5\n",
            "- [ ] Enter it as a new record, as <http://localhost:5150/admin/labels/5>",
            "\n## menu_items\n",
            "`reorder` (parent: from 3 to the top level)",
            "- [ ] Set its place among the others as",
            "\n## posts\n",
            "\n### posts 7\n",
            "`purge`\n- [ ] Delete it in the old admin.\n",
            "\n### posts 12\n",
            "`update` (published, title), `publish`\n",
            "- [ ] Set `published`, `title` as <http://localhost:5150/admin/posts/12>",
            "| system | media | media_purge | 1 |\n",
            "| system | posts | update | 1 |\n",
            "| user | users | login | 1 |\n",
            "\nEnd of the list: 9 entries.\n",
        ] {
            let Some((_, after)) = rest.split_once(part) else {
                panic!("{part:?} is not in its place in\n{summary}");
            };
            rest = after;
        }
        assert_eq!(rest, "");
        assert!(!summary.contains("labels 4"), "{summary}");

        for name in [CHANGES_FILE, SUMMARY_FILE] {
            let text = text(&dir, name);
            for secret in [MARKER, CLIENT, "example.test"] {
                assert!(!text.contains(secret), "{secret} in {name}:\n{text}");
            }
        }
    })
    .await;
}

/// What the application itself writes, through its routes: a record that is
/// changed and deleted, and an account that is anonymised after its work.
#[tokio::test]
async fn the_entries_of_an_anonymised_account_keep_its_id_and_no_name() {
    with_app(|router, ctx| async move {
        let server = test_server(router);
        let root = admin(&ctx, "gyoker@example.test").await;
        let gone = admin(&ctx, "tavozo@example.test").await;
        let call = async |method, path: &str, user: &User, status| {
            let answer = call(&server, &ctx, method, path, Some(user)).await;
            assert_eq!(answer.status_code(), status, "{path}: {}", answer.text());
        };
        ctx.db
            .execute_unprepared(&format!(
                "INSERT INTO labels (id, name, color) VALUES (41, '{MARKER}', '#123456')"
            ))
            .await
            .expect("a label");
        call(
            Method::DELETE,
            "/api/admin/labels/41",
            &gone,
            StatusCode::OK,
        )
        .await;
        call(
            Method::POST,
            "/api/admin/labels/41/purge",
            &gone,
            StatusCode::NO_CONTENT,
        )
        .await;
        let account = format!("/api/admin/users/{}", gone.id);
        call(Method::DELETE, &account, &root, StatusCode::OK).await;
        let purge = format!("{account}/purge");
        call(Method::POST, &purge, &root, StatusCode::NO_CONTENT).await;

        let media = media(&ctx);
        let scratch = ScratchDir::new("export-activity-anonymised");
        let totals = export(
            &ctx.db,
            Export {
                since: now() - TimeDelta::days(3650),
                now: now(),
                dir: scratch.path(),
                media: &media,
                origin: ORIGIN,
                batch: BATCH,
            },
        )
        .await
        .expect("a report");
        assert_eq!(totals.listed, 4);
        let listed: Vec<Value> = lines(scratch.path())
            .iter()
            .take(4)
            .map(|line| {
                assert!(line["request"].is_string(), "{line}");
                json!([line["resource"], line["id"], line["action"], line["actor"]])
            })
            .collect();
        assert_eq!(
            listed,
            [
                json!(["labels", 41, "delete", gone.id]),
                json!(["labels", 41, "purge", gone.id]),
                json!(["users", gone.id, "delete", root.id]),
                json!(["users", gone.id, "purge", root.id]),
            ]
        );
        for name in [CHANGES_FILE, SUMMARY_FILE] {
            let text = text(scratch.path(), name);
            for secret in [MARKER, "example.test\"", "tavozo"] {
                assert!(!text.contains(secret), "{secret} in {name}:\n{text}");
            }
        }
    })
    .await;
}

/// What a restore comes to depends on where the record was at the instant,
/// and a restored menu item has another place than before (ADR 0099 §2). The
/// application's own routes write the entries.
#[tokio::test]
async fn a_restored_record_is_told_by_where_it_was_and_by_where_it_is() {
    with_app(|router, ctx| async move {
        let server = test_server(router);
        let user = admin(&ctx, "ismert@example.test").await;
        let call = async |method, path: &str| {
            let answer = call(&server, &ctx, method, path, Some(&user)).await;
            assert_eq!(
                answer.status_code(),
                StatusCode::OK,
                "{path}: {}",
                answer.text()
            );
        };
        ctx.db
            .execute_unprepared(&format!(
                "INSERT INTO labels (id, name, color) \
                 VALUES (41, '{MARKER} 1', '#123456'), (42, '{MARKER} 2', '#123456'); \
                 INSERT INTO menu_items (id, name, kind, link, position) \
                 VALUES (1, '{MARKER}', 'internal_link', '/a', 0), \
                 (2, '{MARKER}', 'internal_link', '/b', 1)"
            ))
            .await
            .expect("records");
        call(Method::DELETE, "/api/admin/labels/41").await;
        let row = ctx
            .db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT clock_timestamp()",
            ))
            .await
            .expect("query")
            .expect("a row");
        let since: DateTime<Utc> = row.try_get_by_index(0).expect("an instant");
        call(Method::POST, "/api/admin/labels/41/restore").await;
        call(Method::DELETE, "/api/admin/labels/42").await;
        call(Method::POST, "/api/admin/labels/42/restore").await;
        call(Method::DELETE, "/api/admin/menu-items/1").await;
        call(Method::POST, "/api/admin/menu-items/1/restore").await;

        let media = media(&ctx);
        let scratch = ScratchDir::new("export-activity-restored");
        let options = Export {
            since,
            now: now(),
            dir: scratch.path(),
            media: &media,
            origin: ORIGIN,
            batch: BATCH,
        };
        export(&ctx.db, options).await.expect("a report");
        let summary = text(scratch.path(), SUMMARY_FILE);
        let to_do = |record: &str| {
            let (_, of_record) = summary
                .split_once(&format!("\n### {record}\n"))
                .expect(record);
            let of_record = of_record.split("\n#").next().expect("the record's part");
            let last = of_record.trim_end().lines().next_back();
            last.expect("what to do").to_owned()
        };
        assert_eq!(
            to_do("labels 41"),
            "- [ ] It was in backend3's trash before this list begins, and was restored. If the \
             old admin does not have it, enter it as a new record, as \
             <https://admin.example.test/admin/labels/41> shows it now."
        );
        assert_eq!(
            to_do("labels 42"),
            "- Nothing to do: it holds what it held before."
        );
        assert_eq!(
            to_do("menu_items 1"),
            "- [ ] Set its place among the others as \
             <https://admin.example.test/admin/menu_items/1> shows it now."
        );
        assert!(!summary.contains(MARKER), "{summary}");
    })
    .await;
}

/// The size of a batch bounds the memory and nothing else: also where the
/// entries of one instant, or of one record, are in two batches.
#[tokio::test]
async fn the_batches_do_not_change_the_report() {
    with_app_at(now(), |_router, ctx, _clock| async move {
        fill(&ctx).await;
        let media = media(&ctx);
        let scratch = ScratchDir::new("export-activity-batches");
        let mut reports = BTreeMap::new();
        for batch in [1, 2, 3, BATCH] {
            let dir = scratch.path().join(batch.to_string());
            let options = Export {
                since: at(SINCE),
                now: now(),
                dir: &dir,
                media: &media,
                origin: ORIGIN,
                batch,
            };
            export(&ctx.db, options).await.expect("a report");
            reports.insert(batch, (text(&dir, CHANGES_FILE), text(&dir, SUMMARY_FILE)));
        }
        let whole = &reports[&BATCH];
        for (batch, report) in &reports {
            assert_eq!(report, whole, "batches of {batch}");
        }
    })
    .await;
}

/// Every read of a report is in one snapshot: an entry that is written
/// while the report is made is in neither file, nor is it counted. Otherwise
/// the numbers would differ, and the task would refuse its own report.
#[tokio::test]
async fn the_report_is_of_one_moment() {
    with_app_at(now(), |_router, ctx, _clock| async move {
        let user = Actor::User(admin(&ctx, "ismert@example.test").await.id);
        let label = Some(("labels", Some(5)));
        for _ in 0..40 {
            entry(&ctx, at(SINCE), user, Action::Update, label, json!({})).await;
        }
        let media = media(&ctx);
        let scratch = ScratchDir::new("export-activity-moment");
        let options = Export {
            since: at(SINCE),
            now: now(),
            dir: scratch.path(),
            media: &media,
            origin: ORIGIN,
            batch: 1,
        };
        let export = export(&ctx.db, options);
        tokio::pin!(export);
        let mut written = 0;
        let totals = loop {
            tokio::select! {
                report = &mut export => break report.expect("a report"),
                _ = entry(&ctx, now(), user, Action::Update, label, json!({})) => written += 1,
            }
        };
        assert!(written > 0, "nothing was written meanwhile");
        let listed = lines(scratch.path()).len() - 1;
        assert_eq!(u64::try_from(listed).ok(), Some(totals.listed));
        assert!(
            (40..40 + written).contains(&totals.listed),
            "{totals:?}, {written} written meanwhile"
        );
    })
    .await;
}

#[tokio::test]
async fn an_instant_without_changes_gives_a_report_that_says_so() {
    with_app_at(now(), |_router, ctx, _clock| async move {
        let import = at(SINCE) - TimeDelta::hours(2);
        let posts = Some(("posts", None));
        entry(
            &ctx,
            import,
            Actor::Import,
            Action::Import,
            posts,
            json!({}),
        )
        .await;
        let scratch = ScratchDir::new("export-activity-empty");
        run_into(&ctx, scratch.path()).await.expect("a report");
        assert_eq!(
            lines(scratch.path()),
            [json!({"end": {"listed": 0, "import": 0, "system": 0, "account": 0}})]
        );
        let summary = text(scratch.path(), SUMMARY_FILE);
        assert!(
            summary
                .ends_with("\n## Counted, not listed\n\nNothing.\n\nEnd of the list: 0 entries.\n"),
            "{summary}"
        );
        assert!(!summary.contains("## Media library"), "{summary}");
    })
    .await;
}

/// The refusals that need the clock, the log or the file system; every other
/// one is `ExportOptions::from_arguments`'s.
#[tokio::test]
async fn a_refused_run_names_its_argument_and_writes_nothing() {
    with_app_at(now(), |_router, ctx, _clock| async move {
        let scratch = ScratchDir::new("export-activity-refused");
        let new = scratch.path().join("new");
        let refused = async |since: &str, report: &Path, words: &[&str]| {
            let (since, report) = (
                format!("since:{since}"),
                format!("report:{}", report.display()),
            );
            let message = run(&ctx, &[&since, &report])
                .await
                .expect_err("refused")
                .to_string();
            for words in words.iter().chain(&["Nothing was written."]) {
                assert!(message.contains(words), "{words}: {message}");
            }
        };
        refused(SINCE, &new, &["`since`", "activity log of this database"]).await;

        fill(&ctx).await;
        for (since, words) in [
            (
                "2027-01-15T21:30:00",
                "the argument `since` has no time zone",
            ),
            (
                "2027-01-18T02:05:12+01:00",
                "the argument `since` is in the future",
            ),
            (
                "2027-01-15T19:29:59+01:00",
                "before the first entry of the activity log, which is of \
                 2027-01-15T19:30:00.000000+01:00",
            ),
        ] {
            refused(since, &new, &[words]).await;
        }
        assert_eq!(names(scratch.path()), Vec::<String>::new());

        let used = scratch.path().join("used");
        fs::create_dir(&used).expect("a directory");
        fs::write(used.join("summary.md"), "an older report").expect("a file");
        refused(SINCE, &used, &["the argument `report` is", "is not empty"]).await;
        assert_eq!(text(&used, SUMMARY_FILE), "an older report");
        let file = used.join("summary.md");
        refused(SINCE, &file, &["`report`", "is not a directory"]).await;
        let root: PathBuf = media(&ctx).root;
        // Every test run shares this root, so the name is this run's own.
        let name = scratch.path().file_name().expect("a name");
        let inside = std::path::absolute(root.join("uploads").join(name)).expect("a path");
        refused(SINCE, &inside, &["`report`", "inside settings.media.root"]).await;
        assert!(!inside.exists());
    })
    .await;
}

/// [`export`] checks its directory itself, under the lock: another run may
/// have filled it since the check before the lock.
#[tokio::test]
async fn a_report_that_another_run_finished_meanwhile_is_not_touched() {
    with_app_at(now(), |_router, ctx, _clock| async move {
        fill(&ctx).await;
        let media = media(&ctx);
        let scratch = ScratchDir::new("export-activity-taken");
        let options = Export {
            since: at(SINCE),
            now: now(),
            dir: scratch.path(),
            media: &media,
            origin: ORIGIN,
            batch: BATCH,
        };
        export(&ctx.db, options).await.expect("the other run's");
        let finished = [CHANGES_FILE, SUMMARY_FILE].map(|name| text(scratch.path(), name));
        let later = Export {
            since: at(SINCE) + TimeDelta::seconds(6),
            ..options
        };
        let refused = export(&ctx.db, later).await.expect_err("refused");
        let refused = refused.to_string();
        for words in ["the argument `report` is", "is not empty"] {
            assert!(refused.contains(words), "{words}: {refused}");
        }
        assert_eq!(names(scratch.path()), [CHANGES_FILE, SUMMARY_FILE]);
        let after = [CHANGES_FILE, SUMMARY_FILE].map(|name| text(scratch.path(), name));
        assert_eq!(after, finished);
    })
    .await;
}

/// ADR 0016 §4: a run that finds the lock held writes nothing and succeeds.
/// It has checked its directory all the same, so what it leaves cannot be
/// taken for a report.
#[tokio::test]
async fn a_run_that_finds_the_lock_held_leaves_an_empty_directory() {
    with_app_at(now(), |_router, ctx, _clock| async move {
        fill(&ctx).await;
        let scratch = ScratchDir::new("export-activity-lock");
        let dir = scratch.path().join("run");
        let other = hold_task_lock(&ctx.db, TASK_NAME).await;
        run_into(&ctx, &dir).await.expect("skipped");
        assert_eq!(names(&dir), Vec::<String>::new());
        fs::write(dir.join(SUMMARY_FILE), "an older report").expect("a file");
        let refused = run_into(&ctx, &dir).await.expect_err("refused");
        assert!(refused.to_string().contains("is not empty"), "{refused}");
        fs::remove_file(dir.join(SUMMARY_FILE)).expect("removed");

        other.rollback().await.expect("release the lock");
        run_into(&ctx, &dir).await.expect("a report");
        assert_eq!(names(&dir), [CHANGES_FILE, SUMMARY_FILE]);
    })
    .await;
}

#[tokio::test]
async fn a_failed_run_leaves_no_half_report() {
    with_app_at(now(), |_router, ctx, _clock| async move {
        fill(&ctx).await;
        let scratch = ScratchDir::new("export-activity-failed");
        let dir = scratch.path().join("run");
        // The entries are counted without their details, so the run fails
        // once both files are there.
        let rename =
            |from: &str, to: &str| format!("ALTER TABLE activity_log RENAME COLUMN {from} TO {to}");
        ctx.db
            .execute_unprepared(&rename("details", "elsewhere"))
            .await
            .expect("take the column away");
        let error = run_into(&ctx, &dir).await.expect_err("a failed query");
        assert!(!error.to_string().contains(MARKER), "{error}");
        assert_eq!(names(&dir), Vec::<String>::new());
        ctx.db
            .execute_unprepared(&rename("elsewhere", "details"))
            .await
            .expect("bring the column back");
        // The directory can be used again.
        run_into(&ctx, &dir).await.expect("a report");
        assert_eq!(names(&dir), [CHANGES_FILE, SUMMARY_FILE]);
        let end = lines(&dir).pop().expect("a last line");
        let listed = Totals {
            listed: 9,
            system: 2,
            account: 1,
            ..Totals::default()
        };
        assert_eq!(end["end"], serde_json::to_value(listed).expect("JSON"));
    })
    .await;
}
