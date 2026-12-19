//! `create_account` end to end through the built `backend3-cli` in the
//! production environment, which staging runs as too (parity AUTH-09;
//! `AGENTS.md`, "The pre-import invariant"; research: DECISIONS R9 (D10)).
//!
//! On a database whose activity log holds no `import` entry, the task
//! refuses, says why and how to go on, and writes nothing; so does a run
//! that gives `role` twice, which Loco's own map of the arguments would
//! hide. With `before_import:yes` it creates the account, and prints its
//! temporary password once, to stdout, outside every log line, which never
//! holds the address or the name either. The printed password then signs in
//! to the forced password change only. A later run without the argument is
//! refused again: the guard looks for the import, not for accounts.
//!
//! The child process connects to the test's own migrated database, which
//! the test's server shares. The keys of the production configuration are
//! made at run time (ADR 0034 §3). Every account is invented.

use std::time::Duration;

use axum::http::{StatusCode, header::COOKIE};
use backend3::models::users;
use sea_orm::{EntityTrait, PaginatorTrait};
use serde_json::{Value, json};

use crate::support::{
    CLI_MEDIA_PUBLIC_BASE_URL, CLI_PUBLIC_SITE_URL, CliRun, child_database_url,
    cli_content_mac_key, cli_jwt_secret, cli_totp_key, run_cli,
    session_refresh::{cookie_header, renewed_cookie},
    wait_for_children_to_disconnect, with_server,
};

/// How long one run may take on a loaded machine.
const TIMEOUT: Duration = Duration::from_secs(120);

/// The new account's address and name, which no output may show.
const EMAIL: &str = "elso-admin@example.test";
const NAME: &str = "Első Adminisztrátor";

/// Runs `task create_account` with `extra` after the three required
/// arguments, in production, against `database_url`.
fn run(database_url: &str, extra: &[&str]) -> CliRun {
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
        // Every log line the process can write, to show that none of them
        // holds the password, the address or the name.
        ("LOG_LEVEL", "trace"),
    ];
    let email = format!("email:{EMAIL}");
    let name = format!("name:{NAME}");
    let mut args = vec!["task", "create_account", &email, &name, "role:admin"];
    args.extend_from_slice(extra);
    run_cli(&env, &args, TIMEOUT)
}

/// Asserts that no output of `run` holds the address or the name.
fn assert_no_person(run: &CliRun) {
    for text in [&run.stdout, &run.stderr] {
        assert!(!text.contains(EMAIL), "{text}");
        assert!(!text.contains(NAME), "{text}");
    }
}

/// The password on the notice's own line of `stdout`, after checking that
/// it is there once, and in no log line, which production writes as JSON.
fn printed_password(stdout: &str) -> String {
    let password = stdout
        .lines()
        .find_map(|line| line.strip_prefix("    "))
        .unwrap_or_else(|| panic!("no password line: {stdout}"))
        .to_owned();
    assert_eq!(stdout.matches(&password).count(), 1, "{stdout}");
    let logged: Vec<&str> = stdout
        .lines()
        .filter(|line| serde_json::from_str::<Value>(line).is_ok())
        .collect();
    assert!(!logged.is_empty(), "the run logs as JSON: {stdout}");
    assert!(
        logged.iter().all(|line| !line.contains(&password)),
        "{logged:?}"
    );
    password
}

#[tokio::test]
async fn production_refuses_before_the_import_and_creates_with_before_import() {
    with_server(|server, ctx| async move {
        let database_url = child_database_url(&ctx);
        let count = || async { users::Entity::find().count(&ctx.db).await.expect("count") };

        let refused = run(&database_url, &[]);
        wait_for_children_to_disconnect(&ctx).await;
        assert!(!refused.status.success(), "{}", refused.stdout);
        assert!(
            refused.stderr.contains(
                "Refusing to create an account in the `production` environment: the cut-over \
                 import has not run here"
            ),
            "{}",
            refused.stderr
        );
        assert!(
            refused.stderr.contains("before_import:yes"),
            "{}",
            refused.stderr
        );
        assert_no_person(&refused);
        assert_eq!(count().await, 0);

        // Loco's CLI keeps only the last `role` in its map (here `writer`,
        // after the `admin` of `run`); the task sees both tokens and refuses,
        // even where the guard would let it through.
        let repeated = run(&database_url, &["before_import:yes", "role:writer"]);
        wait_for_children_to_disconnect(&ctx).await;
        assert!(!repeated.status.success(), "{}", repeated.stdout);
        assert!(
            repeated
                .stderr
                .contains("create_account got the argument `role` more than once"),
            "{}",
            repeated.stderr
        );
        assert_no_person(&repeated);
        assert_eq!(count().await, 0);

        let created = run(&database_url, &["before_import:yes"]);
        wait_for_children_to_disconnect(&ctx).await;
        assert!(
            created.status.success(),
            "{}\n{}",
            created.stderr,
            created.stdout
        );
        assert_no_person(&created);
        let password = printed_password(&created.stdout);
        assert!(!created.stderr.contains(&password), "{}", created.stderr);
        assert_eq!(count().await, 1);

        // It opens the forced password change, and nothing else.
        let browser = server
            .post("/api/admin/auth/login")
            .add_header("x-forwarded-for", "203.0.113.31")
            .json(&json!({ "email": EMAIL, "password": password }))
            .await;
        assert_eq!(browser.status_code(), StatusCode::OK, "{}", browser.text());
        assert_eq!(browser.text(), r#"{"step":"change_password"}"#);
        let session = renewed_cookie(&browser).expect("a session cookie").token;
        let me = server
            .get("/api/admin/auth/me")
            .add_header(COOKIE, cookie_header(&session))
            .await
            .json::<Value>();
        assert_eq!(me["scope"], json!("password_change"));

        // The guard asks for the import, not for accounts.
        let again = run(&database_url, &[]);
        wait_for_children_to_disconnect(&ctx).await;
        assert!(!again.status.success(), "{}", again.stdout);
        assert!(
            again.stderr.contains("Refusing to create an account"),
            "{}",
            again.stderr
        );
        assert_eq!(count().await, 1);
    })
    .await;
}
