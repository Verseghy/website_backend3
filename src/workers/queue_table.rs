//! Loco's job queue table, `pg_loco_queue`, set up by `db migrate` as a start
//! sets it up (ADR 0075).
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
//! Loco's CLI has no hook after a command: `loco_rs::cli::main` builds its
//! context, runs the command and returns, and `Hooks` has no method for the
//! `db` commands. So [`after_db_migrate`] loads the configuration a second
//! time and opens the queue's own pool once more, which costs a moment and
//! one or two connections for the length of the set-up.

use loco_rs::{
    Error, Result, app::Hooks, bgworker::create_queue_provider, config::Config,
    environment::Environment,
};

use crate::app::App;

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
/// start of the same configuration does, without emptying the queue.
///
/// - `config`: the loaded configuration. Its `workers.mode` and `queue`
///   section decide, as they decide for a start: only `BackgroundQueue` has
///   a queue, and the table goes into the database of `queue.uri`.
///
/// # Errors
///
/// - Loco's error when it cannot build the queue: `workers.mode` is
///   `BackgroundQueue` but the configuration has no `queue` section, or the
///   queue's pool cannot connect within `queue.connect_timeout`.
/// - Loco's error when its set-up fails, for example on a read-only
///   database, or on an older table whose job ids are not unique, to which it
///   cannot add the primary key.
pub async fn set_up_queue_table(config: &Config) -> Result<QueueTable> {
    let Some(queue) = create_queue_provider(config).await? else {
        return Ok(QueueTable::NoQueue);
    };
    // `Queue::setup`, not `bgworker::converge`: the latter would also empty
    // the queue when `queue.dangerously_flush` is on (the module
    // documentation). The queue and its pool go when `queue` is dropped.
    queue.setup().await?;
    Ok(QueueTable::SetUp)
}

/// Sets up the job queue's table after `db migrate` (`src/bin/main.rs`,
/// ADR 0075), and logs what it did.
///
/// - `environment`: the environment in which Loco ran the command, from its
///   `-e` option or the ambient one, as Loco resolves it. Its configuration
///   is loaded through `App::load_config`, with every check of an entry
///   point.
///
/// # Errors
///
/// Returns an [`Error::Message`] that says that the migrations stay applied,
/// gives the cause (a refused configuration or [`set_up_queue_table`]'s
/// error), and says how to set the table up once the cause is fixed.
pub async fn after_db_migrate(environment: &Environment) -> Result<QueueTable> {
    let outcome = match App::load_config(environment).await {
        Ok(config) => set_up_queue_table(&config).await,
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
