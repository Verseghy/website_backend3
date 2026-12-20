//! Production takes the public website's address from `PUBLIC_SITE_URL`,
//! which has no default (ADR 0015 §5, "Copy URL"): every command stops
//! before it connects anywhere when the variable is unset, and when its value
//! is not an absolute http(s) URL in canonical form without a trailing slash,
//! with a message that names the variable or the key and says what to write.
//!
//! Like `tests/cli/media_public_base_url.rs`, these tests run the built
//! `backend3-cli` against a [`ConnectionProbe`], and a positive control shows
//! that the production value gets as far as connecting.

use std::time::Duration;

use crate::support::{
    CLI_MEDIA_PUBLIC_BASE_URL, CLI_PUBLIC_SITE_URL, CliRun, ConnectionProbe, cli_content_mac_key,
    cli_jwt_secret, cli_totp_key, run_cli,
};

const TIMEOUT: Duration = Duration::from_secs(60);

/// Runs `db status` in production with every other variable that
/// config/production.yaml requires and `PUBLIC_SITE_URL` set to `site_url`
/// (unset for `None`), and returns the run with whether the database probe
/// saw a connection.
fn db_status_with(site_url: Option<&str>) -> (CliRun, bool) {
    let probe = ConnectionProbe::bind("127.0.0.1");
    let url = format!(
        "postgres://loco:loco@127.0.0.1:{}/backend3_test",
        probe.port()
    );
    // Production refuses a committed key, so both keys are made now
    // (ADR 0034 §3).
    let jwt_secret = cli_jwt_secret();
    let totp_key = cli_totp_key();
    let content_mac_key = cli_content_mac_key();
    let mut env = vec![
        ("LOCO_ENV", "production"),
        ("DATABASE_URL", url.as_str()),
        ("HOST", "http://localhost"),
        ("MEDIA_PUBLIC_BASE_URL", CLI_MEDIA_PUBLIC_BASE_URL),
        ("JWT_SECRET", jwt_secret.as_str()),
        ("TOTP_ENCRYPTION_KEY", totp_key.as_str()),
        ("CONTENT_MAC_KEY", content_mac_key.as_str()),
        // The probe never answers the PostgreSQL handshake; give up fast.
        ("DB_CONNECT_TIMEOUT", "300"),
    ];
    if let Some(site_url) = site_url {
        env.push(("PUBLIC_SITE_URL", site_url));
    }
    let run = run_cli(&env, &["db", "status"], TIMEOUT);
    let connected = probe.was_connected();
    (run, connected)
}

#[test]
fn an_unset_site_url_stops_production_before_connecting() {
    let (run, connected) = db_status_with(None);
    assert!(!run.status.success(), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("environment variable `PUBLIC_SITE_URL` not found"),
        "{}",
        run.stderr
    );
    assert!(!connected, "connected without a public site address");
}

#[test]
fn an_unusable_site_url_stops_production_and_names_the_key() {
    for (value, fix) in [
        ("", "is empty"),
        ("verseghy-gimnazium.net", "is not an absolute URL"),
        ("https://verseghy-gimnazium.net/", "remove the trailing `/`"),
        // Quotes and backslashes reach the typed check through the escaping
        // filters of config/production.yaml.
        (
            "https://example.org/\"a\\",
            "write it as https://example.org/%22a",
        ),
    ] {
        let (run, connected) = db_status_with(Some(value));
        assert!(!run.status.success(), "{value}: {}", run.stderr);
        assert!(
            run.stderr
                .contains("invalid configuration at `settings.public_site_url`"),
            "{value}: {}",
            run.stderr
        );
        assert!(
            run.stderr.contains("PUBLIC_SITE_URL in production"),
            "{value}: {}",
            run.stderr
        );
        assert!(run.stderr.contains(fix), "{value}: {}", run.stderr);
        assert!(!connected, "{value}: connected with an unusable address");
    }
}

#[test]
fn the_production_site_url_gets_as_far_as_connecting() {
    let (run, connected) = db_status_with(Some(CLI_PUBLIC_SITE_URL));
    assert!(
        !run.status.success(),
        "the probe never completes a handshake"
    );
    assert!(
        !run.stderr.contains("settings.public_site_url"),
        "{}",
        run.stderr
    );
    assert!(connected, "{}", run.stderr);
}
