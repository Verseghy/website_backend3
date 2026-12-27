//! `export_activity` end to end through the built `backend3-cli`, in the
//! production environment and on a read-only database, which is where the
//! reverse move runs it (cutover.md §9.2).
//!
//! The person of the reverse move sees the exit code, the last line and the
//! two files. So these tests read the child's own, and write the words out.
//! Nothing that the log holds of a record's content may be in any of them.
//! The keys of the production configuration are made at run time (ADR 0034
//! §3).

use std::time::Duration;

use backend3::{
    domain::{activity::Action, activity_export::TASK_NAME, authz::Role},
    models::{
        activity_export::first_instant,
        activity_log::{EntityRef, Entry, record},
        job_queue::refuses_writes,
    },
};
use chrono::SecondsFormat;
use loco_rs::app::AppContext;
use sea_orm::{ActiveValue, ConnectionTrait as _};
use serde_json::{Value, json};

use crate::support::{
    CLI_MEDIA_PUBLIC_BASE_URL, CLI_PUBLIC_SITE_URL, CliRun, ScratchDir, admin_probe::account_with,
    child_database_url, cli_content_mac_key, cli_jwt_secret, cli_totp_key,
    concurrent::database_default, hold_task_lock, read_counts::another_pool, run_cli,
    wait_for_children_to_disconnect, with_app,
};

/// How long one run may take on a loaded machine.
const TIMEOUT: Duration = Duration::from_mins(4);

/// Text in the label of the entry and in the name of its author.
const MARKER: &str = "Titkos-Cím-7f3a";

/// Runs the task in production with `arguments`.
///
/// - `ctx`: the test's context, whose database the child reads.
/// - `arguments`: the arguments after the task's name.
async fn export(ctx: &AppContext, arguments: [String; 2]) -> CliRun {
    let (database_url, jwt, totp, mac) = (
        child_database_url(ctx),
        cli_jwt_secret(),
        cli_totp_key(),
        cli_content_mac_key(),
    );
    let run = tokio::task::spawn_blocking(move || {
        let env = [
            ("LOCO_ENV", "production"),
            ("DATABASE_URL", database_url.as_str()),
            ("HOST", "https://admin.example.test"),
            ("MEDIA_PUBLIC_BASE_URL", CLI_MEDIA_PUBLIC_BASE_URL),
            ("PUBLIC_SITE_URL", CLI_PUBLIC_SITE_URL),
            ("JWT_SECRET", jwt.as_str()),
            ("TOTP_ENCRYPTION_KEY", totp.as_str()),
            ("CONTENT_MAC_KEY", mac.as_str()),
            // The child really connects to the test database; a loaded machine
            // can exceed the 5000 ms default of the pool's acquire timeout.
            ("DB_CONNECT_TIMEOUT", "30000"),
        ];
        let [since, report] = &arguments;
        run_cli(&env, &["task", TASK_NAME, since, report], TIMEOUT)
    })
    .await
    .expect("the child ends");
    wait_for_children_to_disconnect(ctx).await;
    run
}

/// The lines of the stdout of `run` but for the JSON log lines, after its
/// exit code was checked. No stream may hold [`MARKER`].
fn printed(run: &CliRun, code: i32) -> Vec<&str> {
    let (stdout, stderr) = (&run.stdout, &run.stderr);
    assert_eq!(run.status.code(), Some(code), "{stdout}\n{stderr}");
    assert!(!format!("{stdout}{stderr}").contains(MARKER), "{stdout}");
    let is_log = |line: &&str| serde_json::from_str::<Value>(line).is_ok();
    stdout.lines().filter(|line| !is_log(line)).collect()
}

