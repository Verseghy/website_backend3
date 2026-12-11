//! The CLI pre-check: the second code-level guard of ADR 0024 §4, layer 3,
//! as amended by ADR 0039 (`doctor --config`) and ADR 0040 (every `db seed`).
//!
//! `Hooks::load_config` cannot see which subcommand runs, so the
//! database-target guard cannot stop `db reset` in production. This check can:
//! `src/bin/main.rs` runs it on the raw arguments before it hands control to
//! `loco_rs::cli::main`, so nothing has been loaded or connected yet. Both
//! `backend3-cli ...` and `cargo loco ...` go through it, because the `loco`
//! cargo alias is `run --` and `backend3-cli` is the default binary.
//!
//! In the `production` environment it refuses the three subcommands that wipe
//! data:
//!
//! - `db reset` (drops every table, then migrates up);
//! - `db truncate` (deletes the rows of every table);
//! - `db seed --reset` / `db seed -r` (a reset before seeding);
//!
//! every other `db seed`, with or without `--from`, `--dump` or
//! `--dump-tables`:
//!
//! - `db seed` runs `Hooks::seed`, which creates the invented development
//!   and E2E account of [`crate::domain::seed`], whose password is published
//!   in this repository. Production holds no account before the cut-over
//!   import, which refuses to run into a `users` table that holds a row
//!   (data-migration.md §4.2), and its first accounts come only from that
//!   import (ADR 0006 §4). The maintainer accepted this refusal as one guard
//!   of that pre-import invariant on 2026-10-25 (ADR 0040, which amends
//!   ADR 0024 §4; research: DECISIONS R9 (D10)). `Hooks::seed` itself
//!   refuses every environment but development, test and e2e, so a seed that
//!   gets past this check still stops there.
//! - `db seed --dump` and `--dump-tables` share the subcommand and its
//!   option grammar. They write every table, password hashes included, to
//!   files in the container; a backup is the operator runbook's procedure,
//!   never a file in a pod;
//!
//! and the one that prints every secret (ADR 0039, amending ADR 0024 §4
//! layer 3; D92, research: DECISIONS R15):
//!
//! - `doctor --config` / `doctor -c`, which prints the whole rendered
//!   configuration (loco-rs 1.4.0 `cli.rs` prints `Config`'s `Display`, its
//!   YAML), the database URL with its password, the session secret and the
//!   TOTP encryption key included. `doctor` without `--config` prints only
//!   the result of each check and stays allowed.
//!
//! `db down` stays allowed so that an operator can roll back one migration;
//! the agent hook blocks it for agents (ADR 0024 §4, layer 2).
//!
//! The environment resolves as Loco resolves it: the value of the global
//! `-e`/`--environment` option when present, otherwise the ambient
//! environment (`LOCO_ENV`, `RAILS_ENV`, `NODE_ENV`, then `development`),
//! which the caller passes in. `doctor --production` (`-p`) also selects
//! production, whatever the other two say: loco-rs 1.4.0 reads the flag as a
//! deprecated `--environment production`. The parser knows the option
//! grammar of the loco-rs 1.4.0 CLI for the `db` and `doctor` subcommands
//! (which options take a value, which short flags exist) and errs on the
//! side of refusing: when `-e` appears more than once, any `production`
//! value counts, and `--config` or `--production` with an inline value,
//! which clap refuses, counts as the flag.
//!
//! The same parser also tells `src/bin/main.rs` whether the arguments name
//! `db migrate`, and with which `-e` value: after Loco has run it, the binary
//! sets up Loco's job queue table, as a start does ([`db_migrate`],
//! ADR 0075). That answer refuses nothing and errs on no side: the set-up
//! runs only after Loco itself parsed the arguments and ran the command
//! without an error, and arguments that clap would refuse never get that far.

/// The environment in which the pre-check refuses its commands.
pub const PRODUCTION: &str = "production";

/// A subcommand that production refuses: one that wipes data, a seed, or
/// the one that prints every secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefusedCommand {
    /// `db reset`.
    DbReset,
    /// `db truncate`.
    DbTruncate,
    /// `db seed --reset` or `db seed -r`.
    DbSeedReset,
    /// Any other `db seed`: plain, with `--from`, `--dump` or
    /// `--dump-tables`.
    DbSeed,
    /// `doctor --config` or `doctor -c`.
    DoctorConfig,
}

impl RefusedCommand {
    /// The command as an operator types it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DbReset => "db reset",
            Self::DbTruncate => "db truncate",
            Self::DbSeedReset => "db seed --reset",
            Self::DbSeed => "db seed",
            Self::DoctorConfig => "doctor --config",
        }
    }
}

