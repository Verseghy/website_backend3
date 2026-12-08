//! The database-target guard: layer 3 of the guardrails of ADR 0024 §4.
//!
//! Loco's test defaults are destructive: `dangerously_truncate` and
//! `dangerously_recreate` wipe the connected database at boot, and
//! `db reset` drops every table in it. Deny rules and the Bash hook only see
//! command text, so they can be bypassed. This guard cannot: `App` calls it
//! from `Hooks::load_config`, which every Loco entry point runs (the test boot
//! helpers, `cargo loco` and the `backend3-cli` binary) before any connection
//! is made. It covers the connections that this process opens. The
//! `sea-orm-cli` that `db entities` starts gets the checked URI and the same
//! environment, but also loads a `.env` file from the working directory or one
//! above it, which the guard does not see: a `PGHOSTADDR` in that file counts
//! there when the environment has none.
//!
//! The rules (ADR 0024 §4, layer 3):
//!
//! 1. In the `test` and `development` environments, every database URI must
//!    name a local host. backend3 also treats `e2e`, the CI end-to-end
//!    environment, as local-only: its configuration only ever points at the
//!    throwaway CI database, so the stricter rule costs nothing there.
//! 2. In any environment, a destructive start-up flag may only be on when the
//!    connection it acts on is local.
//! 3. In `production`, a destructive start-up flag is never allowed.
//!
//! A connection is local when every host in its URI is local and the
//! `PGHOSTADDR` environment variable names no other address (below). ADR 0024
//! names only the URI's host; ADR 0051 adds the variable, because the driver may
//! connect to it instead.
//!
//! "Local" means `localhost`, `127.0.0.1`, `::1` or a Unix socket (a host
//! that starts with `/`). Anything else is not local, including other
//! loopback spellings such as `127.0.0.2` or `0.0.0.0`: the list is short on
//! purpose, so nobody has to reason about which aliases are safe.
//!
//! The guard does not work out which of several hosts the PostgreSQL driver
//! would dial, because sqlx 0.9.0 and 0.9.1 choose differently. Everything
//! that can name the server must be local instead. These are all the inputs
//! from which sqlx-postgres 0.9.0 and 0.9.1 take it; Sea-ORM and Loco's
//! Postgres queue parse their URI with the driver and add none:
//!
//! - **The URI's authority and its `host` and `hostaddr` parameters.** The
//!   parameters can override the authority.
//! - **`PGHOSTADDR`.** In sqlx 0.9.0 it is only the default host, which any
//!   host in the URI replaces. sqlx 0.9.1 keeps it apart from the host and
//!   dials it first, so `PGHOSTADDR=192.0.2.1` with a `localhost` URI
//!   connects to 192.0.2.1; only a Unix socket or the URI's own `hostaddr`
//!   goes before it. The guard refuses an address that is not local with
//!   every URI, those two included: the rule then needs no knowledge of the
//!   driver's order. A value that is not an IP address is ignored, as
//!   sqlx 0.9.1 ignores it; sqlx 0.9.0 would use it only for a URI without a
//!   host, which is refused anyway. `App::load_config` reads the variable and
//!   passes it in, because this module reads no environment (ADR 0008).
//! - **`PGHOST`, and without it a default socket directory or `localhost`.**
//!   sqlx uses them only when the URI has neither an authority host nor a
//!   `host` parameter. Without a `hostaddr` parameter either, the URI is not
//!   local, whatever `PGHOST` says. With only a local `hostaddr`, sqlx 0.9.0
//!   connects to that address; sqlx 0.9.1 does too, unless these defaults give
//!   a socket directory, which it then uses and which is local as well. So the
//!   guard needs no value for `PGHOST`.
//!
//! `PGPORT`, `PGDATABASE` and `PGUSER` fill in what the URI leaves out, but
//! choose no other machine. `PGPASSFILE` and `~/.pgpass` only give a password.
//! sqlx reads no `PGSERVICE` and no `pg_service.conf`. A local port or socket
//! that a tunnel forwards to another machine looks local here, and so does a
//! `localhost` that the system's resolver points elsewhere.
//!
//! Error messages name the environment, the configuration key and the host or
//! address, never the URI itself: it may contain a password.

// `core::net` holds the same address types as `std::net`, without any of the
// socket APIs; `src/domain/` must not name `std::net` (ADR 0008).
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use percent_encoding::percent_decode_str;
use url::Url;

/// The Loco environment whose destructive start-up flags are always refused.
pub const PRODUCTION: &str = "production";

/// The environments in which every database URI must be local.
pub const LOCAL_ONLY_ENVIRONMENTS: &[&str] = &["development", "test", "e2e"];

/// The environment variable that gives the PostgreSQL driver an address to
/// connect to. `App::load_config` reads it and passes its value to [`check`].
pub const HOSTADDR_VARIABLE: &str = "PGHOSTADDR";

/// The URI schemes that sqlx accepts for PostgreSQL.
pub const POSTGRES_SCHEMES: &[&str] = &["postgres", "postgresql"];

/// How strictly an environment's database targets are checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvironmentClass {
    /// `development`, `test` and `e2e`: every URI must be local (rule 1).
    LocalOnly,
    /// `production`: no destructive start-up flag at all (rule 3).
    Production,
    /// Any other environment name: only rule 2 applies.
    Other,
}

