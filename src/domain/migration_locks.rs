//! The bound on the lock wait of the migrations that `db migrate` applies
//! (ADR 0079), and the words of the error of a migration that gave up.
//!
//! **Why a bound.** A migration that changes an existing table asks for a
//! table lock: `SHARE ROW EXCLUSIVE` to add a foreign key that points at it,
//! `ACCESS EXCLUSIVE` for most other changes of its definition. PostgreSQL
//! grants a lock request only when it conflicts neither with the locks held
//! nor with the requests that wait before it, so while the migration waits
//! for a session that holds the table (an open transaction that wrote it, a
//! `pg_dump`), every later statement that conflicts with its request waits
//! behind it: every write of the table, and with `ACCESS EXCLUSIVE` every
//! read too. Without a bound, production's migrate Job would wait as long as
//! that session runs, and hold up the table's users all that time. A bound
//! on the migration's wait is therefore a bound on theirs.
//!
//! **How the bound reaches only the migrator.** Loco runs `db migrate` on the
//! database pool that it builds from `database.uri` in the command's own
//! process (loco-rs 1.4.0 `src/cli.rs`, `src/boot.rs` `run_db`,
//! `src/db/migrate.rs`), and every migration runs on a connection of that
//! pool. So the bound travels as a connection parameter of that URI, only in
//! that process: libpq's `options` parameter carrying `-c
//! lock_timeout=<n>ms`, which sqlx reads as well ([`migrator_uri`]). A
//! server's pool and the queue's pools never get it: `lock_timeout` ends any
//! statement that waits longer than it for a lock, and a request or a worker
//! must not fail on an ordinary wait. Only `lock_timeout`, never
//! `statement_timeout`: a migration that holds its locks and works is never
//! cut short.
//!
//! **Which sessions are the migrator's.** PostgreSQL ends the statement with
//! `lock_not_available` and does not say which lock it waited for. So
//! `backend3-cli` watches `pg_locks` while the migrations run, for the
//! sessions whose `application_name` is the migrator's, and its error names
//! the lock and the sessions that held it ([`LockWait`],
//! [`gave_up_message`]). [`migrator_uri`] always gives them a name of their
//! own, with the process id of `db migrate` in it
//! ([`migrator_application_name`]), and puts it last, so that it replaces a
//! name that `database.uri` gives: that URI is the server's too, and two
//! `db migrate` can run at once, so a name shared with other sessions would
//! let the watch report another session's wait as the migration's.
//!
//! - [`MigrationLockTimeout`] is `settings.migrations.lock_timeout_ms`,
//!   checked against [`MIN_MIGRATION_LOCK_TIMEOUT_MS`] and
//!   [`MAX_MIGRATION_LOCK_TIMEOUT_MS`].
//! - [`migrator_uri`] gives the URI of the migrator's pool,
//!   [`migrator_application_name`] the name of its sessions, and
//!   [`application_name_of`] the name that a URI gives its sessions.
//! - [`LockWait`], [`relation_kind`], [`blocking_pids`] and
//!   [`seen_in_time`] describe a wait that `pg_locks` showed, and
//!   [`SeenWait`] tells it apart from another wait, so that a read that came
//!   too late to see who held the lock keeps what an earlier one saw.
//! - [`gave_up_message`] is the error of a migration that waited in vain.

use std::time::Duration;

use chrono::{DateTime, Utc};
use url::Url;

use super::queue_setup::OPTIONS_PARAMETER;

/// The shortest bound, in milliseconds. Below it, a migration would give up
/// behind the short transactions of the running server, which hold their
/// locks for milliseconds.
pub const MIN_MIGRATION_LOCK_TIMEOUT_MS: u64 = 100;

/// The longest bound, in milliseconds. Every statement that conflicts with
/// the lock that a migration asks for can wait behind it for this long, an
/// admin's save or a sign-in among them, so it stays a short stall of the
/// requests that use the table.
pub const MAX_MIGRATION_LOCK_TIMEOUT_MS: u64 = 10_000;

/// The libpq connection parameter that names a session in
/// `pg_stat_activity.application_name`. sqlx reads it too: the last one in
/// a URI wins, over the `PGAPPNAME` of the process environment as well,
/// which sqlx starts from (sqlx-postgres 0.9.1 `src/options/parse.rs`,
/// `src/options/mod.rs` `new_without_pgpass`).
pub const APPLICATION_NAME_PARAMETER: &str = "application_name";

/// The start of the `application_name` of the migrator's sessions, which
/// [`migrator_application_name`] follows with the process id of
/// `db migrate`, so that `pg_stat_activity` shows them, to an operator and
/// to the watch of `backend3-cli`.
pub const MIGRATOR_APPLICATION_NAME: &str = "backend3-cli db migrate";

/// The most bytes of an `application_name` that PostgreSQL keeps
/// (`NAMEDATALEN` - 1). A longer name is cut, and a session would then
/// report another name than the one that the watch looks for.
pub const APPLICATION_NAME_MAX_BYTES: usize = 63;

/// The key of the bound, named in every message about it.
pub const MIGRATION_LOCK_TIMEOUT_MS_KEY: &str = "settings.migrations.lock_timeout_ms";

/// `settings.migrations.lock_timeout_ms`: how long each lock request of a
/// migration that `db migrate` applies may wait before the migration gives
/// up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MigrationLockTimeout(u16);