/// Where the environment name came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvironmentSource {
    /// The `-e`/`--environment` command-line option.
    Option,
    /// The process environment, as `loco_rs::environment::resolve_from_env`
    /// read it.
    Ambient,
    /// `doctor`'s deprecated `--production` (`-p`) flag, which loco-rs 1.4.0
    /// turns into the production environment.
    DoctorProduction,
}

/// The refusal of a subcommand in production. The `Display` text is the
/// message the operator sees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// The refused subcommand.
    pub command: RefusedCommand,
    /// Where `production` came from.
    pub source: EnvironmentSource,
}

impl core::fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let source = match self.source {
            EnvironmentSource::Option => "from --environment",
            EnvironmentSource::Ambient => "from LOCO_ENV, RAILS_ENV or NODE_ENV",
            EnvironmentSource::DoctorProduction => {
                "from doctor --production, which Loco reads as --environment production"
            }
        };
        let command = self.command.as_str();
        match self.command {
            RefusedCommand::DbReset | RefusedCommand::DbTruncate | RefusedCommand::DbSeedReset => {
                write!(
                    formatter,
                    "Refusing to run `{command}`: the environment is production ({source}), and \
                     this command deletes data. backend3 never runs `db reset`, `db truncate` or \
                     `db seed --reset` in production (ADR 0024). To roll back one migration, use \
                     `db down`; to recover data, follow the restore procedure in the operator \
                     runbook."
                )
            }
            RefusedCommand::DbSeed => write!(
                formatter,
                "Refusing to run `{command}`: the environment is production ({source}), and \
                 backend3 never seeds production. Production holds no account before the cut-over \
                 import, which refuses to run once `users` holds a row, and its first accounts come \
                 only from that import; the seed would create the development and E2E account, \
                 whose password is published (ADR 0040, data-migration.md §4.2). `db seed --dump` \
                 would write every table, password hashes included, to files; to back up data, \
                 follow the backup procedure in the operator runbook."
            ),
            // The message names what the command would print, never a value:
            // nothing has been loaded yet.
            RefusedCommand::DoctorConfig => write!(
                formatter,
                "Refusing to run `{command}`: the environment is production ({source}), and this \
                 command prints the whole configuration, the database URL, the session secret and \
                 the TOTP encryption key included. backend3 never prints its configuration in \
                 production (ADR 0039). To check the configuration, run `doctor` without \
                 `--config`: it loads and checks the configuration and the connections without \
                 printing them."
            ),
        }
    }
}

impl core::error::Error for Refusal {}

/// Options of the `db seed` subcommand that take a value (loco-rs 1.4.0
/// `DbCommands::Seed`). Their value must not be read as a flag.
const SEED_VALUE_OPTIONS: &[&str] = &["--from", "--dump-tables"];

/// What the parser found in the arguments.
#[derive(Debug, Default)]
struct Parsed {
    /// Positional arguments in order, with option values removed.
    positionals: Vec<String>,
    /// Every value given to `-e`/`--environment`.
    environments: Vec<String>,
    /// Whether `-r` or `--reset` appeared after `seed`.
    seed_reset: bool,
    /// Whether `-c` or `--config` appeared after `doctor`.
    doctor_config: bool,
    /// Whether `-p` or `--production` appeared after `doctor`.
    doctor_production: bool,
}