/// Classifies a Loco environment name.
///
/// - `environment`: the environment name as Loco resolved it, for example
///   `test` or `production`. The comparison is exact, as Loco's own is.
#[must_use]
pub fn classify_environment(environment: &str) -> EnvironmentClass {
    if environment == PRODUCTION {
        EnvironmentClass::Production
    } else if LOCAL_ONLY_ENVIRONMENTS.contains(&environment) {
        EnvironmentClass::LocalOnly
    } else {
        EnvironmentClass::Other
    }
}

/// Where a database URI points, as far as this guard is concerned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Locality {
    /// Every host in the URI is local.
    Local,
    /// At least one host is not local; `host` is the first such host, as it
    /// appears in the URI.
    NonLocal {
        /// The offending host.
        host: String,
    },
    /// The URI names no host at all, so the driver would choose one from the
    /// process environment.
    NoHost,
    /// The URI is not a PostgreSQL connection URI.
    Invalid {
        /// Why it was not accepted. Never contains the URI itself.
        reason: String,
    },
}

impl Locality {
    /// A short description for error messages, for example `'db.example.org'`.
    fn describe(&self) -> String {
        match self {
            Self::Local => "local".to_owned(),
            Self::NonLocal { host } => format!("'{host}'"),
            Self::NoHost => "not named in the URI".to_owned(),
            Self::Invalid { reason } => format!("unknown (the URI is invalid: {reason})"),
        }
    }
}

/// Determines where a PostgreSQL connection URI points.
///
/// - `uri`: the connection URI from the configuration, for example
///   `postgres://loco:loco@localhost:5432/backend3_test`.
#[must_use]
pub fn locality(uri: &str) -> Locality {
    let url = match Url::parse(uri) {
        Ok(url) => url,
        Err(error) => {
            return Locality::Invalid {
                reason: error.to_string(),
            };
        }
    };
    if !POSTGRES_SCHEMES.contains(&url.scheme()) {
        return Locality::Invalid {
            reason: format!(
                "scheme '{}' is not PostgreSQL; use postgres:// or postgresql://",
                url.scheme()
            ),
        };
    }

    // sqlx percent-decodes the authority host only to detect a socket path;
    // a TCP host is used as written. Query values are already decoded by
    // `query_pairs`, exactly as sqlx reads them.
    let mut hosts: Vec<(String, bool)> = Vec::new();
    if let Some(host) = url.host_str().filter(|host| !host.is_empty()) {
        hosts.push((host.to_owned(), true));
    }
    for (key, value) in url.query_pairs() {
        if key == "host" || key == "hostaddr" {
            hosts.push((value.into_owned(), false));
        }
    }

    if hosts.is_empty() {
        return Locality::NoHost;
    }
    match hosts
        .into_iter()
        .find(|(host, from_authority)| !is_local_host(host, *from_authority))
    {
        Some((host, _)) => Locality::NonLocal { host },
        None => Locality::Local,
    }
}

/// Whether one host value counts as local.
///
/// - `host`: the host as written in the URI authority or a query parameter.
/// - `from_authority`: true when it came from the authority, which sqlx
///   percent-decodes before checking for a socket path.
fn is_local_host(host: &str, from_authority: bool) -> bool {
    let socket_candidate = if from_authority {
        percent_decode_str(host).decode_utf8_lossy().into_owned()
    } else {
        host.to_owned()
    };
    socket_candidate.starts_with('/') || is_local_tcp_host(host)
}

/// Whether a TCP host name, as a driver connects to it, is one of the three
/// local spellings: `localhost` (in any case), `127.0.0.1` or `::1` (bare, or
/// in the brackets of a URL authority, in any IPv6 notation). Every other
/// name and address is not local, other loopback addresses and
/// container-network names such as `postgres` or `mysql` included.
///
/// The import task applies the same rule to its MySQL source (ADR 0024 §4,
/// layer 3; `domain::import_mysql::source_guard`), so the two guards cannot
/// disagree on what "local" means.
///
/// - `host`: the host exactly as the driver uses it, not percent-decoded.
#[must_use]
pub fn is_local_tcp_host(host: &str) -> bool {
    // Brackets only ever hold an IPv6 address; `[localhost]` is no host.
    if let Some(inner) = host
        .strip_prefix('[')
        .and_then(|inner| inner.strip_suffix(']'))
    {
        return inner
            .parse::<Ipv6Addr>()
            .is_ok_and(|address| address == Ipv6Addr::LOCALHOST);
    }
    host.eq_ignore_ascii_case("localhost") || host.parse().is_ok_and(is_local_address)
}

/// Whether an IP address is one of the two local ones, `127.0.0.1` and `::1`.
///
/// - `address`: the address a driver would connect to.
fn is_local_address(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => address == Ipv4Addr::LOCALHOST,
        IpAddr::V6(address) => address == Ipv6Addr::LOCALHOST,
    }
}

/// The address in `PGHOSTADDR` when it is one the guard must refuse: an IP
/// address that is not local. `None` when the variable is unset, names a local
/// address, or holds anything else, which the driver ignores (see the module
/// documentation).
///
/// - `pghostaddr`: the variable's value. It is parsed as sqlx parses it, with
///   the standard library's `IpAddr`: no brackets, blanks or zone.
fn non_local_hostaddr(pghostaddr: Option<&str>) -> Option<IpAddr> {
    pghostaddr?
        .parse()
        .ok()
        .filter(|address| !is_local_address(*address))
}

