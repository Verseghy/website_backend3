//! A task argument that is not `key:value` stops `backend3-cli` before it
//! connects, in every environment: Loco would hand it to a task that never
//! reads it (`src/domain/task_arguments.rs`).

use std::time::Duration;

use crate::support::{ConnectionProbe, run_cli};

const TIMEOUT: Duration = Duration::from_secs(60);

/// Runs `backend3-cli` with `args` in development, with the database at a
/// probe. Answers the exit code, the error output and whether the process
/// tried to connect.
fn run(args: &[&str]) -> (Option<i32>, String, bool) {
    let probe = ConnectionProbe::bind("127.0.0.1");
    let url = format!(
        "postgres://loco:loco@127.0.0.1:{}/backend3_test",
        probe.port()
    );
    let env = [
        ("LOCO_ENV", "development"),
        ("DATABASE_URL", url.as_str()),
        // Keeps the positive control fast: the probe never answers.
        ("DB_CONNECT_TIMEOUT", "300"),
    ];
    let run = run_cli(&env, args, TIMEOUT);
    (run.status.code(), run.stderr, probe.was_connected())
}

#[test]
fn a_task_argument_that_is_not_a_pair_is_refused_before_connecting() {
    for (args, argument) in [
        (
            &["task", "rich_text_manifest", "dir:target", "--dry-run"][..],
            "`--dry-run`",
        ),
        (&["task", "rich_text_manifest", "dir=target"], "number 1"),
        // Loco would still read this one, but not after a first argument, so
        // its options are refused wherever they follow the task's name.
        (&["task", "rich_text_manifest", "-e", "test"], "`-e`"),
    ] {
        let (code, stderr, connected) = run(args);
        assert_eq!(code, Some(2), "{args:?}: {stderr}");
        assert!(
            stderr.contains(&format!(
                "Error: Refusing to run task `rich_text_manifest`: its argument {argument} is \
                 not `key:value`"
            )),
            "{args:?}: {stderr}"
        );
        assert!(!connected, "{args:?} connected to the database");
    }
}

/// Positive control: the same task with a pair reaches the database, also
/// with Loco's own option before `task`.
#[test]
fn a_task_with_pairs_reaches_the_database() {
    for args in [
        &["task", "rich_text_manifest", "dir:target"][..],
        &[
            "-e",
            "development",
            "task",
            "rich_text_manifest",
            "dir:target",
        ],
    ] {
        let (code, stderr, connected) = run(args);
        assert_eq!(code, Some(1), "{args:?}: {stderr}");
        assert!(connected, "{args:?} never connected: {stderr}");
    }
}
