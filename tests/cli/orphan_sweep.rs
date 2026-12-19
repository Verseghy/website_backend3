//! `orphan_sweep` end to end through the built `backend3-cli` in the
//! production environment, where an operator runs it in a backend3 pod
//! (research: DECISIONS R31 (D141)).
//!
//! Each refusal is the process's exit status as well as its message, which
//! goes to stderr: an argument other than `apply:yes` and, once the import
//! has run, a media root that is not mounted, neither of which prints a
//! line of the sweep's output on stdout, where only the JSON log lines are;
//! and a run before the import has written the owner tables of the
//! production registry (whatever the argument), which names every folder
//! as waiting, opens none and exits non-zero, with the advice that fits
//! whether an import has committed (research: DECISIONS R65 (D298)).
//! `tests/tasks/orphan_sweep.rs` tests what a run does.
//!
//! The child process connects to the test's own migrated database. The
//! keys of the production configuration are made at run time (ADR 0034
//! §3).

use std::{path::Path, time::Duration};

use backend3::{
    domain::{
        activity::{Action, Actor},
        orphan_sweep::{RECREATE_THE_DATABASE, RUN_THE_IMPORT, owner_tables},
        owned_files::FILE_OWNERS,
    },
    models::activity_log::{self, EntityRef, Entry},
};
use loco_rs::app::AppContext;
use serde_json::Value;

use crate::support::{
    CLI_MEDIA_PUBLIC_BASE_URL, CLI_PUBLIC_SITE_URL, CliRun, child_database_url,
    cli_content_mac_key, cli_jwt_secret, cli_totp_key, run_cli, wait_for_children_to_disconnect,
    with_app,
};

/// How long one run may take on a loaded machine.
const TIMEOUT: Duration = Duration::from_secs(120);

/// production.yaml's `settings.media.root`, which the test never creates.
const PRODUCTION_MEDIA_ROOT: &str = "/data/app/public";

/// Runs `task orphan_sweep` with `arguments` in production, against
/// `database_url`.
fn run(database_url: &str, arguments: &[&str]) -> CliRun {
    let jwt_secret = cli_jwt_secret();
    let totp_key = cli_totp_key();
    let content_mac_key = cli_content_mac_key();
    let env = [
        ("LOCO_ENV", "production"),
        ("DATABASE_URL", database_url),
        ("HOST", "http://localhost"),
        ("MEDIA_PUBLIC_BASE_URL", CLI_MEDIA_PUBLIC_BASE_URL),
        ("PUBLIC_SITE_URL", CLI_PUBLIC_SITE_URL),
        ("JWT_SECRET", jwt_secret.as_str()),
        ("TOTP_ENCRYPTION_KEY", totp_key.as_str()),
        ("CONTENT_MAC_KEY", content_mac_key.as_str()),
        // The child really connects to the test database; a loaded machine
        // can exceed the 5000 ms default of the pool's acquire timeout.
        ("DB_CONNECT_TIMEOUT", "30000"),
    ];
    let mut args = vec!["task", "orphan_sweep"];
    args.extend_from_slice(arguments);
    run_cli(&env, &args, TIMEOUT)
}

/// Asserts that `run` failed with `expected` in its stderr and printed no
/// line of the sweep's output: every line of its stdout is a JSON log line.
fn assert_refused(run: &CliRun, expected: &str) {
    assert!(!run.status.success(), "{}\n{}", run.stdout, run.stderr);
    assert!(run.stderr.contains(expected), "{}", run.stderr);
    for line in run.stdout.lines().filter(|line| !line.trim().is_empty()) {
        assert!(
            serde_json::from_str::<Value>(line).is_ok(),
            "a line that is no log line: {line}\n{}",
            run.stdout
        );
    }
}

/// Writes the `import` entry that the import's table writer writes for each
/// of `tables`.
async fn import_wrote(ctx: &AppContext, tables: &[&'static str]) {
    for &table in tables {
        activity_log::record(
            &ctx.db,
            Actor::Import,
            Entry {
                entity: Some(EntityRef::table(table)),
                ..Entry::new(Action::Import)
            },
        )
        .await
        .expect("record the import entry");
    }
}

#[tokio::test]
async fn production_refuses_a_bad_argument_a_run_before_the_import_and_an_unmounted_volume() {
    with_app(|_router, ctx| async move {
        let database_url = child_database_url(&ctx);

        let argument = run(&database_url, &["apply:no"]);
        wait_for_children_to_disconnect(&ctx).await;
        assert_refused(
            &argument,
            "Refusing to run task `orphan_sweep`: the argument `apply` takes only the value \
             `yes`, not \"no\"",
        );

        // Every folder of the production registry waits, and no folder is
        // opened, so the unmounted volume is not what the run reports: first
        // before any import, when the error says to run it, then once only a
        // table that owns no file has its entry, when the import would
        // refuse the database (data-migration.md §4.2) and the error says to
        // recreate it instead.
        for (arguments, imported, advice, other) in [
            (&[][..], &[][..], RUN_THE_IMPORT, RECREATE_THE_DATABASE),
            (
                &["apply:yes"][..],
                &["users"][..],
                RECREATE_THE_DATABASE,
                RUN_THE_IMPORT,
            ),
        ] {
            import_wrote(&ctx, imported).await;
            let before = run(&database_url, arguments);
            wait_for_children_to_disconnect(&ctx).await;
            assert!(
                !before.status.success(),
                "{}\n{}",
                before.stdout,
                before.stderr
            );
            assert!(
                before.stderr.contains(
                    "orphan_sweep did not sweep posts_images/ (posts), posts_images/index/ \
                     (posts), authors_images/ (authors), colleagues_images/ (colleagues): the \
                     activity log holds no `import` entry"
                ),
                "{}",
                before.stderr
            );
            assert!(
                before.stdout.contains(
                    "colleagues_images/: not swept: waits for the import of the table \
                     colleagues, which has no `import` entry yet; nothing in it was listed\n"
                ),
                "{}",
                before.stdout
            );
            assert!(!before.stderr.contains("media root"), "{}", before.stderr);
            assert!(before.stderr.contains(advice), "{}", before.stderr);
            assert!(!before.stderr.contains(other), "{}", before.stderr);
        }

        // Once the import has written every owner table, a dry run opens
        // the media root, which is not mounted here. Should a machine have
        // that directory, the dry run would only read it, and this part says
        // nothing there.
        import_wrote(&ctx, &owner_tables(FILE_OWNERS)).await;
        if !Path::new(PRODUCTION_MEDIA_ROOT).exists() {
            let unmounted = run(&database_url, &[]);
            wait_for_children_to_disconnect(&ctx).await;
            assert_refused(
                &unmounted,
                "orphan_sweep: the media root /data/app/public (settings.media.root) does not \
                 exist; mount the media volume there and run the task again. Nothing was listed \
                 or queued.",
            );
        }
    })
    .await;
}
