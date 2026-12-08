//! The database-target guard on a loaded configuration: every connection of
//! the configuration is checked, with the flags that act on it
//! (ADR 0024 §4, layer 3). `tests/cli/database_guard.rs` checks the same
//! guard end to end through the binary.

use backend3::app::enforce_database_guard;
use loco_rs::{
    config::{Config, QueueConfig},
    environment::Environment,
};

fn test_config() -> Config {
    Environment::Test.load().expect("config/test.yaml")
}

#[test]
fn a_non_local_database_uri_is_refused_in_test() {
    let mut config = test_config();
    config.database.uri = "postgres://loco:secret@db.example.org:5432/backend3_test".to_owned();
    let message = enforce_database_guard(&Environment::Test, &config, None)
        .expect_err("refused")
        .to_string();
    assert!(
        message.starts_with(
            "Refusing to start: LOCO_ENV=test, but the database host in database.uri is \
             'db.example.org'."
        ),
        "{message}"
    );
    assert!(
        !message.contains("secret"),
        "the password never appears: {message}"
    );
}

#[test]
fn a_non_local_queue_uri_is_refused_in_development() {
    let mut config = Environment::Development
        .load()
        .expect("config/development.yaml");
    match config.queue.as_mut() {
        Some(QueueConfig::Postgres(queue)) => {
            queue.uri = "postgres://queue.example.org/x".to_owned();
        }
        other => panic!("development queue must be Postgres, got {other:?}"),
    }
    let message = enforce_database_guard(&Environment::Development, &config, None)
        .expect_err("refused")
        .to_string();
    assert!(
        message.contains("queue.uri is 'queue.example.org'"),
        "{message}"
    );
}

#[test]
fn destructive_flags_are_refused_in_production() {
    let mut config = test_config();
    config.database.uri = "postgres://website_backend3@postgres:5432/verseghy".to_owned();
    config.database.dangerously_recreate = true;
    let message = enforce_database_guard(&Environment::Production, &config, None)
        .expect_err("refused")
        .to_string();
    assert!(
        message.contains("database.dangerously_recreate is true"),
        "{message}"
    );

    config.database.dangerously_recreate = false;
    enforce_database_guard(&Environment::Production, &config, None).expect("no flags, remote host");
}

#[test]
fn destructive_flags_on_a_local_test_database_are_allowed() {
    let mut config = test_config();
    config.database.uri = "postgres://loco:loco@localhost:5432/backend3_test".to_owned();
    config.database.dangerously_truncate = true;
    enforce_database_guard(&Environment::Test, &config, None).expect("local is fine");
}

/// `PGHOSTADDR` can redirect every connection, whatever its URI says
/// (`domain::database_target`, ADR 0051), so the guard gets its value beside
/// the configuration.
#[test]
fn a_non_local_pghostaddr_is_refused_where_only_a_local_database_is_allowed() {
    for environment in [
        Environment::Test,
        Environment::Development,
        Environment::Any("e2e".to_owned()),
    ] {
        let config = environment
            .load()
            .unwrap_or_else(|error| panic!("config/{environment}.yaml: {error}"));
        let message = enforce_database_guard(&environment, &config, Some("192.0.2.1"))
            .expect_err("refused")
            .to_string();
        assert!(
            message.starts_with(&format!(
                "Refusing to start: LOCO_ENV={environment}, but the environment variable \
                 PGHOSTADDR is '192.0.2.1'"
            )),
            "{message}"
        );
        assert!(message.contains("Unset PGHOSTADDR"), "{message}");

        for harmless in ["127.0.0.1", "::1", "", "not an address"] {
            enforce_database_guard(&environment, &config, Some(harmless))
                .unwrap_or_else(|error| panic!("{environment}, '{harmless}': {error}"));
        }
    }
}

#[test]
fn a_destructive_flag_with_a_non_local_pghostaddr_is_refused_in_every_environment() {
    let staging = Environment::Any("staging".to_owned());
    // The development configuration, because it has a queue too.
    let local = || {
        Environment::Development
            .load()
            .expect("config/development.yaml")
    };
    enforce_database_guard(&staging, &local(), Some("192.0.2.1")).expect("no flag is on");

    let mut truncating = local();
    truncating.database.dangerously_truncate = true;
    let mut flushing = local();
    match flushing.queue.as_mut() {
        Some(QueueConfig::Postgres(queue)) => queue.dangerously_flush = true,
        other => panic!("development queue must be Postgres, got {other:?}"),
    }
    for (config, flag) in [
        (truncating, "database.dangerously_truncate"),
        (flushing, "queue.dangerously_flush"),
    ] {
        enforce_database_guard(&staging, &config, None).expect("the flag acts on a local host");
        let message = enforce_database_guard(&staging, &config, Some("192.0.2.1"))
            .expect_err("refused")
            .to_string();
        assert!(
            message.contains(&format!("sets {flag} to true"))
                && message.contains("PGHOSTADDR is '192.0.2.1'"),
            "{message}"
        );
        let message = enforce_database_guard(&Environment::Production, &config, Some("192.0.2.1"))
            .expect_err("refused")
            .to_string();
        assert!(message.contains(&format!("{flag} is true")), "{message}");
    }
}

#[test]
fn production_without_destructive_flags_accepts_any_pghostaddr() {
    let mut config = test_config();
    config.database.uri = "postgres://website_backend3@postgres:5432/verseghy".to_owned();
    enforce_database_guard(&Environment::Production, &config, Some("192.0.2.1"))
        .expect("production has no host restriction");
}
