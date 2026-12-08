//! Integration tests that a non-local database URI, and a non-local
//! `PGHOSTADDR` beside a local URI, fail before connecting in the test (and
//! development, e2e) environment (ADR 0024 §4, layer 3, and ADR 0051).
//!
//! The probe listens on 127.0.0.2: a loopback address, so the test needs no
//! network, but not one of the addresses the guard accepts as local.

use std::time::Duration;

use crate::support::{
    CLI_MEDIA_PUBLIC_BASE_URL, CLI_PUBLIC_SITE_URL, ConnectionProbe, cli_jwt_secret, cli_totp_key,
    run_cli,
};

const TIMEOUT: Duration = Duration::from_secs(60);
const LOCAL: &str = "127.0.0.1";
const NON_LOCAL: &str = "127.0.0.2";

#[test]
fn local_only_environments_refuse_a_non_local_database_before_connecting() {
    for environment in ["test", "development", "e2e"] {
        let probe = ConnectionProbe::bind(NON_LOCAL);
        let url = format!(
            "postgres://loco:loco@{NON_LOCAL}:{}/backend3_test",
            probe.port()
        );

        let run = run_cli(
            &[("LOCO_ENV", environment), ("DATABASE_URL", &url)],
            &["start"],
            TIMEOUT,
        );

        assert_eq!(run.status.code(), Some(1), "{environment}: {}", run.stderr);
        assert!(
            run.stderr.contains(&format!(
                "Refusing to start: LOCO_ENV={environment}, but the database host in \
                 database.uri is '{NON_LOCAL}'."
            )),
            "{environment}: {}",
            run.stderr
        );
        assert!(
            !run.stderr.contains(":loco@"),
            "the URI is never printed: {}",
            run.stderr
        );
        assert!(
            !probe.was_connected(),
            "{environment}: connected to {NON_LOCAL}"
        );
    }
}

/// Positive control: the same address is reachable, so the absence of a
/// connection above is the guard's doing. Production has no host
/// restriction, so `db status` there does connect.
#[test]
fn the_probe_address_is_reachable_when_no_guard_applies() {
    let probe = ConnectionProbe::bind(NON_LOCAL);
    let url = format!(
        "postgres://loco:loco@{NON_LOCAL}:{}/backend3_test",
        probe.port()
    );
    // config/production.yaml requires both keys and the media base URL.
    // Production refuses a committed key, so both keys are made when the
    // test runs (ADR 0034 §3).
    let jwt_secret = cli_jwt_secret();
    let totp_key = cli_totp_key();

    let run = run_cli(
        &[
            ("LOCO_ENV", "production"),
            ("DATABASE_URL", &url),
            ("HOST", "http://localhost"),
            ("MEDIA_PUBLIC_BASE_URL", CLI_MEDIA_PUBLIC_BASE_URL),
            ("PUBLIC_SITE_URL", CLI_PUBLIC_SITE_URL),
            ("JWT_SECRET", &jwt_secret),
            ("TOTP_ENCRYPTION_KEY", &totp_key),
            ("DB_CONNECT_TIMEOUT", "300"),
        ],
        &["db", "status"],
        TIMEOUT,
    );

    assert!(!run.status.success());
    assert!(
        probe.was_connected(),
        "expected a connection: {}",
        run.stderr
    );
}

/// `App::load_config` reads `PGHOSTADDR` itself: the URI names only the local
/// probe here, and the variable names the other one.
#[test]
fn local_only_environments_refuse_a_non_local_pghostaddr_before_connecting() {
    for environment in ["test", "development", "e2e"] {
        let (local, non_local) = ConnectionProbe::bind_pair(LOCAL, NON_LOCAL);
        let url = format!(
            "postgres://loco:loco@{LOCAL}:{}/backend3_test",
            local.port()
        );

        let run = run_cli(
            &[
                ("LOCO_ENV", environment),
                ("DATABASE_URL", &url),
                ("PGHOSTADDR", NON_LOCAL),
            ],
            &["start"],
            TIMEOUT,
        );

        assert_eq!(run.status.code(), Some(1), "{environment}: {}", run.stderr);
        assert!(
            run.stderr.contains(&format!(
                "Refusing to start: LOCO_ENV={environment}, but the environment variable \
                 PGHOSTADDR is '{NON_LOCAL}'"
            )),
            "{environment}: {}",
            run.stderr
        );
        assert!(
            !run.stderr.contains(":loco@"),
            "the URI is never printed: {}",
            run.stderr
        );
        assert!(
            !non_local.was_connected(),
            "{environment}: connected to {NON_LOCAL}"
        );
        assert!(
            !local.was_connected(),
            "{environment}: connected to {LOCAL}"
        );
    }
}

/// Positive control for `PGHOSTADDR`: with a local address in it, the same
/// command passes the guard and connects to the local probe, which both
/// sqlx 0.9.0 (by the URI) and 0.9.1 (by the variable) reach.
#[test]
fn a_local_pghostaddr_passes_the_guard() {
    let (local, non_local) = ConnectionProbe::bind_pair(LOCAL, NON_LOCAL);
    let url = format!(
        "postgres://loco:loco@{LOCAL}:{}/backend3_test",
        local.port()
    );

    let run = run_cli(
        &[
            ("LOCO_ENV", "test"),
            ("DATABASE_URL", &url),
            ("PGHOSTADDR", LOCAL),
            ("DB_CONNECT_TIMEOUT", "300"),
        ],
        &["db", "status"],
        TIMEOUT,
    );

    assert!(!run.status.success());
    assert!(
        local.was_connected(),
        "expected a connection: {}",
        run.stderr
    );
    assert!(!non_local.was_connected(), "connected to {NON_LOCAL}");
}
