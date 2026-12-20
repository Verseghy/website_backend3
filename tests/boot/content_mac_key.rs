//! Production refuses to start without a usable content MAC key (ADR 0013
//! §6, editor.md §8.1, ADR 0023 §11): every command fails before it connects
//! anywhere when `CONTENT_MAC_KEY` is unset, empty, not base64 or shorter
//! than 32 bytes, with a message that names the key and never shows its
//! value. The optional previous key of a rotation, `CONTENT_MAC_PREVIOUS_KEY`,
//! is refused in the same way when it is set and unusable, or when it is the
//! current key. Production refuses the public throwaway key of the local
//! configuration files as either key (ADR 0034 §3).
//!
//! The variables are read by `config/production.yaml` through `get_env`, so
//! these tests run the built `backend3-cli` with an explicit environment
//! (tests/support `run_cli`) instead of changing their own, as the TOTP
//! key's tests do (`totp_encryption_key.rs`). The database points at a
//! [`ConnectionProbe`]; the positive controls show that valid keys get as
//! far as connecting. Every valid key here is made when the test runs
//! ([`cli_content_mac_key`], [`cli_totp_key`], [`cli_jwt_secret`]), because
//! production refuses a committed key (ADR 0034 §3).

use std::time::Duration;

use backend3::domain::rich_text::integrity::{MIN_KEY_LEN, MacKey, PUBLISHED_LOCAL_KEY};
use base64::{Engine as _, engine::general_purpose::STANDARD};

use crate::support::{
    CLI_MEDIA_PUBLIC_BASE_URL, CLI_PUBLIC_SITE_URL, CliRun, ConnectionProbe, cli_content_mac_key,
    cli_jwt_secret, cli_totp_key, run_cli,
};

const TIMEOUT: Duration = Duration::from_secs(60);

/// Runs `db status` in production with `key` as `CONTENT_MAC_KEY` and
/// `previous_key` as `CONTENT_MAC_PREVIOUS_KEY` (each unset for `None`), and
/// every other variable that config/production.yaml requires, and returns
/// the run with whether the database probe saw a connection.
///
/// - `key`: the current key, or `None` to leave the variable unset.
/// - `previous_key`: the previous key, or `None` to leave the variable
///   unset, which the file reads as no previous key.
fn db_status_with(key: Option<&str>, previous_key: Option<&str>) -> (CliRun, bool) {
    let probe = ConnectionProbe::bind("127.0.0.1");
    let url = format!(
        "postgres://loco:loco@127.0.0.1:{}/backend3_test",
        probe.port()
    );
    let jwt_secret = cli_jwt_secret();
    let totp_key = cli_totp_key();
    let mut env = vec![
        ("LOCO_ENV", "production"),
        ("DATABASE_URL", url.as_str()),
        ("HOST", "http://localhost"),
        ("MEDIA_PUBLIC_BASE_URL", CLI_MEDIA_PUBLIC_BASE_URL),
        ("PUBLIC_SITE_URL", CLI_PUBLIC_SITE_URL),
        // The other keys that config/production.yaml requires, made now, so
        // that only the content MAC keys decide the outcome.
        ("JWT_SECRET", jwt_secret.as_str()),
        ("TOTP_ENCRYPTION_KEY", totp_key.as_str()),
        // The probe never answers the PostgreSQL handshake; give up fast.
        ("DB_CONNECT_TIMEOUT", "300"),
    ];
    if let Some(key) = key {
        env.push(("CONTENT_MAC_KEY", key));
    }
    if let Some(previous_key) = previous_key {
        env.push(("CONTENT_MAC_PREVIOUS_KEY", previous_key));
    }
    let run = run_cli(&env, &["db", "status"], TIMEOUT);
    let connected = probe.was_connected();
    (run, connected)
}

/// Asserts that `run` failed before it connected, naming `path` and `start`
/// in its error, and that it never printed a line of `value`.
fn assert_refused(run: &CliRun, connected: bool, path: &str, start: &str, value: &str) {
    assert!(!run.status.success(), "{value:?}: {}", run.stderr);
    let expected = format!("invalid configuration at `{path}`: {start}");
    assert!(
        run.stderr.contains(&expected),
        "{value:?}: expected {expected:?} in {}",
        run.stderr
    );
    for line in value.lines().filter(|line| !line.is_empty()) {
        assert!(
            !run.stderr.contains(line),
            "the value is never printed: {}",
            run.stderr
        );
    }
    assert!(!connected, "{value:?}: connected with an unusable key");
}

#[test]
fn an_unset_key_stops_production_before_connecting() {
    let (run, connected) = db_status_with(None, None);
    assert!(!run.status.success(), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("environment variable `CONTENT_MAC_KEY` not found"),
        "{}",
        run.stderr
    );
    assert!(!connected, "connected without a content MAC key");
}

