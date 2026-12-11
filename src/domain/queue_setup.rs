//! The bound on the lock wait of the job queue set-up that `backend3-cli`
//! runs after `db migrate` (ADR 0076, which amends ADR 0075).
//!
//! **Why a bound.** Loco's set-up of `pg_loco_queue` (loco-rs 1.4.0
//! `src/bgworker/pg.rs`, `initialize_database`) runs `ALTER TABLE ... ADD
//! COLUMN IF NOT EXISTS` every time. That statement takes an `ACCESS
//! EXCLUSIVE` lock on the table even when it changes nothing, and Loco sets
//! no `lock_timeout` for it. PostgreSQL queues every later lock request on a
//! table behind a waiting `ACCESS EXCLUSIVE` request, so while the set-up
//! waits for a session that holds the table (an open transaction that read
//! it, a `pg_dump` of the database), every reader of the table waits too,
//! Loco's `/_readiness` queue ping among them. A bound on the set-up's wait
//! is therefore a bound on theirs.
//!
//! **How the bound reaches Loco.** Loco builds the set-up's pool from
//! `queue.uri` and the pool's sizes, timeouts and logging switch, and takes
//! no other connection setting, none for the sessions of the pool among
//! them. So the bound travels as a connection parameter of that URI:
//! libpq's `options` parameter, which sqlx reads as well, carrying
//! `-c lock_timeout=<n>ms` ([`with_lock_timeout`]). Only the pool that
//! `backend3-cli` opens for the set-up, and drops right after it, gets the
//! parameter; the queue pools of running processes, whose workers and
//! readiness ping share one pool, keep their own settings.
//!
//! - [`SetupLockTimeout`] is `settings.job_queue.setup_lock_timeout_ms`,
//!   checked against [`MIN_SETUP_LOCK_TIMEOUT_MS`] and
//!   [`MAX_SETUP_LOCK_TIMEOUT_MS`].
//! - [`with_lock_timeout`] gives the queue's URI with the parameter.
//! - [`gave_up_on_a_lock`] tells whether a SQLSTATE says that a statement
//!   waited longer than `lock_timeout` for a lock.

use std::time::Duration;

use url::Url;

/// The shortest bound, in milliseconds. Below it, the set-up would give up
/// behind the queue's own short transactions (a worker's poll, an enqueue),
/// which hold their locks for milliseconds.
pub const MIN_SETUP_LOCK_TIMEOUT_MS: u64 = 100;

/// The longest bound, in milliseconds. Every reader of `pg_loco_queue`,
/// `/_readiness` among them, can wait behind the set-up for this long, so
/// it stays a small part of the time in which failed readiness checks take a
/// pod out of its Service.
pub const MAX_SETUP_LOCK_TIMEOUT_MS: u64 = 10_000;

/// PostgreSQL's SQLSTATE `lock_not_available` (class 55, "object not in
/// prerequisite state"): the error of a statement that waited longer than
/// `lock_timeout` for a lock (PostgreSQL 18 documentation, Appendix A).
pub const LOCK_NOT_AVAILABLE: &str = "55P03";

/// The name of the libpq connection parameter that carries server settings
/// as command-line options. sqlx reads it too, and appends a second one to
/// the first (sqlx-postgres 0.9.1 `src/options/parse.rs`).
pub const OPTIONS_PARAMETER: &str = "options";

/// `settings.job_queue.setup_lock_timeout_ms`: how long the set-up that
/// `db migrate` runs waits for a lock before it gives up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetupLockTimeout(u16);

/// Why a value of `settings.job_queue.setup_lock_timeout_ms` is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SetupLockTimeoutError {
    /// The value lies outside [`MIN_SETUP_LOCK_TIMEOUT_MS`] to
    /// [`MAX_SETUP_LOCK_TIMEOUT_MS`].
    #[error(
        "is {0}; set a whole number of milliseconds from {MIN_SETUP_LOCK_TIMEOUT_MS} to \
         {MAX_SETUP_LOCK_TIMEOUT_MS}: every reader of pg_loco_queue, /_readiness among them, can \
         wait behind the job queue's set-up for this long, and PostgreSQL reads 0 as no bound at \
         all (ADR 0076)"
    )]
    OutOfRange(u64),
}

