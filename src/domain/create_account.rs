//! The pure rules of the `create_account` task (parity AUTH-09, ADR 0006 §4,
//! §5): its arguments, the guard that keeps it out of a production database
//! before the cut-over import, and the one notice that shows the new
//! account's temporary password.
//!
//! The task creates an account with one role and a temporary password that
//! the system issues, for the first admin of a fresh development or staging
//! database. Production's first accounts come only from the cut-over import
//! (ADR 0006 §4, ADR 0003), and that import refuses a target whose `users`
//! table holds a row (data-migration.md §4.2). So an account created in
//! production before the import, or on staging before its rehearsal import,
//! would make that import refuse to run. Once the import has run, the guard
//! has nothing left to protect, and the task creates an account there as
//! anywhere else. The pre-import invariant (`AGENTS.md`, "The
//! pre-import invariant"; research: DECISIONS R9 (D10)) asks every change
//! that could write such a row in production for a guard of its own:
//! [`ImportGuard`] is this task's. Staging runs `LOCO_ENV=production` too, so
//! the guard cannot tell the two apart; on a fresh staging database the
//! operator passes [`BEFORE_IMPORT`]`:`[`BEFORE_IMPORT_YES`] on purpose.
//!
//! The task's arguments are `key:value` pairs, which
//! [`super::task_arguments`] has already checked for their form. Loco hands
//! the task every key it was given, so [`AccountOptions::from_arguments`]
//! refuses every key that it does not know, as `super::import_mysql::options`
//! does: a misspelt `before_import` must never fall back to the guarded
//! default without a word, nor a misspelt optional argument to anything else.
//! Loco's map of the pairs keeps only the last of two equal keys, so
//! `role:writer role:admin` would make an admin without a word; the task also
//! reads the arguments as they were given (loco-rs 1.4.0 `Vars::args`) and
//! refuses a key that comes twice ([`repeated_argument`]). Every refusal
//! names the argument and says what to write instead. A refusal repeats the
//! value of `role` and `before_import`, which hold no personal data, and
//! never the value of `email` or `name`, which do: the message may end up in
//! a terminal's scrollback or a pod's log.

use std::collections::BTreeMap;

use chrono::{DateTime, SecondsFormat, Utc};

use super::{
    authz::Role,
    database_target::{EnvironmentClass, classify_environment},
    input::FieldError,
    users::{EMAIL_FIELD, NAME_FIELD, UserInput},
};

/// The task's name, as `backend3-cli task create_account` calls it and as it
/// locks under (ADR 0016 §4).
pub const TASK_NAME: &str = "create_account";

/// The argument that gives the new account's e-mail address. The same name
/// as the user editor's field, so a refused address names it as the editor
/// does.
pub const EMAIL: &str = EMAIL_FIELD;

/// The argument that gives the new account's name, the user editor's
/// field's name.
pub const NAME: &str = NAME_FIELD;

/// The argument that gives the new account's one role (ADR 0007 §2).
pub const ROLE: &str = "role";

/// The argument that lets the task create an account in a guarded
/// environment before the cut-over import has run ([`ImportGuard`]).
pub const BEFORE_IMPORT: &str = "before_import";

/// The one value of [`BEFORE_IMPORT`]. Leaving the argument out keeps the
/// guard, so there is no value that says "no".
pub const BEFORE_IMPORT_YES: &str = "yes";

/// Every argument the task takes, in the order in which the usage names
/// them.
pub const ARGUMENTS: [&str; 4] = [EMAIL, NAME, ROLE, BEFORE_IMPORT];

/// The usage line, which every refusal of an argument ends with.
pub const USAGE: &str = "backend3-cli task create_account email:<e-mail address> \
                         \"name:<name>\" role:<writer|secretary|supervisor|admin> \
                         [before_import:yes]";

