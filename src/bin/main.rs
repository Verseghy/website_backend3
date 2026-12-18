//! `backend3-cli`: the Loco command-line entry point of backend3.
//!
//! The same binary serves `start`, `db`, `task` and `jobs`, and `cargo loco`
//! runs it too (the `loco` cargo alias is `run --`, and this is the package's
//! `default-run`). Before Loco parses anything, the CLI pre-check of
//! ADR 0024 §4 (layer 3) refuses `db reset`, `db truncate` and every
//! `db seed` in production (`domain::cli_guard` says why), and
//! `doctor --config`, which would print every secret of the configuration
//! (ADR 0039). In every environment, `domain::task_arguments` refuses a task
//! argument that is not `key:value`, which Loco would hand to a task that
//! never reads it. Both stop the command before any configuration is loaded
//! or any connection is made.
//!
//! After Loco has run `db migrate` without an error, the binary sets up
//! Loco's job queue table with Loco's own set-up, as a start does, so that a
//! recreated and migrated database has it before any start (ADR 0075,
//! `workers::queue_table`). Loco's CLI has no hook after a command, so this
//! runs here, once `cli::main` has returned. The set-up waits at most
//! `settings.job_queue.setup_lock_timeout_ms` for its locks, so that the
//! readers of the table never wait behind it for longer, and the command
//! exits with 1 when it gave up (ADR 0076).
//!
//! `db migrate` itself runs through `workers::migration_locks::run`, which
//! marks the process before Loco loads its configuration, so that every
//! migration on Loco's pool waits at most `settings.migrations.lock_timeout_ms`
//! for a lock, and which turns a migration that gave up into an error that
//! names it, its lock and its table. The command then exits with 1, with that
//! migration rolled back and the ones before it applied, and sets up no queue
//! table (ADR 0079).

use std::process::ExitCode;

use backend3::{
    app::App,
    domain::{cli_guard, task_arguments},
    workers::{migration_locks, queue_table},
};
use loco_rs::{
    cli,
    environment::{Environment, resolve_from_env},
};
use migration::Migrator;

/// Exit code of a command refused before Loco runs it: the conventional code of
/// a usage error, distinct from the `1` of a failed run.
const EXIT_REFUSED: u8 = 2;

#[tokio::main]
async fn main() -> ExitCode {
    // `args_os` instead of `args`: a non-UTF-8 argument must not panic here.
    // clap reports it properly once Loco parses the arguments.
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    if let Err(refusal) = cli_guard::check(&args, &resolve_from_env()) {
        eprintln!("Error: {refusal}");
        return ExitCode::from(EXIT_REFUSED);
    }
    if let Err(refusal) = task_arguments::check(&args) {
        eprintln!("Error: {refusal}");
        return ExitCode::from(EXIT_REFUSED);
    }
    // Read before Loco runs, from the same arguments. The environment
    // resolves as Loco resolves it in `cli::main`: the `-e` value that clap
    // keeps (the last one; `cli_guard::db_migrate`), otherwise the ambient
    // one.
    let db_migrate = cli_guard::db_migrate(&args).map(|db_migrate| {
        Environment::from(db_migrate.environment.unwrap_or_else(resolve_from_env))
    });

    // Only `db migrate` gets the bound of ADR 0079: clap has not parsed the
    // arguments yet, but `cli_guard::db_migrate` reads them as clap does.
    let outcome = match &db_migrate {
        // Boxed: Loco's CLI future is large, and the watch keeps it beside its
        // own state.
        Some(environment) => {
            migration_locks::run(environment, Box::pin(cli::main::<App, Migrator>())).await
        }
        None => cli::main::<App, Migrator>().await,
    };
    if let Err(error) = outcome {
        // Display, not Debug: the guards' messages are written for
        // operators and must reach them verbatim.
        eprintln!("Error: {error}");
        return ExitCode::FAILURE;
    }
    // Only after Loco ran the command without an error: clap has accepted
    // the arguments as `db migrate`, and the migrations are applied.
    if let Some(environment) = db_migrate
        && let Err(error) = queue_table::after_db_migrate(&environment).await
    {
        eprintln!("Error: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
