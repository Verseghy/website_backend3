//! The pure rules of the `staging_seed` task (ADR 0113; research: DECISIONS
//! R80 (D363)): its argument, the guards that keep it out of production, and
//! what it tells the operator before and after a run.
//!
//! The task fills an empty staging database with invented content
//! ([`content`]), so that staging can be clicked through after the go-live
//! step has emptied it. Staging runs production's configuration and image
//! (`LOCO_ENV=production`), so nothing that Loco knows tells the two apart,
//! and one wrong terminal is all that separates a run on staging from one on
//! production. So four guards stand in the way, each of which refuses alone,
//! and none of which trusts another (ADR 0113 says what happens when each one
//! fails alone):
//!
//! 1. **The switch**: `settings.staging_seed.enabled` is off in every
//!    committed configuration, and only staging's manifests turn it on.
//! 2. **The addresses**: whatever the switch says, the task refuses when an
//!    address that the process is configured with is production's
//!    ([`Addresses`]), or when it cannot tell.
//! 3. **The confirmation**: the operator types the host name of the backend3
//!    to fill ([`CONFIRM`]), which must be the one the process is configured
//!    with. A command that was meant for another pod names another host.
//! 4. **The empty database**: every table that content lives in is empty
//!    ([`guarded_tables`]), checked under a lock in the transaction that
//!    writes.
//!
//! The first three need no database, and [`Clearance::check`] is the only way
//! to pass them: the function that writes takes a [`Clearance`], so no caller
//! can write without them. The task reads the fourth in its transaction and
//! refuses through [`Refusal::NotEmpty`] and [`Refusal::MissingTable`].
//!
//! Every refusal says what to fix and that nothing was written. None of them
//! repeats a configured address: the operator has to look at the deployment
//! that they mean, and must not be able to paste the answer from the refusal.

pub mod content;
pub mod placeholder;

use std::collections::BTreeMap;

use url::{Host, Url};

use super::import_mysql::target::IMPORT_TARGET_TABLES;
use content::Counts;

/// The task's name, as `backend3-cli task staging_seed` calls it and as it
/// locks under (ADR 0016 §4). It says staging, so that nobody takes it for
/// `db seed` or for a step of the cut-over.
pub const TASK_NAME: &str = "staging_seed";

/// The argument that confirms the run: the host name of the public address of
/// the backend3 whose database the operator means to fill.
pub const CONFIRM: &str = "confirm";

/// Every argument the task takes.
pub const ARGUMENTS: [&str; 1] = [CONFIRM];

/// The usage line, which every refusal of an argument shows.
pub const USAGE: &str =
    "backend3-cli task staging_seed confirm:<host name of this staging's public address>";

/// The full key of the switch, for messages. `crate::settings` reads it.
pub const ENABLED_KEY: &str = "settings.staging_seed.enabled";

/// The environment variable that `config/production.yaml` reads the switch
/// from, for messages.
pub const ENABLED_ENV: &str = "STAGING_SEED_ENABLED";

/// What every public name of production holds, and no name of staging: the
/// school's domain without its ending. The public website, the admin, the
/// APIs and the media server all live under it (ADR 0014).
///
/// It is the one host name in backend3's Rust code. ADR 0014 keeps host names
/// out of the code, because code that needs one gets it as an argument; ADR
/// 0113 §3 makes this exception, because a refusal whose name came from the
/// configuration would fail together with that configuration. It is only ever
/// compared with, never used to build an address.
pub const PRODUCTION_NAME: &str = "verseghy-gimnazium";

/// The tables that the task checks beside those that the legacy import
/// writes ([`IMPORT_TARGET_TABLES`]): the content that release 1 adds, which
/// only editors and the cut-over's seed write (ADR 0019 §5). A production
/// database that somehow held nothing else would still be refused for one of
/// these.
pub const RELEASE_1_TABLES: [&str; 4] = ["notices", "banners", "diaktoll_issues", "site_settings"];

/// Every table that must be empty before the task writes, in the order in
/// which they are checked: those of the legacy import, then
/// [`RELEASE_1_TABLES`].
///
/// The import's own list comes first and whole, `users` at its head: a
/// database with an account is in use, whatever else it holds. The task
/// itself writes only some of them.
pub fn guarded_tables() -> impl Iterator<Item = &'static str> {
    IMPORT_TARGET_TABLES.into_iter().chain(RELEASE_1_TABLES)
}