/// The checked arguments of one run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountOptions {
    /// The name and the e-mail address, checked and trimmed by the user
    /// editor's own rules ([`UserInput::check`]).
    pub input: UserInput,
    /// The one role the account gets.
    pub role: Role,
    /// Whether the operator passed [`BEFORE_IMPORT`]`:`[`BEFORE_IMPORT_YES`].
    pub before_import: bool,
}

/// Why the task refused its arguments. The `Display` text is the message the
/// operator sees: it names the argument and says what to write instead.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ArgumentError {
    /// A key that the task does not take, misspelt or meant for another
    /// task.
    #[error(
        "{TASK_NAME} does not take the argument `{name}`; it takes only email, name, role and \
         before_import: {USAGE}"
    )]
    Unknown {
        /// The key as given.
        name: String,
    },
    /// One of the task's arguments was given more than once. Loco would keep
    /// only the last one, so the task refuses rather than guess which was
    /// meant. The message names the key only, never a value.
    #[error(
        "{TASK_NAME} got the argument `{name}` more than once; give each argument once, as in \
         {USAGE}"
    )]
    Repeated {
        /// The argument's name.
        name: &'static str,
    },
    /// A required argument is missing.
    #[error("{TASK_NAME} needs the argument `{name}`: give {what}, as in {USAGE}")]
    Missing {
        /// The argument's name.
        name: &'static str,
        /// What its value is, for the message.
        what: &'static str,
    },
    /// The name or the e-mail address breaks a rule of the user editor.
    #[error("the argument `{}` of {TASK_NAME} {}; correct it and run the task again", .0.field, .0.rule)]
    Field(FieldError),
    /// `role` names no role.
    #[error(
        "the argument `role` of {TASK_NAME} names no role: {value:?}; write exactly one of \
         writer, secretary, supervisor or admin, in lower case"
    )]
    Role {
        /// The value as given.
        value: String,
    },
    /// `before_import` has another value than [`BEFORE_IMPORT_YES`].
    #[error(
        "the argument `before_import` of {TASK_NAME} takes only the value `yes`, not {value:?}; \
         leave it out to keep the guard before the cut-over import"
    )]
    BeforeImport {
        /// The value as given.
        value: String,
    },
}

/// What the value of each required argument is, for [`ArgumentError::Missing`].
///
/// - `name`: [`EMAIL`], [`NAME`] or [`ROLE`].
fn what(name: &'static str) -> &'static str {
    match name {
        EMAIL => "the new account's e-mail address",
        NAME => "the new account's name, in quotes when it holds a space",
        _ => "its role: writer, secretary, supervisor or admin",
    }
}

/// The first of the task's own arguments ([`ARGUMENTS`]) that `given` holds
/// more than once, or `None` when each comes at most once.
///
/// - `given`: the arguments as they were typed, in order (loco-rs 1.4.0
///   `Vars::args`). Each is read as Loco reads it: the key is the text before
///   the first `:`, and a token without a `:` or with an empty key has none
///   ([`super::task_arguments`] refuses such a token before the task runs).
///
/// "First" is the key whose second occurrence comes first. A key that the
/// task does not take is not reported here, however often it comes: the
/// refusal of an unknown key names it first.
#[must_use]
pub fn repeated_argument(given: &[String]) -> Option<&'static str> {
    let mut seen = [false; ARGUMENTS.len()];
    given.iter().find_map(|token| {
        let (key, _) = token.split_once(':')?;
        let index = ARGUMENTS.iter().position(|name| *name == key)?;
        if seen[index] {
            Some(ARGUMENTS[index])
        } else {
            seen[index] = true;
            None
        }
    })
}