impl SetupLockTimeout {
    /// Checks the configured bound.
    ///
    /// - `millis`: the configured number of milliseconds.
    ///
    /// # Errors
    ///
    /// [`SetupLockTimeoutError::OutOfRange`] unless it is from
    /// [`MIN_SETUP_LOCK_TIMEOUT_MS`] to [`MAX_SETUP_LOCK_TIMEOUT_MS`].
    pub fn new(millis: u64) -> Result<Self, SetupLockTimeoutError> {
        (MIN_SETUP_LOCK_TIMEOUT_MS..=MAX_SETUP_LOCK_TIMEOUT_MS)
            .contains(&millis)
            .then(|| u16::try_from(millis).ok())
            .flatten()
            .map(Self)
            .ok_or(SetupLockTimeoutError::OutOfRange(millis))
    }

    /// The bound in milliseconds, the unit of PostgreSQL's `lock_timeout`.
    #[must_use]
    pub fn millis(self) -> u64 {
        u64::from(self.0)
    }

    /// The bound as a duration.
    #[must_use]
    pub fn duration(self) -> Duration {
        Duration::from_millis(self.millis())
    }
}

/// The value of [`OPTIONS_PARAMETER`] that sets `lock_timeout` to `bound`
/// for every session of a pool: `-c lock_timeout=<n>ms`.
///
/// - `bound`: the checked bound.
#[must_use]
pub fn lock_timeout_option(bound: SetupLockTimeout) -> String {
    format!("-c lock_timeout={}ms", bound.millis())
}

/// Why [`with_lock_timeout`] cannot add the bound to a URI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum QueueUriError {
    /// The URI is not a URL. The parser's reason is kept, never the URI,
    /// which holds the database password.
    #[error(
        "the job queue's URI (queue.uri) is not a URL ({0}); the Postgres queue connects with a \
         postgres:// URL"
    )]
    NotAUrl(url::ParseError),
}

/// `uri` with one more connection parameter, [`OPTIONS_PARAMETER`], that
/// sets `lock_timeout` to `bound` in every session of the pool built from
/// it ([`lock_timeout_option`]).
///
/// Everything else of the URI stays as it is: the scheme, the user, the
/// password, the host, the port, the database and the parameters it already
/// has, in their order. The new parameter comes last, so that a
/// `lock_timeout` that the URI already sets, in its own `options` or
/// elsewhere, is overridden by this one: PostgreSQL applies the options of a
/// connection in their order, and the last setting of a name wins.
///
/// - `uri`: the queue's URI, `queue.uri` of the configuration.
/// - `bound`: the checked bound.
///
/// # Errors
///
/// [`QueueUriError::NotAUrl`] when `uri` is not a URL. Loco would refuse
/// it too, when it builds the queue's pool.
pub fn with_lock_timeout(uri: &str, bound: SetupLockTimeout) -> Result<String, QueueUriError> {
    let mut url = Url::parse(uri).map_err(QueueUriError::NotAUrl)?;
    url.query_pairs_mut()
        .append_pair(OPTIONS_PARAMETER, &lock_timeout_option(bound));
    Ok(url.into())
}

