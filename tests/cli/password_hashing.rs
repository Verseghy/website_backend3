//! `settings.password_hashing.permits` is checked before any command
//! connects: in production it comes from the `PASSWORD_HASHING_PERMITS`
//! variable, and a value that is neither `auto` nor a number from 1 to 16
//! stops the process with the key, the variable and what to set.

use std::time::Duration;

use crate::support::{
    CLI_MEDIA_PUBLIC_BASE_URL, CLI_PUBLIC_SITE_URL, ConnectionProbe, cli_content_mac_key,
    cli_jwt_secret, cli_totp_key, run_cli,
};

#[test]
fn bad_hashing_permits_are_refused_before_connecting() {
    // The runs without a problem are the positive controls: they reach the
    // probe.
    for (permits, problem) in [
        (Some("0"), Some("is 0; set `auto`")),
        (Some("17"), Some("is 17; set `auto`")),
        (Some("many"), Some("is \"many\", neither `auto` nor")),
        // Set but empty.
        (Some(""), Some("is null, neither `auto` nor")),
        (Some("2"), None),
        (Some("auto"), None),
        (None, None),
    ] {
        let probe = ConnectionProbe::bind("127.0.0.1");
        let url = format!(
            "postgres://loco:loco@127.0.0.1:{}/backend3_test",
            probe.port()
        );
        // config/production.yaml also requires both keys and both public
        // addresses. Production refuses a committed key, so both keys are
        // made when the test runs (ADR 0034 §3).
        let jwt_secret = cli_jwt_secret();
        let totp_key = cli_totp_key();
        let content_mac_key = cli_content_mac_key();
        let mut env = vec![
            ("LOCO_ENV", "production"),
            ("DATABASE_URL", url.as_str()),
            ("HOST", "http://localhost"),
            ("MEDIA_PUBLIC_BASE_URL", CLI_MEDIA_PUBLIC_BASE_URL),
            ("PUBLIC_SITE_URL", CLI_PUBLIC_SITE_URL),
            ("JWT_SECRET", jwt_secret.as_str()),
            ("TOTP_ENCRYPTION_KEY", totp_key.as_str()),
            ("CONTENT_MAC_KEY", content_mac_key.as_str()),
            // The probe never answers the PostgreSQL handshake.
            ("DB_CONNECT_TIMEOUT", "300"),
        ];
        if let Some(permits) = permits {
            env.push(("PASSWORD_HASHING_PERMITS", permits));
        }
        let run = run_cli(&env, &["db", "status"], Duration::from_secs(60));
        assert!(!run.status.success(), "{}", run.stderr);
        let refused = run.stderr.contains(
            "invalid configuration at `settings.password_hashing.permits`: the number of permits \
             (PASSWORD_HASHING_PERMITS in production) ",
        );
        assert_eq!(refused, problem.is_some(), "{permits:?}: {}", run.stderr);
        if let Some(problem) = problem {
            assert!(run.stderr.contains(problem), "{permits:?}: {}", run.stderr);
        }
        assert_eq!(probe.was_connected(), !refused, "{}", run.stderr);
    }
}