/// Why a value of `settings.migrations.lock_timeout_ms` is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum MigrationLockTimeoutError {
    /// The value lies outside [`MIN_MIGRATION_LOCK_TIMEOUT_MS`] to
    /// [`MAX_MIGRATION_LOCK_TIMEOUT_MS`].
    #[error(
        "is {0}; set a whole number of milliseconds from {MIN_MIGRATION_LOCK_TIMEOUT_MS} to \
         {MAX_MIGRATION_LOCK_TIMEOUT_MS}: every statement that conflicts with the lock that a \
         migration asks for, a write of its table and, for a change of the table's definition, \
         every read, waits behind the migration for this long, and PostgreSQL reads 0 as no \
         bound at all (ADR 0079)"
    )]
    OutOfRange(u64),
}

impl MigrationLockTimeout {
    /// Checks the configured bound.
    ///
    /// - `millis`: the configured number of milliseconds.
    ///
    /// # Errors
    ///
    /// [`MigrationLockTimeoutError::OutOfRange`] unless it is from
    /// [`MIN_MIGRATION_LOCK_TIMEOUT_MS`] to [`MAX_MIGRATION_LOCK_TIMEOUT_MS`].
    pub fn new(millis: u64) -> Result<Self, MigrationLockTimeoutError> {
        (MIN_MIGRATION_LOCK_TIMEOUT_MS..=MAX_MIGRATION_LOCK_TIMEOUT_MS)
            .contains(&millis)
            .then(|| u16::try_from(millis).ok())
            .flatten()
            .map(Self)
            .ok_or(MigrationLockTimeoutError::OutOfRange(millis))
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

    /// The value of the `options` connection parameter that sets
    /// `lock_timeout` to this bound in every session of a pool:
    /// `-c lock_timeout=<n>ms`. Nothing else: no `statement_timeout`, so that
    /// a migration that holds its locks and works is never cut short.
    #[must_use]
    pub fn option(self) -> String {
        format!("-c lock_timeout={}ms", self.millis())
    }
}

/// Why [`migrator_uri`] cannot add the bound to a URI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DatabaseUriError {
    /// The URI is not a URL. The parser's reason is kept, never the URI,
    /// which holds the database password.
    #[error(
        "the database URI (database.uri) is not a URL ({0}); `db migrate` connects to \
         PostgreSQL with a postgres:// URL"
    )]
    NotAUrl(url::ParseError),
}

/// The URI of the migrator's pool and the name that its sessions report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigratorUri {
    /// `database.uri` with the bound and the migrator's name, last.
    pub uri: String,
    /// The `application_name` of every session of a pool built from
    /// [`MigratorUri::uri`] ([`migrator_application_name`], which
    /// [`application_name_of`] reads back from the URI).
    pub application_name: String,
}

/// The `application_name` of the migrator's sessions in the process
/// `process_id`: [`MIGRATOR_APPLICATION_NAME`], a space and the process id,
/// such as `backend3-cli db migrate 4242`.
///
/// The process id keeps two `db migrate` that run at once apart, so that
/// each watches its own sessions only. The name is printable ASCII and at
/// most 34 bytes, well within [`APPLICATION_NAME_MAX_BYTES`], so PostgreSQL
/// reports it as it is: it cuts a longer name and escapes other characters.
///
/// - `process_id`: the process id of `db migrate`, `std::process::id()`.
#[must_use]
pub fn migrator_application_name(process_id: u32) -> String {
    format!("{MIGRATOR_APPLICATION_NAME} {process_id}")
}

/// `uri` with the parameters that bound the migrator's wait for a lock and
/// name its sessions.
///
/// - The `options` parameter, which sets `lock_timeout` to `bound` in every
///   session of the pool built from it ([`MigrationLockTimeout::option`]).
///   It comes after the parameters that the URI already has, so that a
///   `lock_timeout` that the URI sets, in its own `options` or elsewhere, is
///   overridden by this one: sqlx joins the `options` of a URI in their
///   order, after a `PGOPTIONS` of the process environment, PostgreSQL
///   applies them in that order, and the last setting of a name wins.
/// - `application_name` = [`migrator_application_name`] of `process_id`,
///   last, so that it replaces a name that the URI, or `PGAPPNAME`, gives:
///   the watch finds the migrator's sessions by it, and a name that the
///   server's sessions share, or another `db migrate`'s, would let it
///   report their waits as the migration's.
///
/// Everything else of the URI stays as it is: the scheme, the user, the
/// password, the host, the port, the database and the parameters it already
/// has, in their order.
///
/// - `uri`: `database.uri` of the command's configuration.
/// - `bound`: the checked bound.
/// - `process_id`: the process id of `db migrate`, for the name.
///
/// # Errors
///
/// [`DatabaseUriError::NotAUrl`] when `uri` is not a URL. Loco would refuse
/// it too, when it builds the pool.
pub fn migrator_uri(
    uri: &str,
    bound: MigrationLockTimeout,
    process_id: u32,
) -> Result<MigratorUri, DatabaseUriError> {
    let mut url = Url::parse(uri).map_err(DatabaseUriError::NotAUrl)?;
    let application_name = migrator_application_name(process_id);
    url.query_pairs_mut()
        .append_pair(OPTIONS_PARAMETER, &bound.option())
        .append_pair(APPLICATION_NAME_PARAMETER, &application_name);
    Ok(MigratorUri {
        uri: url.into(),
        application_name,
    })
}