/// The checked arguments of one run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedOptions {
    /// The host name that the operator typed, as given.
    pub confirm: String,
}

/// Why the task refused its arguments. The `Display` text is the message the
/// operator sees.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ArgumentError {
    /// A key that the task does not take.
    #[error(
        "{TASK_NAME} does not take the argument `{name}`; it takes only `{CONFIRM}`, as in {USAGE}. \
         Nothing was written."
    )]
    Unknown {
        /// The key as given.
        name: String,
    },
    /// The argument was given more than once. Loco would keep only the last
    /// one, and a run must not rest on a guess.
    #[error(
        "{TASK_NAME} got the argument `{name}` more than once; give it once, as in {USAGE}. \
         Nothing was written."
    )]
    Repeated {
        /// The argument's name.
        name: &'static str,
    },
    /// The confirmation is missing or empty.
    #[error(
        "{TASK_NAME} needs the argument `{CONFIRM}`: it writes made-up content into the database \
         of the backend3 it runs in, so name the one you mean by the host name of its public \
         address, as in {USAGE}. Nothing was written."
    )]
    Missing,
}

impl SeedOptions {
    /// Parses and checks the task's arguments.
    ///
    /// - `arguments`: the `key:value` arguments as Loco hands them over
    ///   (`Vars::cli`), in which only the last of two equal keys is kept.
    /// - `given`: the same arguments as they were typed (`Vars::args`), from
    ///   which a repeated one is told.
    ///
    /// Whether the host name is the right one is [`Clearance::check`]'s to
    /// say.
    ///
    /// # Errors
    ///
    /// The first problem found: an unknown key (in key order), a repeated
    /// argument, a missing or empty `confirm`.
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
        if let Some(name) = super::task_arguments::repeated_key(&ARGUMENTS, given) {
            return Err(ArgumentError::Repeated { name });
        }
        match arguments.get(CONFIRM) {
            Some(confirm) if !confirm.is_empty() => Ok(Self {
                confirm: confirm.clone(),
            }),
            _ => Err(ArgumentError::Missing),
        }
    }
}

/// The addresses that a backend3 process is configured with, all of which
/// production's manifests set to production's public names and staging's to
/// staging's. A struct rather than a list, so that a caller cannot leave one
/// out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Addresses<'a> {
    /// `server.host`, from `HOST`: backend3's own public address.
    pub host: &'a str,
    /// `settings.admin_auth.origin`, from `HOST` too: the admin's origin. A
    /// key of its own, so a configuration that sets it apart is still seen.
    pub admin_origin: &'a str,
    /// `settings.public_site_url`, from `PUBLIC_SITE_URL`: the public
    /// website.
    pub public_site_url: &'a str,
    /// `settings.media.public_base_url`, from `MEDIA_PUBLIC_BASE_URL`: the
    /// base of the public media URLs.
    pub media_public_base_url: &'a str,
}

/// What is wrong with one configured address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AddressProblem {
    /// Its host is one of production's public names.
    #[error(
        "is one of production's public names. This task never runs on production. If this is \
         staging, its manifests must give it staging's own address first"
    )]
    Production,
    /// It is no `http` or `https` URL with a host.
    #[error(
        "is not an http or https URL with a host name, so the task cannot tell whether it is \
         production's. Write staging's own address there, with its scheme"
    )]
    Unreadable,
    /// Its host is an IP address, which may be production's own.
    #[error(
        "names an IP address, so the task cannot tell whether it is production's. Write \
         staging's own host name there"
    )]
    Numeric,
}

/// What an address's host is, as far as the guards look at it.
///
/// - `address`: the configured text.
///
/// The host is read with the `url` crate, the WHATWG parser that browsers
/// follow, so every spelling that a browser would take to production comes
/// out as the one lower-case ASCII name: capitals, a trailing dot, a port, a
/// user name, percent-encoded or full-width letters. The name counts wherever
/// it stands in the host: a subdomain, another ending than `.net`, or a part
/// of a longer label. Refusing a name that only looks like production's costs
/// a rename, and passing one that is production's costs the live site.
///
/// An IP address is refused unless it is the loopback address, which is what
/// a developer's machine and the tests use.
///
/// # Errors
///
/// The [`AddressProblem`] that keeps the task from running with it.
pub fn staging_host(address: &str) -> Result<String, AddressProblem> {
    let url = Url::parse(address).map_err(|_| AddressProblem::Unreadable)?;
    // Another scheme's host is opaque text that the parser does not
    // normalise, so the comparison below would mean nothing.
    if !matches!(url.scheme(), "http" | "https") {
        return Err(AddressProblem::Unreadable);
    }
    match url.host().ok_or(AddressProblem::Unreadable)? {
        Host::Domain(name) if name.contains(PRODUCTION_NAME) => Err(AddressProblem::Production),
        Host::Domain(name) => Ok(name.to_owned()),
        Host::Ipv4(ip) if ip.is_loopback() => Ok(ip.to_string()),
        Host::Ipv6(ip) if ip.is_loopback() => Ok(format!("[{ip}]")),
        Host::Ipv4(_) | Host::Ipv6(_) => Err(AddressProblem::Numeric),
    }
}

