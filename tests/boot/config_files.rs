//! The committed configuration files load and say what the ADRs require.
//!
//! These tests read `config/<env>.yaml` the way Loco does, as committed: a
//! personal `config/<env>.local.yaml` that Loco would merge over it is left
//! out. Values that the files take from the environment through `get_env`
//! (the database URI, for example) are only checked through the guard,
//! because the CI job may set them. `config/production.yaml` needs
//! variables without defaults; the CLI tests in `tests/cli/`,
//! `totp_encryption_key.rs` and `content_mac_key.rs` load it in a child
//! process. `published_keys.rs` checks every key value these files hold
//! against the production refusal.

use std::{net::Ipv4Addr, path::PathBuf};

use backend3::{
    app::enforce_database_guard,
    domain::{
        image_optimise::{PixelBudget, PngEffort},
        rich_text::integrity::{
            MacKey, PUBLISHED_LOCAL_KEY as MAC_KEY, PUBLISHED_LOCAL_KEY_TEXT as MAC_KEY_TEXT,
        },
        session::AbsoluteLimit,
        session_jwt::{JwtSecret, SESSION_LIFETIME_SECS},
        totp_secret::{PUBLISHED_LOCAL_KEY, PUBLISHED_LOCAL_KEY_TEXT, TotpEncryptionKey},
    },
    settings::{Settings, SettingsError, check_session_jwt},
};
use loco_rs::{
    config::{CacheConfig, Config, QueueConfig, WorkerMode},
    controller::middleware::{limit_payload::DefaultBodyLimitKind, remote_ip::ClientIpSource},
    environment::Environment,
};

use crate::support::{cli_jwt_secret, cli_totp_key, load_committed_config, repository_root};

/// The committed `config/<environment>.yaml`, without a developer's
/// git-ignored `<environment>.local.yaml` merged over it
/// ([`load_committed_config`]): these tests check what the repository
/// publishes.
///
/// - `environment`: the environment whose file is loaded.
fn load(environment: &Environment) -> Config {
    load_committed_config(environment)
}

fn local_environments() -> [Environment; 3] {
    [
        Environment::Development,
        Environment::Test,
        Environment::Any("e2e".to_owned()),
    ]
}

#[test]
fn local_configs_pass_the_guard_and_have_typed_settings() {
    for environment in local_environments() {
        let config = load(&environment);
        enforce_database_guard(&environment, &config, None)
            .unwrap_or_else(|error| panic!("{environment}: {error}"));
        let settings = Settings::from_section(config.settings.as_ref())
            .unwrap_or_else(|error| panic!("{environment}: {error}"));
        // ADR 0023 §9: a port of its own, reachable off the host in
        // production only.
        settings
            .check_server_port(config.server.port)
            .unwrap_or_else(|error| panic!("{environment}: {error}"));
        assert_eq!(
            settings.metrics.binding,
            Ipv4Addr::LOCALHOST,
            "{environment}"
        );
        // The committed effort is the documented default of ADR 0033 §5.
        assert_eq!(
            settings.image_optimisation.png,
            PngEffort::DEFAULT,
            "{environment}"
        );
        assert!(!config.database.dangerously_truncate, "{environment}");
        assert!(!config.database.dangerously_recreate, "{environment}");
    }
}

#[test]
fn static_and_fallback_middlewares_are_disabled_and_headers_enabled() {
    for environment in local_environments() {
        let middlewares = load(&environment).server.middlewares;
        let static_assets = middlewares.static_assets.expect("static configured");
        assert!(!static_assets.enable, "{environment}: static (ADR 0004 §3)");
        let fallback = middlewares.fallback.expect("fallback configured");
        assert!(!fallback.enable, "{environment}: fallback (ADR 0004 §3)");
        let compression = middlewares.compression.expect("compression configured");
        assert!(
            compression.enable,
            "{environment}: compression (ADR 0004 §3)"
        );
        // public-api.md §9: the 304 of a public answer. Loco turns the
        // middleware on when the key is absent, but a key without
        // `enable: true` turns it off, so the files write it out.
        let etag = middlewares.etag.expect("etag configured");
        assert!(etag.enable, "{environment}: etag (public-api.md §9)");

        let secure = middlewares
            .secure_headers
            .expect("secure_headers configured");
        assert!(secure.enable, "{environment}: secure_headers (ADR 0023 §6)");
        assert_eq!(secure.preset, "github", "{environment}");
        let overrides = secure.overrides.expect("overrides");
        assert_eq!(
            overrides["Content-Security-Policy"],
            "default-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
            "{environment}"
        );
        assert_eq!(
            overrides["Referrer-Policy"],
            "strict-origin-when-cross-origin"
        );
    }
}

/// Every configuration file the repository commits, sorted: each YAML file
/// in `config/` but the personal overrides that `.gitignore` keeps out of
/// the repository, `local.yaml` and `<anything>.local.yaml`, which loco-rs
/// 1.4.0 merges over `<env>.yaml` (the rule of `published_keys.rs`).
fn committed_config_files() -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(repository_root().join("config"))
        .expect("config/")
        .map(|entry| entry.expect("config/ entry").path())
        .filter(|path| {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            path.extension()
                .is_some_and(|extension| extension == "yaml" || extension == "yml")
                && name != "local.yaml"
                && !name.ends_with(".local.yaml")
        })
        .collect();
    files.sort();
    files
}

