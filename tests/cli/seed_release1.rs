//! `seed_release1` through the built `backend3-cli` in the production
//! environment, where the cut-over runs it (ADR 0142; cutover.md §6, phase 4).
//! The binary refuses a wrong argument, and a run before the import, with
//! production's configuration as it is: before it looks at the seed files, at
//! the report directory or at the media root, which `config/production.yaml`
//! fixes to the volume's path and no test may write to.
//! `tests/tasks/seed_release1.rs` runs the task to its end.
//!
//! The child process connects to the test's own migrated database. The keys of
//! the production configuration are made at run time (ADR 0034 §3).

use std::time::Duration;

use backend3::{
    domain::release1_seed::{NOTICES, SEEDED_TABLES},
    models::activity_log::count_about,
};

use crate::support::{
    CLI_MEDIA_PUBLIC_BASE_URL, CLI_PUBLIC_SITE_URL, CliRun, child_database_url,
    cli_content_mac_key, cli_jwt_secret, cli_totp_key, run_cli, wait_for_children_to_disconnect,
    with_app,
};

/// How long one run may take on a loaded machine.
const TIMEOUT: Duration = Duration::from_secs(120);

/// Runs `task seed_release1` with `arguments` in production, against
/// `database_url`.
fn run(database_url: &str, arguments: &[&str]) -> CliRun {
    let jwt_secret = cli_jwt_secret();
    let totp_key = cli_totp_key();
    let content_mac_key = cli_content_mac_key();
    let env = [
        ("LOCO_ENV", "production"),
        ("DATABASE_URL", database_url),
        ("HOST", "https://backend3.example.test"),
        ("PUBLIC_SITE_URL", CLI_PUBLIC_SITE_URL),
        ("MEDIA_PUBLIC_BASE_URL", CLI_MEDIA_PUBLIC_BASE_URL),
        ("JWT_SECRET", jwt_secret.as_str()),
        ("TOTP_ENCRYPTION_KEY", totp_key.as_str()),
        ("CONTENT_MAC_KEY", content_mac_key.as_str()),
        // A loaded machine can exceed the pool's default acquire timeout.
        ("DB_CONNECT_TIMEOUT", "30000"),
    ];
    let mut args = vec!["task", "seed_release1"];
    args.extend_from_slice(arguments);
    run_cli(&env, &args, TIMEOUT)
}

#[tokio::test]
async fn production_refuses_a_wrong_argument_and_a_run_before_the_import() {
    with_app(|_router, ctx| async move {
        let database_url = child_database_url(&ctx);
        for (arguments, words) in [
            (&[][..], "needs a directory in the argument `report`"),
            (
                &["report:/reports/seed", "storage_root:/data"][..],
                "does not take the argument `storage_root`",
            ),
            (
                &["report:/reports/seed"][..],
                "the legacy import has not run on this database",
            ),
        ] {
            let refused = run(&database_url, arguments);
            wait_for_children_to_disconnect(&ctx).await;
            assert!(!refused.status.success(), "{arguments:?}");
            for word in [words, "Nothing was written."] {
                let stderr = &refused.stderr;
                assert!(stderr.contains(word), "{arguments:?}: {word:?} in {stderr}");
            }
        }
        for table in SEEDED_TABLES.into_iter().chain([NOTICES]) {
            assert_eq!(count_about(&ctx.db, table).await.expect("count"), 0);
        }
    })
    .await;
}