/// One database connection that the configuration asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection<'a> {
    /// The configuration key the URI comes from, for example `database.uri`.
    /// Error messages name it.
    pub uri_key: &'a str,
    /// The connection URI.
    pub uri: &'a str,
    /// The configuration keys of the destructive start-up flags that are set
    /// to `true` for this connection, for example
    /// `database.dangerously_truncate`. Empty when none is on.
    pub enabled_destructive_flags: Vec<&'a str>,
}

/// Why the guard refused a configuration. The `Display` text is the message
/// the operator sees; it says what was found and how to fix it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    /// Rule 1: a non-local host in a local-only environment.
    #[error(
        "Refusing to start: LOCO_ENV={environment}, but the database host in {uri_key} is \
         '{host}'. Tests and development may only use a local database (localhost, 127.0.0.1, \
         ::1 or a Unix socket). Point DATABASE_URL at a local PostgreSQL, for example the one \
         that compose.yaml starts."
    )]
    NonLocalHost {
        /// The environment name.
        environment: String,
        /// The configuration key of the URI.
        uri_key: String,
        /// The first non-local host found.
        host: String,
    },
    /// Rule 1: a URI without a host in a local-only environment.
    #[error(
        "Refusing to start: LOCO_ENV={environment}, but {uri_key} names no database host, so the \
         PostgreSQL driver would take it from PGHOST or PGHOSTADDR. Tests and development may \
         only use a local database (localhost, 127.0.0.1, ::1 or a Unix socket). Write the host \
         into the URI, for example postgres://loco:loco@localhost:5432/backend3_test, or name a \
         socket directory with ?host=/run/postgresql."
    )]
    NoHost {
        /// The environment name.
        environment: String,
        /// The configuration key of the URI.
        uri_key: String,
    },
    /// Rule 1: a non-local `PGHOSTADDR` in a local-only environment.
    #[error(
        "Refusing to start: LOCO_ENV={environment}, but the environment variable \
         {HOSTADDR_VARIABLE} is '{address}', and the PostgreSQL driver may connect to that \
         address instead of the host in {uri_key}. Tests and development may only use a local \
         database (localhost, 127.0.0.1, ::1 or a Unix socket). Unset {HOSTADDR_VARIABLE}, or \
         set it to 127.0.0.1 or ::1."
    )]
    NonLocalHostaddr {
        /// The environment name.
        environment: String,
        /// The configuration key of the first URI it would redirect.
        uri_key: String,
        /// The address in the variable.
        address: IpAddr,
    },
    /// Rule 1: a URI that is not a PostgreSQL URI in a local-only environment.
    #[error(
        "Refusing to start: LOCO_ENV={environment}, but {uri_key} is not a valid PostgreSQL \
         connection URI ({reason}). Use the form postgres://user:password@localhost:5432/name."
    )]
    InvalidUri {
        /// The environment name.
        environment: String,
        /// The configuration key of the URI.
        uri_key: String,
        /// Why the URI was not accepted.
        reason: String,
    },
    /// Rule 3: a destructive start-up flag in production.
    #[error(
        "Refusing to start: LOCO_ENV=production, but {flag} is true. That flag wipes data at \
         startup and is never allowed in production. Set it to false in config/production.yaml."
    )]
    DestructiveFlagInProduction {
        /// The configuration key of the flag.
        flag: String,
    },
    /// Rule 2: a destructive start-up flag on a connection that is not local.
    #[error(
        "Refusing to start: LOCO_ENV={environment} sets {flag} to true, but the database host in \
         {uri_key} is {target}. Destructive start-up flags may only act on a local database \
         (localhost, 127.0.0.1, ::1 or a Unix socket). Set the flag to false or point the URI at \
         a local PostgreSQL."
    )]
    DestructiveFlagOnNonLocalDatabase {
        /// The environment name.
        environment: String,
        /// The configuration key of the flag.
        flag: String,
        /// The configuration key of the URI.
        uri_key: String,
        /// A description of the host that was found.
        target: String,
    },
    /// Rule 2: a destructive start-up flag while `PGHOSTADDR` is not local.
    #[error(
        "Refusing to start: LOCO_ENV={environment} sets {flag} to true, but the environment \
         variable {HOSTADDR_VARIABLE} is '{address}', and the PostgreSQL driver may connect to \
         that address instead of the host in {uri_key}. Destructive start-up flags may only act \
         on a local database (localhost, 127.0.0.1, ::1 or a Unix socket). Set the flag to \
         false, or unset {HOSTADDR_VARIABLE}."
    )]
    DestructiveFlagWithNonLocalHostaddr {
        /// The environment name.
        environment: String,
        /// The configuration key of the flag.
        flag: String,
        /// The configuration key of the URI.
        uri_key: String,
        /// The address in the variable.
        address: IpAddr,
    },
}