/// `line` of a YAML file without its comment: the text before the first `#`
/// that starts the line or follows whitespace, where YAML starts a comment.
/// A `#` after whitespace inside a quoted value ends the line early here,
/// which can only hide text from the caller's check, never invent any.
///
/// - `line`: one line of the file.
fn without_comment(line: &str) -> &str {
    let mut previous = None;
    for (index, character) in line.char_indices() {
        if character == '#' && previous.is_none_or(char::is_whitespace) {
            return &line[..index];
        }
        previous = Some(character);
    }
    line
}

#[test]
fn no_committed_config_turns_on_loco_s_cors_middleware() {
    // ADR 0044 §2, as the maintainer answered on 2026-11-15 (research:
    // DECISIONS R35 (D152)): a sign-in without a credential cookie is not
    // checked, and no page on another origin can send one, in part because
    // `/api/admin` answers no CORS preflight. Loco's global `cors`
    // middleware would answer preflights on every route, so it stays off in
    // every committed file, production.yaml included (ADR 0014: the one
    // CORS layer sits on /api/v1). Loco leaves it off when the key is absent
    // (loco-rs 1.4.0 `default_middleware_stack`), which
    // `routes_outside_the_public_api_never_send_cors_headers` in
    // tests/requests/public_router.rs shows under config/test.yaml, so no
    // file names the key at all, not even with `enable: false`.
    for environment in local_environments() {
        let middlewares = load(&environment).server.middlewares;
        assert!(
            middlewares.cors.is_none(),
            "{environment}: server.middlewares.cors (ADR 0044 §2, ADR 0014)"
        );
    }
    // config/production.yaml loads only with its variables set, so every
    // committed file, that one included, is also read as text: no line names
    // `cors` outside a comment, as a block key, in a flow mapping or quoted.
    let files = committed_config_files();
    assert!(
        files
            .iter()
            .any(|file| file.ends_with("config/production.yaml")),
        "production.yaml must be among {files:?}"
    );
    for file in files {
        let source = std::fs::read_to_string(&file)
            .unwrap_or_else(|error| panic!("{}: {error}", file.display()));
        let naming: Vec<(usize, &str)> = source
            .lines()
            .enumerate()
            .filter(|(_, line)| without_comment(line).to_ascii_lowercase().contains("cors"))
            .map(|(index, line)| (index + 1, line))
            .collect();
        assert!(
            naming.is_empty(),
            "{}: Loco's cors middleware stays off (ADR 0044 §2), but these lines name it: \
             {naming:?}",
            file.display()
        );
    }
}

