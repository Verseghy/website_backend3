//! `settings.sitemap.allow_without_import` in the production environment,
//! which staging runs too (ADR 0136 §3): a configuration that sets it to
//! `true` stops every command before it connects anywhere, and
//! config/production.yaml as it is committed does not.
//!
//! The database is a [`ConnectionProbe`]; the keys are made when the test
//! runs (ADR 0034 §3).

use std::time::Duration;

use crate::support::{
    CLI_MEDIA_PUBLIC_BASE_URL, CLI_PUBLIC_SITE_URL, ConnectionProbe, ScratchDir,
    cli_content_mac_key, cli_jwt_secret, cli_totp_key, repository_root, run_cli,
};

/// How long one run may take on a loaded machine.
const TIMEOUT: Duration = Duration::from_secs(60);

/// The committed setting, as config/production.yaml writes it.
const COMMITTED: &str = "    allow_without_import: false\n";

#[test]
fn production_refuses_to_start_when_the_sitemap_need_not_wait_for_the_import() {
    let committed = std::fs::read_to_string(repository_root().join("config/production.yaml"))
        .expect("config/production.yaml");
    assert_eq!(committed.matches(COMMITTED).count(), 1);
    for (value, refused) in [("true", true), ("false", false)] {
        let folder = ScratchDir::new("production-sitemap");
        let changed = committed.replace(COMMITTED, &format!("    allow_without_import: {value}\n"));
        std::fs::write(folder.path().join("production.yaml"), changed).expect("write the copy");

        let probe = ConnectionProbe::bind("127.0.0.1");
        let url = format!(
            "postgres://loco:loco@127.0.0.1:{}/backend3_test",
            probe.port()
        );
        let (jwt_secret, totp_key) = (cli_jwt_secret(), cli_totp_key());
        let content_mac_key = cli_content_mac_key();
        let run = run_cli(
            &[
                ("LOCO_ENV", "production"),
                (
                    "LOCO_CONFIG_FOLDER",
                    folder.path().to_str().expect("a UTF-8 path"),
                ),
                ("DATABASE_URL", url.as_str()),
                ("HOST", "http://localhost"),
                ("MEDIA_PUBLIC_BASE_URL", CLI_MEDIA_PUBLIC_BASE_URL),
                ("PUBLIC_SITE_URL", CLI_PUBLIC_SITE_URL),
                ("JWT_SECRET", jwt_secret.as_str()),
                ("TOTP_ENCRYPTION_KEY", totp_key.as_str()),
                ("CONTENT_MAC_KEY", content_mac_key.as_str()),
                // The probe never answers the PostgreSQL handshake; give up
                // fast.
                ("DB_CONNECT_TIMEOUT", "300"),
            ],
            &["db", "status"],
            TIMEOUT,
        );
        // Neither run gets an answer from the probe, so both fail; what
        // differs is where they stopped.
        assert!(!run.status.success(), "{value}: {}", run.stderr);
        assert_eq!(probe.was_connected(), !refused, "{value}: {}", run.stderr);
        assert_eq!(
            run.stderr.contains(
                "refusing to start: settings.sitemap.allow_without_import is true in the \
                 environment `production`"
            ),
            refused,
            "{value}: {}",
            run.stderr
        );
    }
}
