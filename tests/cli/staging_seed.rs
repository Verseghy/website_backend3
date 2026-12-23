//! `staging_seed` end to end through the built `backend3-cli` in the
//! production environment, whose configuration staging runs too (ADR 0113
//! §2). The task writes made-up content, so these tests hold that the binary
//! refuses it wherever a guard is closed, in the configuration that
//! production really has:
//!
//! - as production is deployed, without `STAGING_SEED_ENABLED`, whatever the
//!   operator types;
//! - with the switch wrongly on, while an address is still production's: each
//!   of the three variables that name one, alone;
//! - with a switch that is no boolean, which stops every command;
//! - as staging is deployed, for a run that names another host, and for a
//!   database that holds a row.
//!
//! No run here gets past the guards: `config/production.yaml` fixes the media
//! root to the volume's path, which no test may write to. So the last case
//! shows that staging's configuration opens the first three guards, and
//! `tests/tasks/staging_seed.rs` runs the task to its end.
//!
//! The child process connects to the test's own migrated database. The keys
//! of the production configuration are made at run time (ADR 0034 §3), and
//! the staging's names are invented (RFC 2606).

use std::time::Duration;

use backend3::{domain::staging_seed::guarded_tables, models::labels};
use loco_rs::app::AppContext;
use sea_orm::{ConnectionTrait, DbBackend, EntityTrait, PaginatorTrait, Statement};
use serde_json::Value;

use crate::support::{
    CLI_MEDIA_PUBLIC_BASE_URL, CLI_PUBLIC_SITE_URL, CliRun, child_database_url,
    cli_content_mac_key, cli_jwt_secret, cli_totp_key, run_cli, wait_for_children_to_disconnect,
    with_app,
};

/// How long one run may take on a loaded machine.
const TIMEOUT: Duration = Duration::from_secs(120);

/// Production's `HOST` (config/production.yaml, ADR 0014).
const PRODUCTION_HOST: &str = "https://backend3.microshift.verseghy-gimnazium.net";

/// An invented staging's `HOST`, and the argument that confirms it.
const STAGING_HOST: &str = "https://backend3.staging.example";
const STAGING_CONFIRM: &str = "confirm:backend3.staging.example";

/// The addresses of a deployment, in the order `HOST`, `PUBLIC_SITE_URL`,
/// `MEDIA_PUBLIC_BASE_URL`.
type Deployment<'a> = [&'a str; 3];

/// Production as it is deployed.
const PRODUCTION: Deployment<'static> = [
    PRODUCTION_HOST,
    CLI_PUBLIC_SITE_URL,
    CLI_MEDIA_PUBLIC_BASE_URL,
];

/// The invented staging as its manifests would deploy it.
const STAGING: Deployment<'static> = [
    STAGING_HOST,
    "https://www.staging.example",
    "https://media.staging.example/storage",
];

/// Runs `task staging_seed` with `arguments` in the production environment of
/// `deployment`, against `database_url`.
///
/// - `switch`: `STAGING_SEED_ENABLED`, `None` when the manifests leave it out.
fn run(
    database_url: &str,
    deployment: Deployment<'_>,
    switch: Option<&str>,
    arguments: &[&str],
) -> CliRun {
    let [host, site, media] = deployment;
    let jwt_secret = cli_jwt_secret();
    let totp_key = cli_totp_key();
    let content_mac_key = cli_content_mac_key();
    let mut env = vec![
        ("LOCO_ENV", "production"),
        ("DATABASE_URL", database_url),
        ("HOST", host),
        ("PUBLIC_SITE_URL", site),
        ("MEDIA_PUBLIC_BASE_URL", media),
        ("JWT_SECRET", jwt_secret.as_str()),
        ("TOTP_ENCRYPTION_KEY", totp_key.as_str()),
        ("CONTENT_MAC_KEY", content_mac_key.as_str()),
        // The child really connects to the test database; a loaded machine
        // can exceed the 5000 ms default of the pool's acquire timeout.
        ("DB_CONNECT_TIMEOUT", "30000"),
    ];
    env.extend(switch.map(|value| ("STAGING_SEED_ENABLED", value)));
    let mut args = vec!["task", "staging_seed"];
    args.extend_from_slice(arguments);
    run_cli(&env, &args, TIMEOUT)
}

/// Asserts that `run` failed with every one of `words` in its stderr and
/// announced nothing: every line of its stdout is a JSON log line.
fn assert_refused(run: &CliRun, words: &[&str], context: &str) {
    assert!(!run.status.success(), "{context}: {}", run.stdout);
    for word in words {
        assert!(
            run.stderr.contains(word),
            "{context}: {word:?} in {}",
            run.stderr
        );
    }
    for line in run.stdout.lines().filter(|line| !line.trim().is_empty()) {
        assert!(
            serde_json::from_str::<Value>(line).is_ok(),
            "{context}: a line that is no log line: {line}"
        );
    }
}

