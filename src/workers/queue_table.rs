//! Loco's job queue table, `pg_loco_queue`, set up by `db migrate` as a start
//! sets it up (ADR 0075), with a bound on its wait for a lock (ADR 0076).
//!
//! loco-rs 1.4.0 creates the table only in the Postgres queue's set-up
//! (`src/bgworker/pg.rs`, `initialize_database`), which a starting process
//! runs, in every start mode (`src/boot.rs`, `create_app`, through
//! `bgworker::converge`). The migrations never create it (ADR 0016 §3,
//! ADR 0009). Without this module, a database that is recreated and migrated
//! while backend3 runs would have no queue table until the next start: every
//! `/_readiness` answers 503 without it, because Loco's queue ping reads the
//! table, and the `jobs` commands of the housekeeping cron jobs fail. So
//! `backend3-cli` runs the same set-up right after Loco has run `db migrate`
//! without an error (`src/bin/main.rs`, `domain::cli_guard::db_migrate`).
//!
//! The set-up is Loco's own, never a copy of its DDL: [`set_up_queue_table`]
//! builds the queue that a start of the same configuration builds
//! (`bgworker::create_queue_provider`, from the same `workers` and `queue`
//! sections) and calls its `setup`, the call that `bgworker::converge` makes
//! at a start. A Loco upgrade that changes the table therefore changes both
//! at once, and backend3 keeps no second schema of it. Loco runs the set-up
//! in one transaction under an advisory lock and only adds what is missing,
//! so it changes nothing on a table that a start or an earlier run has set
//! up, waits for a start that sets it up at the same moment, and never
//! touches the jobs. It is deliberately not `converge`, which also empties
//! the queue when `queue.dangerously_flush` is on: that is a start's choice,
//! never a migration's.
//!
//! **The bounded wait (ADR 0076).** Loco's set-up runs `ALTER TABLE ... ADD
//! COLUMN IF NOT EXISTS` every time, which takes an `ACCESS EXCLUSIVE` lock
//! on the table even when nothing changes, and PostgreSQL queues every later
//! reader of the table behind that request while it waits. `db migrate`
//! runs before every deployment, with or without a pending migration, so
//! [`set_up_queue_table`] gives the queue it builds a URI whose sessions
//! carry `lock_timeout` (`domain::queue_setup::with_lock_timeout`,
//! `settings.job_queue.setup_lock_timeout_ms`). The set-up then waits at most
//! that long for the table's lock, and for the advisory lock while another
//! process sets the table up, and gives up with PostgreSQL's
//! `lock_not_available`, which [`set_up_queue_table`] turns into an error
//! that names the lock, the bound and the likely holders. The set-up's
//! transaction rolls back, so the table stays as it was. The bound sits on
//! that one pool, which this module opens and drops: the pools of running
//! processes, whose workers and readiness ping share one pool, keep their
//! own settings. A start's own set-up stays Loco's.
//!
//! It gives up once and does not try again by itself: every attempt holds
//! the readers up once more, and a retry already happens outside it
//! (production's migrate Job tries a few times over some minutes, and a
//! later `db migrate` or the next start sets the table up; ADR 0076 §2).
//!
//! Loco's CLI has no hook after a command: `loco_rs::cli::main` builds its
//! context, runs the command and returns, and `Hooks` has no method for the
//! `db` commands. So [`after_db_migrate`] loads the configuration a second
//! time and opens the queue's own pool once more, which costs a moment and
//! one or two connections for the length of the set-up.

use loco_rs::{
    Error, Result,
    app::Hooks,
    bgworker::create_queue_provider,
    config::{Config, QueueConfig, WorkerMode},
    environment::Environment,
};

use crate::{
    app::App,
    domain::queue_setup::{SetupLockTimeout, gave_up_on_a_lock, with_lock_timeout},
    models::database_failure,
    settings::{SETUP_LOCK_TIMEOUT_MS_KEY, Settings},
};

