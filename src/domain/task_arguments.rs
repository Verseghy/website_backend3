//! The form of a task's command-line arguments: each one is `key:value`.
//!
//! Every task of backend3 reads its arguments as `key:value` pairs, and
//! loco-rs 1.2.0's CLI refused anything else before it loaded the
//! configuration. Since loco-rs 1.3.0 `task <name>` hands every word after the
//! name to the task as it is, and a task that reads only the pairs never sees
//! the others. `task import_mysql mode:apply --dry-run` would then commit, and
//! `mode=apply` would run as a dry run, both without a word. Loco still reads
//! its own options after the name, but only up to the first argument:
//! `-e test mode:apply` would choose the environment, `mode:apply -e test`
//! would not. The rule here is simpler: after the name come pairs only. So
//! `src/bin/main.rs` runs [`check`] on the raw arguments, next to the CLI
//! pre-check of [`crate::domain::cli_guard`] and before Loco loads or connects
//! to anything. It covers every task, also one that takes no argument.
//!
//! Which keys a task takes is the task's own check, as in
//! `domain::import_mysql::options`.

/// The names of Loco's `task` subcommand: its own and its alias (loco-rs 1.4.0
/// `src/cli.rs`, `Commands::Task`).
const TASK_SUBCOMMANDS: [&str; 2] = ["task", "t"];

/// Loco's one option that takes a value before a task's name, in the two
/// spellings whose value is the next argument. `-etest`, `-e=test` and
/// `--environment=test` hold theirs.
const ENVIRONMENT_OPTIONS: [&str; 2] = ["-e", "--environment"];

/// A task argument that is not `key:value`. The `Display` text is the message
/// the operator sees.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "Refusing to run task `{task}`: its argument {argument} is not `key:value`, the only form \
     that backend3's tasks read. Write every argument after the task's name as `key:value`, \
     with quotes around one that holds a space, and put Loco's own options before `task`, as in \
     `-e test task {task}`."
)]
pub struct NotKeyValue {
    /// The task's name, as given.
    pub task: String,
    /// Which argument was refused, without its text where that may be a
    /// secret: an option by its name (`` `--dry-run` ``), any other by its
    /// place after the task's name (`number 2`).
    pub argument: String,
}

/// Whether `argument` is `key:value` with a key that is not empty and is not
/// an option (`--mode:apply`). The value may be empty or hold more colons.
fn is_key_value(argument: &str) -> bool {
    argument
        .split_once(':')
        .is_some_and(|(key, _)| !key.is_empty() && !key.starts_with('-'))
}

/// How the refusal names `argument`, the one at `place` after the task's name,
/// counted from 1. The refusal may end up in a pod's log, and a value may be a
/// secret, so it repeats only the name of an option: a long one up to its `=`
/// or `:` (`--source=mysql://user:password@host`), a short one up to its
/// letter (`-ppassword`). Any other argument may be a value as a whole, for
/// example the second word of one that was not quoted.
fn described(place: usize, argument: &str) -> String {
    let name = if argument.starts_with("--") {
        argument.split(['=', ':']).next()
    } else if argument.starts_with('-') {
        // The `-` and the character after it, if there is one.
        let end = argument.char_indices().nth(2).map(|(end, _)| end);
        argument.get(..end.unwrap_or(argument.len()))
    } else {
        None
    };
    match name {
        Some(name) if name.len() < argument.len() => format!("`{name}...`"),
        Some(name) => format!("`{name}`"),
        None => format!("number {place}"),
    }
}

/// The task's name and the arguments after it, or `None` when `args` runs
/// another subcommand or names no task (`task` alone lists the tasks).
fn task_call(args: &[String]) -> Option<(&str, &[String])> {
    let mut rest = args;
    let mut in_task = false;
    loop {
        let (first, after) = rest.split_first()?;
        rest = after;
        if ENVIRONMENT_OPTIONS.contains(&first.as_str()) {
            rest = rest.get(1..)?;
        } else if first.starts_with('-') {
            // Another option, or the `--` that ends them.
        } else if in_task {
            return Some((first, rest));
        } else if TASK_SUBCOMMANDS.contains(&first.as_str()) {
            in_task = true;
        } else {
            return None;
        }
    }
}