#[test]
fn the_comment_strip_keeps_every_way_of_naming_a_key() {
    // The text check above sees a key however it is written, and only a
    // comment is dropped.
    for (line, kept) in [
        ("    cors:", "    cors:"),
        ("    cors: # off", "    cors: "),
        (
            "  middlewares: {cors: {enable: true}}",
            "  middlewares: {cors: {enable: true}}",
        ),
        (r#"    "cors": {}"#, r#"    "cors": {}"#),
        ("    # cors: stays off", "    "),
        ("# cors", ""),
        (
            "    key: value#with-hash # cors",
            "    key: value#with-hash ",
        ),
        ("", ""),
    ] {
        assert_eq!(without_comment(line), kept, "{line:?}");
    }
}

#[test]
fn test_config_is_safe_and_deterministic() {
    let config = load(&Environment::Test);
    assert_eq!(config.workers.mode, WorkerMode::ForegroundBlocking);
    assert!(config.queue.is_none());
    assert!(matches!(config.cache, CacheConfig::Null));
    assert!(config.database.auto_migrate);
    assert!(
        config.database.uri.starts_with("postgres://"),
        "Loco's per-test databases only work with the postgres:// scheme"
    );
    let settings = Settings::from_section(config.settings.as_ref()).expect("settings");
    assert_eq!(
        settings.admin_ui.dist_dir.to_str(),
        Some("tests/fixtures/admin-dist")
    );
}

#[test]
fn the_tests_resolve_the_client_address_from_the_router_hop() {
    // The request tests of the sign-in and account entries check the
    // address that ADR 0023 §2's source gives: the rightmost
    // X-Forwarded-For value, or the socket address without the header.
    let remote_ip = load(&Environment::Test)
        .server
        .middlewares
        .remote_ip
        .expect("remote_ip configured");
    assert!(remote_ip.enable);
    assert_eq!(remote_ip.source, ClientIpSource::RightmostXForwardedFor);
}

/// The settings of `server.middlewares.<middleware>` in `config/<name>`, one
/// line each, without comments. The indentation of the block itself is taken
/// off and any deeper one kept, so that a line one level up or down, which is
/// another setting to YAML, is another line here too.
///
/// config/production.yaml cannot be loaded here (the module documentation
/// says why), so the tests below compare its text with that of
/// config/test.yaml, which the tests above load.
///
/// - `name`: the file's name in `config/`.
/// - `middleware`: the middleware's key, which the file has once.
fn middleware_block(name: &str, middleware: &str) -> Vec<String> {
    let path = repository_root().join("config").join(name);
    let text = std::fs::read_to_string(&path).expect(name);
    let lines: Vec<&str> = text
        .lines()
        .map(|line| without_comment(line).trim_end())
        .filter(|line| !line.is_empty())
        .collect();
    let indent = |line: &str| line.len() - line.trim_start().len();
    let key = format!("    {middleware}:");
    let at = lines.iter().position(|line| *line == key);
    let at = at.unwrap_or_else(|| panic!("{name}: no `{middleware}` at its place"));
    // The nearest keys further out are its parents.
    let parent = |most: usize| lines[..at].iter().rfind(|line| indent(line) <= most);
    assert_eq!(parent(2), Some(&"  middlewares:"), "{name}");
    assert_eq!(parent(0), Some(&"server:"), "{name}");
    lines[at + 1..]
        .iter()
        .take_while(|line| indent(line) > 4)
        .map(|line| line.strip_prefix("      ").unwrap_or(line).to_owned())
        .collect()
}

#[test]
fn production_resolves_the_client_address_as_the_tests_do() {
    // ADR 0023 §2.
    for name in ["production.yaml", "test.yaml"] {
        assert_eq!(
            middleware_block(name, "remote_ip"),
            ["enable: true", "source: RightmostXForwardedFor"],
            "{name}"
        );
    }
}

#[test]
fn production_sends_the_global_headers_that_the_tests_check() {
    // ADR 0023 §6: the request tests check the headers of config/test.yaml.
    let production = middleware_block("production.yaml", "secure_headers");
    assert_eq!(production[..2], ["enable: true", "preset: github"]);
    assert_eq!(production, middleware_block("test.yaml", "secure_headers"));
}

#[test]
fn development_runs_the_production_queue_setup() {
    let config = load(&Environment::Development);
    assert_eq!(config.workers.mode, WorkerMode::BackgroundQueue);
    match config.queue {
        Some(QueueConfig::Postgres(queue)) => {
            assert_eq!(queue.num_workers, 1);
            assert_eq!(queue.max_connections, 2);
            assert_eq!(queue.poll_interval_sec, 5);
            // The main pool's timeouts (config/production.yaml says why).
            assert_eq!(queue.connect_timeout, config.database.connect_timeout);
            assert_eq!(queue.idle_timeout, config.database.idle_timeout);
            assert!(!queue.dangerously_flush);
            let reaper = queue.reaper.expect("reaper");
            assert_eq!(reaper.age_minutes, 30);
            assert_eq!(reaper.interval_seconds, 300);
        }
        other => panic!("queue must be Postgres (ADR 0016), got {other:?}"),
    }
    match config.cache {
        CacheConfig::InMem(cache) => assert_eq!(cache.max_capacity, 1000),
        other => panic!("cache must be InMem with 1000 entries, got {other:?}"),
    }
}

/// The text of `key` in the top-level `section` of a configuration file, as
/// written, before Loco renders its templates; `None` when the section or
/// the key is missing. It reads the block style of the committed files: the
/// section's own keys are indented by two spaces.
///
/// - `source`: the file's text.
/// - `section`: the top-level key, for example `queue`.
/// - `key`: a key right below it, for example `connect_timeout`.
fn written_value<'a>(source: &'a str, section: &str, key: &str) -> Option<&'a str> {
    let header = format!("{section}:");
    let key = format!("  {key}:");
    source
        .lines()
        .map(without_comment)
        .skip_while(|line| line.trim_end() != header)
        .skip(1)
        .take_while(|line| line.is_empty() || line.starts_with(' '))
        .find_map(|line| line.strip_prefix(key.as_str()))
        .map(str::trim)
}

