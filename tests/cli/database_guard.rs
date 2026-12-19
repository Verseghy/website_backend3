//! Integration tests that a non-local database URI, and a non-local
//! `PGHOSTADDR` beside a local URI, fail before connecting in the test (and
//! development, e2e) environment (ADR 0024 §4, layer 3, and ADR 0051).
//!
//! The probe listens on 127.0.0.2: a loopback address, so the test needs no
//! network, but not one of the addresses the guard accepts as local.

use std::time::Duration;

use crate::support::{
    CLI_MEDIA_PUBLIC_BASE_URL, CLI_PUBLIC_SITE_URL, CliRun, ConnectionProbe, cli_content_mac_key,
    cli_jwt_secret, cli_totp_key, run_cli,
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

/// Runs `db status` in production, which has no host restriction, so the
/// driver alone decides where to connect.
///
/// - `url`: the database URL.
/// - `hostaddr`: the value of `PGHOSTADDR`, or `None` to leave it unset.
fn production_db_status(url: &str, hostaddr: Option<&str>) -> CliRun {
    // config/production.yaml requires both keys and the media base URL.
    // Production refuses a committed key, so both keys are made when the
    // test runs (ADR 0034 §3).
    let jwt_secret = cli_jwt_secret();
    let totp_key = cli_totp_key();
    let content_mac_key = cli_content_mac_key();
    let mut env = vec![
        ("LOCO_ENV", "production"),
        ("DATABASE_URL", url),
        ("HOST", "http://localhost"),
        ("MEDIA_PUBLIC_BASE_URL", CLI_MEDIA_PUBLIC_BASE_URL),
        ("PUBLIC_SITE_URL", CLI_PUBLIC_SITE_URL),
        ("JWT_SECRET", &jwt_secret),
        ("TOTP_ENCRYPTION_KEY", &totp_key),
        ("CONTENT_MAC_KEY", &content_mac_key),
        ("DB_CONNECT_TIMEOUT", "300"),
    ];
    env.extend(hostaddr.map(|address| ("PGHOSTADDR", address)));
    run_cli(&env, &["db", "status"], TIMEOUT)
}

/// Positive control: the same address is reachable, so the absence of a
/// connection above is the guard's doing.
#[test]
fn the_probe_address_is_reachable_when_no_guard_applies() {
    let probe = ConnectionProbe::bind(NON_LOCAL);
    let url = format!(
        "postgres://loco:loco@{NON_LOCAL}:{}/backend3_test",
        probe.port()
    );

    let run = production_db_status(&url, None);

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
/// command passes the guard and connects to the local probe.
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

/// What the driver does with `PGHOSTADDR` where no guard applies, and so why
/// the guard counts the variable beside every URI (ADR 0051): it goes before
/// the URI's host, and only a Unix socket or the URI's own `hostaddr` goes
/// before it. `domain::database_target` describes this order. The guard does
/// not rely on it, so a driver update that fails this test has changed the
/// description, not the guard.
#[test]
fn the_driver_connects_to_pghostaddr_before_the_host_of_the_uri() {
    for (authority, query, reaches_local, reaches_non_local) in [
        (LOCAL, "", false, true),
        ("localhost", "", false, true),
        (LOCAL, "?hostaddr=127.0.0.1", true, false),
        // A socket directory that does not exist: nothing is reached, and the
        // error below shows that the driver tried the socket.
        ("%2Fnonexistent", "", false, false),
    ] {
        let (local, non_local) = ConnectionProbe::bind_pair(LOCAL, NON_LOCAL);
        let url = format!(
            "postgres://loco:loco@{authority}:{}/backend3_test{query}",
            local.port()
        );

        let run = production_db_status(&url, Some(NON_LOCAL));

        assert!(!run.status.success(), "{authority}{query}");
        assert_eq!(
            (local.was_connected(), non_local.was_connected()),
            (reaches_local, reaches_non_local),
            "(local, non-local) for {authority}{query}: {}",
            run.stderr
        );
        if !reaches_local && !reaches_non_local {
            assert!(
                run.stderr
                    .contains("error communicating with database: No such file or directory"),
                "{authority}{query}: {}",
                run.stderr
            );
        }
    }
}