impl AccountOptions {
    /// Parses and checks the task's arguments.
    ///
    /// - `arguments`: the `key:value` arguments as Loco hands them over
    ///   (`Vars::cli`), in which only the last of two equal keys is kept.
    /// - `given`: the same arguments as they were typed (`Vars::args`), from
    ///   which a repeated one is told ([`repeated_argument`]).
    ///
    /// # Errors
    ///
    /// The first problem found, as an [`ArgumentError`] that names the
    /// argument: an unknown key (checked first, in key order), a repeated
    /// argument, a missing `email`, `name` or `role` (in that order), the name
    /// and then the address by the user editor's rules ([`UserInput::check`]),
    /// then `role`, then `before_import`.
    pub fn from_arguments(
        arguments: &BTreeMap<String, String>,
        given: &[String],
    ) -> Result<Self, ArgumentError> {
        if let Some(name) = arguments
            .keys()
            .find(|name| !ARGUMENTS.contains(&name.as_str()))
        {
            return Err(ArgumentError::Unknown { name: name.clone() });
        }
        if let Some(name) = repeated_argument(given) {
            return Err(ArgumentError::Repeated { name });
        }
        let required = |name: &'static str| {
            arguments
                .get(name)
                .map(String::as_str)
                .ok_or(ArgumentError::Missing {
                    name,
                    what: what(name),
                })
        };
        let (email, name, role) = (required(EMAIL)?, required(NAME)?, required(ROLE)?);
        let input = UserInput::check(name, email).map_err(ArgumentError::Field)?;
        let role = Role::from_name(role).ok_or_else(|| ArgumentError::Role {
            value: role.to_owned(),
        })?;
        let before_import = match arguments.get(BEFORE_IMPORT).map(String::as_str) {
            None => false,
            Some(BEFORE_IMPORT_YES) => true,
            Some(value) => {
                return Err(ArgumentError::BeforeImport {
                    value: value.to_owned(),
                });
            }
        };
        Ok(Self {
            input,
            role,
            before_import,
        })
    }
}

/// Whether a run must find the cut-over import's trace before it creates an
/// account: an `import` entry in the activity log, which the import writes
/// for every table when it commits (data-migration.md §5.4) and nothing else
/// writes.
///
/// The guard is on in every environment whose database need not be local,
/// that is every environment but development, test and e2e
/// ([`classify_environment`]): production and staging, which both run
/// `LOCO_ENV=production`, and any other name, which nothing in backend3
/// knows to be a throwaway database. That is the stricter reading of "in
/// production", as the seed's refusal reads every other name
/// (`super::seed::check_environment`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportGuard {
    /// The run creates the account whether the import has run or not: a
    /// local environment, or the operator passed
    /// [`BEFORE_IMPORT`]`:`[`BEFORE_IMPORT_YES`].
    Off,
    /// The run refuses while the activity log holds no `import` entry.
    On {
        /// The environment's name, for the refusal.
        environment: String,
    },
}

impl ImportGuard {
    /// The guard of a run.
    ///
    /// - `environment`: the environment's name as Loco resolved it, such as
    ///   `production`. The comparison is exact, as Loco's own is.
    /// - `before_import`: whether the operator passed
    ///   [`BEFORE_IMPORT`]`:`[`BEFORE_IMPORT_YES`].
    #[must_use]
    pub fn new(environment: &str, before_import: bool) -> Self {
        let local = classify_environment(environment) == EnvironmentClass::LocalOnly;
        if local || before_import {
            Self::Off
        } else {
            Self::On {
                environment: environment.to_owned(),
            }
        }
    }

    /// Whether the run needs to know if the import has run.
    #[must_use]
    pub const fn needs_import(&self) -> bool {
        matches!(self, Self::On { .. })
    }

    /// Checks the guard against what the database holds.
    ///
    /// - `import_ran`: whether the activity log holds an `import` entry. The
    ///   caller reads it only when [`ImportGuard::needs_import`] says so.
    ///
    /// # Errors
    ///
    /// [`BeforeImportRefusal`] when the guard is on and the import has not
    /// run.
    pub fn check(&self, import_ran: bool) -> Result<(), BeforeImportRefusal> {
        match self {
            Self::On { environment } if !import_ran => Err(BeforeImportRefusal {
                environment: environment.clone(),
            }),
            _ => Ok(()),
        }
    }
}