#[test]
fn every_queue_waits_for_the_database_as_long_as_the_main_pool() {
    // `connect_timeout` follows the main pool's variable and default
    // (research: DECISIONS R41 (D178)). `idle_timeout` does the same, so that
    // one set of variables governs both pools. The files are read as text,
    // because config/production.yaml loads only with its variables set, and
    // because equal values would not show that both come from one variable.
    // tests/boot/queue_timeouts.rs starts the production configuration with a
    // slow database.
    let mut with_queue = Vec::new();
    for file in committed_config_files() {
        let name = file
            .file_name()
            .expect("a file name")
            .to_string_lossy()
            .into_owned();
        let source =
            std::fs::read_to_string(&file).unwrap_or_else(|error| panic!("{name}: {error}"));
        if written_value(&source, "queue", "kind").is_none() {
            continue;
        }
        for key in ["connect_timeout", "idle_timeout"] {
            let main = written_value(&source, "database", key);
            assert!(main.is_some(), "{name}: database.{key}");
            assert_eq!(
                written_value(&source, "queue", key),
                main,
                "{name}: queue.{key} must be written like database.{key}"
            );
        }
        if name == "production.yaml" {
            assert_eq!(
                written_value(&source, "queue", "connect_timeout"),
                Some(r#"<%= get_env(name="DB_CONNECT_TIMEOUT", default="5000") %>"#)
            );
            assert_eq!(
                written_value(&source, "queue", "idle_timeout"),
                Some(r#"<%= get_env(name="DB_IDLE_TIMEOUT", default="600000") %>"#)
            );
        }
        with_queue.push(name);
    }
    assert_eq!(with_queue, ["development.yaml", "production.yaml"]);
}

#[test]
fn a_written_value_is_read_from_its_own_section_only() {
    let source = "queue:\n  kind: Postgres\n  # idle_timeout: 1\n  reaper:\n    age_minutes: 30\n\n\
                  # a comment\ndatabase:\n  idle_timeout: 500 # ms\n";
    for (section, key, value) in [
        ("queue", "kind", Some("Postgres")),
        ("queue", "idle_timeout", None),
        ("queue", "age_minutes", None),
        ("database", "idle_timeout", Some("500")),
        ("database", "kind", None),
        ("cache", "kind", None),
    ] {
        assert_eq!(
            written_value(source, section, key),
            value,
            "{section}.{key}"
        );
    }
}

#[test]
fn e2e_serves_the_admin_build_on_port_5150() {
    let config = load(&Environment::Any("e2e".to_owned()));
    assert_eq!(config.server.port, 5150);
    assert!(config.database.auto_migrate);
    let settings = Settings::from_section(config.settings.as_ref()).expect("settings");
    assert_eq!(settings.admin_ui.dist_dir.to_str(), Some("admin/dist"));
}

#[test]
fn local_configs_use_the_published_throwaway_totp_key() {
    // ADR 0006 §6 and ADR 0034 §2 item 3: the local environments carry one
    // fixed value that is no secret and says so when decoded, so nobody
    // mistakes it for a real key. The local environments keep it, and
    // production refuses the same settings (ADR 0034 §3).
    let text = std::str::from_utf8(PUBLISHED_LOCAL_KEY_TEXT).expect("readable text");
    assert!(text.contains("public and throwaway"), "{text}");
    let expected = TotpEncryptionKey::from_base64(PUBLISHED_LOCAL_KEY).expect("a valid key");
    for environment in local_environments() {
        let settings = Settings::from_section(load(&environment).settings.as_ref())
            .unwrap_or_else(|error| panic!("{environment}: {error}"));
        assert_eq!(
            settings.admin_auth.totp_encryption_key, expected,
            "{environment}"
        );
        let config = load(&environment);
        let jwt_secret = check_session_jwt(config.auth.as_ref())
            .unwrap_or_else(|error| panic!("{environment}: {error}"));
        settings
            .refuse_published_keys(&environment, &jwt_secret)
            .unwrap_or_else(|error| panic!("{environment}: {error}"));
        assert!(
            matches!(
                settings.refuse_published_keys(&Environment::Production, &jwt_secret),
                Err(SettingsError::PublishedTotpKey)
            ),
            "{environment}: production must refuse this key"
        );
    }
}

#[test]
fn local_configs_pass_the_session_check_with_their_own_published_secret() {
    // ADR 0006 §1 and ADR 0034 §2 item 3: each local environment signs its
    // sessions with a throwaway secret of its own, published in its file,
    // which the local environment keeps and production refuses by name
    // (ADR 0034 §3). The lifetime and the locations are the ones of
    // ADR 0006 §1, or the check would fail.
    for environment in local_environments() {
        let config = load(&environment);
        let jwt = config.get_jwt_config().expect("auth.jwt");
        assert_eq!(jwt.expiration, SESSION_LIFETIME_SECS, "{environment}");
        let secret = check_session_jwt(config.auth.as_ref())
            .unwrap_or_else(|error| panic!("{environment}: {error}"));
        let file = format!("config/{environment}.yaml");
        assert_eq!(secret.published_in(), Some(file.as_str()), "{environment}");

        // With a TOTP key of its own, production still refuses the secret,
        // and names the file it comes from.
        let mut section = config.settings.clone().expect("settings");
        section["admin_auth"]["totp_encryption_key"] = cli_totp_key().into();
        let settings = Settings::from_section(Some(&section)).expect("settings");
        settings
            .refuse_published_keys(&environment, &secret)
            .unwrap_or_else(|error| panic!("{environment}: {error}"));
        match settings.refuse_published_keys(&Environment::Production, &secret) {
            Err(SettingsError::PublishedJwtSecret { published_in }) => {
                assert_eq!(published_in, file, "{environment}");
            }
            other => panic!("{environment}: production must refuse this secret, got {other:?}"),
        }
    }
}

#[test]
fn production_reads_the_jwt_secret_from_the_environment_without_a_default() {
    // As for the TOTP key below: no default (ADR 0023 §11), and the escaping
    // filters, without which a value with a quote fails as a YAML error that
    // does not name auth.jwt.secret (tests/cli/session_secret.rs runs it end
    // to end). The lifetime and the locations are fixed in the file.
    let source = std::fs::read_to_string(repository_root().join("config/production.yaml"))
        .expect("config/production.yaml");
    let lines: Vec<&str> = source
        .lines()
        .filter(|line| line.trim_start().starts_with("secret:"))
        .collect();
    assert_eq!(
        lines,
        [
            r#"    secret: "<%= get_env(name='JWT_SECRET') | replace(from='\\', to='\\\\') | replace(from='\"', to='\\\"') %>""#
        ]
    );
    assert!(
        source.contains(
            "auth:\n  jwt:\n"
        ) && source.contains(
            "    expiration: 7200\n"
        ) && source.contains(
            "    location:\n      - from: Cookie\n        name: __Host-admin_session\n      - from: Bearer\n"
        ),
        "config/production.yaml: auth.jwt as ADR 0006 §1 fixes it"
    );
}

#[test]
fn production_reads_the_totp_key_from_the_environment_without_a_default() {
    // A secret takes no default (ADR 0023 §11): an unset variable must stop
    // the process, never fall back to the local value. The escaping filters
    // are pinned too, because without them a value with a quote fails as a
    // YAML error that does not name the key. The file is read as text
    // because loading it needs the variable (tests/boot/totp_encryption_key.rs
    // runs it end to end).
    let source = std::fs::read_to_string(repository_root().join("config/production.yaml"))
        .expect("config/production.yaml");
    let lines: Vec<&str> = source
        .lines()
        .filter(|line| line.trim_start().starts_with("totp_encryption_key:"))
        .collect();
    assert_eq!(
        lines,
        [
            r#"    totp_encryption_key: "<%= get_env(name='TOTP_ENCRYPTION_KEY') | replace(from='\\', to='\\\\') | replace(from='\"', to='\\\"') %>""#
        ]
    );
}

#[test]
fn local_configs_use_the_published_content_mac_key_and_no_previous_key() {
    // ADR 0013 §6 and ADR 0034 §2 item 3: the local environments tag the
    // bodies they store with one fixed key that is no secret and says so
    // when decoded, and no rotation is under way in them. The local
    // environments keep it; production refuses the same settings, once the
    // TOTP key and the JWT secret are its own (ADR 0034 §3).
    let text = std::str::from_utf8(MAC_KEY_TEXT).expect("readable text");
    assert!(text.contains("public and throwaway"), "{text}");
    let expected = MacKey::from_base64(MAC_KEY).expect("a valid key");
    for environment in local_environments() {
        let config = load(&environment);
        let settings = Settings::from_section(config.settings.as_ref())
            .unwrap_or_else(|error| panic!("{environment}: {error}"));
        assert_eq!(settings.content_integrity.key, expected, "{environment}");
        assert_eq!(
            settings.content_integrity.previous_key, None,
            "{environment}"
        );
        let ring = settings
            .content_integrity
            .ring()
            .unwrap_or_else(|error| panic!("{environment}: {error}"));
        assert_eq!(ring.current(), &expected, "{environment}");
        assert_eq!(ring.key_ids().count(), 1, "{environment}");

        let mut section = config.settings.clone().expect("settings");
        section["admin_auth"]["totp_encryption_key"] = cli_totp_key().into();
        let settings = Settings::from_section(Some(&section)).expect("settings");
        let own_secret = JwtSecret::from_base64(&cli_jwt_secret()).expect("a valid secret");
        settings
            .refuse_published_keys(&environment, &own_secret)
            .unwrap_or_else(|error| panic!("{environment}: {error}"));
        assert!(
            matches!(
                settings.refuse_published_keys(&Environment::Production, &own_secret),
                Err(SettingsError::PublishedContentMacKey)
            ),
            "{environment}: production must refuse this key"
        );
    }
}

#[test]
fn production_reads_the_content_mac_keys_from_the_environment() {
    // ADR 0023 §11: the key takes no default, so an unset variable stops the
    // process; the previous key's default, the empty string, means no
    // previous key, never a development value. Both are quoted and escaped
    // like the TOTP key, so any value reaches the typed check. Read as text,
    // because loading the file needs the variables
    // (tests/boot/content_mac_key.rs runs it end to end).
    let source = std::fs::read_to_string(repository_root().join("config/production.yaml"))
        .expect("config/production.yaml");
    let lines: Vec<&str> = source
        .lines()
        .filter(|line| {
            let line = line.trim_start();
            line.starts_with("content_integrity:")
                || line.starts_with("key:")
                || line.starts_with("previous_key:")
        })
        .collect();
    assert_eq!(
        lines,
        [
            "  content_integrity:",
            r#"    key: "<%= get_env(name='CONTENT_MAC_KEY') | replace(from='\\', to='\\\\') | replace(from='\"', to='\\\"') %>""#,
            r#"    previous_key: "<%= get_env(name='CONTENT_MAC_PREVIOUS_KEY', default='') | replace(from='\\', to='\\\\') | replace(from='\"', to='\\\"') %>""#,
        ]
    );
}

#[test]
fn local_configs_give_their_own_server_as_the_admin_origin() {
    // ADR 0044: the admin is loaded from http://localhost:5150 in every local
    // environment (the E2E run, `cargo loco start`, and the Vite dev server,
    // whose proxy gives its own pages' requests that origin), so a browser
    // at the admin sends it with every write. The E2E server's `HOST` is
    // that origin too, as production's is (ADR 0014). Development reads its
    // port from PORT (5150 by default, another one for a second server), so
    // its origin is pinned to its own port; test and e2e fix both.
    for environment in local_environments() {
        let config = load(&environment);
        let settings = Settings::from_section(config.settings.as_ref())
            .unwrap_or_else(|error| panic!("{environment}: {error}"));
        let expected = match environment {
            Environment::Development => format!("http://localhost:{}", config.server.port),
            _ => "http://localhost:5150".to_owned(),
        };
        assert_eq!(
            settings.admin_auth.origin.as_str(),
            expected,
            "{environment}"
        );
    }
    let e2e = load(&Environment::Any("e2e".to_owned()));
    assert_eq!(e2e.server.host, "http://localhost:5150");
}

#[test]
fn production_reads_the_admin_origin_from_host() {
    // ADR 0014 sets HOST to the admin origin, and `server.host` reads the
    // same variable, so the two cannot drift apart. The escaping filters are
    // those of the other values read into a string, so any value reaches the
    // typed check (tests/cli/admin_origin.rs runs it end to end).
    let source = std::fs::read_to_string(repository_root().join("config/production.yaml"))
        .expect("config/production.yaml");
    let lines: Vec<&str> = source
        .lines()
        .filter(|line| {
            let line = line.trim_start();
            line.starts_with("origin:") || line.starts_with("host:")
        })
        .collect();
    assert_eq!(
        lines,
        [
            r#"  host: <%= get_env(name="HOST") %>"#,
            r#"    origin: "<%= get_env(name='HOST') | replace(from='\\', to='\\\\') | replace(from='\"', to='\\\"') %>""#,
        ]
    );
}

#[test]
fn test_and_e2e_configure_no_import_source() {
    // data-migration.md §4.1: these files never read
    // IMPORT_SOURCE_DATABASE_URL, so a variable left in a shell cannot point
    // a test run or the E2E server at a source; the import task's tests set
    // the source in the context they run it with.
    for environment in [Environment::Test, Environment::Any("e2e".to_owned())] {
        let settings = Settings::from_section(load(&environment).settings.as_ref())
            .unwrap_or_else(|error| panic!("{environment}: {error}"));
        assert!(
            !settings.import.source_database_url.is_set(),
            "{environment}: {:?}",
            settings.import.source_database_url
        );
    }
}

#[test]
fn production_and_development_read_the_import_source_with_an_unset_default() {
    // data-migration.md §4.1: the source comes from IMPORT_SOURCE_DATABASE_URL
    // and nowhere else, its default is the empty string (unset), and it is
    // quoted and escaped like the TOTP key, so any value reaches the task's
    // own check. Read as text, because the variable decides the loaded value
    // (tests/cli/import_mysql.rs runs production end to end).
    for file in ["config/production.yaml", "config/development.yaml"] {
        let source = std::fs::read_to_string(repository_root().join(file)).expect(file);
        let lines: Vec<&str> = source
            .lines()
            .filter(|line| line.trim_start().starts_with("source_database_url:"))
            .collect();
        assert_eq!(
            lines,
            [
                r#"    source_database_url: "<%= get_env(name='IMPORT_SOURCE_DATABASE_URL', default='') | replace(from='\\', to='\\\\') | replace(from='\"', to='\\\"') %>""#
            ],
            "{file}"
        );
    }
}

/// The request body limit of a loaded configuration, in bytes.
fn body_limit(config: &Config) -> usize {
    match config
        .server
        .middlewares
        .limit_payload
        .clone()
        .unwrap_or_default()
        .body_limit
    {
        DefaultBodyLimitKind::Limit(limit) => limit,
        DefaultBodyLimitKind::Disable => panic!("the body limit must stay on"),
    }
}

#[test]
fn every_local_config_takes_bodies_of_128_mib() {
    // ADR 0015 §6 and ADR 0023 §5: `body_limit: 128mib`, 134,217,728 bytes,
    // not Loco's default of 2,000,000 bytes. The admin JSON routes take
    // 4 MiB of it (controllers::admin::JSON_BODY_LIMIT).
    for environment in local_environments() {
        assert_eq!(
            body_limit(&load(&environment)),
            134_217_728,
            "{environment}"
        );
    }
}

#[test]
fn production_takes_bodies_of_128_mib() {
    // The file is read as text, because loading it needs its variables;
    // the block is the same as in the local files, which load above.
    let source = std::fs::read_to_string(repository_root().join("config/production.yaml"))
        .expect("config/production.yaml");
    assert_eq!(
        source
            .matches("\n    limit_payload:\n      body_limit: 128mib\n")
            .count(),
        1,
        "server.middlewares.limit_payload.body_limit: 128mib"
    );
    for environment in local_environments() {
        let path = repository_root().join(format!("config/{environment}.yaml"));
        let local = std::fs::read_to_string(&path).expect("a config file");
        assert!(
            local.contains("\n    limit_payload:\n      body_limit: 128mib\n"),
            "{environment}"
        );
    }
}

#[test]
fn local_media_settings_point_below_target_and_only_e2e_serves_storage() {
    for environment in local_environments() {
        let settings = Settings::from_section(load(&environment).settings.as_ref())
            .unwrap_or_else(|error| panic!("{environment}: {error}"));
        let media = &settings.media;
        // Three siblings below the git-ignored target/, one set per
        // environment, so a development server and the E2E server never
        // share a file.
        let base = PathBuf::from(format!("target/media/{environment}"));
        assert_eq!(media.root, base.join("public"), "{environment}");
        assert_eq!(media.tmp_dir, base.join("tmp"), "{environment}");
        assert_eq!(media.trash_dir, base.join("trash"), "{environment}");
        // ADR 0015 §3: 2 GiB of reserve.
        assert_eq!(media.min_free_bytes, 2_147_483_648, "{environment}");
        // A local address, never the production host, and no trailing
        // slash (public-api.md §2.3).
        let base_url = media.public_base_url.as_str();
        assert!(
            base_url.starts_with("http://localhost"),
            "{environment}: {base_url}"
        );
        assert!(base_url.ends_with("/storage"), "{environment}: {base_url}");
        // The public website's address: local too, so a URL copied from a
        // local media library never points at production (ADR 0015 §5).
        let site_url = settings.public_site_url.as_str();
        assert!(
            site_url.starts_with("http://localhost"),
            "{environment}: {site_url}"
        );
        // Only the E2E server serves /storage, with the fallback router
        // (ADR 0015 §4): it stands in for the backend3 host and has no media
        // server (config/e2e.yaml). Development and the tests keep it off,
        // as production does; the request tests turn it on themselves
        // (tests/requests/storage.rs).
        let e2e = environment == Environment::Any("e2e".to_owned());
        assert_eq!(media.serve_storage, e2e, "{environment}");
        // ADR 0015 §7: 50 megapixels.
        assert_eq!(
            settings.image_optimisation.pixel_budget,
            PixelBudget::DEFAULT,
            "{environment}"
        );
    }
}

#[test]
fn production_media_settings_are_the_volume_and_its_base_url_has_no_default() {
    // ADR 0015 §3's table, and an address that takes no default
    // (public-api.md §2.3): unset, the process stops naming the variable
    // (tests/cli/media_public_base_url.rs runs it end to end).
    let source = std::fs::read_to_string(repository_root().join("config/production.yaml"))
        .expect("config/production.yaml");
    let media: Vec<&str> = source
        .lines()
        .skip_while(|line| *line != "  media:")
        .take_while(|line| line.is_empty() || line.starts_with("    ") || *line == "  media:")
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect();
    assert_eq!(
        media,
        [
            "  media:",
            "    root: /data/app/public",
            "    tmp_dir: /data/backend3/tmp",
            "    trash_dir: /data/backend3/trash",
            "    min_free_bytes: 2147483648",
            r#"    public_base_url: "<%= get_env(name='MEDIA_PUBLIC_BASE_URL') | replace(from='\\', to='\\\\') | replace(from='\"', to='\\\"') %>""#,
            r#"    serve_storage: <%= get_env(name="MEDIA_SERVE_STORAGE", default="false") %>"#,
        ]
    );
    assert!(source.contains("\n    pixel_budget: 50000000\n"));
    // The public website's address has no default either
    // (tests/cli/public_site_url.rs).
    assert!(source.contains(concat!(
        "\n  public_site_url: ",
        r#""<%= get_env(name='PUBLIC_SITE_URL') | replace(from='\\', to='\\\\') | replace(from='\"', to='\\\"') %>""#,
        "\n"
    )));
}

/// The lines of `settings.admin_auth` in `source` other than comments, the
/// TOTP key and the admin origin, whose values differ between the files on
/// purpose (the admin origin has tests of its own above).
fn admin_auth_values(source: &str) -> Vec<&str> {
    source
        .lines()
        .skip_while(|line| *line != "  admin_auth:")
        .skip(1)
        .take_while(|line| line.starts_with("    "))
        .filter(|line| {
            let line = line.trim_start();
            !line.starts_with('#')
                && !line.starts_with("totp_encryption_key:")
                && !line.starts_with("origin:")
        })
        .collect()
}

#[test]
fn every_config_writes_out_the_admin_auth_defaults_of_adr_0006() {
    // ADR 0006 §8's four values, which the maintainer kept (research:
    // DECISIONS R9, D07). The code has no default for them, so every file,
    // production included, writes them out, with the same values: a
    // session limit tried locally is the one production enforces.
    let expected = [
        "    session_absolute_max_secs: 43200",
        "    reset_link_ttl_secs: 86400",
        "    temp_password_ttl_secs: 259200",
        "    force_change_short_legacy_password: true",
    ];
    for file in [
        "config/development.yaml",
        "config/test.yaml",
        "config/e2e.yaml",
        "config/production.yaml",
    ] {
        let source = std::fs::read_to_string(repository_root().join(file)).expect(file);
        assert_eq!(admin_auth_values(&source), expected, "{file}");
    }
    // And the loaded settings of the local files are those values.
    for environment in local_environments() {
        let settings = Settings::from_section(load(&environment).settings.as_ref())
            .unwrap_or_else(|error| panic!("{environment}: {error}"));
        let admin_auth = settings.admin_auth;
        assert_eq!(
            admin_auth.session_absolute_max_secs.secs(),
            AbsoluteLimit::DEFAULT_SECS,
            "{environment}"
        );
        assert_eq!(
            admin_auth.reset_link_ttl_secs.get(),
            86_400,
            "{environment}"
        );
        assert_eq!(
            admin_auth.temp_password_ttl_secs.get(),
            259_200,
            "{environment}"
        );
        assert!(
            admin_auth.force_change_short_legacy_password,
            "{environment}"
        );
    }
}

#[test]
fn every_config_writes_out_the_sign_in_throttle_of_adr_0023() {
    // ADR 0023 §3: 5 failures, 1 minute doubling up to 15, forgotten after
    // 24 hours; 20 failures of one client address in 15 minutes. The code has
    // no default, and a limit tried locally is the one production enforces.
    let expected = "\n  login_throttle:\n    account:\n      max_failures: 5\n      \
                    lock_secs: 60\n      max_lock_secs: 900\n      decay_secs: 86400\n    \
                    address:\n      max_failures: 20\n      window_secs: 900\n";
    for file in [
        "config/development.yaml",
        "config/test.yaml",
        "config/e2e.yaml",
        "config/production.yaml",
    ] {
        let source = std::fs::read_to_string(repository_root().join(file)).expect(file);
        assert!(source.contains(expected), "{file}");
    }
}

#[test]
fn every_config_hashes_passwords_under_the_same_limits() {
    // Production can set the number of permits without a new image; its
    // default is the local files' value.
    let permits = r#"<%= get_env(name="PASSWORD_HASHING_PERMITS", default="auto") %>"#;
    for (file, permits) in [
        ("config/development.yaml", "auto"),
        ("config/test.yaml", "auto"),
        ("config/e2e.yaml", "auto"),
        ("config/production.yaml", permits),
    ] {
        let source = std::fs::read_to_string(repository_root().join(file)).expect(file);
        let expected = format!("\n  password_hashing:\n    permits: {permits}\n    wait_secs: 5\n");
        assert!(source.contains(&expected), "{file}");
    }
}

#[test]
fn every_config_writes_out_the_same_rich_text_limits() {
    // editor.md §7.2: the sanitiser's defaults, 2 MiB in, 256 levels, 8 MiB
    // out, and two admin writes cleaned at once. The code has no default,
    // and a limit tried locally is the one production enforces.
    let expected = "\n  rich_text:\n    max_input_bytes: 2097152\n    max_nesting_depth: 256\n    \
                    max_output_bytes: 8388608\n    permits: 2\n    wait_secs: 5\n";
    for file in [
        "config/development.yaml",
        "config/test.yaml",
        "config/e2e.yaml",
        "config/production.yaml",
    ] {
        let source = std::fs::read_to_string(repository_root().join(file)).expect(file);
        assert!(source.contains(expected), "{file}");
    }
}

#[test]
fn every_config_bounds_the_queue_set_up_s_lock_wait_alike() {
    // ADR 0076: the set-up that `db migrate` runs waits at most 2 s for its
    // locks, below the readiness probe's timeout. The code has no default,
    // and the bound tried locally is the one production uses.
    let expected = "\n  job_queue:\n    setup_lock_timeout_ms: 2000\n";
    for file in [
        "config/development.yaml",
        "config/test.yaml",
        "config/e2e.yaml",
        "config/production.yaml",
    ] {
        let source = std::fs::read_to_string(repository_root().join(file)).expect(file);
        assert!(source.contains(expected), "{file}");
    }
}

#[test]
fn every_config_bounds_the_migrations_lock_wait_alike() {
    // ADR 0079: every migration that `db migrate` applies waits at most 2 s
    // for each lock that it asks for, so the statements that queue behind
    // its request wait no longer. The code has no default, and the bound
    // tried locally is the one production uses. No configuration sets a
    // `lock_timeout` in a database URI instead: the bound reaches the
    // migrator's pool only (ADR 0076, ADR 0079).
    let expected = "\n  migrations:\n    lock_timeout_ms: 2000\n";
    for file in [
        "config/development.yaml",
        "config/test.yaml",
        "config/e2e.yaml",
        "config/production.yaml",
    ] {
        let source = std::fs::read_to_string(repository_root().join(file)).expect(file);
        assert!(source.contains(expected), "{file}");
        for line in source.lines().filter(|line| line.contains("uri:")) {
            assert!(!line.contains("lock_timeout"), "{file}: {line}");
        }
    }
}

#[test]
fn the_staging_seed_is_off_in_every_committed_config() {
    // ADR 0113 §2: only staging's manifests turn the task on. Staging runs
    // config/production.yaml too, so that file reads the switch from the
    // environment, with a default that is off; the local files write it out.
    for environment in local_environments() {
        let settings = Settings::from_section(load(&environment).settings.as_ref())
            .unwrap_or_else(|error| panic!("{environment}: {error}"));
        assert!(!settings.staging_seed.enabled, "{environment}");
    }
    for (file, value) in [
        ("config/development.yaml", "false"),
        ("config/test.yaml", "false"),
        ("config/e2e.yaml", "false"),
        (
            "config/production.yaml",
            r#"<%= get_env(name="STAGING_SEED_ENABLED", default="false") %>"#,
        ),
    ] {
        let source = std::fs::read_to_string(repository_root().join(file)).expect(file);
        let expected = format!("\n  staging_seed:\n    enabled: {value}\n");
        assert!(source.contains(&expected), "{file}");
        // Written once, so nothing later in the file turns it on.
        assert_eq!(source.matches("staging_seed:").count(), 1, "{file}");
    }
}

#[test]
fn only_the_local_configs_allow_a_sitemap_without_the_import() {
    // ADR 0136 §3: written out in every file. Production's is a fixed value,
    // never read from a variable, because staging runs that file too and
    // neither may change it.
    for environment in local_environments() {
        let settings = Settings::from_section(load(&environment).settings.as_ref())
            .unwrap_or_else(|error| panic!("{environment}: {error}"));
        assert!(settings.sitemap.allow_without_import, "{environment}");
    }
    for (file, value) in [
        ("config/development.yaml", "true"),
        ("config/test.yaml", "true"),
        ("config/e2e.yaml", "true"),
        ("config/production.yaml", "false"),
    ] {
        let source = std::fs::read_to_string(repository_root().join(file)).expect(file);
        let expected = format!("\n  sitemap:\n    allow_without_import: {value}\n");
        assert!(source.contains(&expected), "{file}");
        assert_eq!(source.matches("allow_without_import:").count(), 1, "{file}");
    }
}