/// Every unusable value, including the ones YAML treats specially inside
/// the double-quoted string of config/production.yaml (quotes, backslashes,
/// line breaks), reaches the typed check and gets its message, naming the
/// key and the variable.
#[test]
fn an_unusable_key_stops_production_and_names_the_key() {
    let short = STANDARD.encode([0x5a_u8; MIN_KEY_LEN - 1]);
    // The broken forms of a valid key start from one made now, so this file
    // holds no key that production would accept once repaired.
    let valid = cli_content_mac_key();
    let trailing_newline = format!("{valid}\n");
    let pasted = "Wrong-Secret-Pasted-Here-0123456789-0123456789";
    for (value, problem) in [
        ("", "is empty"),
        (pasted, "is not valid base64"),
        (
            short.as_str(),
            "decodes to 31 bytes; it must be base64 of at least 32",
        ),
        ("Pasted'Single'Quote", "is not valid base64"),
        ("Pasted\"Double\"Quote", "is not valid base64"),
        ("Pasted\\Back\\Slash\\", "is not valid base64"),
        (trailing_newline.as_str(), "is not valid base64"),
    ] {
        let (run, connected) = db_status_with(Some(value), None);
        assert_refused(
            &run,
            connected,
            "settings.content_integrity.key",
            &format!("the content MAC key (CONTENT_MAC_KEY in production) {problem}"),
            value,
        );
    }
}

/// A previous key is optional, but one that is set is checked like the
/// current key, and it may not be the current key: the ring would hold one
/// key twice (editor.md §8.3).
#[test]
fn an_unusable_previous_key_stops_production_and_names_it() {
    let key = cli_content_mac_key();
    let short = STANDARD.encode([0x5b_u8; MIN_KEY_LEN - 1]);
    for (value, problem) in [
        ("Pasted\"Previous\"Key", "is not valid base64"),
        (short.as_str(), "decodes to 31 bytes"),
        (key.as_str(), "has the id of settings.content_integrity.key"),
    ] {
        let (run, connected) = db_status_with(Some(&key), Some(value));
        assert_refused(
            &run,
            connected,
            "settings.content_integrity.previous_key",
            &format!(
                "the previous content MAC key (CONTENT_MAC_PREVIOUS_KEY in production) {problem}"
            ),
            value,
        );
    }
}

/// ADR 0034 §3: the key that config/development.yaml, config/test.yaml and
/// config/e2e.yaml publish is valid base64 of more than 32 bytes, so only
/// the published-key check stops it, as the current key or as the previous
/// one. The message names the key and the variable, says where the key
/// comes from, and does not repeat the value.
#[test]
fn the_published_local_key_stops_production_as_either_key() {
    let (run, connected) = db_status_with(Some(PUBLISHED_LOCAL_KEY), None);
    assert!(!run.status.success(), "{}", run.stderr);
    assert!(
        run.stderr.contains(
            "refusing to start: settings.content_integrity.key (CONTENT_MAC_KEY) is the public \
             throwaway key of config/development.yaml, config/test.yaml and config/e2e.yaml, \
             which production refuses; set CONTENT_MAC_KEY to the key from the secret store \
             (the backend-secrets key backend3-content-mac-key)"
        ),
        "{}",
        run.stderr
    );
    assert!(
        !run.stderr.contains(PUBLISHED_LOCAL_KEY),
        "the value is never printed: {}",
        run.stderr
    );
    assert!(!connected, "connected with the published key");

    let key = cli_content_mac_key();
    let (run, connected) = db_status_with(Some(&key), Some(PUBLISHED_LOCAL_KEY));
    assert!(!run.status.success(), "{}", run.stderr);
    assert!(
        run.stderr.contains(
            "refusing to start: settings.content_integrity.previous_key \
             (CONTENT_MAC_PREVIOUS_KEY) is the public throwaway key"
        ),
        "{}",
        run.stderr
    );
    assert!(!run.stderr.contains(PUBLISHED_LOCAL_KEY), "{}", run.stderr);
    assert!(!connected, "connected with the published previous key");
}

/// Positive controls: with a valid key made when the test runs, and with no
/// previous key, an empty one or a second key of its own, the same command
/// gets past the configuration and tries the database, so the refusals
/// above are the key check's doing.
#[test]
fn valid_keys_let_production_reach_the_database() {
    let key = cli_content_mac_key();
    let previous = cli_content_mac_key();
    for previous_key in [None, Some(""), Some(previous.as_str())] {
        let (run, connected) = db_status_with(Some(&key), previous_key);
        assert!(
            !run.status.success(),
            "the probe never answers, so the command fails"
        );
        assert!(
            !run.stderr.contains("content_integrity"),
            "{previous_key:?}: {}",
            run.stderr
        );
        assert!(
            connected,
            "{previous_key:?}: db status should have connected: {}",
            run.stderr
        );
    }
}

/// The key that the production tests use ([`cli_content_mac_key`]) is one
/// that production accepts and no committed file holds (ADR 0034 §3):
/// canonical base64 of at least 32 bytes, not the published key, and new on
/// every call, so it cannot be a fixed value copied into the tests, and two
/// calls give two keys of one ring.
#[test]
fn the_run_time_key_is_valid_unpublished_and_new_each_time() {
    let first = cli_content_mac_key();
    let decoded = STANDARD.decode(&first).expect("canonical base64");
    assert!(decoded.len() >= MIN_KEY_LEN, "{first}");
    let key = MacKey::from_base64(&first).expect("a valid content MAC key");
    assert!(!key.is_published_local_key());
    assert_ne!(first, PUBLISHED_LOCAL_KEY);
    let second = cli_content_mac_key();
    assert_ne!(first, second);
    let second = MacKey::from_base64(&second).expect("a valid content MAC key");
    assert_ne!(key.id(), second.id());
}