/// The `application_name` that the sessions of a pool built from `uri`
/// report: the value of the URI's last `application_name` parameter, which
/// sqlx keeps. `None` when the URI is not a URL, or sets none or an empty
/// one, which names no session apart from the others.
///
/// - `uri`: a database URI, such as [`MigratorUri::uri`].
#[must_use]
pub fn application_name_of(uri: &str) -> Option<String> {
    Url::parse(uri).ok().and_then(|url| {
        url.query_pairs()
            .filter(|(name, _)| name == APPLICATION_NAME_PARAMETER)
            .last()
            .map(|(_, value)| value.into_owned())
            .filter(|value| !value.is_empty())
    })
}

/// A lock that a session of the migrator asked for and did not get, as
/// `pg_locks` showed it while the migrations ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockWait {
    /// `pg_locks.locktype`: `relation` for a table lock, `transactionid` for
    /// a row that another transaction changed, and so on.
    pub locktype: String,
    /// `pg_locks.mode`, such as `ShareRowExclusiveLock`.
    pub mode: String,
    /// The relation of a `relation` or `tuple` lock, as PostgreSQL names it
    /// (`regclass`: schema-qualified only when it is not on the search
    /// path); `None` for the other kinds.
    pub relation: Option<String>,
    /// `pg_class.relkind` of [`LockWait::relation`], such as `r` for a
    /// table ([`relation_kind`]).
    pub relkind: Option<String>,
    /// The sessions that held the lock or waited for it first, by process
    /// id, as `pg_blocking_pids` named them ([`blocking_pids`]). Empty when
    /// the read did not see them ([`SeenWait::after`]).
    pub blockers: Vec<i32>,
}

/// One read of `pg_locks`: the wait that it showed, and what tells that wait
/// apart from every other one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenWait {
    /// The process id of the session that waited (`pg_locks.pid`). A session
    /// waits for one lock at a time.
    pub pid: i32,
    /// When that session began to wait for the lock (`pg_locks.waitstart`).
    /// `None` for the moment that PostgreSQL takes to write it down after
    /// the wait began.
    pub since: Option<DateTime<Utc>>,
    /// The lock, and the sessions that held it as far as this read saw them.
    pub wait: LockWait,
}

impl SeenWait {
    /// This read, with the sessions that held the lock from `earlier` when
    /// this one saw none and both saw the same wait.
    ///
    /// A lock that is not granted has a holder, but a read can miss it.
    /// PostgreSQL lists the waiting locks first and answers
    /// `pg_blocking_pids` after that, and a wait that ends in between, as the
    /// wait of a migration that gives up does, is in the list with nobody who
    /// blocks it. Such a read is the last one of its wait, so without this
    /// it would replace the one that knew the holder, and the error would not
    /// name it.
    ///
    /// Only the same wait hands them on: the same session, waiting since the
    /// same instant for the same lock. The sessions that held up another
    /// wait, of the same table too, say nothing about this one, so then, and
    /// when either read does not know since when the session waited, the
    /// holder stays unknown, which [`describe`] says.
    ///
    /// - `earlier`: what the reads before this one saw, `None` when they saw
    ///   no wait.
    #[must_use]
    pub fn after(mut self, earlier: Option<&Self>) -> Self {
        if self.wait.blockers.is_empty()
            && let Some(earlier) = earlier.filter(|earlier| self.is_same_wait(earlier))
        {
            self.wait.blockers.clone_from(&earlier.wait.blockers);
        }
        self
    }

    /// Whether `other` is a read of the same wait: the session, the start of
    /// the wait, which both must know, and the lock, whoever held it.
    fn is_same_wait(&self, other: &Self) -> bool {
        // Every field by name, so that a new one has to be decided here.
        let LockWait {
            locktype,
            mode,
            relation,
            relkind: _,
            blockers: _,
        } = &self.wait;
        self.pid == other.pid
            && self.since.is_some()
            && self.since == other.since
            && *locktype == other.wait.locktype
            && *mode == other.wait.mode
            && *relation == other.wait.relation
    }
}

/// The word for a relation of `pg_class.relkind` `relkind`, for messages:
/// `table`, `index`, `sequence` and so on, and `relation` for a kind that
/// has no word here.
///
/// - `relkind`: the one-letter kind that PostgreSQL 18 stores.
#[must_use]
pub fn relation_kind(relkind: &str) -> &'static str {
    match relkind {
        "r" => "table",
        "p" => "partitioned table",
        "i" | "I" => "index",
        "S" => "sequence",
        "v" => "view",
        "m" => "materialized view",
        "f" => "foreign table",
        "t" => "TOAST table",
        "c" => "composite type",
        _ => "relation",
    }
}

/// The process ids of `text`, which `array_to_string(pg_blocking_pids(..),
/// ',')` wrote: numbers separated by commas. Anything that is not a
/// number is left out, so that a message never repeats it.
///
/// - `text`: the comma-separated list, empty when no session blocked.
#[must_use]
pub fn blocking_pids(text: &str) -> Vec<i32> {
    text.split(',')
        .filter_map(|pid| pid.trim().parse().ok())
        .collect()
}