/// Why the task refused to run. The `Display` text is the message the
/// operator sees: what stands in the way, what to do, and that nothing was
/// written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    /// The switch is off.
    #[error(
        "Refusing to run {TASK_NAME}: {ENABLED_KEY} is off, as it is everywhere but on staging. \
         The task writes made-up content, so only staging's manifests turn it on, with \
         {ENABLED_ENV}=true. If this is staging, set it there; if this is production, stop: the \
         task must never run here (ADR 0113). Nothing was written."
    )]
    Disabled,
    /// A configured address is production's, or cannot be told from it.
    #[error(
        "Refusing to run {TASK_NAME}: `{key}` ({variable} in production.yaml) {problem} \
         (ADR 0113). Nothing was written."
    )]
    Address {
        /// The configuration key of the address.
        key: &'static str,
        /// The environment variable that `config/production.yaml` reads it
        /// from.
        variable: &'static str,
        /// What is wrong with it.
        problem: AddressProblem,
    },
    /// The confirmation names another host than the configured one.
    #[error(
        "Refusing to run {TASK_NAME}: the argument `{CONFIRM}` does not name the host of this \
         backend3's own public address (`server.host`, HOST in its manifests). Either this is \
         not the pod you mean, or the name is not written as a host name alone, without https://, \
         port or path. Look the address up in the manifests of the staging you want to fill, not \
         in this pod. Nothing was written."
    )]
    Confirmation,
    /// A guarded table does not exist.
    #[error(
        "Refusing to run {TASK_NAME}: the database has no table `{table}`, so it is not migrated \
         to this build. Migrate it with `backend3-cli db migrate` and run the task again. Nothing \
         was written."
    )]
    MissingTable {
        /// The first table of [`guarded_tables`] that is missing.
        table: &'static str,
    },
    /// A guarded table holds a row.
    #[error(
        "Refusing to run {TASK_NAME}: the table `{table}` already holds a row, and the task \
         fills only an empty, freshly migrated database (ADR 0113). It never adds to content that \
         is there, a second run of its own included. If this is staging and its content may go, \
         recreate its database, empty its uploads volume, where the pictures of an earlier run stay \
         otherwise, migrate the database with `backend3-cli db migrate`, and run the task before \
         anything else writes to it, the first account included. Nothing was written."
    )]
    NotEmpty {
        /// The first table of [`guarded_tables`] that holds a row.
        table: &'static str,
    },
}

/// The proof that the switch, the addresses and the confirmation allow a run.
///
/// The only way to get one is [`Clearance::check`], and the function that
/// writes the content takes one, so the guards cannot be left out. It does
/// not stand for the fourth guard, the empty database, which only the writing
/// transaction can check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clearance {
    /// The host name of this backend3's public address.
    host: String,
}

impl Clearance {
    /// Checks the three guards that need no database, in this order: the
    /// switch, the addresses in the order of [`Addresses`], the confirmation.
    ///
    /// - `enabled`: `settings.staging_seed.enabled`.
    /// - `addresses`: what the process is configured with.
    /// - `options`: the checked arguments of the run.
    ///
    /// The confirmation is compared with the host name alone, without regard
    /// to the case of ASCII letters, as host names are.
    ///
    /// # Errors
    ///
    /// The [`Refusal`] of the first guard that does not hold.
    pub fn check(
        enabled: bool,
        addresses: &Addresses<'_>,
        options: &SeedOptions,
    ) -> Result<Self, Refusal> {
        if !enabled {
            return Err(Refusal::Disabled);
        }
        let host = checked("server.host", "HOST", addresses.host)?;
        for (key, variable, address) in [
            ("settings.admin_auth.origin", "HOST", addresses.admin_origin),
            (
                "settings.public_site_url",
                "PUBLIC_SITE_URL",
                addresses.public_site_url,
            ),
            (
                "settings.media.public_base_url",
                "MEDIA_PUBLIC_BASE_URL",
                addresses.media_public_base_url,
            ),
        ] {
            checked(key, variable, address)?;
        }
        if !options.confirm.eq_ignore_ascii_case(&host) {
            return Err(Refusal::Confirmation);
        }
        Ok(Self { host })
    }