/// Whether `sqlstate` is [`LOCK_NOT_AVAILABLE`], the code of a statement
/// that waited longer than `lock_timeout` for a lock.
///
/// - `sqlstate`: the SQLSTATE that the server reported with an error.
#[must_use]
pub fn gave_up_on_a_lock(sqlstate: &str) -> bool {
    sqlstate == LOCK_NOT_AVAILABLE
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn bound(millis: u64) -> SetupLockTimeout {
        SetupLockTimeout::new(millis).expect("a bound in range")
    }

    #[test]
    fn the_bound_takes_the_range_and_nothing_else() {
        for millis in [100, 2000, 10_000] {
            let bound = bound(millis);
            assert_eq!(bound.millis(), millis);
            assert_eq!(bound.duration(), Duration::from_millis(millis));
        }
        for millis in [0, 1, 99, 10_001, 65_536, u64::MAX] {
            assert_eq!(
                SetupLockTimeout::new(millis),
                Err(SetupLockTimeoutError::OutOfRange(millis))
            );
        }
    }

    #[test]
    fn the_refusal_says_what_to_set_and_why() {
        let message = SetupLockTimeoutError::OutOfRange(0).to_string();
        assert!(
            message.starts_with("is 0; set a whole number of milliseconds from 100 to 10000"),
            "{message}"
        );
        assert!(
            message.contains("PostgreSQL reads 0 as no bound"),
            "{message}"
        );
        assert!(message.contains("ADR 0076"), "{message}");
    }

    #[test]
    fn the_option_sets_lock_timeout_in_milliseconds() {
        assert_eq!(lock_timeout_option(bound(2000)), "-c lock_timeout=2000ms");
        assert_eq!(lock_timeout_option(bound(100)), "-c lock_timeout=100ms");
    }

    #[test]
    fn the_parameter_is_added_after_the_ones_the_uri_has() {
        let uri = with_lock_timeout(
            "postgres://loco:loco@127.0.0.1:5432/backend3_development",
            bound(2000),
        )
        .expect("a URL");
        assert_eq!(
            uri,
            "postgres://loco:loco@127.0.0.1:5432/backend3_development\
             ?options=-c+lock_timeout%3D2000ms"
        );

        // An `options` of the URI's own stays, before this one: the last
        // setting of a name wins.
        let uri = with_lock_timeout(
            "postgres://loco:loco@localhost/db?application_name=x&options=-c%20lock_timeout%3D0",
            bound(500),
        )
        .expect("a URL");
        let pairs: Vec<(String, String)> = Url::parse(&uri)
            .expect("a URL")
            .query_pairs()
            .into_owned()
            .collect();
        assert_eq!(
            pairs,
            [
                ("application_name".to_owned(), "x".to_owned()),
                ("options".to_owned(), "-c lock_timeout=0".to_owned()),
                ("options".to_owned(), "-c lock_timeout=500ms".to_owned()),
            ]
        );
    }

    #[test]
    fn a_password_and_a_socket_directory_stay_as_they_are() {
        let uri = with_lock_timeout(
            "postgresql://user:p%40ss%2Fw%3Ard@%2Fvar%2Frun%2Fpostgresql/db#tail",
            bound(1000),
        )
        .expect("a URL");
        let url = Url::parse(&uri).expect("a URL");
        assert_eq!(url.username(), "user");
        assert_eq!(url.password(), Some("p%40ss%2Fw%3Ard"));
        assert_eq!(url.host_str(), Some("%2Fvar%2Frun%2Fpostgresql"));
        assert_eq!(url.path(), "/db");
        assert_eq!(url.fragment(), Some("tail"));
    }

    #[test]
    fn a_uri_that_is_not_a_url_is_refused_without_its_text() {
        for uri in [
            "",
            "/var/run/postgresql",
            "postgres://loco:secret@[::1/db",
            "postgres://loco:secret@localhost:99999/db",
        ] {
            let error = with_lock_timeout(uri, bound(2000)).expect_err(uri);
            let message = error.to_string();
            assert!(
                message.starts_with("the job queue's URI (queue.uri) is not a URL ("),
                "{message}"
            );
            assert!(!message.contains("secret"), "{message}");
        }
    }

    #[test]
    fn only_lock_not_available_is_a_lock_that_was_given_up_on() {
        assert!(gave_up_on_a_lock("55P03"));
        // Deadlocks, serialisation failures, the statement timeout, other
        // class-55 codes and a lower-case spelling are something else.
        for sqlstate in ["40P01", "40001", "57014", "55006", "55000", "55p03", ""] {
            assert!(!gave_up_on_a_lock(sqlstate), "{sqlstate}");
        }
    }

    /// A URL of the shapes that `DATABASE_URL` takes: a user, a password
    /// with characters that need encoding, a host or address, a port, a
    /// database and some parameters.
    fn database_url() -> impl Strategy<Value = String> {
        (
            prop_oneof![Just("postgres"), Just("postgresql")],
            "[a-z][a-z0-9_]{0,10}",
            "[ -~]{0,16}",
            prop_oneof![
                Just("127.0.0.1".to_owned()),
                Just("[::1]".to_owned()),
                "[a-z][a-z0-9-]{0,12}(\\.[a-z]{2,5})?",
            ],
            proptest::option::of(1_u16..),
            "[a-z_][a-z0-9_]{0,12}",
            proptest::collection::vec(("[a-z_]{1,8}", "[ -~]{0,12}"), 0..4),
        )
            .prop_map(|(scheme, user, password, host, port, database, pairs)| {
                let mut url =
                    Url::parse(&format!("{scheme}://{host}/{database}")).expect("a base URL");
                url.set_username(&user).expect("a user");
                url.set_password(Some(&password)).expect("a password");
                url.set_port(port).expect("a port");
                if !pairs.is_empty() {
                    url.query_pairs_mut().extend_pairs(pairs);
                }
                url.into()
            })
    }

    /// Numbers of milliseconds that reach both ends of the range in every
    /// run: the values around each end, the whole stretch from 0 to twice
    /// the longest bound, and any `u64` beside them. `any::<u64>()` alone
    /// would almost never draw a value near either end, so a mistake there
    /// would pass.
    fn millis() -> impl Strategy<Value = u64> {
        prop_oneof![
            (MIN_SETUP_LOCK_TIMEOUT_MS - 2)..=(MIN_SETUP_LOCK_TIMEOUT_MS + 2),
            (MAX_SETUP_LOCK_TIMEOUT_MS - 2)..=(MAX_SETUP_LOCK_TIMEOUT_MS + 2),
            0..=(2 * MAX_SETUP_LOCK_TIMEOUT_MS),
            any::<u64>(),
        ]
    }

    proptest! {
        #[test]
        fn the_bound_is_accepted_exactly_in_its_range(millis in millis()) {
            let accepted = SetupLockTimeout::new(millis).is_ok();
            prop_assert_eq!(
                accepted,
                (MIN_SETUP_LOCK_TIMEOUT_MS..=MAX_SETUP_LOCK_TIMEOUT_MS).contains(&millis)
            );
            if let Ok(bound) = SetupLockTimeout::new(millis) {
                prop_assert_eq!(bound.millis(), millis);
            }
        }

        #[test]
        fn only_the_parameter_is_added(
            uri in database_url(),
            millis in MIN_SETUP_LOCK_TIMEOUT_MS..=MAX_SETUP_LOCK_TIMEOUT_MS,
        ) {
            let before = Url::parse(&uri).expect("a URL");
            let after = Url::parse(
                &with_lock_timeout(&uri, bound(millis)).expect("a URL"),
            )
            .expect("the result is a URL");
            prop_assert_eq!(after.scheme(), before.scheme());
            prop_assert_eq!(after.username(), before.username());
            prop_assert_eq!(after.password(), before.password());
            prop_assert_eq!(after.host_str(), before.host_str());
            prop_assert_eq!(after.port(), before.port());
            prop_assert_eq!(after.path(), before.path());
            prop_assert_eq!(after.fragment(), before.fragment());
            let mut expected: Vec<(String, String)> =
                before.query_pairs().into_owned().collect();
            expected.push((
                OPTIONS_PARAMETER.to_owned(),
                format!("-c lock_timeout={millis}ms"),
            ));
            let pairs: Vec<(String, String)> = after.query_pairs().into_owned().collect();
            prop_assert_eq!(pairs, expected);
        }

        #[test]
        fn a_text_is_a_given_up_lock_only_when_it_is_55p03(sqlstate in "[0-9A-Za-z]{0,6}") {
            prop_assert_eq!(gave_up_on_a_lock(&sqlstate), sqlstate == LOCK_NOT_AVAILABLE);
        }
    }
}