/// Whether a wait last seen `since_seen` before the migration gave up is
/// the wait that it gave up on.
///
/// The wait that ended in `lock_not_available` lasted the whole bound and
/// ended when the migration gave up, so the watch saw it within the bound
/// before that moment; an earlier wait of the same run ended before that one
/// began, at least the bound before it. A wait seen longer ago is therefore
/// another one, and the message names none rather than a wrong one.
///
/// - `since_seen`: the time from the last poll that showed the wait to the
///   moment when the command failed.
/// - `bound`: the bound that the migrations waited.
#[must_use]
pub fn seen_in_time(since_seen: Duration, bound: MigrationLockTimeout) -> bool {
    since_seen < bound.duration()
}

/// What `wait` was a wait for, in words: its mode, what it locks and who
/// held it, such as "`ShareRowExclusiveLock` on the table users, which the
/// session with pid 4242 held". A holder that was not seen is called that,
/// so that the message never reads as if there was none.
///
/// - `wait`: the wait that `pg_locks` showed.
#[must_use]
pub fn describe(wait: &LockWait) -> String {
    let kind = relation_kind(wait.relkind.as_deref().unwrap_or_default());
    let target = match (wait.locktype.as_str(), wait.relation.as_deref()) {
        ("relation", Some(name)) => format!("the {kind} {name}"),
        ("tuple", Some(name)) => format!("a row of the {kind} {name}"),
        ("transactionid", _) => "a row that another transaction changed".to_owned(),
        ("virtualxid", _) => "the end of another transaction".to_owned(),
        ("advisory", _) => "an advisory lock".to_owned(),
        (locktype, _) => format!("a lock of type {locktype}"),
    };
    let held = match wait.blockers.as_slice() {
        [] => ", which another session held (its pid was not seen; pg_locks and \
               pg_stat_activity show the sessions that hold locks)"
            .to_owned(),
        [pid] => format!(", which the session with pid {pid} held"),
        pids => format!(
            ", which the sessions with pids {} held",
            pids.iter()
                .map(i32::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        ),
    };
    format!("{mode} on {target}{held}", mode = wait.mode)
}

/// The error of a migration that waited `bound` for a lock in vain: which
/// migration, which lock on which table, who held it, why it stopped, what
/// it left behind and what to do.
///
/// - `migration`: the name of the migration that gave up, the first that
///   `seaql_migrations` does not record; `None` when it could not be read.
/// - `wait`: the lock that it waited for, when the watch of `pg_locks` saw
///   it ([`seen_in_time`]).
/// - `bound`: the bound that it waited.
/// - `cause`: PostgreSQL's refusal as Loco returned it, "canceling statement
///   due to lock timeout", which names no value of a row.
#[must_use]
pub fn gave_up_message(
    migration: Option<&str>,
    wait: Option<&LockWait>,
    bound: MigrationLockTimeout,
    cause: &str,
) -> String {
    let migration = migration.map_or_else(
        || "the first pending migration (`db status` lists it)".to_owned(),
        |name| format!("the migration {name}"),
    );
    let wait = wait.map_or_else(
        || {
            "The lock that it waited for was not seen; pg_locks and pg_stat_activity show the \
             sessions that hold locks on the tables that the migration changes"
                .to_owned()
        },
        |wait| format!("It waited for {}", describe(wait)),
    );
    format!(
        "{migration} waited {millis} ms ({MIGRATION_LOCK_TIMEOUT_MS_KEY}) for a lock in vain and \
         gave up ({cause}). {wait}: an open transaction that wrote the table or, when the \
         migration changes the table's definition, one that read it, or a pg_dump of the \
         database. It stopped waiting so that the statements that queue behind its request do \
         not wait any longer (ADR 0079). Its transaction rolled back: the database is as it was \
         before this migration, which seaql_migrations does not record, and the migrations \
         before it stay applied. Run `db migrate` again once that session has ended; \
         production's migrate Job tries again by itself",
        millis = bound.millis(),
    )
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn bound(millis: u64) -> MigrationLockTimeout {
        MigrationLockTimeout::new(millis).expect("a bound in range")
    }

    fn pairs(uri: &str) -> Vec<(String, String)> {
        Url::parse(uri)
            .expect("a URL")
            .query_pairs()
            .into_owned()
            .collect()
    }

    fn users_wait(blockers: Vec<i32>) -> LockWait {
        LockWait {
            locktype: "relation".to_owned(),
            mode: "ShareRowExclusiveLock".to_owned(),
            relation: Some("users".to_owned()),
            relkind: Some("r".to_owned()),
            blockers,
        }
    }

    /// What [`describe`] says of a holder that no read saw.
    const NOT_SEEN: &str = ", which another session held (its pid was not seen; pg_locks and \
                            pg_stat_activity show the sessions that hold locks)";

    /// One read of the wait of session 17 for `users`, which began
    /// `since_ms` milliseconds after the epoch, with the holders that it saw.
    fn read_of(since_ms: Option<i64>, blockers: &[i32]) -> SeenWait {
        SeenWait {
            pid: 17,
            since: since_ms
                .map(|millis| DateTime::from_timestamp_millis(millis).expect("in range")),
            wait: users_wait(blockers.to_vec()),
        }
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
                MigrationLockTimeout::new(millis),
                Err(MigrationLockTimeoutError::OutOfRange(millis))
            );
        }
    }

    #[test]
    fn the_refusal_says_what_to_set_and_why() {
        let message = MigrationLockTimeoutError::OutOfRange(0).to_string();
        assert!(
            message.starts_with("is 0; set a whole number of milliseconds from 100 to 10000"),
            "{message}"
        );
        assert!(
            message.contains("PostgreSQL reads 0 as no bound"),
            "{message}"
        );
        assert!(message.contains("ADR 0079"), "{message}");
    }

    #[test]
    fn the_option_sets_lock_timeout_and_nothing_else() {
        assert_eq!(bound(2000).option(), "-c lock_timeout=2000ms");
        assert_eq!(bound(100).option(), "-c lock_timeout=100ms");
        assert!(!bound(10_000).option().contains("statement_timeout"));
    }

    #[test]
    fn the_migrator_s_uri_gets_the_bound_and_its_name_last() {
        let migrator = migrator_uri(
            "postgres://loco:loco@127.0.0.1:5432/backend3_development",
            bound(2000),
            4242,
        )
        .expect("a URL");
        assert_eq!(
            migrator.uri,
            "postgres://loco:loco@127.0.0.1:5432/backend3_development\
             ?options=-c+lock_timeout%3D2000ms&application_name=backend3-cli+db+migrate+4242"
        );
        assert_eq!(migrator.application_name, "backend3-cli db migrate 4242");
        assert_eq!(
            application_name_of(&migrator.uri).as_deref(),
            Some("backend3-cli db migrate 4242")
        );

        // An `options` of the URI's own stays, before this one: the last
        // setting of a name wins.
        let migrator = migrator_uri(
            "postgres://loco:loco@localhost/db?sslmode=disable&options=-c%20lock_timeout%3D0",
            bound(500),
            7,
        )
        .expect("a URL");
        assert_eq!(
            pairs(&migrator.uri),
            [
                ("sslmode".to_owned(), "disable".to_owned()),
                ("options".to_owned(), "-c lock_timeout=0".to_owned()),
                ("options".to_owned(), "-c lock_timeout=500ms".to_owned()),
                (
                    "application_name".to_owned(),
                    "backend3-cli db migrate 7".to_owned()
                ),
            ]
        );
    }

    #[test]
    fn the_migrator_s_name_replaces_one_that_the_uri_gives() {
        // The server's sessions may share a name of `database.uri`, so the
        // migrator's own comes last and wins (sqlx keeps the last one).
        let migrator = migrator_uri(
            "postgres://loco:loco@localhost/db?application_name=first&application_name=server",
            bound(2000),
            31,
        )
        .expect("a URL");
        assert_eq!(migrator.application_name, "backend3-cli db migrate 31");
        assert_eq!(
            pairs(&migrator.uri),
            [
                ("application_name".to_owned(), "first".to_owned()),
                ("application_name".to_owned(), "server".to_owned()),
                ("options".to_owned(), "-c lock_timeout=2000ms".to_owned()),
                (
                    "application_name".to_owned(),
                    "backend3-cli db migrate 31".to_owned()
                ),
            ]
        );
        assert_eq!(
            application_name_of(&migrator.uri),
            Some(migrator.application_name)
        );
    }

    #[test]
    fn each_process_names_its_migrator_apart() {
        assert_eq!(migrator_application_name(0), "backend3-cli db migrate 0");
        assert_eq!(
            migrator_application_name(4_194_304),
            "backend3-cli db migrate 4194304"
        );
        assert_eq!(
            migrator_application_name(u32::MAX),
            "backend3-cli db migrate 4294967295"
        );
        assert_ne!(migrator_application_name(1), migrator_application_name(2));
        // The longest name fits in what PostgreSQL keeps.
        assert!(migrator_application_name(u32::MAX).len() <= APPLICATION_NAME_MAX_BYTES);
    }

    #[test]
    fn the_name_of_a_uri_is_its_last_non_empty_one() {
        for (uri, name) in [
            ("postgres://localhost/db", None),
            ("postgres://localhost/db?application_name=", None),
            ("postgres://localhost/db?application_name=a", Some("a")),
            (
                "postgres://localhost/db?application_name=a&x=1&application_name=b+c",
                Some("b c"),
            ),
            ("not a url", None),
        ] {
            assert_eq!(application_name_of(uri).as_deref(), name, "{uri}");
        }
    }

    #[test]
    fn a_password_and_a_socket_directory_stay_as_they_are() {
        let migrator = migrator_uri(
            "postgresql://user:p%40ss%2Fw%3Ard@%2Fvar%2Frun%2Fpostgresql/db#tail",
            bound(1000),
            1,
        )
        .expect("a URL");
        let url = Url::parse(&migrator.uri).expect("a URL");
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
            let error = migrator_uri(uri, bound(2000), 1).expect_err(uri);
            let message = error.to_string();
            assert!(
                message.starts_with("the database URI (database.uri) is not a URL ("),
                "{message}"
            );
            assert!(!message.contains("secret"), "{message}");
        }
    }

    #[test]
    fn every_kind_of_relation_has_its_word() {
        for (relkind, word) in [
            ("r", "table"),
            ("p", "partitioned table"),
            ("i", "index"),
            ("I", "index"),
            ("S", "sequence"),
            ("v", "view"),
            ("m", "materialized view"),
            ("f", "foreign table"),
            ("t", "TOAST table"),
            ("c", "composite type"),
            ("", "relation"),
            ("R", "relation"),
            ("rr", "relation"),
        ] {
            assert_eq!(relation_kind(relkind), word, "{relkind:?}");
        }
    }

    #[test]
    fn the_blocking_pids_are_read_and_nothing_else() {
        assert_eq!(blocking_pids(""), Vec::<i32>::new());
        assert_eq!(blocking_pids("4242"), [4242]);
        assert_eq!(blocking_pids("4242,17"), [4242, 17]);
        assert_eq!(blocking_pids(" 1 , 2 "), [1, 2]);
        assert_eq!(blocking_pids("1,x,,3"), [1, 3]);
    }

    #[test]
    fn a_wait_is_the_last_one_only_within_the_bound() {
        let bound = bound(2000);
        assert!(seen_in_time(Duration::ZERO, bound));
        assert!(seen_in_time(Duration::from_millis(1999), bound));
        assert!(!seen_in_time(Duration::from_millis(2000), bound));
        assert!(!seen_in_time(Duration::from_secs(60), bound));
    }

    #[test]
    fn a_read_without_the_holder_keeps_the_one_that_an_earlier_read_of_the_wait_saw() {
        // The last read of a wait that ends while PostgreSQL answers it: the
        // lock is still listed, and nobody blocks it any more.
        let first = read_of(Some(1000), &[4242]).after(None);
        assert_eq!(first, read_of(Some(1000), &[4242]));
        let last = read_of(Some(1000), &[]).after(Some(&first));
        assert_eq!(last, read_of(Some(1000), &[4242]));
        // Also after several such reads.
        let again = read_of(Some(1000), &[]).after(Some(&last));
        assert_eq!(again.wait.blockers, [4242]);
        // A read that saw the holders itself is newer than the earlier one.
        let newer = read_of(Some(1000), &[7, 8]).after(Some(&first));
        assert_eq!(newer.wait.blockers, [7, 8]);
        // No read of the wait saw them.
        let unknown = read_of(Some(1000), &[]);
        assert_eq!(unknown.clone().after(None), unknown);
        assert_eq!(unknown.clone().after(Some(&unknown)), unknown);
    }

    #[test]
    fn the_holder_of_another_wait_is_never_named() {
        let earlier = read_of(Some(1000), &[4242]);
        let last = |change: fn(&mut SeenWait)| {
            let mut last = read_of(Some(1000), &[]);
            change(&mut last);
            last
        };
        for (case, last) in [
            ("a later wait for the same lock", read_of(Some(1001), &[])),
            ("another session", last(|seen| seen.pid = 18)),
            (
                "another table",
                last(|seen| seen.wait.relation = Some("posts".to_owned())),
            ),
            ("no table", last(|seen| seen.wait.relation = None)),
            (
                "another mode",
                last(|seen| seen.wait.mode = "AccessExclusiveLock".to_owned()),
            ),
            (
                "another kind of lock",
                last(|seen| seen.wait.locktype = "tuple".to_owned()),
            ),
            ("a start that is not known", read_of(None, &[])),
        ] {
            assert_eq!(last.clone().after(Some(&earlier)), last, "{case}");
        }
        // Two unknown starts are not the same one.
        let unknown = read_of(None, &[]);
        let earlier = read_of(None, &[4242]);
        assert_eq!(unknown.clone().after(Some(&earlier)), unknown);
    }

    #[test]
    fn a_wait_names_its_lock_its_table_and_who_held_it() {
        assert_eq!(
            describe(&users_wait(vec![4242])),
            "ShareRowExclusiveLock on the table users, which the session with pid 4242 held"
        );
        assert_eq!(
            describe(&users_wait(vec![1, 2, 3])),
            "ShareRowExclusiveLock on the table users, which the sessions with pids 1, 2, 3 held"
        );
        assert_eq!(
            describe(&users_wait(Vec::new())),
            format!("ShareRowExclusiveLock on the table users{NOT_SEEN}")
        );
        for (locktype, relation, relkind, target) in [
            (
                "relation",
                Some("users_email_key"),
                Some("i"),
                "the index users_email_key",
            ),
            ("relation", Some("x"), None, "the relation x"),
            (
                "tuple",
                Some("posts"),
                Some("r"),
                "a row of the table posts",
            ),
            (
                "transactionid",
                None,
                None,
                "a row that another transaction changed",
            ),
            ("virtualxid", None, None, "the end of another transaction"),
            ("advisory", None, None, "an advisory lock"),
            ("object", None, None, "a lock of type object"),
            ("relation", None, None, "a lock of type relation"),
        ] {
            let wait = LockWait {
                locktype: locktype.to_owned(),
                mode: "ShareLock".to_owned(),
                relation: relation.map(str::to_owned),
                relkind: relkind.map(str::to_owned),
                blockers: Vec::new(),
            };
            assert_eq!(describe(&wait), format!("ShareLock on {target}{NOT_SEEN}"));
        }
    }

    #[test]
    fn the_error_names_the_migration_the_table_and_the_bound() {
        let wait = users_wait(vec![4242]);
        let message = gave_up_message(
            Some("m20261211_030000_events"),
            Some(&wait),
            bound(2000),
            "Execution Error: canceling statement due to lock timeout",
        );
        assert!(
            message.starts_with(
                "the migration m20261211_030000_events waited 2000 ms \
                 (settings.migrations.lock_timeout_ms) for a lock in vain and gave up \
                 (Execution Error: canceling statement due to lock timeout). It waited for \
                 ShareRowExclusiveLock on the table users, which the session with pid 4242 held: "
            ),
            "{message}"
        );
        for part in [
            "a pg_dump of the database",
            "(ADR 0079)",
            "Its transaction rolled back: the database is as it was before this migration, \
             which seaql_migrations does not record, and the migrations before it stay applied",
            "Run `db migrate` again once that session has ended",
        ] {
            assert!(message.contains(part), "{part}: {message}");
        }
    }

    #[test]
    fn the_error_says_what_it_could_not_see() {
        let message = gave_up_message(None, None, bound(100), "lock timeout");
        assert!(
            message.starts_with(
                "the first pending migration (`db status` lists it) waited 100 ms \
                 (settings.migrations.lock_timeout_ms) for a lock in vain"
            ),
            "{message}"
        );
        assert!(
            message.contains("The lock that it waited for was not seen; pg_locks"),
            "{message}"
        );
    }

    /// A URL of the shapes that `DATABASE_URL` takes: a user, a password
    /// with characters that need encoding, a host or address, a port, a
    /// database and some parameters, `application_name` among them now and
    /// then.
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
            proptest::collection::vec(
                (
                    prop_oneof![Just("application_name".to_owned()), "[a-z_]{1,8}"],
                    "[ -~]{0,12}",
                ),
                0..4,
            ),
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
    /// run, as in `queue_setup`'s tests.
    fn millis() -> impl Strategy<Value = u64> {
        prop_oneof![
            (MIN_MIGRATION_LOCK_TIMEOUT_MS - 2)..=(MIN_MIGRATION_LOCK_TIMEOUT_MS + 2),
            (MAX_MIGRATION_LOCK_TIMEOUT_MS - 2)..=(MAX_MIGRATION_LOCK_TIMEOUT_MS + 2),
            0..=(2 * MAX_MIGRATION_LOCK_TIMEOUT_MS),
            any::<u64>(),
        ]
    }

    /// A wait as `pg_locks` may show it.
    fn lock_wait() -> impl Strategy<Value = LockWait> {
        (
            prop_oneof![
                Just("relation".to_owned()),
                Just("tuple".to_owned()),
                Just("transactionid".to_owned()),
                "[a-z]{1,12}",
            ],
            "[A-Za-z]{1,24}",
            proptest::option::of("[a-z_][a-z0-9_.\"]{0,20}"),
            proptest::option::of("[a-zA-Z]"),
            proptest::collection::vec(1_i32.., 0..4),
        )
            .prop_map(|(locktype, mode, relation, relkind, blockers)| LockWait {
                locktype,
                mode,
                relation,
                relkind,
                blockers,
            })
    }

    /// A read of the watch, from few enough sessions, starts and locks that
    /// two of them are often of the same wait.
    fn seen_wait() -> impl Strategy<Value = SeenWait> {
        (
            1_i32..3,
            proptest::option::of(0_i64..2),
            prop_oneof![Just("relation"), Just("tuple")],
            prop_oneof![Just(None), Just(Some("users")), Just(Some("posts"))],
            proptest::collection::vec(1_i32..6, 0..3),
        )
            .prop_map(|(pid, since, locktype, relation, blockers)| SeenWait {
                pid,
                since: since.and_then(DateTime::from_timestamp_millis),
                wait: LockWait {
                    locktype: locktype.to_owned(),
                    relation: relation.map(str::to_owned),
                    ..users_wait(blockers)
                },
            })
    }

    proptest! {
        #[test]
        fn a_read_is_kept_as_it_is_but_for_a_holder_that_it_did_not_see(
            earlier in proptest::option::of(seen_wait()),
            last in seen_wait(),
        ) {
            let merged = last.clone().after(earlier.as_ref());
            // The lock, the session and the start are always the last read's.
            let without_holders = |seen: &SeenWait| SeenWait {
                wait: LockWait { blockers: Vec::new(), ..seen.wait.clone() },
                ..seen.clone()
            };
            prop_assert_eq!(without_holders(&merged), without_holders(&last));
            // The holders are its own or, when it saw none, those of an
            // earlier read of the same wait.
            let same_wait = |earlier: &SeenWait| {
                last.since.is_some() && without_holders(earlier) == without_holders(&last)
            };
            let expected = match &earlier {
                Some(earlier) if last.wait.blockers.is_empty() && same_wait(earlier) => {
                    &earlier.wait.blockers
                }
                _ => &last.wait.blockers,
            };
            prop_assert_eq!(&merged.wait.blockers, expected);
        }

        #[test]
        fn the_bound_is_accepted_exactly_in_its_range(millis in millis()) {
            let accepted = MigrationLockTimeout::new(millis).is_ok();
            prop_assert_eq!(
                accepted,
                (MIN_MIGRATION_LOCK_TIMEOUT_MS..=MAX_MIGRATION_LOCK_TIMEOUT_MS).contains(&millis)
            );
            if let Ok(bound) = MigrationLockTimeout::new(millis) {
                prop_assert_eq!(bound.millis(), millis);
                prop_assert_eq!(bound.option(), format!("-c lock_timeout={millis}ms"));
            }
        }

        #[test]
        fn only_the_parameters_are_added(
            uri in database_url(),
            millis in MIN_MIGRATION_LOCK_TIMEOUT_MS..=MAX_MIGRATION_LOCK_TIMEOUT_MS,
            process_id in any::<u32>(),
        ) {
            let before = Url::parse(&uri).expect("a URL");
            let migrator = migrator_uri(&uri, bound(millis), process_id).expect("a URL");
            let after = Url::parse(&migrator.uri).expect("the result is a URL");
            prop_assert_eq!(after.scheme(), before.scheme());
            prop_assert_eq!(after.username(), before.username());
            prop_assert_eq!(after.password(), before.password());
            prop_assert_eq!(after.host_str(), before.host_str());
            prop_assert_eq!(after.port(), before.port());
            prop_assert_eq!(after.path(), before.path());
            prop_assert_eq!(after.fragment(), before.fragment());
            let name = migrator_application_name(process_id);
            let mut expected: Vec<(String, String)> =
                before.query_pairs().into_owned().collect();
            expected.push((OPTIONS_PARAMETER.to_owned(), format!("-c lock_timeout={millis}ms")));
            expected.push((APPLICATION_NAME_PARAMETER.to_owned(), name.clone()));
            prop_assert_eq!(pairs(&migrator.uri), expected);
            // The name watched is the one that the sessions report, whatever
            // name the URI gave.
            prop_assert_eq!(
                application_name_of(&migrator.uri),
                Some(migrator.application_name.clone())
            );
            prop_assert_eq!(migrator.application_name, name);
        }

        #[test]
        fn the_migrator_s_name_is_one_that_postgresql_reports_as_it_is(
            process_id in any::<u32>(),
            other in any::<u32>(),
        ) {
            let name = migrator_application_name(process_id);
            // PostgreSQL keeps 63 bytes and escapes what is not printable
            // ASCII; this name is neither cut nor escaped.
            prop_assert!(name.len() <= APPLICATION_NAME_MAX_BYTES);
            prop_assert!(name.bytes().all(|byte| (b' '..=b'~').contains(&byte)));
            let start = format!("{MIGRATOR_APPLICATION_NAME} ");
            prop_assert!(name.starts_with(&start));
            let digits = process_id.to_string();
            prop_assert_eq!(name.strip_prefix(&start), Some(digits.as_str()));
            prop_assert_eq!(name == migrator_application_name(other), process_id == other);
        }

        #[test]
        fn every_relkind_gets_a_word(relkind in "\\PC{0,3}") {
            let word = relation_kind(&relkind);
            prop_assert!([
                "table", "partitioned table", "index", "sequence", "view",
                "materialized view", "foreign table", "TOAST table", "composite type",
                "relation",
            ]
            .contains(&word));
        }

        #[test]
        fn the_pids_written_are_the_pids_read(pids in proptest::collection::vec(any::<i32>(), 0..6)) {
            let text = pids.iter().map(i32::to_string).collect::<Vec<_>>().join(",");
            prop_assert_eq!(blocking_pids(&text), pids);
        }

        #[test]
        fn text_without_a_digit_gives_no_pid(text in "[^0-9]{0,24}") {
            prop_assert_eq!(blocking_pids(&text), Vec::<i32>::new());
        }

        #[test]
        fn at_most_one_pid_comes_from_each_piece(text in "[0-9a-z, +-]{0,24}") {
            let pieces = text.split(',').count();
            prop_assert!(blocking_pids(&text).len() <= pieces);
        }

        #[test]
        fn a_wait_is_current_exactly_within_the_bound(
            since in 0_u64..30_000,
            millis in MIN_MIGRATION_LOCK_TIMEOUT_MS..=MAX_MIGRATION_LOCK_TIMEOUT_MS,
        ) {
            prop_assert_eq!(
                seen_in_time(Duration::from_millis(since), bound(millis)),
                since < millis
            );
        }

        #[test]
        fn the_error_always_names_the_bound_its_key_and_what_was_seen(
            migration in proptest::option::of("m[0-9]{8}_[0-9]{6}_[a-z_]{1,12}"),
            wait in proptest::option::of(lock_wait()),
            millis in MIN_MIGRATION_LOCK_TIMEOUT_MS..=MAX_MIGRATION_LOCK_TIMEOUT_MS,
        ) {
            let message = gave_up_message(
                migration.as_deref(),
                wait.as_ref(),
                bound(millis),
                "canceling statement due to lock timeout",
            );
            let waited = format!("waited {millis} ms ({MIGRATION_LOCK_TIMEOUT_MS_KEY})");
            prop_assert!(message.contains(&waited));
            prop_assert!(message.contains("(ADR 0079)"));
            if let Some(migration) = &migration {
                let named = format!("the migration {migration} ");
                prop_assert!(message.starts_with(&named));
            }
            match &wait {
                Some(wait) => {
                    prop_assert!(message.contains(&describe(wait)));
                    prop_assert!(message.contains(&wait.mode));
                    if wait.locktype == "relation"
                        && let Some(relation) = &wait.relation
                    {
                        prop_assert!(message.contains(relation.as_str()));
                    }
                    for pid in &wait.blockers {
                        prop_assert!(message.contains(&pid.to_string()));
                    }
                }
                None => prop_assert!(message.contains("was not seen")),
            }
        }
    }
}