    /// The host name of this backend3's public address, which the operator
    /// confirmed.
    #[must_use]
    pub fn host(&self) -> &str {
        &self.host
    }
}

/// The host of one configured address, or the refusal that names its key.
///
/// - `key`: its configuration key.
/// - `variable`: the environment variable behind it.
/// - `address`: the configured text.
fn checked(key: &'static str, variable: &'static str, address: &str) -> Result<String, Refusal> {
    staging_host(address).map_err(|problem| Refusal::Address {
        key,
        variable,
        problem,
    })
}

/// What the task prints once every guard has passed and before it writes:
/// where it is, what it is about to write, and how.
///
/// - `clearance`: the passed guards, for the host name.
/// - `database`: the name of the database that the transaction is in, as
///   PostgreSQL gives it.
/// - `counts`: what the run will write ([`Counts::planned`]).
/// - `week`: the canteen's week, as its Monday and its Friday.
#[must_use]
pub fn plan_notice(
    clearance: &Clearance,
    database: &str,
    counts: &Counts,
    week: (chrono::NaiveDate, chrono::NaiveDate),
) -> String {
    let (monday, friday) = week;
    format!(
        "{TASK_NAME} is about to write made-up content into an empty database.\n\
         \x20 backend3:  {host}\n\
         \x20 database:  {database}\n\
         \x20 content:   {counts}\n\
         \x20 canteen:   {monday} to {friday}\n\
         Everything is written in one transaction, as the system („Rendszer” in the activity \
         log). No account is created.\n",
        host = clearance.host(),
    )
}

/// What the task prints after the commit: what it wrote and what comes next.
///
/// - `counts`: what the run wrote.
#[must_use]
pub fn done_notice(counts: &Counts) -> String {
    format!(
        "{TASK_NAME} wrote {counts}. Every text, name and picture is invented.\n\
         Next: create the first account with the create_account task and before_import:yes \
         (AGENTS.md, \"The first account\"). The legacy import refuses this database from now on; \
         a rehearsal needs a recreated one.\n"
    )
}