/// Checks the database connections of one configuration against the rules of
/// this module and returns the first violation.
///
/// - `environment`: the Loco environment name the configuration was loaded
///   for.
/// - `connections`: every database connection the configuration describes,
///   with the destructive flags that act on each.
/// - `pghostaddr`: the value of the `PGHOSTADDR` environment variable
///   ([`HOSTADDR_VARIABLE`]) of the process that will connect, `None` when it
///   is unset. It applies to every connection.
///
/// # Errors
///
/// Returns a [`Refusal`] that names the environment, the configuration key
/// and the host or address involved. Production flags are checked first, then
/// each connection in the given order, its URI before `pghostaddr`.
pub fn check(
    environment: &str,
    connections: &[Connection<'_>],
    pghostaddr: Option<&str>,
) -> Result<(), Refusal> {
    let class = classify_environment(environment);
    let hostaddr = non_local_hostaddr(pghostaddr);

    if class == EnvironmentClass::Production
        && let Some(flag) = connections
            .iter()
            .flat_map(|connection| connection.enabled_destructive_flags.iter())
            .next()
    {
        return Err(Refusal::DestructiveFlagInProduction {
            flag: (*flag).to_owned(),
        });
    }

    for connection in connections {
        let found = locality(connection.uri);
        if class == EnvironmentClass::LocalOnly {
            let refusal = match &found {
                Locality::Local => None,
                Locality::NonLocal { host } => Some(Refusal::NonLocalHost {
                    environment: environment.to_owned(),
                    uri_key: connection.uri_key.to_owned(),
                    host: host.clone(),
                }),
                Locality::NoHost => Some(Refusal::NoHost {
                    environment: environment.to_owned(),
                    uri_key: connection.uri_key.to_owned(),
                }),
                Locality::Invalid { reason } => Some(Refusal::InvalidUri {
                    environment: environment.to_owned(),
                    uri_key: connection.uri_key.to_owned(),
                    reason: reason.clone(),
                }),
            };
            if let Some(refusal) = refusal {
                return Err(refusal);
            }
        }
        if found != Locality::Local
            && let Some(flag) = connection.enabled_destructive_flags.first()
        {
            return Err(Refusal::DestructiveFlagOnNonLocalDatabase {
                environment: environment.to_owned(),
                flag: (*flag).to_owned(),
                uri_key: connection.uri_key.to_owned(),
                target: found.describe(),
            });
        }
        if let Some(address) = hostaddr {
            if class == EnvironmentClass::LocalOnly {
                return Err(Refusal::NonLocalHostaddr {
                    environment: environment.to_owned(),
                    uri_key: connection.uri_key.to_owned(),
                    address,
                });
            }
            if let Some(flag) = connection.enabled_destructive_flags.first() {
                return Err(Refusal::DestructiveFlagWithNonLocalHostaddr {
                    environment: environment.to_owned(),
                    flag: (*flag).to_owned(),
                    uri_key: connection.uri_key.to_owned(),
                    address,
                });
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const TRUNCATE: &str = "database.dangerously_truncate";
    const RECREATE: &str = "database.dangerously_recreate";

    fn connection<'a>(uri: &'a str, flags: &[&'a str]) -> Connection<'a> {
        Connection {
            uri_key: "database.uri",
            uri,
            enabled_destructive_flags: flags.to_vec(),
        }
    }

    /// The guard with `PGHOSTADDR` unset, for the tests of the URI and flag
    /// rules. The tests of `PGHOSTADDR` call `super::check`.
    fn check(environment: &str, connections: &[Connection<'_>]) -> Result<(), Refusal> {
        super::check(environment, connections, None)
    }

    #[test]
    fn environments_are_classified_exactly() {
        assert_eq!(
            classify_environment("production"),
            EnvironmentClass::Production
        );
        assert_eq!(
            classify_environment("development"),
            EnvironmentClass::LocalOnly
        );
        assert_eq!(classify_environment("test"), EnvironmentClass::LocalOnly);
        assert_eq!(classify_environment("e2e"), EnvironmentClass::LocalOnly);
        assert_eq!(classify_environment("staging"), EnvironmentClass::Other);
        assert_eq!(classify_environment("Production"), EnvironmentClass::Other);
        assert_eq!(classify_environment(""), EnvironmentClass::Other);
    }

    #[test]
    fn local_hosts() {
        for uri in [
            "postgres://loco:loco@localhost:5432/backend3_test",
            "postgresql://loco:loco@localhost/backend3_test",
            "postgres://LocalHost/db",
            "postgres://127.0.0.1:5432/db",
            "postgres://[::1]:5432/db",
            "postgres://[0:0:0:0:0:0:0:1]/db",
            "postgres://%2Frun%2Fpostgresql/db",
            "postgres:///db?host=/run/postgresql",
            "postgres://localhost/db?host=/tmp&hostaddr=127.0.0.1",
            "postgres:///db?hostaddr=127.0.0.1",
            "postgres://localhost/db?host=[::1]",
            "  postgres://localhost/db  ",
        ] {
            assert_eq!(locality(uri), Locality::Local, "{uri}");
        }
    }

    #[test]
    fn non_local_hosts() {
        for (uri, host) in [
            (
                "postgres://loco:loco@db.example.org:5432/x",
                "db.example.org",
            ),
            ("postgres://postgres:5432/x", "postgres"),
            ("postgres://127.0.0.2/x", "127.0.0.2"),
            ("postgres://0.0.0.0/x", "0.0.0.0"),
            ("postgres://127.1/x", "127.1"),
            ("postgres://[::ffff:127.0.0.1]/x", "[::ffff:7f00:1]"),
            ("postgres://local%68ost/x", "local%68ost"),
            ("postgres://localhost./x", "localhost."),
            ("postgres://h1,h2/x", "h1,h2"),
            (
                "postgres://localhost/x?host=db.example.org",
                "db.example.org",
            ),
            ("postgres://localhost/x?hostaddr=10.0.0.5", "10.0.0.5"),
            ("postgres://%2Ftmp/x?host=remote", "remote"),
            ("postgres:///x?host=", ""),
            // Brackets hold only an IPv6 address: a bracketed name or IPv4
            // address in a query parameter is no local host.
            ("postgres://localhost/x?host=[localhost]", "[localhost]"),
            ("postgres://localhost/x?hostaddr=[127.0.0.1]", "[127.0.0.1]"),
        ] {
            assert_eq!(
                locality(uri),
                Locality::NonLocal {
                    host: host.to_owned()
                },
                "{uri}"
            );
        }
    }

    #[test]
    fn exactly_three_tcp_hosts_are_local() {
        for host in [
            "localhost",
            "LocalHost",
            "127.0.0.1",
            "::1",
            "[::1]",
            "[0:0:0:0:0:0:0:1]",
        ] {
            assert!(is_local_tcp_host(host), "{host}");
        }
        for host in [
            "",
            "mysql",
            "postgres",
            "db.example.org",
            "127.0.0.2",
            "127.1",
            "0.0.0.0",
            "::",
            "[::2]",
            "::ffff:127.0.0.1",
            "localhost.",
            "local%68ost",
            "/run/mysqld/mysqld.sock",
            "[localhost]",
            "[127.0.0.1]",
            " localhost",
        ] {
            assert!(!is_local_tcp_host(host), "{host}");
        }
    }

    #[test]
    fn uris_without_a_host() {
        assert_eq!(locality("postgres:///backend3_test"), Locality::NoHost);
        assert_eq!(locality("postgres:backend3_test"), Locality::NoHost);
    }

    #[test]
    fn invalid_uris_never_echo_the_uri() {
        for uri in [
            "",
            "localhost:5432",
            "not a uri",
            "postgres://u:secret@/db",
            "mysql://u:secret@localhost/db",
            "sqlite://secret.sqlite",
        ] {
            match locality(uri) {
                Locality::Invalid { reason } => {
                    assert!(!reason.contains("secret"), "{uri}: {reason}");
                }
                other => panic!("{uri}: expected Invalid, got {other:?}"),
            }
        }
    }

    #[test]
    fn local_only_environments_refuse_non_local_hosts() {
        for environment in LOCAL_ONLY_ENVIRONMENTS {
            let refusal = check(
                environment,
                &[connection("postgres://db.example.org/x", &[])],
            )
            .expect_err("non-local host must be refused");
            assert_eq!(
                refusal,
                Refusal::NonLocalHost {
                    environment: (*environment).to_owned(),
                    uri_key: "database.uri".to_owned(),
                    host: "db.example.org".to_owned(),
                }
            );
            let message = refusal.to_string();
            assert!(message.starts_with(&format!("Refusing to start: LOCO_ENV={environment}")));
            assert!(message.contains("'db.example.org'"), "{message}");
            assert!(
                message.contains("Point DATABASE_URL at a local PostgreSQL"),
                "{message}"
            );
        }
    }

    #[test]
    fn local_only_environments_refuse_missing_and_invalid_hosts() {
        assert_eq!(
            check("test", &[connection("postgres:///x", &[])]),
            Err(Refusal::NoHost {
                environment: "test".to_owned(),
                uri_key: "database.uri".to_owned(),
            })
        );
        assert!(matches!(
            check("development", &[connection("mysql://localhost/x", &[])]),
            Err(Refusal::InvalidUri { .. })
        ));
    }

    #[test]
    fn local_only_environments_accept_local_hosts_and_flags() {
        assert_eq!(
            check(
                "test",
                &[connection(
                    "postgres://loco:loco@localhost:5432/backend3_test",
                    &[TRUNCATE, RECREATE]
                )]
            ),
            Ok(())
        );
    }

    #[test]
    fn every_connection_is_checked() {
        let connections = [
            connection("postgres://localhost/x", &[]),
            Connection {
                uri_key: "queue.uri",
                uri: "postgres://queue.example.org/x",
                enabled_destructive_flags: vec![],
            },
        ];
        assert_eq!(
            check("development", &connections),
            Err(Refusal::NonLocalHost {
                environment: "development".to_owned(),
                uri_key: "queue.uri".to_owned(),
                host: "queue.example.org".to_owned(),
            })
        );
    }

    #[test]
    fn production_refuses_destructive_flags_even_on_local_hosts() {
        assert_eq!(
            check(
                "production",
                &[connection("postgres://localhost/x", &[RECREATE])]
            ),
            Err(Refusal::DestructiveFlagInProduction {
                flag: RECREATE.to_owned()
            })
        );
        let message = check("production", &[connection("postgres://db/x", &[TRUNCATE])])
            .expect_err("refused")
            .to_string();
        assert!(
            message.contains("database.dangerously_truncate is true"),
            "{message}"
        );
    }

    #[test]
    fn production_accepts_remote_hosts_without_flags() {
        assert_eq!(
            check(
                "production",
                &[connection("postgres://u:p@postgres:5432/verseghy", &[])]
            ),
            Ok(())
        );
    }

    #[test]
    fn other_environments_refuse_flags_on_non_local_hosts_only() {
        assert_eq!(
            check("staging", &[connection("postgres://postgres/x", &[])]),
            Ok(())
        );
        assert_eq!(
            check(
                "staging",
                &[connection("postgres://localhost/x", &[TRUNCATE])]
            ),
            Ok(())
        );
        assert_eq!(
            check(
                "staging",
                &[connection("postgres://postgres/x", &[TRUNCATE])]
            ),
            Err(Refusal::DestructiveFlagOnNonLocalDatabase {
                environment: "staging".to_owned(),
                flag: TRUNCATE.to_owned(),
                uri_key: "database.uri".to_owned(),
                target: "'postgres'".to_owned(),
            })
        );
        assert!(matches!(
            check("staging", &[connection("postgres:///x", &[RECREATE])]),
            Err(Refusal::DestructiveFlagOnNonLocalDatabase { .. })
        ));
    }

    #[test]
    fn no_connections_is_fine() {
        assert_eq!(check("test", &[]), Ok(()));
        assert_eq!(check("production", &[]), Ok(()));
        // Nothing connects, so PGHOSTADDR redirects nothing.
        assert_eq!(super::check("test", &[], Some("192.0.2.1")), Ok(()));
    }

    #[test]
    fn only_a_non_local_ip_address_in_pghostaddr_counts() {
        for (value, address) in [
            ("192.0.2.1", "192.0.2.1"),
            ("10.0.0.5", "10.0.0.5"),
            ("2001:db8::1", "2001:db8::1"),
            // The short list of local addresses holds here too.
            ("127.0.0.2", "127.0.0.2"),
            ("0.0.0.0", "0.0.0.0"),
            ("::", "::"),
            ("::ffff:127.0.0.1", "::ffff:127.0.0.1"),
        ] {
            assert_eq!(
                non_local_hostaddr(Some(value)).map(|address| address.to_string()),
                Some(address.to_owned()),
                "{value}"
            );
        }
        for value in [
            "127.0.0.1",
            "::1",
            "0:0:0:0:0:0:0:1",
            // No IP address for the driver's parser, so the driver ignores it.
            "",
            "localhost",
            "db.example.org",
            " 192.0.2.1",
            "192.0.2.1:5432",
            "192.0.2.1,192.0.2.2",
            "192.0.2.01",
            "192.0.513",
            "[2001:db8::1]",
            "fe80::1%eth0",
        ] {
            assert_eq!(non_local_hostaddr(Some(value)), None, "{value}");
        }
        assert_eq!(non_local_hostaddr(None), None);
    }

    /// URIs that pass the host rule by every route: a TCP host, a Unix socket
    /// and a `hostaddr` of their own.
    const LOCAL_URIS: &[&str] = &[
        "postgres://loco:secret@localhost:5432/x",
        "postgres://loco:secret@127.0.0.1:5432/x",
        "postgres://loco:secret@%2Frun%2Fpostgresql/x",
        "postgres:///x?host=/run/postgresql",
        "postgres://loco:secret@localhost/x?hostaddr=127.0.0.1",
        "postgres:///x?hostaddr=127.0.0.1",
    ];

    #[test]
    fn local_only_environments_refuse_a_non_local_pghostaddr_with_every_uri() {
        for environment in LOCAL_ONLY_ENVIRONMENTS {
            for uri in LOCAL_URIS {
                let refusal = super::check(environment, &[connection(uri, &[])], Some("192.0.2.1"))
                    .expect_err("a non-local PGHOSTADDR must be refused");
                assert_eq!(
                    refusal,
                    Refusal::NonLocalHostaddr {
                        environment: (*environment).to_owned(),
                        uri_key: "database.uri".to_owned(),
                        address: IpAddr::from([192, 0, 2, 1]),
                    },
                    "{uri}"
                );
                let message = refusal.to_string();
                assert!(
                    message.starts_with(&format!(
                        "Refusing to start: LOCO_ENV={environment}, but the environment variable \
                         PGHOSTADDR is '192.0.2.1'"
                    )),
                    "{message}"
                );
                assert!(
                    message.ends_with("Unset PGHOSTADDR, or set it to 127.0.0.1 or ::1."),
                    "{message}"
                );
                assert!(!message.contains("secret"), "{message}");
            }
        }
    }

    #[test]
    fn a_local_pghostaddr_never_excuses_the_uri() {
        assert!(matches!(
            super::check(
                "test",
                &[connection("postgres://db.example.org/x", &[])],
                Some("127.0.0.1")
            ),
            Err(Refusal::NonLocalHost { .. })
        ));
        assert!(matches!(
            super::check("test", &[connection("postgres:///x", &[])], Some("::1")),
            Err(Refusal::NoHost { .. })
        ));
        assert!(matches!(
            super::check(
                "staging",
                &[connection("postgres://postgres/x", &[TRUNCATE])],
                Some("127.0.0.1")
            ),
            Err(Refusal::DestructiveFlagOnNonLocalDatabase { .. })
        ));
    }

    #[test]
    fn a_non_local_uri_is_reported_before_pghostaddr() {
        assert!(matches!(
            super::check(
                "test",
                &[connection("postgres://db.example.org/x", &[])],
                Some("192.0.2.1")
            ),
            Err(Refusal::NonLocalHost { .. })
        ));
    }

    #[test]
    fn other_environments_refuse_a_non_local_pghostaddr_only_with_a_flag() {
        for environment in ["production", "staging"] {
            for uri in ["postgres://localhost/x", "postgres://postgres/x"] {
                assert_eq!(
                    super::check(environment, &[connection(uri, &[])], Some("192.0.2.1")),
                    Ok(()),
                    "{environment}: {uri}"
                );
            }
        }
        // The flag may be on any connection, not only the first.
        let connections = [
            connection("postgres://localhost/x", &[]),
            Connection {
                uri_key: "queue.uri",
                uri: "postgres://localhost/x",
                enabled_destructive_flags: vec!["queue.dangerously_flush"],
            },
        ];
        let refusal = super::check("staging", &connections, Some("2001:db8::1"))
            .expect_err("a flag with a non-local PGHOSTADDR must be refused");
        assert_eq!(
            refusal,
            Refusal::DestructiveFlagWithNonLocalHostaddr {
                environment: "staging".to_owned(),
                flag: "queue.dangerously_flush".to_owned(),
                uri_key: "queue.uri".to_owned(),
                address: "2001:db8::1".parse().expect("an IPv6 address"),
            }
        );
        let message = refusal.to_string();
        assert!(
            message.contains("sets queue.dangerously_flush to true")
                && message.contains("PGHOSTADDR is '2001:db8::1'")
                && message.ends_with("Set the flag to false, or unset PGHOSTADDR."),
            "{message}"
        );
        // Production refuses the flag itself, whatever the address.
        assert!(matches!(
            super::check(
                "production",
                &[connection("postgres://localhost/x", &[TRUNCATE])],
                Some("192.0.2.1")
            ),
            Err(Refusal::DestructiveFlagInProduction { .. })
        ));
    }

    /// A DNS-style host name that is never `localhost`.
    fn remote_host() -> impl Strategy<Value = String> {
        "[a-z][a-z0-9-]{0,10}(\\.[a-z][a-z0-9-]{0,10}){0,3}".prop_filter("not localhost", |host| {
            !host.eq_ignore_ascii_case("localhost")
        })
    }

    fn local_host() -> impl Strategy<Value = String> {
        prop_oneof![
            Just("localhost".to_owned()),
            Just("LOCALHOST".to_owned()),
            Just("127.0.0.1".to_owned()),
            Just("[::1]".to_owned()),
            Just("%2Frun%2Fpostgresql".to_owned()),
        ]
    }

    fn credentials() -> impl Strategy<Value = String> {
        prop_oneof![
            Just(String::new()),
            "[a-z]{1,8}@",
            "[a-z]{1,8}:[a-zA-Z0-9]{1,12}@",
        ]
    }

    fn port() -> impl Strategy<Value = String> {
        prop_oneof![
            Just(String::new()),
            (1u16..).prop_map(|port| format!(":{port}"))
        ]
    }

    proptest! {
        #[test]
        fn only_the_exact_environment_names_are_classified(environment in any::<String>()) {
            let expected = match environment.as_str() {
                "production" => EnvironmentClass::Production,
                "development" | "test" | "e2e" => EnvironmentClass::LocalOnly,
                _ => EnvironmentClass::Other,
            };
            prop_assert_eq!(classify_environment(&environment), expected);
        }

        #[test]
        fn decorated_environment_names_are_other(
            name in prop_oneof![
                Just("production"), Just("development"), Just("test"), Just("e2e")
            ],
            prefix in "[ A-Za-z0-9_.-]{0,3}",
            suffix in "[ A-Za-z0-9_.-]{0,3}",
            uppercase in any::<bool>(),
        ) {
            let mut decorated = format!("{prefix}{name}{suffix}");
            if uppercase {
                decorated = decorated.to_uppercase();
            }
            prop_assume!(decorated != name);
            prop_assert_eq!(classify_environment(&decorated), EnvironmentClass::Other);
        }

        #[test]
        fn locality_never_panics(uri in any::<String>()) {
            let _ = locality(&uri);
        }

        #[test]
        fn only_127_0_0_1_of_the_loopback_network_is_a_local_tcp_host(
            b in any::<u8>(),
            c in any::<u8>(),
            d in any::<u8>(),
        ) {
            let host = format!("127.{b}.{c}.{d}");
            prop_assert_eq!(is_local_tcp_host(&host), (b, c, d) == (0, 0, 1));
        }

        #[test]
        fn localhost_is_a_local_tcp_host_in_any_case_and_nothing_around_it(
            upper in proptest::collection::vec(any::<bool>(), 9),
            decoration in prop_oneof![Just(""), Just("."), Just(" "), Just("x"), Just("-")],
            before in any::<bool>(),
        ) {
            let host: String = "localhost"
                .chars()
                .zip(upper)
                .map(|(letter, upper)| if upper { letter.to_ascii_uppercase() } else { letter })
                .collect();
            prop_assert!(is_local_tcp_host(&host));
            let bracketed = format!("[{host}]");
            prop_assert!(!is_local_tcp_host(&bracketed), "{}", bracketed);
            if !decoration.is_empty() {
                let decorated = if before {
                    format!("{decoration}{host}")
                } else {
                    format!("{host}{decoration}")
                };
                prop_assert!(!is_local_tcp_host(&decorated), "{}", decorated);
            }
        }

        #[test]
        fn generated_names_are_never_local_tcp_hosts(host in remote_host()) {
            prop_assert!(!is_local_tcp_host(&host));
        }

        #[test]
        fn generated_local_uris_pass_everywhere_without_flags(
            scheme in prop_oneof![Just("postgres"), Just("postgresql")],
            auth in credentials(),
            host in local_host(),
            port in port(),
            database in "[a-z_]{1,16}",
            environment in prop_oneof![
                Just("test"), Just("development"), Just("e2e"), Just("production"), Just("staging")
            ],
        ) {
            let uri = format!("{scheme}://{auth}{host}{port}/{database}");
            prop_assert_eq!(locality(&uri), Locality::Local);
            prop_assert_eq!(check(environment, &[connection(&uri, &[])]), Ok(()));
        }

        #[test]
        fn generated_remote_uris_are_refused_in_local_only_environments(
            auth in credentials(),
            host in remote_host(),
            port in port(),
            database in "[a-z_]{1,16}",
            environment in prop_oneof![Just("test"), Just("development"), Just("e2e")],
        ) {
            let uri = format!("postgres://{auth}{host}{port}/{database}");
            let refusal = check(environment, &[connection(&uri, &[])]);
            prop_assert_eq!(
                refusal,
                Err(Refusal::NonLocalHost {
                    environment: environment.to_owned(),
                    uri_key: "database.uri".to_owned(),
                    host,
                })
            );
        }

        #[test]
        fn a_remote_host_parameter_overrides_a_local_authority(
            local in local_host(),
            remote in remote_host(),
            key in prop_oneof![Just("host"), Just("hostaddr")],
        ) {
            let uri = format!("postgres://{local}/db?{key}={remote}");
            prop_assert_eq!(locality(&uri), Locality::NonLocal { host: remote });
        }

        #[test]
        fn every_other_address_in_pghostaddr_is_refused_where_only_local_is_allowed(
            address in any::<IpAddr>(),
            uri in proptest::sample::select(LOCAL_URIS),
            environment in prop_oneof![Just("test"), Just("development"), Just("e2e")],
            flags in proptest::sample::subsequence(vec![TRUNCATE, RECREATE], 0..=2),
        ) {
            prop_assume!(address != Ipv4Addr::LOCALHOST && address != Ipv6Addr::LOCALHOST);
            let value = address.to_string();
            prop_assert_eq!(
                super::check(environment, &[connection(uri, &flags)], Some(&value)),
                Err(Refusal::NonLocalHostaddr {
                    environment: environment.to_owned(),
                    uri_key: "database.uri".to_owned(),
                    address,
                })
            );
            let elsewhere = super::check("staging", &[connection(uri, &flags)], Some(&value));
            prop_assert_eq!(elsewhere.is_err(), !flags.is_empty());
        }

        #[test]
        fn a_pghostaddr_that_is_local_or_no_address_changes_nothing(
            value in prop_oneof![
                Just("127.0.0.1".to_owned()),
                Just("::1".to_owned()),
                remote_host(),
                any::<String>().prop_filter("no address", |value| value.parse::<IpAddr>().is_err()),
            ],
            host in prop_oneof![local_host(), remote_host(), Just(String::new())],
            environment in prop_oneof![Just("test"), Just("staging"), Just("production")],
            flags in proptest::sample::subsequence(vec![TRUNCATE, RECREATE], 0..=2),
        ) {
            let uri = format!("postgres://{host}/db");
            let connections = [connection(&uri, &flags)];
            prop_assert_eq!(
                super::check(environment, &connections, Some(&value)),
                check(environment, &connections)
            );
        }

        #[test]
        fn production_refuses_any_destructive_flag(
            host in prop_oneof![local_host(), remote_host()],
            flags in proptest::sample::subsequence(vec![TRUNCATE, RECREATE], 1..=2),
        ) {
            let uri = format!("postgres://{host}/db");
            let result = check("production", &[connection(&uri, &flags)]);
            prop_assert_eq!(
                result,
                Err(Refusal::DestructiveFlagInProduction { flag: flags[0].to_owned() })
            );
        }

        #[test]
        fn messages_never_contain_the_password(
            password in "[a-zA-Z0-9]{12,20}",
            host in remote_host(),
            environment in prop_oneof![Just("test"), Just("staging"), Just("production")],
        ) {
            for (host, pghostaddr) in [(host.as_str(), None), ("localhost", Some("192.0.2.1"))] {
                let uri = format!("postgres://user:{password}@{host}/db");
                let refusal =
                    super::check(environment, &[connection(&uri, &[TRUNCATE])], pghostaddr)
                        .expect_err("a flag on a database that is not local is refused");
                prop_assert!(!refusal.to_string().contains(&password));
            }
        }
    }
}