/// Writes one entry about label 41 and makes the database read-only for
/// every later session. Returns the `since` argument of its instant.
async fn one_change_and_read_only(ctx: &AppContext) -> String {
    let user = account_with(ctx, "ismert@example.test", &[Role::Admin], &[], |user| {
        user.name = ActiveValue::Set(MARKER.to_owned());
    })
    .await;
    let entry = Entry {
        entity: Some(EntityRef::record("labels", 41)),
        label: Some(MARKER.to_owned()),
        ..Entry::new(Action::Create)
    };
    let actor = backend3::domain::activity::Actor::User(user.id);
    record(&ctx.db, actor, entry).await.expect("an entry");
    let first = first_instant(&ctx.db).await.expect("query").expect("one");
    database_default(&ctx.db, "default_transaction_read_only", "on").await;

    // What the child will meet: a session of its age cannot write.
    let later = another_pool(ctx, "-c application_name=later").await;
    assert!(refuses_writes(&later).await.expect("query"));
    let refused = later
        .execute_unprepared("UPDATE activity_log SET ip = NULL WHERE false")
        .await
        .expect_err("a read-only database");
    assert!(
        refused.to_string().contains("read-only transaction"),
        "{refused}"
    );
    later.close().await.expect("close the pool");
    format!(
        "since:{}",
        first.to_rfc3339_opts(SecondsFormat::Micros, true)
    )
}

#[tokio::test]
async fn a_read_only_database_gives_a_complete_report_and_exit_code_0() {
    with_app(|_router, ctx| async move {
        let since = one_change_and_read_only(&ctx).await;
        let scratch = ScratchDir::new("export-activity-cli");
        let dir = scratch.path().join("run");
        let report = format!("report:{}", dir.display());
        let run = export(&ctx, [since, report.clone()]).await;
        let lines = printed(&run, 0);
        let last = lines.last().copied().unwrap_or_default();
        assert!(
            last.starts_with("export_activity: listed 1 entries in "),
            "{last}"
        );

        let read = |name: &str| std::fs::read_to_string(dir.join(name)).expect(name);
        let (changes, summary) = (read("changes.jsonl"), read("summary.md"));
        let (change, end) = changes.split_once('\n').expect("two lines");
        let change: Value = serde_json::from_str(change).expect("JSON");
        assert_eq!(
            json!([change["resource"], change["id"], change["action"]]),
            json!(["labels", 41, "create"])
        );
        assert_eq!(
            end,
            "{\"end\":{\"listed\":1,\"import\":0,\"system\":0,\"account\":0}}\n"
        );
        for words in [
            "When this list was made, a new session of the database could not write.",
            "- [ ] Enter it as a new record, as <https://admin.example.test/admin/labels/41>",
        ] {
            assert!(summary.contains(words), "{words}: {summary}");
        }
        assert!(
            summary.ends_with("\nEnd of the list: 1 entries.\n"),
            "{summary}"
        );
        assert!(!format!("{changes}{summary}").contains(MARKER), "{summary}");

        // A refusal says what to fix on stderr and exits with 1.
        let run = export(&ctx, ["since:2027-01-15T21:30:00".to_owned(), report]).await;
        assert_eq!(printed(&run, 1), [""; 0]);
        assert!(
            run.stderr
                .contains("the argument `since` has no time zone: \"2027-01-15T21:30:00\""),
            "{}",
            run.stderr
        );
    })
    .await;
}

/// ADR 0016 §4: also on the read-only database, the lock keeps a second run
/// out. It says so, writes nothing and exits with 0.
#[tokio::test]
async fn a_run_that_finds_the_lock_held_says_so_and_exits_with_0() {
    with_app(|_router, ctx| async move {
        let since = one_change_and_read_only(&ctx).await;
        let scratch = ScratchDir::new("export-activity-cli-lock");
        let dir = scratch.path().join("run");
        let other = hold_task_lock(&ctx.db, TASK_NAME).await;
        let run = export(&ctx, [since, format!("report:{}", dir.display())]).await;
        assert_eq!(
            printed(&run, 0),
            [
                "export_activity: another run of this task holds its lock, so this one wrote no \
              report"
            ]
        );
        assert_eq!(std::fs::read_dir(&dir).expect("a directory").count(), 0);
        other.rollback().await.expect("release the lock");
    })
    .await;
}