/// What the task prints when another run holds its lock.
pub const SKIPPED_RUN: &str =
    "staging_seed did nothing: another run of it is working on this database right now.\n";

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// A staging that does not exist (RFC 2606).
    const HOST: &str = "https://backend3.staging.example";

    /// The addresses of that staging.
    fn addresses() -> Addresses<'static> {
        Addresses {
            host: HOST,
            admin_origin: HOST,
            public_site_url: "https://www.staging.example",
            media_public_base_url: "https://media.staging.example/storage",
        }
    }

    /// The options of a run that names that staging.
    fn options() -> SeedOptions {
        SeedOptions {
            confirm: "backend3.staging.example".to_owned(),
        }
    }

    /// Parses `pairs` as the task does: Loco's map and the typed words.
    fn parse(pairs: &[(&str, &str)]) -> Result<SeedOptions, ArgumentError> {
        let map = pairs
            .iter()
            .map(|&(key, value)| (key.to_owned(), value.to_owned()))
            .collect();
        let typed: Vec<String> = pairs.iter().map(|(k, v)| format!("{k}:{v}")).collect();
        SeedOptions::from_arguments(&map, &typed)
    }

    #[test]
    fn the_arguments_are_the_confirmation_alone() {
        assert_eq!(
            parse(&[(CONFIRM, "backend3.staging.example")]),
            Ok(options())
        );
        assert_eq!(parse(&[]), Err(ArgumentError::Missing));
        assert_eq!(parse(&[(CONFIRM, "")]), Err(ArgumentError::Missing));
        assert_eq!(
            parse(&[(CONFIRM, "a"), (CONFIRM, "b")]),
            Err(ArgumentError::Repeated { name: CONFIRM })
        );
        // An unknown key is named first, whatever else is wrong.
        assert_eq!(
            parse(&[("confirmed", "yes")]),
            Err(ArgumentError::Unknown {
                name: "confirmed".to_owned()
            })
        );
        for error in [
            parse(&[]).expect_err("missing"),
            parse(&[("force", "yes")]).expect_err("unknown"),
            parse(&[(CONFIRM, "a"), (CONFIRM, "a")]).expect_err("repeated"),
        ] {
            let message = error.to_string();
            assert!(message.contains(USAGE), "{message}");
            assert!(message.ends_with("Nothing was written."), "{message}");
        }
    }

    #[test]
    fn a_staging_that_is_switched_on_and_named_is_cleared() {
        let clearance = Clearance::check(true, &addresses(), &options()).expect("cleared");
        assert_eq!(clearance.host(), "backend3.staging.example");
        // Host names have no case, and the comparison leaves out the port,
        // which a host name does not hold.
        let shouted = SeedOptions {
            confirm: "BACKEND3.Staging.example".to_owned(),
        };
        assert_eq!(
            Clearance::check(true, &addresses(), &shouted),
            Ok(clearance)
        );
        let local = Addresses {
            host: "http://localhost:5150",
            admin_origin: "http://localhost:5150",
            public_site_url: "http://127.0.0.1:5150",
            media_public_base_url: "http://[::1]:5150/storage",
        };
        let confirm = SeedOptions {
            confirm: "localhost".to_owned(),
        };
        assert!(Clearance::check(true, &local, &confirm).is_ok());
    }

    #[test]
    fn the_switch_alone_refuses() {
        assert_eq!(
            Clearance::check(false, &addresses(), &options()),
            Err(Refusal::Disabled)
        );
    }

    #[test]
    fn each_production_address_alone_refuses_while_the_switch_is_on() {
        let production = "https://backend3.microshift.verseghy-gimnazium.net";
        let site = "https://verseghy-gimnazium.net";
        let media = "https://backend.microshift.verseghy-gimnazium.net/storage";
        let ours = addresses();
        for (addresses, key) in [
            (
                Addresses {
                    host: production,
                    ..ours
                },
                "server.host",
            ),
            (
                Addresses {
                    admin_origin: production,
                    ..ours
                },
                "settings.admin_auth.origin",
            ),
            (
                Addresses {
                    public_site_url: site,
                    ..ours
                },
                "settings.public_site_url",
            ),
            (
                Addresses {
                    media_public_base_url: media,
                    ..ours
                },
                "settings.media.public_base_url",
            ),
        ] {
            // The operator even confirms the very host that is configured.
            let host = Url::parse(addresses.host).expect("a URL");
            let confirm = SeedOptions {
                confirm: host.host_str().expect("a host").to_owned(),
            };
            let refusal = Clearance::check(true, &addresses, &confirm).expect_err(key);
            assert!(
                matches!(
                    refusal,
                    Refusal::Address { key: named, problem: AddressProblem::Production, .. }
                        if named == key
                ),
                "{key}: {refusal:?}"
            );
        }
    }

    #[test]
    fn a_confirmation_of_another_host_alone_refuses() {
        for confirm in [
            "yes",
            "staging.example",
            "backend3.staging.example.",
            " backend3.staging.example",
            "https://backend3.staging.example",
            "backend3.staging.example:443",
            "backend3.microshift.verseghy-gimnazium.net",
        ] {
            let options = SeedOptions {
                confirm: confirm.to_owned(),
            };
            assert_eq!(
                Clearance::check(true, &addresses(), &options),
                Err(Refusal::Confirmation),
                "{confirm:?}"
            );
        }
    }

    #[test]
    fn production_is_refused_in_every_spelling_that_leads_there() {
        for address in [
            "https://verseghy-gimnazium.net",
            "https://verseghy-gimnazium.net./",
            "https://VERSEGHY-Gimnazium.NET",
            "HTTPS://admin.verseghy-gimnazium.net:8443/admin",
            "http://backend.microshift.verseghy-gimnazium.net/storage",
            "https://user:secret@verseghy-gimnazium.net",
            "https://%76erseghy-gimnazium.net",
            "https://\u{ff56}erseghy-gimnazium.net",
            "https://verseghy\u{ad}-gimnazium.net",
            "  https://verseghy-gimnazium.net\n",
            "https:\\\\verseghy-gimnazium.net",
            "https:verseghy-gimnazium.net",
            "https://verseghy-gimnazium.hu",
            "https://old-verseghy-gimnazium-site.example",
        ] {
            assert_eq!(
                staging_host(address),
                Err(AddressProblem::Production),
                "{address:?}"
            );
        }
    }

    #[test]
    fn an_address_that_cannot_be_told_is_refused() {
        for address in [
            "",
            "backend3.staging.example",
            "/storage",
            "https://",
            "ftp://backend3.staging.example",
            "verseghy://VERSEGHY-GIMNAZIUM.net",
        ] {
            assert_eq!(
                staging_host(address),
                Err(AddressProblem::Unreadable),
                "{address:?}"
            );
        }
        for address in [
            "https://203.0.113.7",
            "https://3405803783",
            "http://[2001:db8::1]",
        ] {
            assert_eq!(
                staging_host(address),
                Err(AddressProblem::Numeric),
                "{address:?}"
            );
        }
        for (address, host) in [
            ("http://127.0.0.1:5150", "127.0.0.1"),
            ("http://[::1]:5150", "[::1]"),
            ("http://localhost", "localhost"),
        ] {
            assert_eq!(staging_host(address), Ok(host.to_owned()), "{address:?}");
        }
    }

    #[test]
    fn every_refusal_says_what_to_fix_and_that_nothing_was_written() {
        let address = |problem| Refusal::Address {
            key: "settings.public_site_url",
            variable: "PUBLIC_SITE_URL",
            problem,
        };
        for (refusal, words) in [
            (
                Refusal::Disabled,
                &[ENABLED_KEY, ENABLED_ENV, "staging"][..],
            ),
            (
                address(AddressProblem::Production),
                &[
                    "settings.public_site_url",
                    "PUBLIC_SITE_URL",
                    "never runs on production",
                ],
            ),
            (
                address(AddressProblem::Unreadable),
                &["cannot tell", "scheme"],
            ),
            (
                address(AddressProblem::Numeric),
                &["IP address", "host name"],
            ),
            (Refusal::Confirmation, &["`confirm`", "HOST", "manifests"]),
            (
                Refusal::MissingTable { table: "notices" },
                &["`notices`", "db migrate"],
            ),
            (
                Refusal::NotEmpty { table: "users" },
                &[
                    "`users`",
                    "recreate its database",
                    "empty its uploads volume",
                ],
            ),
        ] {
            let message = refusal.to_string();
            assert!(
                message.starts_with("Refusing to run staging_seed: "),
                "{message}"
            );
            assert!(message.ends_with("Nothing was written."), "{message}");
            for word in words {
                assert!(message.contains(word), "{word}: {message}");
            }
        }
    }

    #[test]
    fn a_refused_confirmation_does_not_give_the_answer_away() {
        let options = SeedOptions {
            confirm: "yes".to_owned(),
        };
        let message = Clearance::check(true, &addresses(), &options)
            .expect_err("refused")
            .to_string();
        assert!(!message.contains("staging.example"), "{message}");
    }

    #[test]
    fn the_guarded_tables_are_the_imports_and_release_1s_each_once() {
        let tables: Vec<_> = guarded_tables().collect();
        assert_eq!(tables.first(), Some(&"users"));
        assert!(
            IMPORT_TARGET_TABLES
                .iter()
                .all(|table| tables.contains(table))
        );
        assert!(RELEASE_1_TABLES.iter().all(|table| tables.contains(table)));
        let unique: std::collections::BTreeSet<_> = tables.iter().collect();
        assert_eq!(unique.len(), tables.len());
    }

    #[test]
    fn the_notices_say_where_what_and_what_is_next() {
        let clearance = Clearance::check(true, &addresses(), &options()).expect("cleared");
        let day = |d| chrono::NaiveDate::from_ymd_opt(2026, 12, d).expect("a day");
        let counts = Counts::planned();
        let plan = plan_notice(&clearance, "some_database", &counts, (day(21), day(25)));
        for words in [
            "about to write made-up content",
            "backend3.staging.example",
            "some_database",
            "2026-12-21 to 2026-12-25",
            "one transaction",
            "Rendszer",
            "No account is created",
        ] {
            assert!(plan.contains(words), "{words}: {plan}");
        }
        assert!(plan.contains(&counts.to_string()), "{plan}");
        let done = done_notice(&counts);
        assert!(done.contains(&counts.to_string()), "{done}");
        assert!(
            done.contains("create_account") && done.contains("before_import:yes"),
            "{done}"
        );
        assert!(SKIPPED_RUN.starts_with(TASK_NAME));
    }

    /// One label of a host name: production's name, a longer label that holds
    /// it, one that comes close to it, or an ordinary one. Each starts with a
    /// letter, so that the host is a name and never an IP address.
    fn label() -> impl Strategy<Value = String> {
        prop_oneof![
            1 => Just(PRODUCTION_NAME.to_owned()),
            1 => ("[a-z]{0,3}", "[a-z0-9]{0,3}")
                .prop_map(|(before, after)| format!("{before}{PRODUCTION_NAME}{after}")),
            2 => prop::sample::select(vec![
                "verseghy",
                "gimnazium",
                "verseghygimnazium",
                "verseghy-gimnaziu",
                "erseghy-gimnazium",
                "gimnazium-verseghy",
            ])
            .prop_map(str::to_owned),
            4 => "[a-z][a-z0-9]{0,8}",
        ]
    }

    /// One spelling of a character of an ASCII host name that a browser reads
    /// as the character itself: as it is, a capital, percent-encoded, or full
    /// width.
    fn spelled(letter: char, way: u8) -> String {
        match way {
            1 => letter.to_ascii_uppercase().to_string(),
            2 => format!("%{:02X}", u32::from(letter)),
            // The full-width forms stand 0xFEE0 above ASCII.
            3 => char::from_u32(u32::from(letter) + 0xFEE0)
                .expect("a full-width form")
                .to_string(),
            _ => letter.to_string(),
        }
    }

    proptest! {
        #[test]
        fn production_is_refused_however_its_name_is_spelled(
            ways in proptest::collection::vec(0u8..4, PRODUCTION_NAME.len()),
            before in "([a-z][a-z0-9]{0,8}\\.){0,3}",
            after in "\\.(net|hu|example)\\.?",
            scheme in prop::sample::select(vec!["http", "https", "HTTPS"]),
            port in prop::option::of(1u16..),
            path in "(/[a-z]{0,6}){0,2}",
        ) {
            let name: String = PRODUCTION_NAME
                .chars()
                .zip(ways)
                .map(|(letter, way)| spelled(letter, way))
                .collect();
            let port = port.map(|port| format!(":{port}")).unwrap_or_default();
            let address = format!("{scheme}://{before}{name}{after}{port}{path}");
            prop_assert_eq!(staging_host(&address), Err(AddressProblem::Production), "{}", address);
            // In whichever setting it stands, with the switch on.
            let ours = addresses();
            for addresses in [
                Addresses { host: &address, ..ours },
                Addresses { admin_origin: &address, ..ours },
                Addresses { public_site_url: &address, ..ours },
                Addresses { media_public_base_url: &address, ..ours },
            ] {
                let refused = matches!(
                    Clearance::check(true, &addresses, &options()),
                    Err(Refusal::Address { problem: AddressProblem::Production, .. })
                );
                prop_assert!(refused, "{}", address);
            }
        }

        #[test]
        fn a_host_is_refused_exactly_when_it_holds_productions_name(
            labels in proptest::collection::vec(label(), 1..5),
            ways in proptest::collection::vec(0u8..4, 8),
        ) {
            // Judged by the plain name, while the task reads the spelled one.
            let host = labels.join(".");
            let spelled: String = host
                .chars()
                .zip(ways.into_iter().cycle())
                // A dot stays one: it only separates the labels.
                .map(|(c, way)| if c == '.' { c.to_string() } else { spelled(c, way) })
                .collect();
            let expected = if host.contains(PRODUCTION_NAME) {
                Err(AddressProblem::Production)
            } else {
                Ok(host)
            };
            prop_assert_eq!(staging_host(&format!("https://{spelled}")), expected, "{}", spelled);
        }

        #[test]
        fn no_run_is_cleared_while_the_switch_is_off(confirm in "\\PC{0,40}") {
            let options = SeedOptions { confirm };
            prop_assert_eq!(
                Clearance::check(false, &addresses(), &options),
                Err(Refusal::Disabled)
            );
        }

        #[test]
        fn only_the_configured_host_confirms(confirm in "[a-z0-9.:/-]{0,40}") {
            let cleared = Clearance::check(true, &addresses(), &SeedOptions {
                confirm: confirm.clone(),
            });
            prop_assert_eq!(cleared.is_ok(), confirm == "backend3.staging.example");
        }
    }
}