/// The refusal of a run in a guarded environment before the cut-over import.
/// The `Display` text is the message the operator sees.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "Refusing to create an account in the `{environment}` environment: the cut-over import has \
     not run here (the activity log holds no `import` entry). An account created in production \
     before the cut-over window makes the cut-over import refuse to run, because the import \
     never merges into a database whose `users` table holds a row (data-migration.md §4.2); \
     production's first accounts come only from that import. Staging runs as `production` too: \
     on a fresh staging database, where you do mean to create the first account before its \
     rehearsal import, run the task again with the argument `before_import:yes`; that import \
     then refuses until the database is recreated. Nothing was written."
)]
pub struct BeforeImportRefusal {
    /// The environment's name.
    pub environment: String,
}

/// The text that shows the new account's temporary password, once: the task
/// writes it to stdout and nowhere else, never into the log.
///
/// - `account_id`: the new account's id, by which the operator can find it
///   in the admin („Felhasználók”) without its address.
/// - `role`: the role it got.
/// - `password`: the temporary password, as the person will type it.
/// - `expires_at`: from when the password opens nothing
///   (`admin_auth.temp_password_ttl_secs` after the run, ADR 0006 §5).
///
/// It names neither the address nor the name, which the operator typed and
/// which are personal data. The password stands on a line of its own, so
/// that it can be copied without the words around it.
#[must_use]
pub fn created_notice(
    account_id: i64,
    role: Role,
    password: &str,
    expires_at: DateTime<Utc>,
) -> String {
    let expiry = expires_at.to_rfc3339_opts(SecondsFormat::Secs, true);
    format!(
        "Created the account with id {account_id} and the role {role}. Its temporary password, \
         shown only this once:\n\n    {password}\n\nIt opens only the forced password change \
         and expires at {expiry}.\n"
    )
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::domain::{
        database_target::LOCAL_ONLY_ENVIRONMENTS,
        input::FieldRule,
        users::{EMAIL_MAX_CHARS, NAME_MAX_CHARS},
    };

    /// The arguments of `pairs`, as Loco hands them over.
    fn arguments(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|&(key, value)| (key.to_owned(), value.to_owned()))
            .collect()
    }

    /// The arguments of a valid run, with `role`.
    fn valid(role: &str) -> Vec<(&'static str, String)> {
        vec![
            (EMAIL, "elso-admin@example.test".to_owned()),
            (NAME, "Első Adminisztrátor".to_owned()),
            (ROLE, role.to_owned()),
        ]
    }

    /// The arguments of `pairs` as they were typed, in order, as Loco keeps
    /// them beside its map (`Vars::args`).
    fn typed(pairs: &[(&str, &str)]) -> Vec<String> {
        pairs
            .iter()
            .map(|(key, value)| format!("{key}:{value}"))
            .collect()
    }

    /// Parses `pairs`, both as Loco's map and as typed, as the task does.
    fn parse(pairs: &[(&str, String)]) -> Result<AccountOptions, ArgumentError> {
        let pairs: Vec<(&str, &str)> = pairs.iter().map(|(k, v)| (*k, v.as_str())).collect();
        AccountOptions::from_arguments(&arguments(&pairs), &typed(&pairs))
    }

    fn instant() -> DateTime<Utc> {
        "2026-12-11T07:00:00Z".parse().expect("RFC 3339")
    }

    #[test]
    fn every_role_is_taken_by_its_name() {
        for role in Role::ALL {
            let options = parse(&valid(role.name())).expect("valid");
            assert_eq!(options.role, role);
            assert_eq!(options.input.email(), "elso-admin@example.test");
            assert_eq!(options.input.name(), "Első Adminisztrátor");
            assert!(!options.before_import);
        }
        let names = Role::ALL.map(Role::name);
        assert_eq!(names, ["writer", "secretary", "supervisor", "admin"]);
    }

    #[test]
    fn the_name_and_the_address_are_trimmed_as_the_editor_trims_them() {
        let pairs = [
            (EMAIL, "  elso-admin@example.test ".to_owned()),
            (NAME, " Első Adminisztrátor\u{3000}".to_owned()),
            (ROLE, "admin".to_owned()),
        ];
        let options = parse(&pairs).expect("valid");
        assert_eq!(options.input.email(), "elso-admin@example.test");
        assert_eq!(options.input.name(), "Első Adminisztrátor");
    }

    #[test]
    fn before_import_takes_yes_only() {
        let mut pairs = valid("admin");
        pairs.push((BEFORE_IMPORT, "yes".to_owned()));
        assert!(parse(&pairs).expect("valid").before_import);
        for value in ["", "no", "true", "Yes", " yes", "1"] {
            let mut pairs = valid("admin");
            pairs.push((BEFORE_IMPORT, value.to_owned()));
            let refusal = parse(&pairs).expect_err(value);
            assert_eq!(
                refusal,
                ArgumentError::BeforeImport {
                    value: value.to_owned()
                }
            );
            assert!(refusal.to_string().contains("`before_import`"), "{refusal}");
        }
    }

    #[test]
    fn an_unknown_key_is_refused_first_and_named() {
        let mut pairs = valid("nobody");
        pairs.push(("mode", "apply".to_owned()));
        pairs.push(("before-import", "yes".to_owned()));
        let refusal = parse(&pairs).expect_err("unknown");
        // Key order: `-` sorts before `m`.
        assert_eq!(
            refusal,
            ArgumentError::Unknown {
                name: "before-import".to_owned()
            }
        );
        assert_eq!(
            refusal.to_string(),
            format!(
                "create_account does not take the argument `before-import`; it takes only \
                 email, name, role and before_import: {USAGE}"
            )
        );
    }

    #[test]
    fn a_repeated_argument_is_refused_by_name_without_its_values() {
        for name in ARGUMENTS {
            for second in ["masodik-titok", "admin", "yes"] {
                let mut pairs = valid("writer");
                pairs.push((BEFORE_IMPORT, "yes".to_owned()));
                pairs.push((name, second.to_owned()));
                let refusal = parse(&pairs).expect_err(name);
                assert_eq!(refusal, ArgumentError::Repeated { name });
                let message = refusal.to_string();
                assert_eq!(
                    message,
                    format!(
                        "create_account got the argument `{name}` more than once; give each \
                         argument once, as in {USAGE}"
                    )
                );
                assert!(!message.contains("masodik-titok"), "{message}");
                assert!(!message.contains("elso-admin"), "{message}");
            }
        }
        // The same value twice is refused too: the rule is about the key.
        let mut pairs = valid("admin");
        pairs.push((ROLE, "admin".to_owned()));
        assert_eq!(parse(&pairs), Err(ArgumentError::Repeated { name: ROLE }));
    }

    #[test]
    fn an_unknown_key_comes_before_a_repeated_one_and_that_before_a_missing_one() {
        let pairs = [
            (ROLE, "writer".to_owned()),
            (ROLE, "admin".to_owned()),
            ("mode", "apply".to_owned()),
        ];
        assert_eq!(
            parse(&pairs),
            Err(ArgumentError::Unknown {
                name: "mode".to_owned()
            })
        );
        // `email` and `name` are missing, and `role` comes twice.
        assert_eq!(
            parse(&pairs[..2]),
            Err(ArgumentError::Repeated { name: ROLE })
        );
    }

    #[test]
    fn repeated_argument_reads_keys_as_loco_does() {
        let given = |tokens: &[&str]| tokens.iter().map(|&t| t.to_owned()).collect::<Vec<_>>();
        assert_eq!(repeated_argument(&[]), None);
        assert_eq!(
            repeated_argument(&given(&["email:a@x.test", "name:A", "role:admin"])),
            None
        );
        // The key ends at the first colon; the value may hold more.
        assert_eq!(
            repeated_argument(&given(&["name:a:b", "name:c"])),
            Some(NAME)
        );
        // An unknown key is no business of this check, however often it
        // comes, nor a token without a key.
        assert_eq!(
            repeated_argument(&given(&["mode:a", "mode:b", ":x", ":y", "role", "role"])),
            None
        );
        // The key whose second occurrence comes first.
        assert_eq!(
            repeated_argument(&given(&["role:a", "email:b", "email:c", "role:d"])),
            Some(EMAIL)
        );
        // Keys are compared exactly, as Loco compares them.
        assert_eq!(
            repeated_argument(&given(&["role:a", "Role:b", "role :c"])),
            None
        );
    }

    #[test]
    fn a_missing_argument_is_named_in_the_order_email_name_role() {
        for (missing, expected) in [(EMAIL, EMAIL), (NAME, NAME), (ROLE, ROLE)] {
            let pairs: Vec<_> = valid("admin")
                .into_iter()
                .filter(|(key, _)| *key != missing)
                .collect();
            let refusal = parse(&pairs).expect_err(missing);
            assert!(
                matches!(refusal, ArgumentError::Missing { name, .. } if name == expected),
                "{refusal:?}"
            );
            assert!(
                refusal.to_string().starts_with(&format!(
                    "create_account needs the argument `{expected}`: give "
                )),
                "{refusal}"
            );
        }
        let refusal = parse(&[]).expect_err("nothing");
        assert!(matches!(
            refusal,
            ArgumentError::Missing { name: EMAIL, .. }
        ));
    }

    #[test]
    fn a_bad_name_or_address_is_refused_by_the_editors_rules_and_named() {
        let cases = [
            (NAME, "   ", FieldRule::Required),
            (
                NAME,
                &"n".repeat(NAME_MAX_CHARS + 1),
                FieldRule::TooLong {
                    max: NAME_MAX_CHARS,
                },
            ),
            (NAME, "Nul\u{0}név", FieldRule::InvalidCharacter),
            (EMAIL, "", FieldRule::Required),
            (EMAIL, "nem-cim", FieldRule::InvalidEmail),
            (
                EMAIL,
                &format!("{}@example.test", "a".repeat(EMAIL_MAX_CHARS)),
                FieldRule::TooLong {
                    max: EMAIL_MAX_CHARS,
                },
            ),
        ];
        for (field, value, rule) in cases {
            let pairs: Vec<_> = valid("admin")
                .into_iter()
                .map(|(key, old)| (key, if key == field { value.to_owned() } else { old }))
                .collect();
            let refusal = parse(&pairs).expect_err(value);
            assert_eq!(refusal, ArgumentError::Field(FieldError::new(field, rule)));
            let message = refusal.to_string();
            assert!(
                message.starts_with(&format!("the argument `{field}` of create_account {rule}")),
                "{message}"
            );
        }
    }

    #[test]
    fn the_name_is_checked_before_the_address() {
        let pairs = [
            (EMAIL, "nem-cim".to_owned()),
            (NAME, String::new()),
            (ROLE, "admin".to_owned()),
        ];
        assert_eq!(
            parse(&pairs),
            Err(ArgumentError::Field(FieldError::new(
                NAME,
                FieldRule::Required
            )))
        );
    }

    #[test]
    fn an_unknown_role_is_refused_and_named_after_the_fields() {
        for value in ["", "Admin", "ADMIN", " admin", "editor", "rendszergazda"] {
            let refusal = parse(&valid(value)).expect_err(value);
            assert_eq!(
                refusal,
                ArgumentError::Role {
                    value: value.to_owned()
                }
            );
            assert!(
                refusal
                    .to_string()
                    .starts_with("the argument `role` of create_account names no role: "),
                "{refusal}"
            );
        }
        // The fields come first.
        let mut pairs = valid("editor");
        pairs[0].1 = "nem-cim".to_owned();
        assert!(matches!(parse(&pairs), Err(ArgumentError::Field(_))));
    }

    #[test]
    fn no_refusal_repeats_the_address_or_the_name() {
        let pairs = [
            (EMAIL, "titkos-cim".to_owned()),
            (NAME, "Titkos Név".to_owned()),
            (ROLE, "admin".to_owned()),
        ];
        let message = parse(&pairs).expect_err("bad address").to_string();
        assert!(!message.contains("titkos-cim"), "{message}");
        assert!(!message.contains("Titkos"), "{message}");
    }

    #[test]
    fn the_guard_is_off_in_the_local_environments_and_with_before_import() {
        for environment in LOCAL_ONLY_ENVIRONMENTS {
            for before_import in [false, true] {
                let guard = ImportGuard::new(environment, before_import);
                assert_eq!(guard, ImportGuard::Off, "{environment}");
                assert!(!guard.needs_import());
                assert_eq!(guard.check(false), Ok(()));
            }
        }
        for environment in ["production", "staging", "Production", ""] {
            assert_eq!(ImportGuard::new(environment, true), ImportGuard::Off);
        }
    }

    #[test]
    fn the_guard_refuses_production_and_every_other_name_before_the_import() {
        for environment in ["production", "staging", "Production", "test ", ""] {
            let guard = ImportGuard::new(environment, false);
            assert!(guard.needs_import(), "{environment:?}");
            assert_eq!(guard.check(true), Ok(()));
            let refusal = guard.check(false).expect_err(environment);
            assert_eq!(refusal.environment, environment);
            let message = refusal.to_string();
            assert!(
                message.starts_with(&format!(
                    "Refusing to create an account in the `{environment}` environment: "
                )),
                "{message}"
            );
            assert!(message.contains("before_import:yes"), "{message}");
            assert!(message.contains("data-migration.md §4.2"), "{message}");
        }
    }

    #[test]
    fn the_notice_shows_the_password_on_a_line_of_its_own() {
        let notice = created_notice(7, Role::Admin, "ABCDEFGH23456789", instant());
        assert_eq!(
            notice,
            "Created the account with id 7 and the role admin. Its temporary password, shown \
             only this once:\n\n    ABCDEFGH23456789\n\nIt opens only the forced password \
             change and expires at 2026-12-11T07:00:00Z.\n"
        );
    }

    proptest! {
        /// Whatever else is given, a key outside ARGUMENTS is refused by
        /// name before anything else.
        #[test]
        fn any_unknown_key_is_refused_by_name(
            key in "[a-z_-]{1,20}",
            value in any::<String>(),
        ) {
            prop_assume!(!ARGUMENTS.contains(&key.as_str()));
            let pairs = [(ROLE, "nobody"), (ROLE, "admin"), (key.as_str(), value.as_str())];
            let refusal = AccountOptions::from_arguments(&arguments(&pairs), &typed(&pairs))
                .expect_err("unknown");
            prop_assert_eq!(refusal, ArgumentError::Unknown { name: key });
        }

        /// Any argument of the task given twice, with any values and
        /// wherever the second comes, is refused by its name, and the
        /// refusal repeats neither value.
        #[test]
        fn any_repeated_argument_is_refused_by_name(
            name in prop::sample::select(ARGUMENTS.to_vec()),
            // "zz" occurs nowhere in the message, so a value found there
            // would be the value itself.
            first in "zz[a-z@.]{1,18}",
            second in "zz[a-z@.]{1,18}",
            at in 0_usize..=4,
        ) {
            let mut pairs = vec![
                (EMAIL, "elso-admin@example.test"),
                (NAME, "Első Adminisztrátor"),
                (ROLE, "writer"),
            ];
            if name == BEFORE_IMPORT {
                pairs.push((BEFORE_IMPORT, "yes"));
            }
            // Give the argument the first value where it stands, and add
            // the second one at a chosen place.
            for pair in &mut pairs {
                if pair.0 == name {
                    pair.1 = first.as_str();
                }
            }
            pairs.insert(at.min(pairs.len()), (name, second.as_str()));
            let refusal = AccountOptions::from_arguments(&arguments(&pairs), &typed(&pairs))
                .expect_err("repeated");
            prop_assert_eq!(&refusal, &ArgumentError::Repeated { name });
            let message = refusal.to_string();
            prop_assert!(!message.contains(&first), "{}", message);
            prop_assert!(!message.contains(&second), "{}", message);
        }

        /// Arguments that each come once are never refused as repeated.
        #[test]
        fn distinct_arguments_are_never_repeated(
            keys in prop::sample::subsequence(ARGUMENTS.to_vec(), 0..=ARGUMENTS.len()),
            others in prop::collection::vec("[a-z]{1,8}", 0..4),
            value in any::<String>(),
        ) {
            let mut given: Vec<String> = keys.iter().map(|key| format!("{key}:{value}")).collect();
            given.extend(others.iter().map(|other| format!("x{other}:{value}")));
            prop_assert_eq!(repeated_argument(&given), None);
        }

        /// A role is taken exactly when it is one of the four names.
        #[test]
        fn a_role_is_taken_exactly_when_it_names_one(value in any::<String>()) {
            let pairs = [
                (EMAIL, "elso-admin@example.test".to_owned()),
                (NAME, "Első Adminisztrátor".to_owned()),
                (ROLE, value.clone()),
            ];
            match parse(&pairs) {
                Ok(options) => prop_assert_eq!(options.role.name(), value.as_str()),
                Err(refusal) => {
                    prop_assert!(!Role::ALL.map(Role::name).contains(&value.as_str()));
                    prop_assert_eq!(refusal, ArgumentError::Role { value });
                }
            }
        }

        /// The parsed input is exactly what the user editor would store.
        #[test]
        fn the_input_is_the_editors(name in any::<String>(), email in any::<String>()) {
            let pairs = [
                (EMAIL, email.clone()),
                (NAME, name.clone()),
                (ROLE, "writer".to_owned()),
            ];
            let parsed = parse(&pairs).map(|options| options.input);
            prop_assert_eq!(parsed, UserInput::check(&name, &email).map_err(ArgumentError::Field));
        }

        /// The guard is on exactly outside the local environments without
        /// before_import, and then refuses exactly when the import has not run.
        #[test]
        fn the_guard_refuses_exactly_a_guarded_run_before_the_import(
            environment in prop_oneof![
                Just("development".to_owned()),
                Just("test".to_owned()),
                Just("e2e".to_owned()),
                Just("production".to_owned()),
                any::<String>(),
            ],
            before_import: bool,
            import_ran: bool,
        ) {
            let guard = ImportGuard::new(&environment, before_import);
            let local = LOCAL_ONLY_ENVIRONMENTS.contains(&environment.as_str());
            prop_assert_eq!(guard.needs_import(), !local && !before_import);
            prop_assert_eq!(
                guard.check(import_ran).is_err(),
                !local && !before_import && !import_ran
            );
        }

        /// The notice holds the password exactly once, on a line of its
        /// own, and the expiry to the second.
        #[test]
        fn the_notice_holds_the_password_once(
            account_id in 1_i64..=i64::MAX,
            role in prop::sample::select(Role::ALL.to_vec()),
            password in "[2-9A-HJ-NP-Z]{16}",
            seconds in 0_i64..=4_102_444_800,
        ) {
            let expires_at = DateTime::from_timestamp(seconds, 0).expect("in range");
            let notice = created_notice(account_id, role, &password, expires_at);
            prop_assert_eq!(notice.matches(&password).count(), 1);
            let line = format!("\n    {password}\n");
            prop_assert!(notice.contains(&line));
            let expiry = expires_at.to_rfc3339_opts(SecondsFormat::Secs, true);
            prop_assert!(notice.contains(&expiry));
            let id = format!("id {account_id} ");
            prop_assert!(notice.contains(&id));
        }
    }
}