/// Splits the arguments into positionals, environment values and the seed
/// reset flag, following clap's rules for the options that matter here.
fn parse(args: &[String]) -> Parsed {
    let mut parsed = Parsed::default();
    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str();
        index += 1;
        let in_seed = parsed.positionals.len() >= 2
            && parsed.positionals[0] == "db"
            && parsed.positionals[1] == "seed";
        // `doctor` has no positional arguments, so its flags may follow it
        // in any order (loco-rs 1.4.0 `Commands::Doctor`).
        let in_doctor = parsed
            .positionals
            .first()
            .is_some_and(|first| first == "doctor");

        if arg == "--" {
            parsed.positionals.extend(args[index..].iter().cloned());
            break;
        }
        if let Some(long) = arg.strip_prefix("--") {
            let (name, inline) = match long.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (long, None),
            };
            if name == "environment" {
                let value = inline.map(str::to_owned).or_else(|| {
                    let next = args.get(index).cloned();
                    index += 1;
                    next
                });
                parsed.environments.extend(value);
            } else if in_seed && name == "reset" {
                parsed.seed_reset = true;
            } else if in_doctor && name == "config" {
                parsed.doctor_config = true;
            } else if in_doctor && name == "production" {
                parsed.doctor_production = true;
            } else if in_seed && inline.is_none() && SEED_VALUE_OPTIONS.contains(&arg) {
                index += 1;
            }
            continue;
        }
        if let Some(cluster) = arg.strip_prefix('-').filter(|cluster| !cluster.is_empty()) {
            // A cluster of short flags, such as `-rd`. `-e` takes the rest of
            // the cluster as its value (`-eproduction`, `-e=production`), or
            // the next argument when nothing follows it.
            for (position, short) in cluster.char_indices() {
                match short {
                    'e' => {
                        let rest = &cluster[position + short.len_utf8()..];
                        let rest = rest.strip_prefix('=').unwrap_or(rest);
                        if rest.is_empty() {
                            parsed.environments.extend(args.get(index).cloned());
                            index += 1;
                        } else {
                            parsed.environments.push(rest.to_owned());
                        }
                        break;
                    }
                    'r' if in_seed => parsed.seed_reset = true,
                    'c' if in_doctor => parsed.doctor_config = true,
                    'p' if in_doctor => parsed.doctor_production = true,
                    _ => {}
                }
            }
            continue;
        }
        parsed.positionals.push(arg.to_owned());
    }
    parsed
}

/// Checks the command-line arguments of `backend3-cli` before Loco runs them.
///
/// - `args`: the arguments after the program name, as the process received
///   them.
/// - `ambient_environment`: the environment name Loco would use when no
///   `-e`/`--environment` option is given, from
///   `loco_rs::environment::resolve_from_env()`.
///
/// # Errors
///
/// Returns a [`Refusal`] when the environment resolves to `production` and
/// the arguments name `db reset`, `db truncate`, `db seed` in any form
/// (`--reset` and `-r` give [`RefusedCommand::DbSeedReset`], every other form
/// [`RefusedCommand::DbSeed`]), or `doctor` with `--config`. For `doctor`,
/// `--production` also makes the environment `production`, as it does in
/// Loco.
pub fn check(args: &[String], ambient_environment: &str) -> Result<(), Refusal> {
    let parsed = parse(args);

    let command = match parsed
        .positionals
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["db", "reset", ..] => RefusedCommand::DbReset,
        ["db", "truncate", ..] => RefusedCommand::DbTruncate,
        ["db", "seed", ..] if parsed.seed_reset => RefusedCommand::DbSeedReset,
        ["db", "seed", ..] => RefusedCommand::DbSeed,
        ["doctor", ..] if parsed.doctor_config => RefusedCommand::DoctorConfig,
        _ => return Ok(()),
    };

    let source = if parsed.environments.is_empty() {
        (ambient_environment == PRODUCTION).then_some(EnvironmentSource::Ambient)
    } else {
        parsed
            .environments
            .iter()
            .any(|environment| environment == PRODUCTION)
            .then_some(EnvironmentSource::Option)
    }
    // loco-rs 1.4.0 switches `doctor --production` to production after it
    // has resolved the environment, so the flag wins over both sources.
    .or_else(|| {
        parsed
            .doctor_production
            .then_some(EnvironmentSource::DoctorProduction)
    });

    match source {
        Some(source) => Err(Refusal { command, source }),
        None => Ok(()),
    }
}

/// The `db migrate` that the arguments of `backend3-cli` name, with what
/// `src/bin/main.rs` needs to set up the job queue's table after it
/// (ADR 0075).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbMigrate {
    /// The value of the `-e`/`--environment` option; `None` without the
    /// option, when Loco uses the ambient environment
    /// (`loco_rs::environment::resolve_from_env`).
    pub environment: Option<String>,
}