/// Checks that every argument of a `task <name>` command is `key:value`.
///
/// - `args`: the arguments of `backend3-cli` after the program name, as the
///   process received them. A command that runs no task passes.
///
/// # Errors
///
/// [`NotKeyValue`] for the first argument after the task's name that has no
/// `:`, has nothing before it, or starts with `-`.
pub fn check(args: &[String]) -> Result<(), NotKeyValue> {
    let Some((task, arguments)) = task_call(args) else {
        return Ok(());
    };
    match (1..)
        .zip(arguments)
        .find(|(_, argument)| !is_key_value(argument))
    {
        None => Ok(()),
        Some((place, argument)) => Err(NotKeyValue {
            task: task.to_owned(),
            argument: described(place, argument),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// How the refusal of `line`, split at its spaces, names the argument.
    fn refused(line: &str) -> Option<String> {
        let args: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
        check(&args).err().map(|refusal| refusal.argument)
    }

    #[test]
    fn key_value_arguments_pass() {
        for line in [
            "task import_mysql",
            "task import_mysql mode:dry-run snapshot_at:2026-10-23T17:01:02Z",
            "t rich_text_manifest dir:target/manifest",
            // An empty value is the task's to refuse, with its key's name.
            "task rich_text_manifest dir:",
            "-e test task import_mysql mode:apply",
            "--environment test task import_mysql mode:apply",
            "--environment=test task import_mysql mode:apply",
            "-etest task import_mysql mode:apply",
            "task -e test import_mysql mode:apply",
            "task -- import_mysql mode:apply",
        ] {
            assert_eq!(refused(line), None, "{line}");
        }
    }

    #[test]
    fn every_other_argument_of_a_task_is_refused() {
        for (line, argument) in [
            ("task import_mysql mode:apply --dry-run", "`--dry-run`"),
            ("task import_mysql --dry-run mode:apply", "`--dry-run`"),
            ("task import_mysql mode=apply", "number 1"),
            ("task import_mysql mode:apply mode=", "number 2"),
            ("task import_mysql :apply", "number 1"),
            ("task import_mysql --mode:apply", "`--mode...`"),
            // A value may be a secret, so the refusal never repeats one.
            (
                "task import_mysql --source=mysql://user:password@host/db",
                "`--source...`",
            ),
            ("task import_mysql -ppassword", "`-p...`"),
            ("task import_mysql -éjelszó", "`-é...`"),
            // The second word of a value without quotes; base64 ends in `=`.
            ("task import_mysql key:correct horse", "number 2"),
            ("task import_mysql key: cGFzc3dvcmQ=", "number 2"),
            ("task import_mysql mode:apply -e test", "`-e`"),
            ("task import_mysql -e test mode:apply", "`-e`"),
            ("task import_mysql -- mode:apply", "`--`"),
            ("task import_mysql -", "`-`"),
            ("task import_mysql --help", "`--help`"),
            ("t import_mysql apply", "number 1"),
            ("-e test task import_mysql apply", "number 1"),
            // The value of `-e` is not the subcommand or the task's name.
            ("-e task task import_mysql apply", "number 1"),
            ("task -e test import_mysql apply", "number 1"),
        ] {
            assert_eq!(refused(line).as_deref(), Some(argument), "{line}");
        }
    }

    #[test]
    fn commands_that_run_no_task_pass() {
        for line in [
            "",
            "task",
            "task -e test",
            "-e",
            "-e task",
            "start --server-and-worker",
            "db migrate",
            "jobs retry --id task",
            "generate task report",
        ] {
            assert_eq!(refused(line), None, "{line}");
        }
    }

    #[test]
    fn the_message_names_the_task_and_the_argument_and_says_what_to_write() {
        let args = ["task", "import_mysql", "mode=apply"].map(str::to_owned);
        assert_eq!(
            check(&args).expect_err("refused").to_string(),
            "Refusing to run task `import_mysql`: its argument number 1 is not `key:value`, \
             the only form that backend3's tasks read. Write every argument after the task's \
             name as `key:value`, with quotes around one that holds a space, and put Loco's \
             own options before `task`, as in `-e test task import_mysql`."
        );
    }

    proptest! {
        /// A task call passes exactly when each of its arguments is a pair,
        /// whatever they hold, and a refusal names the first that is not.
        #[test]
        fn a_task_call_passes_exactly_when_every_argument_is_a_pair(
            arguments in prop::collection::vec("[-a-z:=é ]{0,8}", 0..6)
        ) {
            let mut args = vec!["task".to_owned(), "probe".to_owned()];
            args.extend(arguments.iter().cloned());
            let stray = arguments.iter().position(|argument| {
                argument.starts_with([':', '-']) || !argument.contains(':')
            });
            prop_assert_eq!(
                check(&args).err().map(|refusal| refusal.argument),
                stray.map(|index| described(index + 1, &arguments[index]))
            );
        }

        /// Any arguments are read without a panic, and another subcommand's
        /// are never refused.
        #[test]
        fn other_subcommands_are_never_refused(
            arguments in prop::collection::vec(".{0,8}", 0..6)
        ) {
            let _ = check(&arguments);
            let mut args = vec!["jobs".to_owned()];
            args.extend(arguments);
            prop_assert_eq!(check(&args), Ok(()));
        }
    }
}