/// Asserts that every guarded table of the test's database is empty.
async fn assert_empty(ctx: &AppContext, context: &str) {
    for table in guarded_tables() {
        let sql = format!("SELECT EXISTS (SELECT 1 FROM \"{table}\")");
        let filled: bool = ctx
            .db
            .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
            .await
            .expect("read the table")
            .expect("one row")
            .try_get_by_index(0)
            .expect("a boolean");
        assert!(!filled, "{context}: {table} holds a row");
    }
}

#[tokio::test]
async fn production_refuses_with_and_without_the_switch() {
    with_app(|_router, ctx| async move {
        let database_url = child_database_url(&ctx);
        let production_confirm = "confirm:backend3.microshift.verseghy-gimnazium.net";

        // The form of the arguments comes before the guards (ADR 0113 §2),
        // so a run without `confirm` is refused for that, with and without
        // the switch.
        for switch in [None, Some("true")] {
            let refused = run(&database_url, PRODUCTION, switch, &[]);
            wait_for_children_to_disconnect(&ctx).await;
            assert_refused(
                &refused,
                &["needs the argument `confirm`", "Nothing was written."],
                "production without an argument",
            );
        }

        // As deployed: no switch, whatever the operator confirms.
        for arguments in [&[production_confirm][..], &[STAGING_CONFIRM][..]] {
            let refused = run(&database_url, PRODUCTION, None, arguments);
            wait_for_children_to_disconnect(&ctx).await;
            assert_refused(
                &refused,
                &[
                    "Refusing to run staging_seed: settings.staging_seed.enabled is off",
                    "Nothing was written.",
                ],
                "production as deployed",
            );
        }

        // The switch wrongly on: production's addresses refuse by
        // themselves, and so does each of them beside a staging's.
        let [host, site, media] = PRODUCTION;
        let [staging_host, staging_site, staging_media] = STAGING;
        for (deployment, key, confirm) in [
            (PRODUCTION, "`server.host` (HOST", production_confirm),
            (
                [host, staging_site, staging_media],
                "`server.host` (HOST",
                production_confirm,
            ),
            (
                [staging_host, site, staging_media],
                "`settings.public_site_url` (PUBLIC_SITE_URL",
                STAGING_CONFIRM,
            ),
            (
                [staging_host, staging_site, media],
                "`settings.media.public_base_url` (MEDIA_PUBLIC_BASE_URL",
                STAGING_CONFIRM,
            ),
        ] {
            let refused = run(&database_url, deployment, Some("true"), &[confirm]);
            wait_for_children_to_disconnect(&ctx).await;
            assert_refused(
                &refused,
                &[
                    key,
                    "is one of production's public names",
                    "This task never runs on production",
                    "Nothing was written.",
                ],
                key,
            );
        }
        assert_empty(&ctx, "production").await;
    })
    .await;
}

#[tokio::test]
async fn staging_refuses_an_unconfirmed_run_a_bad_switch_and_a_database_in_use() {
    with_app(|_router, ctx| async move {
        let database_url = child_database_url(&ctx);
        let on = Some("true");
        for (switch, arguments, words) in [
            (
                None,
                &[STAGING_CONFIRM][..],
                &["is off", "STAGING_SEED_ENABLED=true"][..],
            ),
            (Some("false"), &[STAGING_CONFIRM][..], &["is off"][..]),
            (
                Some("yes"),
                &[STAGING_CONFIRM][..],
                &["invalid configuration at `settings.staging_seed.enabled`"][..],
            ),
            (on, &[][..], &["needs the argument `confirm`"][..]),
            (on, &["confirm:yes"][..], &["does not name the host"][..]),
            // Loco's map would keep the second one alone.
            (
                on,
                &["confirm:other.example", STAGING_CONFIRM][..],
                &["got the argument `confirm` more than once"][..],
            ),
            (
                on,
                &[STAGING_CONFIRM, "force:yes"][..],
                &["does not take the argument `force`"][..],
            ),
        ] {
            let refused = run(&database_url, STAGING, switch, arguments);
            wait_for_children_to_disconnect(&ctx).await;
            assert_refused(&refused, words, &format!("{switch:?} {arguments:?}"));
            // The refusal must not hand the operator the answer.
            assert!(
                !refused.stderr.contains("backend3.staging.example"),
                "{}",
                refused.stderr
            );
        }
        assert_empty(&ctx, "staging").await;

        // Everything as on staging, and one row: the switch, the addresses
        // and the confirmation let the run through to the database.
        ctx.db
            .execute_unprepared("INSERT INTO labels (name, color) VALUES ('Próba', '#000000')")
            .await
            .expect("insert a label");
        let refused = run(&database_url, STAGING, on, &[STAGING_CONFIRM]);
        wait_for_children_to_disconnect(&ctx).await;
        assert_refused(
            &refused,
            &[
                "the table `labels` already holds a row",
                "Nothing was written.",
            ],
            "a database in use",
        );
        assert_eq!(
            labels::Entity::find().count(&ctx.db).await.expect("count"),
            1
        );
    })
    .await;
}