/// Tells whether the arguments of `backend3-cli` name `db migrate`, and
/// which environment they select.
///
/// - `args`: the arguments after the program name, as the process received
///   them.
///
/// Returns `None` for every other command. `db reset` and `db seed --reset`
/// apply the migrations too, but production refuses both before they run
/// (above), and backend3 never resets a database elsewhere either: it
/// recreates the database and runs `db migrate` (`AGENTS.md`, "Commands").
///
/// The answer describes the arguments only: the caller acts on it once Loco
/// has parsed them itself and run the command without an error (the module
/// documentation). The environment is the last `-e` value: loco-rs 1.4.0
/// declares `-e` as a global option with one value, and clap takes it once
/// at each subcommand level and keeps the deepest level's value, which is
/// the last one in the arguments (`-e test db migrate -e development` runs
/// in `development`); it refuses the option twice at one level. So the
/// set-up uses the configuration whose database Loco's migrations used.
#[must_use]
pub fn db_migrate(args: &[String]) -> Option<DbMigrate> {
    let parsed = parse(args);
    match parsed
        .positionals
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["db", "migrate", ..] => Some(DbMigrate {
            environment: parsed.environments.last().cloned(),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    fn refused(line: &str, ambient: &str) -> Option<RefusedCommand> {
        check(&args(line), ambient)
            .err()
            .map(|refusal| refusal.command)
    }

    #[test]
    fn refuses_the_three_wiping_commands_in_ambient_production() {
        assert_eq!(
            refused("db reset", "production"),
            Some(RefusedCommand::DbReset)
        );
        assert_eq!(
            refused("db truncate", "production"),
            Some(RefusedCommand::DbTruncate)
        );
        assert_eq!(
            refused("db seed --reset", "production"),
            Some(RefusedCommand::DbSeedReset)
        );
        assert_eq!(
            refused("db seed -r", "production"),
            Some(RefusedCommand::DbSeedReset)
        );
        assert_eq!(
            refused("db seed -dr", "production"),
            Some(RefusedCommand::DbSeedReset)
        );
        assert_eq!(
            refused("db seed --from src/fixtures --reset", "production"),
            Some(RefusedCommand::DbSeedReset)
        );
    }

    #[test]
    fn allows_everything_else_in_production() {
        for line in [
            "",
            "start",
            "start --server-and-worker",
            "db migrate",
            "db down",
            "db down 2",
            "db status",
            "seed",
            "task seed",
            "task reset",
            "jobs tidy",
            "routes",
            "reset",
            "db",
            // `doctor` without `--config` prints only its checks' results.
            "doctor",
            "doctor -p",
            "doctor --production",
            // `-ec` gives `-e` the value `c`; it is no `-c` flag.
            "doctor -ec",
            // `-c` and `-p` mean other things to other subcommands.
            "middleware --config",
            "middleware -c",
            "scheduler -c config/scheduler.yaml",
            "start -p 5150",
            "task config",
            "config doctor",
        ] {
            assert_eq!(check(&args(line), "production"), Ok(()), "{line}");
        }
    }

    /// Every form of `db seed` that does not reset: the seed would create the
    /// published development and E2E account, and `--dump` writes every table
    /// to files (ADR 0040 §3). An `-r` that is the value of
    /// `--from` or `--dump-tables` is no reset, so those stay `DbSeed`.
    #[test]
    fn refuses_every_other_db_seed_in_ambient_production() {
        for line in [
            "db seed",
            "db seed --from src/fixtures",
            "db seed --from=src/fixtures",
            "db seed --dump",
            "db seed -d",
            "db seed --dump-tables users",
            "db seed --dump-tables=users,activity_log",
            "db seed --from -r",
            "db seed --from=-r",
            "db seed --dump-tables r",
        ] {
            assert_eq!(
                refused(line, "production"),
                Some(RefusedCommand::DbSeed),
                "{line}"
            );
        }
    }

    #[test]
    fn refuses_doctor_config_in_production_in_every_spelling() {
        for line in [
            "doctor --config",
            "doctor -c",
            "doctor -cp",
            "doctor -pc",
            "doctor -p -c",
            "doctor --production --config",
            "doctor -ce production",
            "doctor --config -e production",
            "-e production doctor -c",
            // clap refuses a value for a flag; refusing first costs nothing.
            "doctor --config=true",
            "doctor -c=1",
        ] {
            assert_eq!(
                refused(line, "production"),
                Some(RefusedCommand::DoctorConfig),
                "{line}"
            );
        }
    }

    #[test]
    fn doctor_production_selects_production_whatever_the_environment_says() {
        let source =
            |line: &str, ambient: &str| check(&args(line), ambient).err().map(|r| r.source);
        for (line, ambient) in [
            ("doctor -c -p", "development"),
            ("doctor -cp", "test"),
            ("doctor --config --production", "e2e"),
            ("doctor --production=false --config", "development"),
            // Loco switches to production after it has read -e.
            ("-e development doctor -pc", "development"),
            ("doctor -c -p -e test", "production"),
        ] {
            assert_eq!(
                source(line, ambient),
                Some(EnvironmentSource::DoctorProduction),
                "{line}"
            );
        }
        // An -e production or an ambient production is named instead.
        assert_eq!(
            source("-e production doctor -c -p", "test"),
            Some(EnvironmentSource::Option)
        );
        assert_eq!(
            source("doctor -cp", "production"),
            Some(EnvironmentSource::Ambient)
        );
    }

    #[test]
    fn allows_doctor_config_outside_production() {
        for ambient in ["development", "test", "e2e", "staging", "Production", ""] {
            for line in ["doctor --config", "doctor -c", "doctor --config -e test"] {
                assert_eq!(check(&args(line), ambient), Ok(()), "{ambient}: {line}");
            }
        }
        // An explicit non-production environment overrides an ambient one.
        assert_eq!(
            check(&args("-e development doctor -c"), "production"),
            Ok(())
        );
    }

    #[test]
    fn the_doctor_message_says_why_and_what_to_run_instead() {
        let message = check(&args("doctor --config"), "production")
            .expect_err("refused")
            .to_string();
        assert!(
            message.starts_with(
                "Refusing to run `doctor --config`: the environment is production (from \
                 LOCO_ENV, RAILS_ENV or NODE_ENV), and this command prints the whole \
                 configuration"
            ),
            "{message}"
        );
        assert!(
            message.contains("the database URL, the session secret and the TOTP encryption key"),
            "{message}"
        );
        assert!(message.contains("(ADR 0039)"), "{message}");
        assert!(
            message.contains("run `doctor` without `--config`"),
            "{message}"
        );
        assert!(!message.contains("deletes data"), "{message}");
        let message = check(&args("doctor -cp"), "development")
            .expect_err("refused")
            .to_string();
        assert!(
            message.contains(
                "(from doctor --production, which Loco reads as --environment production)"
            ),
            "{message}"
        );
    }

    #[test]
    fn arguments_after_a_double_dash_still_count() {
        // clap would not treat `db` after `--` as a subcommand and would fail
        // instead, so refusing here costs nothing and keeps the check simple
        // and fail-closed.
        assert_eq!(
            refused("-- db reset", "production"),
            Some(RefusedCommand::DbReset)
        );
    }

    #[test]
    fn allows_the_commands_outside_production() {
        for ambient in ["development", "test", "e2e", "staging", "Production", ""] {
            for line in [
                "db reset",
                "db truncate",
                "db seed --reset",
                "db seed",
                "db seed --dump",
            ] {
                assert_eq!(check(&args(line), ambient), Ok(()), "{ambient}: {line}");
            }
        }
    }

    #[test]
    fn the_environment_option_wins_over_the_ambient_environment() {
        let source =
            |line: &str, ambient: &str| check(&args(line), ambient).err().map(|r| r.source);
        assert_eq!(
            source("-e production db reset", "development"),
            Some(EnvironmentSource::Option)
        );
        assert_eq!(
            source("--environment production db reset", "test"),
            Some(EnvironmentSource::Option)
        );
        assert_eq!(
            source("--environment=production db reset", "test"),
            Some(EnvironmentSource::Option)
        );
        assert_eq!(
            source("-eproduction db reset", "test"),
            Some(EnvironmentSource::Option)
        );
        assert_eq!(
            source("-e=production db reset", "test"),
            Some(EnvironmentSource::Option)
        );
        assert_eq!(
            source("db reset -e production", "test"),
            Some(EnvironmentSource::Option)
        );
        assert_eq!(
            source("db -e production reset", "test"),
            Some(EnvironmentSource::Option)
        );
        assert_eq!(
            source("db seed -re production", "test"),
            Some(EnvironmentSource::Option)
        );
        assert_eq!(
            source("db reset", "production"),
            Some(EnvironmentSource::Ambient)
        );
        // An explicit non-production environment overrides an ambient production.
        assert_eq!(source("-e development db reset", "production"), None);
        assert_eq!(source("db reset --environment test", "production"), None);
    }

    #[test]
    fn repeated_environment_options_refuse_if_any_is_production() {
        assert!(check(&args("-e test -e production db reset"), "test").is_err());
        assert!(check(&args("-e production -e test db reset"), "test").is_err());
    }

    #[test]
    fn option_values_are_not_mistaken_for_subcommands() {
        // `production` is the value of -e here, so the subcommand is `db reset`.
        assert_eq!(
            refused("-e production db reset", "test"),
            Some(RefusedCommand::DbReset)
        );
        // `db` is the value of -e, so the positionals are `reset` only.
        assert_eq!(check(&args("-e db reset"), "production"), Ok(()));
    }

    #[test]
    fn the_message_says_what_was_refused_and_what_to_do() {
        let message = check(&args("db reset"), "production")
            .expect_err("refused")
            .to_string();
        assert!(
            message.starts_with("Refusing to run `db reset`"),
            "{message}"
        );
        assert!(message.contains("from LOCO_ENV"), "{message}");
        assert!(message.contains("use `db down`"), "{message}");
        let message = check(&args("-e production db seed -r"), "test")
            .expect_err("refused")
            .to_string();
        assert!(
            message.starts_with("Refusing to run `db seed --reset`"),
            "{message}"
        );
        assert!(message.contains("from --environment"), "{message}");
        let message = check(&args("db seed"), "production")
            .expect_err("refused")
            .to_string();
        assert!(
            message.starts_with("Refusing to run `db seed`:"),
            "{message}"
        );
        assert!(message.contains("never seeds production"), "{message}");
        assert!(message.contains("cut-over import"), "{message}");
        assert!(message.contains("ADR 0040"), "{message}");
        assert!(message.contains("backup procedure"), "{message}");
        assert!(!message.contains("deletes data"), "{message}");
    }

    #[test]
    fn command_names() {
        assert_eq!(RefusedCommand::DbReset.as_str(), "db reset");
        assert_eq!(RefusedCommand::DbTruncate.as_str(), "db truncate");
        assert_eq!(RefusedCommand::DbSeedReset.as_str(), "db seed --reset");
        assert_eq!(RefusedCommand::DbSeed.as_str(), "db seed");
        assert_eq!(RefusedCommand::DoctorConfig.as_str(), "doctor --config");
    }

    fn migrate(line: &str) -> Option<DbMigrate> {
        db_migrate(&args(line))
    }

    fn found_in(environment: Option<&str>) -> DbMigrate {
        DbMigrate {
            environment: environment.map(str::to_owned),
        }
    }

    #[test]
    fn names_db_migrate() {
        assert_eq!(migrate("db migrate"), Some(found_in(None)));
        // clap would refuse the extra argument; Loco then runs nothing, and
        // so the caller sets nothing up.
        assert_eq!(migrate("db migrate extra"), Some(found_in(None)));
    }

    #[test]
    fn every_other_command_is_none() {
        for line in [
            "",
            "start",
            "start --server-and-worker",
            "start --worker",
            "db",
            "db status",
            "db down",
            "db down 2",
            // These apply the migrations too, but never run in production
            // and never on backend3's databases (`db_migrate`).
            "db reset",
            "db seed --reset",
            "db seed -r",
            "db truncate",
            "db entities",
            "db schema",
            "db seed",
            "db seed --dump",
            "jobs tidy",
            "task migrate",
            "task db migrate",
            "migrate",
            "migrate db",
            "doctor",
        ] {
            assert_eq!(migrate(line), None, "{line}");
        }
    }

    #[test]
    fn the_environment_is_the_option_s_value_wherever_it_stands() {
        for (line, environment) in [
            ("-e production db migrate", "production"),
            ("--environment production db migrate", "production"),
            ("--environment=staging db migrate", "staging"),
            ("db -etest migrate", "test"),
            ("db -e=e2e migrate", "e2e"),
            ("db migrate -e development", "development"),
            ("db migrate --environment development", "development"),
            // clap takes -e once at each subcommand level and keeps the
            // deepest level's value, the last one: Loco's migrations ran in
            // that environment, so the set-up must too.
            ("-e test db migrate -e development", "development"),
            ("db -e test migrate -e e2e", "e2e"),
            ("-e production db -e test migrate", "test"),
            ("--environment=test db --environment ci migrate", "ci"),
            // clap refuses -e twice at one level, so this never reaches the
            // set-up; the answer is still defined.
            ("-e test -e production db migrate", "production"),
        ] {
            assert_eq!(migrate(line), Some(found_in(Some(environment))), "{line}");
        }
    }

    #[test]
    fn an_option_value_is_no_subcommand() {
        // `db` is the value of -e, so the positionals are `migrate` only.
        assert_eq!(migrate("-e db migrate"), None);
        // `migrate` is the value of -e, so the positionals are `db` only.
        assert_eq!(migrate("db -e migrate"), None);
        assert_eq!(migrate("db --environment migrate"), None);
    }

    /// The tokens of the commands that this module knows, the `-e` option
    /// left out: argument lists over them reach every branch of the parser.
    fn command_token() -> impl Strategy<Value = &'static str> {
        proptest::sample::select(vec![
            "db",
            "migrate",
            "reset",
            "seed",
            "truncate",
            "status",
            "doctor",
            "-r",
            "--reset",
            "-d",
            "-dr",
            "--from",
            "--dump-tables",
            "src/fixtures",
            "--",
        ])
    }

    /// An `-e` option with `name` in one of the spellings that clap takes.
    fn environment_named(name: &str) -> impl Strategy<Value = Vec<String>> + use<> {
        prop_oneof![
            Just(vec!["-e".to_owned(), name.to_owned()]),
            Just(vec!["--environment".to_owned(), name.to_owned()]),
            Just(vec![format!("--environment={name}")]),
            Just(vec![format!("-e{name}")]),
            Just(vec![format!("-e={name}")]),
        ]
    }

    /// Arguments that can never form a refused command or set the
    /// environment: no `db`, no `doctor`, no option starting with `-e` or
    /// `--environment`.
    fn harmless_arg() -> impl Strategy<Value = String> {
        "[a-z0-9_.:/-]{0,12}".prop_filter("no db, no doctor and no -e", |arg| {
            arg != "db"
                && arg != "doctor"
                && !arg.starts_with("-e")
                && !arg.starts_with("--env")
                && arg != "--"
        })
    }

    /// `doctor --config` in one of its spellings, each without `-p`.
    fn doctor_config() -> impl Strategy<Value = Vec<&'static str>> {
        prop_oneof![Just(vec!["doctor", "--config"]), Just(vec!["doctor", "-c"]),]
    }

    /// Options and values of `db seed`, in the loco-rs 1.4.0 grammar.
    fn seed_argument() -> impl Strategy<Value = &'static str> {
        proptest::sample::select(vec![
            "--dump",
            "-d",
            "--from",
            "--from=src/fixtures",
            "src/fixtures",
            "--dump-tables",
            "users",
            "-r",
            "--reset",
            "-dr",
        ])
    }

    fn environment_option() -> impl Strategy<Value = Vec<String>> {
        prop_oneof![
            Just(vec!["-e".to_owned(), "production".to_owned()]),
            Just(vec!["--environment".to_owned(), "production".to_owned()]),
            Just(vec!["--environment=production".to_owned()]),
            Just(vec!["-eproduction".to_owned()]),
        ]
    }

    proptest! {
        #[test]
        fn never_panics(args in proptest::collection::vec(any::<String>(), 0..8), ambient in any::<String>()) {
            let _ = check(&args, &ambient);
        }

        #[test]
        fn nothing_is_refused_outside_production(
            args in proptest::collection::vec(any::<String>(), 0..8),
            ambient in "[a-z]{0,12}",
        ) {
            prop_assume!(ambient != PRODUCTION);
            // `doctor --production` selects production without naming it.
            prop_assume!(!args.iter().any(|arg| arg.contains(PRODUCTION) || arg == "doctor"));
            prop_assert_eq!(check(&args, &ambient), Ok(()));
        }

        #[test]
        fn doctor_production_refuses_doctor_config_from_any_environment(
            command in doctor_config(),
            production in prop_oneof![Just("-p"), Just("--production")],
            ambient in "[a-z]{0,12}",
            extra in proptest::collection::vec(harmless_arg(), 0..3),
        ) {
            let mut args: Vec<String> = command.iter().map(|part| (*part).to_owned()).collect();
            args.push(production.to_owned());
            // Harmless arguments after `doctor` change nothing for the
            // pre-check (clap would refuse most of them).
            args.extend(extra);
            let refusal = check(&args, &ambient);
            prop_assert!(refusal.is_err(), "{args:?}");
            let refusal = refusal.unwrap_err();
            prop_assert_eq!(refusal.command, RefusedCommand::DoctorConfig);
            let expected = if ambient == PRODUCTION {
                EnvironmentSource::Ambient
            } else {
                EnvironmentSource::DoctorProduction
            };
            prop_assert_eq!(refusal.source, expected);
        }

        #[test]
        fn commands_without_db_or_doctor_are_never_refused(
            args in proptest::collection::vec(harmless_arg(), 0..8),
        ) {
            prop_assert_eq!(check(&args, PRODUCTION), Ok(()));
        }

        /// Whatever options follow, `db seed` never runs in production; it
        /// is `DbSeed` unless a reset flag is among them.
        #[test]
        fn every_db_seed_is_refused_in_production(
            options in proptest::collection::vec(seed_argument(), 0..6),
        ) {
            let mut args = vec!["db".to_owned(), "seed".to_owned()];
            args.extend(options.iter().map(|option| (*option).to_owned()));
            let command = check(&args, PRODUCTION).err().map(|refusal| refusal.command);
            prop_assert!(
                matches!(command, Some(RefusedCommand::DbSeed | RefusedCommand::DbSeedReset)),
                "{args:?}: {command:?}"
            );
            if !options.iter().any(|option| matches!(*option, "-r" | "--reset" | "-dr")) {
                prop_assert_eq!(command, Some(RefusedCommand::DbSeed), "{:?}", args);
            }
        }

        #[test]
        fn the_environment_option_is_found_anywhere(
            command in prop_oneof![
                Just(vec!["db", "reset"]),
                Just(vec!["db", "truncate"]),
                Just(vec!["db", "seed", "--reset"]),
                Just(vec!["db", "seed"]),
                Just(vec!["db", "seed", "--dump"]),
                doctor_config(),
            ],
            option in environment_option(),
            position in 0usize..4,
        ) {
            let mut args: Vec<String> = command.iter().map(|part| (*part).to_owned()).collect();
            let position = position.min(args.len());
            for (offset, part) in option.into_iter().enumerate() {
                args.insert(position + offset, part);
            }
            let refusal = check(&args, "development");
            prop_assert!(refusal.is_err(), "{args:?}");
            prop_assert_eq!(refusal.unwrap_err().source, EnvironmentSource::Option);
        }

        #[test]
        fn db_migrate_never_panics(args in proptest::collection::vec(any::<String>(), 0..8)) {
            let _ = db_migrate(&args);
        }

        /// Wherever the option stands and however it is spelt, `db migrate`
        /// is found and the environment is the option's value.
        #[test]
        fn db_migrate_is_found_with_its_environment(
            (name, option) in "[a-z][a-z0-9_]{0,11}".prop_flat_map(|name| {
                (Just(name.clone()), environment_named(&name))
            }),
            position in 0usize..3,
        ) {
            let mut args = vec!["db".to_owned(), "migrate".to_owned()];
            for (offset, part) in option.into_iter().enumerate() {
                args.insert(position + offset, part);
            }
            prop_assert_eq!(
                db_migrate(&args),
                Some(DbMigrate { environment: Some(name) }),
                "{:?}",
                args
            );
        }

        /// clap takes `-e` once at each subcommand level and keeps the
        /// deepest level's value: with one option before `db` and a second
        /// one after `db` or `migrate`, Loco's migrations run in the second
        /// one's environment, so it is the one found.
        #[test]
        fn the_deepest_environment_is_found(
            (outer, outer_option) in "[a-z][a-z0-9_]{0,11}".prop_flat_map(|name| {
                (Just(name.clone()), environment_named(&name))
            }),
            (inner, inner_option) in "[a-z][a-z0-9_]{0,11}".prop_flat_map(|name| {
                (Just(name.clone()), environment_named(&name))
            }),
            after_migrate in any::<bool>(),
        ) {
            let mut args = outer_option;
            args.push("db".to_owned());
            if after_migrate {
                args.push("migrate".to_owned());
                args.extend(inner_option);
            } else {
                args.extend(inner_option);
                args.push("migrate".to_owned());
            }
            prop_assert_eq!(
                db_migrate(&args),
                Some(DbMigrate { environment: Some(inner) }),
                "{:?} (outer {})",
                args,
                outer
            );
        }

        #[test]
        fn commands_without_db_never_migrate(
            args in proptest::collection::vec(harmless_arg(), 0..8),
        ) {
            prop_assert_eq!(db_migrate(&args), None);
        }

        /// Both answers come from one parser, and no command that the
        /// pre-check refuses in production is ever `db migrate`. Without
        /// `-e` among the words, the ambient environment stands. Half of the
        /// lists start with `db migrate`, whatever follows, so that the
        /// property meets it often.
        #[test]
        fn db_migrate_is_never_a_refused_command(
            starts_with_it in any::<bool>(),
            words in proptest::collection::vec(command_token(), 0..7),
        ) {
            let head: &[&str] = if starts_with_it { &["db", "migrate"] } else { &[] };
            let args: Vec<String> =
                head.iter().chain(&words).map(|word| (*word).to_owned()).collect();
            let found = db_migrate(&args);
            if starts_with_it {
                prop_assert!(found.is_some(), "{:?}", args);
            }
            if let Some(found) = found {
                prop_assert!(check(&args, PRODUCTION).is_ok(), "{:?}", args);
                prop_assert_eq!(found.environment, None);
            }
        }
    }
}