/// What [`set_up_queue_table`] found to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueTable {
    /// The configuration runs the Postgres queue, and its table is set up as
    /// a start sets it up.
    SetUp,
    /// The configuration runs no queue (`workers.mode` is not
    /// `BackgroundQueue`, as in the test and e2e configurations, which run
    /// jobs inline), so a start sets none up either, and nothing was done.
    NoQueue,
}

/// Sets up the job queue's table of `config` with Loco's own set-up, as a
/// start of the same configuration does, without emptying the queue, and
/// waits at most `bound` for each lock that the set-up takes.
///
/// - `config`: the loaded configuration. Its `workers.mode` and `queue`
///   section decide, as they decide for a start: only `BackgroundQueue` has
///   a queue, and the table goes into the database of `queue.uri`.
/// - `bound`: how long the set-up waits for a lock,
///   `settings.job_queue.setup_lock_timeout_ms` of the same configuration
///   (ADR 0076). It goes into the URI of the set-up's own pool only.
///
/// # Errors
///
/// - Loco's error when it cannot build the queue: `workers.mode` is
///   `BackgroundQueue` but the configuration has no `queue` section, or the
///   queue's pool cannot connect within `queue.connect_timeout`; and the
///   refusal of a `queue.uri` that is not a URL.
/// - An [`Error::Message`] that names the lock and the bound when the
///   set-up waited `bound` for a lock in vain (PostgreSQL's
///   `lock_not_available`, [`lock_wait_message`]). The set-up's
///   transaction rolled back, so the table is as it was.
/// - Loco's error when its set-up fails otherwise, for example on a
///   read-only database, or on an older table whose job ids are not unique,
///   to which it cannot add the primary key.
pub async fn set_up_queue_table(config: &Config, bound: SetupLockTimeout) -> Result<QueueTable> {
    let config = with_bounded_queue(config, bound)?;
    let Some(queue) = create_queue_provider(&config).await? else {
        return Ok(QueueTable::NoQueue);
    };
    // `Queue::setup`, not `bgworker::converge`: the latter would also empty
    // the queue when `queue.dangerously_flush` is on (the module
    // documentation). The queue and its pool go when `queue` is dropped.
    match queue.setup().await {
        Ok(()) => Ok(QueueTable::SetUp),
        Err(error) if gave_up_waiting(&error) => {
            Err(Error::Message(lock_wait_message(bound, &error)))
        }
        Err(error) => Err(error),
    }
}

/// `config` with `bound` in the URI of its Postgres queue, when it runs one;
/// otherwise `config` as it is, because no queue is built from it.
///
/// - `config`: the loaded configuration.
/// - `bound`: how long each session of the queue's pool waits for a lock.
///
/// # Errors
///
/// The refusal of a `queue.uri` that is not a URL, which never quotes the
/// URI, because it holds the database password.
fn with_bounded_queue(config: &Config, bound: SetupLockTimeout) -> Result<Config> {
    let mut config = config.clone();
    if config.workers.mode == WorkerMode::BackgroundQueue
        && let Some(QueueConfig::Postgres(queue)) = &mut config.queue
    {
        queue.uri = with_lock_timeout(&queue.uri, bound).map_err(Error::wrap)?;
    }
    Ok(config)
}

/// Whether `error`, from Loco's set-up, is PostgreSQL's `lock_not_available`:
/// a statement of the set-up waited longer than its `lock_timeout`.
///
/// - `error`: what `Queue::setup` returned. Loco boxes the driver's error
///   into an `Error::Any`, whose chain `models::database_failure` follows.
///   `workers::migration_locks` asks the same of what Loco's `db migrate`
///   returned, an `Error::DB` (ADR 0079).
pub(crate) fn gave_up_waiting(error: &Error) -> bool {
    database_failure::of_error(error)
        .and_then(|failure| failure.sqlstate)
        .is_some_and(|sqlstate| gave_up_on_a_lock(sqlstate.as_str()))
}

/// The error of a set-up that waited `bound` for a lock in vain: which locks
/// it waits for, who may hold them, why it stops waiting, and that it
/// changed nothing.
///
/// - `bound`: the bound that the set-up waited.
/// - `error`: PostgreSQL's refusal, as Loco returned it; its text names no
///   value of a row ("canceling statement due to lock timeout").
fn lock_wait_message(bound: SetupLockTimeout, error: &Error) -> String {
    format!(
        "the set-up waited {millis} ms ({SETUP_LOCK_TIMEOUT_MS_KEY}) for a lock in vain and gave \
         up ({error}). It takes an ACCESS EXCLUSIVE lock on pg_loco_queue, after the advisory \
         lock that keeps two set-ups apart, and another session held one of them longer: an open \
         transaction that read or wrote the table, a pg_dump of the database, or the set-up of a \
         starting process (pg_locks and pg_stat_activity show the session). It stops waiting so \
         that the readers of pg_loco_queue, /_readiness among them, do not wait behind it any \
         longer (ADR 0076); its transaction rolled back, and the table is as it was",
        millis = bound.millis(),
    )
}

/// Sets up the job queue's table of `config` as [`set_up_queue_table`] does,
/// with the bound that `config` itself sets:
/// `settings.job_queue.setup_lock_timeout_ms` (ADR 0076).
///
/// [`after_db_migrate`] runs the set-up through this function, so that the
/// configuration of the command's environment, and nothing else, decides
/// how long the set-up waits for a lock. `tests/workers/queue_table.rs`
/// runs it with a bound that no committed configuration has, to show that.
///
/// - `config`: the loaded configuration. Its `settings` section gives the
///   bound; its `workers.mode` and `queue` section decide whether and where
///   a table is set up, as for [`set_up_queue_table`].
///
/// # Errors
///
/// - An [`Error::Message`] with the refusal of `config`'s `settings`
///   section, which names the key, when it has no valid bound (or is
///   otherwise invalid). Nothing has connected to the database then.
/// - [`set_up_queue_table`]'s errors.
pub async fn set_up_as_configured(config: &Config) -> Result<QueueTable> {
    let settings = Settings::from_section(config.settings.as_ref()).map_err(Error::msg)?;
    set_up_queue_table(config, settings.job_queue.setup_lock_timeout_ms).await
}

/// Sets up the job queue's table after `db migrate` (`src/bin/main.rs`,
/// ADR 0075), with the bound of ADR 0076, and logs what it did.
///
/// - `environment`: the environment in which Loco ran the command, from its
///   `-e` option or the ambient one, as Loco resolves it. Its configuration
///   is loaded through `App::load_config`, with every check of an entry
///   point, and its `settings.job_queue.setup_lock_timeout_ms` bounds the
///   set-up's wait for a lock ([`set_up_as_configured`]).
///
/// # Errors
///
/// Returns an [`Error::Message`] that says that the migrations stay applied,
/// gives the cause (a refused configuration or [`set_up_queue_table`]'s
/// error), and says how to set the table up once the cause is fixed.
pub async fn after_db_migrate(environment: &Environment) -> Result<QueueTable> {
    let outcome = match App::load_config(environment).await {
        Ok(config) => set_up_as_configured(&config).await,
        Err(error) => Err(error),
    };
    match outcome {
        Ok(QueueTable::SetUp) => {
            tracing::info!("set up the job queue's table pg_loco_queue, as a start does");
            Ok(QueueTable::SetUp)
        }
        Ok(QueueTable::NoQueue) => {
            tracing::info!(
                "this configuration runs no job queue (workers.mode is not BackgroundQueue), \
                 so there is no queue table to set up"
            );
            Ok(QueueTable::NoQueue)
        }
        Err(error) => Err(Error::Message(format!(
            "`db migrate` applied the migrations, but the job queue's table (pg_loco_queue) \
             could not be set up: {error}. The migrations stay applied. Once the cause is \
             fixed, run `db migrate` again, which applies no migration twice and sets the \
             table up; a start of backend3 sets it up as well (ADR 0075)."
        ))),
    }
}
