//! The pure part of the accounts step (docs/design/data-migration.md
//! §6.12-§6.15, §10 V10): from the legacy `users` and spatie's permission
//! tables to `users`, `user_roles` and `user_permissions`.
//!
//! **What the legacy data must be** ([`LegacyAccounts::check`]). These rules
//! stop both modes before a row is written, and the refusal names every
//! broken one:
//!
//! - no two accounts share an e-mail address apart from its case;
//! - every password is a bcrypt string as Laravel writes it
//!   ([`is_legacy_hash`]), at the cost 10 of every legacy hash;
//! - `roles` and `permissions` hold exactly the 4 legacy roles and the 9
//!   legacy permissions, and `role_has_permissions` exactly the 20 links of
//!   [`LEGACY_ROLE_PERMISSIONS`]. None of them is copied: the mapping is in
//!   code (ADR 0007 §3), so the links of the 8 kept permissions must also
//!   equal `Role::permissions`. The 2 links of [`RETIRED_PERMISSION`] are
//!   reported as skipped (ADR 0007 §9);
//! - `model_has_roles` and `model_has_permissions` belong to [`USER_MODEL`]
//!   on every row, and name a legacy role or a kept permission.
//!
//! **What the rows become.** A role assignment of an account that is gone is
//! dropped and counted (§6.14). A direct grant of one has no such rule, so
//! the foreign key refuses it. An account keeps its name, address and hash
//! verbatim, and has to meet the rules of a new account
//! ([`LegacyUser::check`]).
//!
//! **No message and no part of the report shows an account.** They hold ids,
//! counts and the fixed names of this module, never a name, an address or a
//! hash (§6.12), and the `Debug` text of a [`LegacyUser`] holds its id only.
//!
//! **V4 seals the three tables** ([`RowDetail::Sealed`]): it compares every
//! column like that of any other table, but the report gets no digest of a row
//! or a column of them. An account is a name and an address, which can be
//! tried against a digest, beside a hash; a role or a grant is one of a
//! handful of possible rows. One digest over the three tables together
//! ([`AccountsPart::digest`]) lets two runs be compared
//! ([`super::digests::sealed_digest`]). It names no account that differs.
//!
//! **V3 of `roles`** ([`verify_roles_sequence`]): the import reads that table
//! and never writes it, but its sequence must not give a role id again that
//! MySQL issued.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    num::NonZeroU32,
};

use chrono::{DateTime, Utc};

use super::{
    defects::SHOWN_PROBLEMS,
    digests::{DigestColumn, DigestValue, DigestedTable, ExpectedCell, RowDetail, RunValue},
    resolutions::FileDigest,
    tables::{CheckOutcome, RowRefusal, verify_sequence},
    times::SourceTime,
    values::RowKey,
};
use crate::domain::{
    authz::{AccountGrants, Permission, Role},
    input::{self, FieldError, FieldRule},
    users::{EMAIL_FIELD, NAME_FIELD, NAME_MAX_CHARS, UserRevision},
};

/// The legacy table of the accounts.
pub const LEGACY_USERS: &str = "users";

/// The legacy table of the roles, which is verified and not copied.
pub const LEGACY_ROLES: &str = "roles";

/// The legacy table of the permissions, which is verified and not copied.
pub const LEGACY_PERMISSIONS: &str = "permissions";

/// The legacy table of the roles' permissions, which is verified and not
/// copied.
pub const LEGACY_ROLE_LINKS: &str = "role_has_permissions";

/// The legacy table of the accounts' roles.
pub const LEGACY_USER_ROLES: &str = "model_has_roles";

/// The legacy table of the accounts' direct grants.
pub const LEGACY_USER_PERMISSIONS: &str = "model_has_permissions";

/// The target table of the accounts.
pub const USERS: &str = "users";

/// The target table of the accounts' roles.
pub const USER_ROLES: &str = "user_roles";

/// The target table of the accounts' extra grants.
pub const USER_PERMISSIONS: &str = "user_permissions";

/// The `guard_name` of every legacy role and permission.
pub const GUARD: &str = "web";

/// The `model_type` of every legacy assignment and grant: Laravel's user
/// class.
pub const USER_MODEL: &str = "App\\User";

/// The one legacy permission that backend3 does not have: the newsletter is
/// retired (ADR 0007 §9).
pub const RETIRED_PERMISSION: &str = "edit newsletter";

/// The 9 legacy permissions, all of which the legacy `admin` role has.
pub const LEGACY_PERMISSION_NAMES: [&str; 9] = [
    "edit posts",
    "edit events",
    "edit canteens",
    "edit users",
    RETIRED_PERMISSION,
    "edit colleagues",
    "publish posts",
    "edit labels",
    "edit authors",
];

/// The legacy role map of data-migration.md §6.15: its 20 links.
pub const LEGACY_ROLE_PERMISSIONS: [(Role, &[&str]); 4] = [
    (Role::Writer, &["edit posts", "edit labels", "edit authors"]),
    (
        Role::Secretary,
        &[
            "edit events",
            "edit canteens",
            RETIRED_PERMISSION,
            "edit colleagues",
        ],
    ),
    (
        Role::Supervisor,
        &["edit posts", "publish posts", "edit labels", "edit authors"],
    ),
    (Role::Admin, &LEGACY_PERMISSION_NAMES),
];

/// A link of a role to a legacy permission, by name.
pub type RoleLink = (Role, &'static str);

/// The start of every legacy hash: Laravel's `$2y$` and the cost 10
/// (data-migration.md §6.12).
pub const LEGACY_HASH_PREFIX: &str = "$2y$10$";

/// Whether `hash` is a bcrypt string as the legacy admin writes it: 60
/// characters, [`LEGACY_HASH_PREFIX`], and 53 characters of bcrypt's
/// alphabet (the salt and the digest).
///
/// - `hash`: a legacy `users.password` or an imported `password_hash`.
///
/// The whole shape is checked, not only the prefix and the length: a
/// malformed string never verifies, so its account could not sign in.
///
/// The cost must be 10, as it is in every hash of the dump (§6.12), and not
/// merely one that bcrypt takes (4 to 31; the `bcrypt` crate refuses any
/// other, so such an account could never sign in either). A failed sign-in
/// that verified no stored hash verifies `password_hash::DUMMY_BCRYPT_HASH`,
/// whose cost is 10, so that a known address costs as much as an unknown
/// one (research: DECISIONS R39 (D171)). bcrypt works at the cost stored in
/// the hash, so an imported hash of another cost would bring that timing
/// difference back. Such a hash stops the run, and the maintainer decides
/// what happens to it before it is imported.
#[must_use]
pub fn is_legacy_hash(hash: &str) -> bool {
    hash.strip_prefix(LEGACY_HASH_PREFIX).is_some_and(|digest| {
        digest.len() == 53
            && digest
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"./".contains(&byte))
    })
}

/// The columns of `users` that V11 compares, in the order of
/// [`LegacyUser::expected_times`].
pub const USER_TIME_COLUMNS: [&str; 2] = ["created_at", "updated_at"];

/// How V4 compares `users` ([`LegacyUser::expected_cells`]).
pub const USER_DIGESTS: DigestedTable = DigestedTable {
    table: USERS,
    key: &["id"],
    columns: &[
        DigestColumn::source("id"),
        DigestColumn::transform("pid"),
        DigestColumn::source(EMAIL_FIELD),
        DigestColumn::source(NAME_FIELD),
        DigestColumn::source("password_hash"),
        DigestColumn::transform("must_change_password"),
        DigestColumn::transform("temp_password_expires_at"),
        DigestColumn::transform("temp_password_issued_by"),
        DigestColumn::transform("token_version"),
        DigestColumn::transform("active"),
        DigestColumn::transform("last_login_at"),
        DigestColumn::transform("totp_secret_encrypted"),
        DigestColumn::transform("totp_enabled_at"),
        DigestColumn::transform("totp_last_step"),
        DigestColumn::transform("anonymised_at"),
        DigestColumn::source("created_at"),
        DigestColumn::source("updated_at"),
        DigestColumn::transform("created_by"),
        DigestColumn::transform("updated_by"),
        DigestColumn::transform("deleted_at"),
        DigestColumn::transform("deleted_by"),
    ],
    detail: RowDetail::Sealed,
};

/// How V4 compares `user_roles` ([`Given::role_cells`]).
pub const USER_ROLE_DIGESTS: DigestedTable = DigestedTable {
    table: USER_ROLES,
    key: &["user_id", "role_id"],
    columns: &[
        DigestColumn::source("user_id"),
        // By the role's name, from the code's mapping.
        DigestColumn::transform("role_id"),
    ],
    detail: RowDetail::Sealed,
};

/// How V4 compares `user_permissions` ([`Given::permission_cells`]).
pub const USER_PERMISSION_DIGESTS: DigestedTable = DigestedTable {
    table: USER_PERMISSIONS,
    key: &["user_id", "permission"],
    columns: &[
        DigestColumn::source("user_id"),
        DigestColumn::transform("permission"),
    ],
    detail: RowDetail::Sealed,
};

/// A row of the legacy `users`. Its `remember_token` is never read (parity
/// AUTH-02).
#[derive(Clone, PartialEq, Eq)]
pub struct LegacyUser {
    /// The account's id, which it keeps.
    pub id: NonZeroU32,
    /// The name, as stored.
    pub name: String,
    /// The e-mail address, as stored.
    pub email: String,
    /// The password hash, as stored.
    pub password: String,
    /// When the account was made; NULL becomes `snapshot_at` (§5.2).
    pub created_at: Option<DateTime<Utc>>,
    /// When the account was last changed; NULL becomes `snapshot_at`.
    pub updated_at: Option<DateTime<Utc>>,
}

impl fmt::Debug for LegacyUser {
    /// The id only: a log line or a failed assertion must not show a person
    /// or a hash.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LegacyUser")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl LegacyUser {
    /// Checks the account against the rules of a new account
    /// (`domain::users::UserInput::check`), on the stored text: nothing is
    /// trimmed, so an address with white space around it, which no sign-in
    /// would find, is refused.
    ///
    /// # Errors
    ///
    /// The [`FieldError`] of the first field that breaks a rule: a blank
    /// name, or an address that the sign-in screen does not take. Neither
    /// can be over its limit: the legacy columns hold 191 characters.
    pub fn check(&self) -> Result<(), FieldError> {
        input::required_text(NAME_FIELD, &self.name, NAME_MAX_CHARS)?;
        if input::is_email(&self.email) {
            Ok(())
        } else {
            Err(FieldError::new(EMAIL_FIELD, FieldRule::InvalidEmail))
        }
    }

    /// The imported state of the account, which its `import` revision holds:
    /// the allow-list of ADR 0011 §4, without the hash.
    ///
    /// - `grants`: the account's imported roles and grants
    ///   ([`CheckedAccounts::grants_of`]).
    #[must_use]
    pub fn revision_snapshot(&self, grants: &AccountGrants) -> UserRevision {
        UserRevision::of(&self.name, Some(&self.email), true, grants)
    }

    /// What V4 expects the account's row to hold, in the order of
    /// [`USER_DIGESTS`]: the legacy values, and the state of an account that
    /// has never signed in (the module documentation of
    /// `tasks::import_mysql::accounts`).
    ///
    /// - `pid`: the public id that the run gave the account, as text: a value
    ///   of the run (§11.2).
    /// - `snapshot_at`: the run's argument, which stands for a NULL
    ///   timestamp (§5.2).
    #[must_use]
    pub fn expected_cells(&self, pid: &str, snapshot_at: DateTime<Utc>) -> Vec<ExpectedCell> {
        let instant = |instant: Option<DateTime<Utc>>| {
            instant.map_or_else(
                || ExpectedCell::snapshot_at(snapshot_at),
                |instant| DigestValue::Instant(instant).into(),
            )
        };
        let mut cells = vec![
            DigestValue::Integer(self.id.get().into()).into(),
            ExpectedCell::Run(RunValue::AccountPid, DigestValue::text(pid)),
            DigestValue::text(&self.email).into(),
            DigestValue::text(&self.name).into(),
            DigestValue::text(&self.password).into(),
            // must_change_password, temp_password_expires_at and
            // temp_password_issued_by.
            DigestValue::Flag(false).into(),
            DigestValue::Null.into(),
            DigestValue::Null.into(),
            // token_version, active and last_login_at.
            DigestValue::Integer(0).into(),
            DigestValue::Flag(true).into(),
            DigestValue::Null.into(),
            // The three TOTP columns, then anonymised_at.
            DigestValue::Null.into(),
            DigestValue::Null.into(),
            DigestValue::Null.into(),
            DigestValue::Null.into(),
            instant(self.created_at),
            instant(self.updated_at),
        ];
        cells.extend(ExpectedCell::unset_audit());
        cells
    }

    /// The legacy values of the columns [`USER_TIME_COLUMNS`], which V11
    /// compares with the stored instants (data-migration.md §10): the
    /// `TIMESTAMP`s of the legacy row in UTC.
    ///
    /// - `snapshot_at`: the run's argument, which stands for a NULL
    ///   (§5.2).
    #[must_use]
    pub fn expected_times(
        &self,
        snapshot_at: DateTime<Utc>,
    ) -> [SourceTime; USER_TIME_COLUMNS.len()] {
        [self.created_at, self.updated_at]
            .map(|stored| SourceTime::Instant(stored.unwrap_or(snapshot_at)))
    }

    /// How many of the account's two instants are NULL.
    fn null_instants(&self) -> usize {
        usize::from(self.created_at.is_none()) + usize::from(self.updated_at.is_none())
    }
}

/// A row of the legacy `roles` or `permissions`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyName {
    /// The row's id.
    pub id: NonZeroU32,
    /// The role's or permission's name.
    pub name: String,
    /// Laravel's guard, [`GUARD`] on every row.
    pub guard_name: String,
}

/// A row of the legacy `role_has_permissions`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LegacyRoleLink {
    /// The id of the permission.
    pub permission_id: i64,
    /// The id of the role.
    pub role_id: i64,
}

/// A row of the legacy `model_has_roles` or `model_has_permissions`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyUserLink {
    /// The id of the role or permission.
    pub given_id: i64,
    /// The id of the account.
    pub model_id: i64,
    /// Laravel's class of `model_id`, [`USER_MODEL`] on every row.
    pub model_type: String,
}

/// Every row that the accounts step reads, each table in key order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LegacyAccounts {
    /// `users`.
    pub users: Vec<LegacyUser>,
    /// `roles`.
    pub roles: Vec<LegacyName>,
    /// `permissions`.
    pub permissions: Vec<LegacyName>,
    /// `role_has_permissions`.
    pub role_links: Vec<LegacyRoleLink>,
    /// `model_has_roles`.
    pub user_roles: Vec<LegacyUserLink>,
    /// `model_has_permissions`.
    pub user_permissions: Vec<LegacyUserLink>,
}

/// A row for a join table of the accounts: what an account was given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Given<T> {
    /// The legacy row's key, for a refusal.
    pub key: RowKey,
    /// The account.
    pub user_id: i64,
    /// The role or permission.
    pub given: T,
}

impl Given<Role> {
    /// What V4 expects the `user_roles` row to hold, in the order of
    /// [`USER_ROLE_DIGESTS`].
    #[must_use]
    pub fn role_cells(&self) -> Vec<ExpectedCell> {
        vec![
            DigestValue::Integer(self.user_id).into(),
            DigestValue::Integer(self.given.id()).into(),
        ]
    }
}

impl Given<Permission> {
    /// What V4 expects the `user_permissions` row to hold, in the order of
    /// [`USER_PERMISSION_DIGESTS`].
    #[must_use]
    pub fn permission_cells(&self) -> Vec<ExpectedCell> {
        vec![
            DigestValue::Integer(self.user_id).into(),
            DigestValue::text(self.given.name()).into(),
        ]
    }
}

/// The legacy accounts once [`LegacyAccounts::check`] has passed them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedAccounts {
    /// The role assignments to import, in key order.
    pub roles: Vec<Given<Role>>,
    /// The role of each dropped assignment: its account is gone.
    pub orphans: Vec<Role>,
    /// The direct grants to import, in key order.
    pub permissions: Vec<Given<Permission>>,
    /// The links of [`RETIRED_PERMISSION`], which no code mapping has.
    pub skipped_links: Vec<RoleLink>,
}

impl CheckedAccounts {
    /// What the import gives the account `user_id`.
    ///
    /// - `user_id`: the account's id.
    #[must_use]
    pub fn grants_of(&self, user_id: i64) -> AccountGrants {
        AccountGrants {
            roles: given_to(&self.roles, user_id),
            extra: given_to(&self.permissions, user_id),
        }
    }
}

/// What `rows` give the account `user_id`.
fn given_to<T: Copy + Ord>(rows: &[Given<T>], user_id: i64) -> BTreeSet<T> {
    rows.iter()
        .filter(|row| row.user_id == user_id)
        .map(|row| row.given)
        .collect()
}

/// The legacy accounts break a rule that stops both modes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountsRefusal {
    /// One line per broken rule.
    pub problems: Vec<String>,
}

impl fmt::Display for AccountsRefusal {
    /// What to do, then one line per broken rule: the first 50
    /// (`SHOWN_PROBLEMS`) and a count of the rest.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "refusing to import: the legacy accounts, roles or permissions are not what the \
             import expects (data-migration.md §6.12-§6.15). Fix them in the current admin before \
             the final dump, or the importer gets a rule for them. Never edit the legacy database \
             (ADR 0017 §4):",
        )?;
        for problem in self.problems.iter().take(SHOWN_PROBLEMS) {
            write!(f, "\n- {problem}")?;
        }
        match self.problems.len().saturating_sub(SHOWN_PROBLEMS) {
            0 => Ok(()),
            more => write!(f, "\n- and {more} more"),
        }
    }
}

impl std::error::Error for AccountsRefusal {}

impl LegacyAccounts {
    /// Checks the rules that the module documentation lists, and returns what
    /// each account is given.
    ///
    /// # Errors
    ///
    /// [`AccountsRefusal`], with every broken rule.
    pub fn check(&self) -> Result<CheckedAccounts, AccountsRefusal> {
        let mut problems = self.user_problems();
        let roles = self.known_roles(&mut problems);
        let permissions = self.known_permissions(&mut problems);
        let skipped_links = self.check_links(&roles, &permissions, &mut problems);

        let assigned = known_links(
            &self.user_roles,
            (LEGACY_USER_ROLES, "role_id"),
            |id| roles.get(&id).copied(),
            "its role is none of the 4 legacy roles",
            &mut problems,
        );
        let granted = known_links(
            &self.user_permissions,
            (LEGACY_USER_PERMISSIONS, "permission_id"),
            |id| Permission::from_name(permissions.get(&id)?),
            "its permission is none of the 8 legacy permissions that ADR 0007 keeps",
            &mut problems,
        );
        if !problems.is_empty() {
            return Err(AccountsRefusal { problems });
        }
        let users: BTreeSet<i64> = self.users.iter().map(|user| user.id.get().into()).collect();
        let (assigned, orphans): (Vec<_>, Vec<_>) = assigned
            .into_iter()
            .partition(|row| users.contains(&row.user_id));
        Ok(CheckedAccounts {
            roles: assigned,
            orphans: orphans.into_iter().map(|row| row.given).collect(),
            permissions: granted,
            skipped_links,
        })
    }

    /// The accounts that share an address apart from its case, and those
    /// whose password is no legacy hash.
    ///
    /// An address that [`LegacyUser::check`] accepts is ASCII, so this
    /// comparison is the one of the target's unique index on `lower(email)`.
    fn user_problems(&self) -> Vec<String> {
        let mut by_email: BTreeMap<String, Vec<u32>> = BTreeMap::new();
        for user in &self.users {
            by_email
                .entry(user.email.to_lowercase())
                .or_default()
                .push(user.id.get());
        }
        let mut shared: Vec<Vec<u32>> =
            by_email.into_values().filter(|ids| ids.len() > 1).collect();
        // By id: the order of the addresses would say something about them.
        shared.sort();
        let shared = shared.into_iter().map(|ids| {
            let ids: Vec<String> = ids.iter().map(ToString::to_string).collect();
            format!(
                "`{LEGACY_USERS}` ids {} have the same e-mail address, apart from its case",
                ids.join(", ")
            )
        });
        let hashes = self
            .users
            .iter()
            .filter(|user| !is_legacy_hash(&user.password))
            .map(|user| {
                format!(
                    "`{LEGACY_USERS}` id {}: the password is not a 60-character $2y$10$ bcrypt \
                     hash",
                    user.id
                )
            });
        shared.chain(hashes).collect()
    }

    /// The legacy roles by id, with a problem for each of the 4 that is
    /// missing and for every other row.
    fn known_roles(&self, problems: &mut Vec<String>) -> BTreeMap<i64, Role> {
        let mut known = BTreeMap::new();
        for row in &self.roles {
            let id = i64::from(row.id.get());
            match Role::from_name(&row.name) {
                Some(role) if role.id() == id && row.guard_name == GUARD => {
                    known.insert(id, role);
                }
                _ => problems.push(format!(
                    "`{LEGACY_ROLES}` id {id} is none of the 4 legacy roles, with their ids and \
                     the guard `{GUARD}`"
                )),
            }
        }
        for role in Role::ALL {
            if !known.contains_key(&role.id()) {
                problems.push(format!(
                    "`{LEGACY_ROLES}` has no role `{role}` with the id {} and the guard `{GUARD}`",
                    role.id()
                ));
            }
        }
        known
    }

    /// The names of the legacy permissions by id, with a problem for each of
    /// the 9 that is missing and for every other row, a repeated name
    /// included.
    fn known_permissions(&self, problems: &mut Vec<String>) -> BTreeMap<i64, &'static str> {
        let mut known = BTreeMap::new();
        let mut missing: Vec<&'static str> = LEGACY_PERMISSION_NAMES.to_vec();
        for row in &self.permissions {
            let at = missing.iter().position(|name| *name == row.name);
            match at {
                Some(at) if row.guard_name == GUARD => {
                    known.insert(row.id.get().into(), missing.remove(at));
                }
                _ => problems.push(format!(
                    "`{LEGACY_PERMISSIONS}` id {} is none of the 9 legacy permissions, once each \
                     and with the guard `{GUARD}`",
                    row.id
                )),
            }
        }
        for name in missing {
            problems.push(format!(
                "`{LEGACY_PERMISSIONS}` has no permission `{name}` with the guard `{GUARD}`"
            ));
        }
        known
    }

    /// Compares the links of the roles with [`LEGACY_ROLE_PERMISSIONS`], and
    /// those of the kept permissions with the code, and returns the links of
    /// [`RETIRED_PERMISSION`].
    fn check_links(
        &self,
        roles: &BTreeMap<i64, Role>,
        permissions: &BTreeMap<i64, &'static str>,
        problems: &mut Vec<String>,
    ) -> Vec<RoleLink> {
        let before = problems.len();
        let mut missing: BTreeSet<RoleLink> = LEGACY_ROLE_PERMISSIONS
            .iter()
            .flat_map(|(role, names)| names.iter().map(|name| (*role, *name)))
            .collect();
        let links = missing.clone();
        for link in &self.role_links {
            let named = roles
                .get(&link.role_id)
                .zip(permissions.get(&link.permission_id))
                .map(|(role, name)| (*role, *name));
            if !named.is_some_and(|named| missing.remove(&named)) {
                problems.push(format!(
                    "`{LEGACY_ROLE_LINKS}` permission_id {}, role_id {} is none of the 20 legacy \
                     links",
                    link.permission_id, link.role_id
                ));
            }
        }
        for (role, name) in missing {
            problems.push(format!(
                "`{LEGACY_ROLE_LINKS}` does not give the role `{role}` the permission `{name}`"
            ));
        }
        if problems.len() == before {
            // The source has exactly the legacy links, so one comparison
            // tells whether the code still grants the same.
            problems.extend(code_problems(&links));
        }
        links
            .into_iter()
            .filter(|(_, name)| *name == RETIRED_PERMISSION)
            .collect()
    }
}

/// Where the role mapping in code differs from `links`, over the legacy
/// permissions that backend3 keeps (ADR 0007 §9).
fn code_problems(links: &BTreeSet<RoleLink>) -> Vec<String> {
    let mut problems = Vec::new();
    for role in Role::ALL {
        for name in LEGACY_PERMISSION_NAMES {
            let Some(permission) = Permission::from_name(name) else {
                continue;
            };
            let (legacy, code) = (
                links.contains(&(role, name)),
                role.permissions().contains(&permission),
            );
            if legacy != code {
                let gives = |gives| if gives { "gives" } else { "does not give" };
                problems.push(format!(
                    "the legacy role `{role}` {} `{name}`, but the role mapping in code \
                     (src/domain/authz.rs) {} it",
                    gives(legacy),
                    gives(code)
                ));
            }
        }
    }
    problems
}

/// What each row of a legacy table of the accounts' roles or grants gives,
/// with a problem for every row of another model type and for every row that
/// gives nothing known.
///
/// - `rows`: the rows.
/// - `(table, column)`: the legacy table and its column of `given_id`.
/// - `known`: the role or permission of an id.
/// - `unknown`: the problem of an id that `known` does not know.
/// - `problems`: gains the problems.
fn known_links<T>(
    rows: &[LegacyUserLink],
    (table, column): (&'static str, &'static str),
    known: impl Fn(i64) -> Option<T>,
    unknown: &str,
    problems: &mut Vec<String>,
) -> Vec<Given<T>> {
    let mut links = Vec::new();
    for row in rows {
        let key = RowKey::new(vec![(column, row.given_id), ("model_id", row.model_id)]);
        if row.model_type != USER_MODEL {
            problems.push(format!(
                "`{table}` {key}: its model_type is not {USER_MODEL}"
            ));
        }
        match known(row.given_id) {
            Some(given) => links.push(Given {
                key,
                user_id: row.model_id,
                given,
            }),
            None => problems.push(format!("`{table}` {key}: {unknown}")),
        }
    }
    links
}

/// How many of `roles` are each role, every role included.
///
/// - `roles`: the roles to count.
#[must_use]
pub fn per_role(roles: impl IntoIterator<Item = Role>) -> BTreeMap<Role, usize> {
    let mut counts: BTreeMap<Role, usize> = Role::ALL.into_iter().map(|role| (role, 0)).collect();
    for role in roles {
        *counts.entry(role).or_default() += 1;
    }
    counts
}

/// What V10 counts in the target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountCounts {
    /// The rows of `users`.
    pub users: usize,
    /// The rows of `users` whose `password_hash` is no legacy hash
    /// ([`is_legacy_hash`]).
    pub other_hashes: usize,
    /// The rows of `user_roles` of each role ([`per_role`]).
    pub roles: BTreeMap<Role, usize>,
    /// The rows of `user_permissions`.
    pub grants: usize,
}

/// V3 of the identity sequence of `roles` ([`verify_roles_sequence`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RolesSequence {
    /// The id that the sequence gives next, read back; `None` until the
    /// check has run.
    pub next_id: Option<i64>,
    /// How V3 ended.
    pub v3: CheckOutcome,
}

/// V3 of `roles` failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "refusing to import: {0} (data-migration.md §10). The import does not write `roles`: the \
     migration that seeds it sets its sequence (ADR 0007 §3)"
)]
pub struct RolesSequenceFailure(String);

/// Runs V3 (data-migration.md §10) on the identity sequence of `roles`,
/// whose rows the migration seeds with backend1's ids and which stays an
/// identity column (research: DECISIONS R27 (D126)).
///
/// - `source`: the legacy rows, whose role ids the sequence must be past, as
///   the ids of the code's roles.
/// - `auto_increment`: the `AUTO_INCREMENT` of the legacy `roles`.
/// - `next_id`: the id that the target's sequence gives next, read back.
///
/// Returns the outcome for the report, also of a failed check.
pub fn verify_roles_sequence(
    source: &LegacyAccounts,
    auto_increment: u64,
    next_id: i64,
) -> (RolesSequence, Result<(), RolesSequenceFailure>) {
    let max_id = source
        .roles
        .iter()
        .map(|role| role.id.get().into())
        .chain(Role::ALL.into_iter().map(Role::id))
        .max();
    let verified = verify_sequence("roles", max_id, auto_increment, next_id);
    let sequence = RolesSequence {
        next_id: Some(next_id),
        v3: if verified.is_ok() {
            CheckOutcome::Passed
        } else {
            CheckOutcome::Failed
        },
    };
    (sequence, verified.map_err(RolesSequenceFailure))
}

/// The report's Accounts part (data-migration.md §11.3): counts, and one
/// digest over all accounts together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountsPart {
    /// How many accounts the source has.
    pub source_users: usize,
    /// How many of them no role assignment names.
    pub without_role: usize,
    /// How many NULL `created_at` and `updated_at` values became
    /// `snapshot_at`.
    pub null_instants: usize,
    /// The role assignments of the source, per role.
    pub source_roles: BTreeMap<Role, usize>,
    /// Those that are dropped because their account is gone, per role.
    pub orphans: BTreeMap<Role, usize>,
    /// How many direct grants the source has.
    pub source_grants: usize,
    /// The links of the retired permission, which are skipped.
    pub skipped_links: Vec<RoleLink>,
    /// What V10 counted in the target.
    pub target: AccountCounts,
    /// How V10 ended.
    pub v10: CheckOutcome,
    /// V3 of the sequence of `roles`, which the step fills in.
    pub roles_sequence: RolesSequence,
    /// One digest over every row of `users`, `user_roles` and
    /// `user_permissions` ([`super::digests::sealed_digest`]), which the step
    /// fills in; `None` until V4 has passed for all three.
    pub digest: Option<FileDigest>,
}

/// V10 failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("refusing to import: V10 failed: {} (data-migration.md §10)", .failures.join("; "))]
pub struct AccountsFailure {
    /// One sentence part per difference.
    pub failures: Vec<String>,
}

/// Runs V10 (data-migration.md §10) and builds the Accounts part, which a
/// failed check has too, without the two parts that the step fills in: V3 of
/// `roles` and the digest.
///
/// - `source`: the legacy rows.
/// - `checked`: what [`LegacyAccounts::check`] made of them.
/// - `refused`: the rows that a dry run left out of the three tables, because
///   a rule of the target refuses them. They are problems of their own, so
///   V10 does not expect them (ADR 0047 §2).
/// - `target`: what was read back from the target.
pub fn verify_accounts(
    source: &LegacyAccounts,
    checked: &CheckedAccounts,
    refused: &[&RowRefusal],
    target: AccountCounts,
) -> (AccountsPart, Result<(), AccountsFailure>) {
    let refused_of = |table: &str| -> BTreeSet<&RowKey> {
        refused
            .iter()
            .filter(|refusal| refusal.table == table)
            .map(|refusal| &refusal.key)
            .collect()
    };
    let refused_roles = refused_of(USER_ROLES);
    let expected_roles = per_role(
        checked
            .roles
            .iter()
            .filter(|row| !refused_roles.contains(&row.key))
            .map(|row| row.given),
    );
    let mut failures = Vec::new();
    let mut compare = |what: &str, found: usize, expected: usize| {
        if found != expected {
            failures.push(format!("{what}: {found}, expected {expected}"));
        }
    };
    compare(
        "accounts",
        target.users,
        source.users.len().saturating_sub(refused_of(USERS).len()),
    );
    compare(
        "accounts whose password_hash is not a 60-character $2y$10$ bcrypt hash",
        target.other_hashes,
        0,
    );
    for (role, expected) in expected_roles {
        let found = target.roles.get(&role).copied().unwrap_or_default();
        compare(&format!("accounts with the role {role}"), found, expected);
    }
    compare(
        "extra grants",
        target.grants,
        checked
            .permissions
            .len()
            .saturating_sub(refused_of(USER_PERMISSIONS).len()),
    );

    let assigned: BTreeSet<i64> = checked.roles.iter().map(|row| row.user_id).collect();
    let orphans = checked.orphans.iter().copied();
    let part = AccountsPart {
        source_users: source.users.len(),
        without_role: source
            .users
            .iter()
            .filter(|user| !assigned.contains(&user.id.get().into()))
            .count(),
        null_instants: source.users.iter().map(LegacyUser::null_instants).sum(),
        source_roles: per_role(
            checked
                .roles
                .iter()
                .map(|row| row.given)
                .chain(orphans.clone()),
        ),
        orphans: per_role(orphans),
        source_grants: checked.permissions.len(),
        skipped_links: checked.skipped_links.clone(),
        target,
        v10: if failures.is_empty() {
            CheckOutcome::Passed
        } else {
            CheckOutcome::Failed
        },
        roles_sequence: RolesSequence::default(),
        digest: None,
    };
    let result = if failures.is_empty() {
        Ok(())
    } else {
        Err(AccountsFailure { failures })
    };
    (part, result)
}

/// Legacy rows for the tests of this module and of the report.
#[cfg(test)]
pub(super) mod testing {
    use super::{
        GUARD, LEGACY_PERMISSION_NAMES, LEGACY_ROLE_PERMISSIONS, LegacyAccounts, LegacyName,
        LegacyRoleLink, LegacyUser, LegacyUserLink, NonZeroU32, USER_MODEL,
    };
    use crate::domain::{authz::Role, password_hash::DUMMY_BCRYPT_HASH};

    pub(crate) fn id(number: usize) -> NonZeroU32 {
        NonZeroU32::new(number.try_into().expect("small")).expect("an id")
    }

    /// An invented account, whose hash is the hash of no account's password.
    pub(crate) fn user(number: usize, email: &str) -> LegacyUser {
        LegacyUser {
            id: id(number),
            name: "Próba Elek".to_owned(),
            email: email.to_owned(),
            password: DUMMY_BCRYPT_HASH.to_owned(),
            created_at: None,
            updated_at: None,
        }
    }

    pub(crate) fn given(given_id: i64, model_id: i64) -> LegacyUserLink {
        LegacyUserLink {
            given_id,
            model_id,
            model_type: USER_MODEL.to_owned(),
        }
    }

    fn name(id: NonZeroU32, name: &str) -> LegacyName {
        LegacyName {
            id,
            name: name.to_owned(),
            guard_name: GUARD.to_owned(),
        }
    }

    /// The 4 roles, the 9 permissions (with the ids 1 to 9, in the order of
    /// [`LEGACY_PERMISSION_NAMES`]) and the 20 links, without an account.
    pub(crate) fn no_accounts() -> LegacyAccounts {
        let permission_id = |name: &&str| {
            let at = LEGACY_PERMISSION_NAMES.iter().position(|n| n == name);
            i64::try_from(at.expect("a legacy permission") + 1).expect("small")
        };
        LegacyAccounts {
            roles: Role::ALL
                .into_iter()
                .enumerate()
                .map(|(index, role)| name(id(index + 1), role.name()))
                .collect(),
            permissions: LEGACY_PERMISSION_NAMES
                .iter()
                .enumerate()
                .map(|(index, permission)| name(id(index + 1), permission))
                .collect(),
            role_links: LEGACY_ROLE_PERMISSIONS
                .iter()
                .flat_map(|(role, names)| {
                    names.iter().map(|name| LegacyRoleLink {
                        permission_id: permission_id(name),
                        role_id: role.id(),
                    })
                })
                .collect(),
            ..LegacyAccounts::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::{
        testing::{given, id, no_accounts, user},
        *,
    };
    use crate::domain::{
        import_mysql::{digests::testing::row_by_column, tables::TargetRule},
        password_hash::DUMMY_BCRYPT_HASH,
        users::UserInput,
    };

    /// Account 5 is a writer and a supervisor, 6 has no role, 7 is a writer
    /// with two direct grants (`edit events`, `edit canteens`); account 9 is
    /// gone, and its `admin` assignment is left.
    fn accounts() -> LegacyAccounts {
        LegacyAccounts {
            users: vec![
                user(5, "Egy@example.test"),
                user(6, "ketto@example.test"),
                user(7, "harom@example.test"),
            ],
            user_roles: vec![given(1, 5), given(1, 7), given(3, 5), given(4, 9)],
            user_permissions: vec![given(2, 7), given(3, 7)],
            ..no_accounts()
        }
    }

    /// The problems of `change` made to the accounts above.
    fn problems(change: impl FnOnce(&mut LegacyAccounts)) -> Vec<String> {
        let mut accounts = accounts();
        change(&mut accounts);
        accounts.check().expect_err("refused").problems
    }

    #[test]
    fn the_legacy_map_has_twenty_links_and_eighteen_are_the_code_s() {
        let links: BTreeSet<RoleLink> = LEGACY_ROLE_PERMISSIONS
            .iter()
            .flat_map(|(role, names)| names.iter().map(|name| (*role, *name)))
            .collect();
        assert_eq!(links.len(), 20);
        let kept = |(_, name): &&RoleLink| Permission::from_name(name).is_some();
        assert_eq!(links.iter().filter(kept).count(), 18);
        assert_eq!(code_problems(&links), Vec::<String>::new());
    }

    #[test]
    fn a_code_mapping_that_differs_names_each_difference() {
        let mut links: BTreeSet<RoleLink> = LEGACY_ROLE_PERMISSIONS
            .iter()
            .flat_map(|(role, names)| names.iter().map(|name| (*role, *name)))
            .collect();
        links.remove(&(Role::Writer, "edit labels"));
        links.insert((Role::Secretary, "edit users"));
        // Not compared: backend3 does not have it.
        links.remove(&(Role::Admin, RETIRED_PERMISSION));
        assert_eq!(
            code_problems(&links),
            [
                "the legacy role `writer` does not give `edit labels`, but the role mapping in \
                 code (src/domain/authz.rs) gives it",
                "the legacy role `secretary` gives `edit users`, but the role mapping in code \
                 (src/domain/authz.rs) does not give it",
            ]
        );
    }

    #[test]
    fn the_accounts_keep_both_roles_and_lose_only_the_orphan() {
        let checked = accounts().check().expect("as expected");
        assert_eq!(
            checked.grants_of(5),
            AccountGrants {
                roles: BTreeSet::from([Role::Writer, Role::Supervisor]),
                extra: BTreeSet::new(),
            }
        );
        assert_eq!(checked.grants_of(6), AccountGrants::default());
        assert_eq!(
            checked.grants_of(7),
            AccountGrants {
                roles: BTreeSet::from([Role::Writer]),
                extra: BTreeSet::from([Permission::EditEvents, Permission::EditCanteens]),
            }
        );
        assert_eq!(checked.roles.len(), 3);
        assert_eq!(checked.orphans, [Role::Admin]);
        assert_eq!(
            checked.skipped_links,
            [
                (Role::Secretary, RETIRED_PERMISSION),
                (Role::Admin, RETIRED_PERMISSION)
            ]
        );
    }

    /// The target's foreign key refuses it: only a role has the rule of §6.14.
    #[test]
    fn a_direct_grant_of_a_deleted_account_is_kept_for_the_foreign_key() {
        let mut accounts = accounts();
        accounts.user_permissions.push(given(3, 9));
        let checked = accounts.check().expect("no rule of the whole");
        assert_eq!(checked.permissions.len(), 3);
        assert_eq!(
            checked.permissions[2].key.to_string(),
            "permission_id 3, model_id 9"
        );
    }

    #[test]
    fn shared_addresses_and_other_hashes_are_named_by_id() {
        let found = problems(|accounts| {
            accounts.users.push(user(8, "EGY@EXAMPLE.TEST"));
            accounts.users.push(user(11, "egy@example.test"));
            accounts.users[1].password = "titkos".to_owned();
        });
        assert_eq!(
            found,
            [
                "`users` ids 5, 8, 11 have the same e-mail address, apart from its case",
                "`users` id 6: the password is not a 60-character $2y$10$ bcrypt hash",
            ]
        );
    }

    #[test]
    fn roles_that_are_not_the_legacy_ones_are_refused() {
        for (change, unknown) in [
            (
                (|role| role.name = "Writer".to_owned()) as fn(&mut LegacyName),
                1,
            ),
            (|role| role.guard_name = "api".to_owned(), 1),
            (|role| role.id = id(12), 12),
        ] {
            let found = problems(|accounts| change(&mut accounts.roles[0]));
            assert_eq!(
                found[..2],
                [
                    format!(
                        "`roles` id {unknown} is none of the 4 legacy roles, with their ids and \
                         the guard `web`"
                    ),
                    "`roles` has no role `writer` with the id 1 and the guard `web`".to_owned(),
                ]
            );
        }
        // An empty source, such as the compose one, has none of them.
        let empty = LegacyAccounts::default().check().expect_err("no roles");
        assert_eq!(empty.problems.len(), 4 + 9 + 20);
    }

    #[test]
    fn permissions_that_are_not_the_nine_legacy_names_are_refused() {
        let other = "is none of the 9 legacy permissions, once each and with the guard `web`";
        let mut tenth = no_accounts().permissions[0].clone();
        tenth.id = id(10);
        assert_eq!(
            problems(|accounts| accounts.permissions.push(tenth)),
            [format!("`permissions` id 10 {other}")]
        );
        let found = problems(|accounts| {
            accounts.permissions[0].name = "manage backups".to_owned();
            accounts.permissions[3].guard_name = "api".to_owned();
        });
        for problem in [
            format!("`permissions` id 1 {other}"),
            format!("`permissions` id 4 {other}"),
            "`permissions` has no permission `edit posts` with the guard `web`".to_owned(),
            "`permissions` has no permission `edit users` with the guard `web`".to_owned(),
        ] {
            assert!(found.contains(&problem), "{problem} in {found:?}");
        }
    }

    #[test]
    fn links_that_are_not_the_legacy_map_are_refused() {
        let found = problems(|accounts| {
            // `edit posts` of the writer becomes `edit events`.
            accounts.role_links[0].permission_id = 2;
            accounts.role_links.push(LegacyRoleLink {
                permission_id: 1,
                role_id: 77,
            });
        });
        assert_eq!(
            found,
            [
                "`role_has_permissions` permission_id 2, role_id 1 is none of the 20 legacy links",
                "`role_has_permissions` permission_id 1, role_id 77 is none of the 20 legacy links",
                "`role_has_permissions` does not give the role `writer` the permission `edit posts`",
            ]
        );
    }

    #[test]
    fn other_models_and_unknown_roles_and_permissions_are_refused() {
        let found = problems(|accounts| {
            accounts.user_roles[0].model_type = "App\\Models\\User".to_owned();
            accounts.user_roles.push(given(8, 5));
            accounts.user_permissions[0].model_type = "app\\user".to_owned();
            // `edit newsletter`, and a permission that is not there.
            accounts.user_permissions.push(given(5, 5));
            accounts.user_permissions.push(given(30, 5));
        });
        let kept = "its permission is none of the 8 legacy permissions that ADR 0007 keeps";
        assert_eq!(
            found,
            [
                "`model_has_roles` role_id 1, model_id 5: its model_type is not App\\User"
                    .to_owned(),
                "`model_has_roles` role_id 8, model_id 5: its role is none of the 4 legacy roles"
                    .to_owned(),
                "`model_has_permissions` permission_id 2, model_id 7: its model_type is not \
                 App\\User"
                    .to_owned(),
                format!("`model_has_permissions` permission_id 5, model_id 5: {kept}"),
                format!("`model_has_permissions` permission_id 30, model_id 5: {kept}"),
            ]
        );
    }

    #[test]
    fn a_refusal_names_fifty_problems_and_counts_the_rest() {
        let refusal = |count: usize| {
            let problems = (1..=count).map(|n| format!("problem {n}")).collect();
            AccountsRefusal { problems }.to_string()
        };
        let text = refusal(50);
        assert!(
            text.starts_with("refusing to import: the legacy accounts, roles or permissions"),
            "{text}"
        );
        assert!(text.ends_with("\n- problem 50"), "{text}");
        let text = refusal(52);
        assert!(text.ends_with("\n- problem 50\n- and 2 more"), "{text}");
    }

    #[test]
    fn an_account_must_meet_the_rules_of_a_new_one_as_it_is_stored() {
        assert_eq!(user(5, "Egy.Ketto@example.test").check(), Ok(()));
        let mut blank = user(5, "egy@example.test");
        blank.name = " \u{a0}".to_owned();
        assert_eq!(
            blank.check(),
            Err(FieldError::new("name", FieldRule::Required))
        );
        for email in [
            "",
            "egy",
            " egy@example.test",
            "egy@example.test ",
            "ő@x.test",
        ] {
            assert_eq!(
                user(5, email).check(),
                Err(FieldError::new("email", FieldRule::InvalidEmail)),
                "{email:?}"
            );
        }
    }

    #[test]
    fn the_snapshot_holds_the_roles_and_grants_and_the_debug_text_only_the_id() {
        let accounts = accounts();
        let checked = accounts.check().expect("as expected");
        let legacy = &accounts.users[2];
        let snapshot = serde_json::to_value(legacy.revision_snapshot(&checked.grants_of(7)))
            .expect("a snapshot");
        assert_eq!(
            snapshot,
            serde_json::json!({
                "name": "Próba Elek",
                "email": "harom@example.test",
                "active": true,
                "roles": ["writer"],
                "extra_permissions": ["edit canteens", "edit events"],
            })
        );
        assert_eq!(format!("{legacy:?}"), "LegacyUser { id: 7, .. }");
    }

    /// What the target holds after an import of [`accounts`].
    fn imported() -> AccountCounts {
        AccountCounts {
            users: 3,
            other_hashes: 0,
            roles: per_role([Role::Writer, Role::Writer, Role::Supervisor]),
            grants: 2,
        }
    }

    #[test]
    fn v10_counts_the_accounts_and_builds_the_report_s_part() {
        let mut accounts = accounts();
        accounts.users[0].created_at = Some("2021-07-01T10:00:00Z".parse().expect("RFC 3339"));
        let checked = accounts.check().expect("as expected");
        let (part, verified) = verify_accounts(&accounts, &checked, &[], imported());
        assert_eq!(verified, Ok(()));
        assert_eq!(
            part,
            AccountsPart {
                source_users: 3,
                without_role: 1,
                null_instants: 5,
                source_roles: per_role([Role::Writer, Role::Writer, Role::Supervisor, Role::Admin]),
                orphans: per_role([Role::Admin]),
                source_grants: 2,
                skipped_links: checked.skipped_links.clone(),
                target: imported(),
                v10: CheckOutcome::Passed,
                // The step fills these two in.
                roles_sequence: RolesSequence::default(),
                digest: None,
            }
        );

        let other = AccountCounts {
            users: 4,
            other_hashes: 1,
            roles: per_role([Role::Writer, Role::Supervisor, Role::Admin]),
            grants: 1,
        };
        let (part, verified) = verify_accounts(&accounts, &checked, &[], other);
        assert_eq!(part.v10, CheckOutcome::Failed);
        assert_eq!(
            verified.expect_err("every count differs").to_string(),
            "refusing to import: V10 failed: accounts: 4, expected 3; accounts whose \
             password_hash is not a 60-character $2y$10$ bcrypt hash: 1, expected 0; accounts with \
             the role writer: 1, expected 2; accounts with the role admin: 1, expected 0; extra \
             grants: 1, expected 2 (data-migration.md §10)"
        );
    }

    #[test]
    fn v10_does_not_expect_the_rows_that_a_dry_run_left_out() {
        let accounts = accounts();
        let checked = accounts.check().expect("as expected");
        // Account 7, its role and one of its grants.
        let refused = [
            refusal(USERS, &RowKey::id(7)),
            refusal(USER_ROLES, &checked.roles[1].key),
            refusal(USER_PERMISSIONS, &checked.permissions[0].key),
        ];
        let target = AccountCounts {
            users: 2,
            other_hashes: 0,
            roles: per_role([Role::Writer, Role::Supervisor]),
            grants: 1,
        };
        let refused: Vec<&RowRefusal> = refused.iter().collect();
        let (_, verified) = verify_accounts(&accounts, &checked, &refused, target);
        assert_eq!(verified, Ok(()));
    }

    #[test]
    fn only_a_whole_2y_bcrypt_string_of_cost_10_is_a_legacy_hash() {
        assert!(is_legacy_hash(DUMMY_BCRYPT_HASH));
        let digest = &DUMMY_BCRYPT_HASH[7..];
        for other in [
            String::new(),
            format!("$2a$10${digest}"),
            format!("$2b$10${digest}"),
            format!("$2y$1${digest}x"),
            format!("$2y$1x${digest}"),
            format!("$2y$10${digest}x"),
            format!("$2y$10${}", &digest[1..]),
            format!("$2y$10${}", "ő".repeat(26) + "x"),
            format!("$2y$10$ {}", &digest[1..]),
            format!(" {DUMMY_BCRYPT_HASH}"),
            // Costs that the bcrypt crate refuses, so they never verify.
            format!("$2y$03${digest}"),
            format!("$2y$32${digest}"),
            format!("$2y$99${digest}"),
            // Costs that verify, but at another price than the dummy hash.
            format!("$2y$04${digest}"),
            format!("$2y$12${digest}"),
            format!("$2y$31${digest}"),
        ] {
            assert!(!is_legacy_hash(&other), "{other:?}");
        }
    }

    /// The refusal of the row `key` of `table`, as a dry run records it when
    /// a rule of the target refuses the row.
    fn refusal(table: &'static str, key: &RowKey) -> RowRefusal {
        RowRefusal {
            table,
            key: key.clone(),
            rule: TargetRule::Check {
                constraint: "a rule".to_owned(),
            },
        }
    }

    /// The ids of the legacy permissions that ADR 0007 keeps, in the
    /// numbering of [`no_accounts`]: all but `edit newsletter`, 5.
    const KEPT_PERMISSION_IDS: [i64; 8] = [1, 2, 3, 4, 6, 7, 8, 9];

    proptest! {
        #[test]
        fn every_bcrypt_string_of_the_legacy_admin_is_a_legacy_hash(
            hash in "\\$2y\\$10\\$[./A-Za-z0-9]{53}",
            at in any::<prop::sample::Index>(),
        ) {
            prop_assert!(is_legacy_hash(&hash));
            prop_assert_eq!(hash.len(), 60);
            // One character less is none any more.
            let mut shorter = hash;
            shorter.remove(at.index(60));
            prop_assert!(!is_legacy_hash(&shorter));
        }

        /// Whatever its digest, a hash of another cost is none, whether
        /// bcrypt takes the cost (4 to 31) or not.
        #[test]
        fn a_bcrypt_string_of_another_cost_is_no_legacy_hash(
            cost in prop_oneof![0u8..10, 11u8..100],
            digest in "[./A-Za-z0-9]{53}",
        ) {
            let hash = format!("$2y${cost:02}${digest}");
            prop_assert!(!is_legacy_hash(&hash), "{}", hash);
        }

        /// The rule of an imported account is the rule of a new one on its
        /// stored text: what the user editor would store unchanged, which
        /// is never an address outside ASCII.
        #[test]
        fn an_account_passes_exactly_when_a_new_one_would_store_its_text_as_it_is(
            name in prop_oneof![any::<String>(), "[ \u{a0}a-zőÉ]{0,6}"],
            email in prop_oneof![
                "(?s).{0,60}",
                "[ \t\n\u{a0}\u{feff}]?[a-cő.+-]{0,3}@[a-c.-]{0,5}[ \n\u{a0}]?",
                Just("Egy.Ketto@example.test".to_owned()),
            ],
        ) {
            let mut legacy = user(5, &email);
            legacy.name.clone_from(&name);
            let accepted = legacy.check().is_ok();
            // At most 60 characters, so the length limit of a new address
            // (254) never decides; the legacy column holds 191.
            let stored_as_it_is =
                UserInput::check(&name, &email).is_ok_and(|input| input.email() == email);
            prop_assert_eq!(accepted, stored_as_it_is);
            if accepted {
                prop_assert!(email.is_ascii(), "{:?}", email);
            }
        }

        /// The snapshot of an imported account is the one that a save of
        /// the stored account writes, and holds the allow-list only: never
        /// the hash.
        #[test]
        fn an_imported_snapshot_is_the_stored_one_and_holds_no_hash(
            name in "[^$]{0,40}",
            email in "[^$]{0,40}",
            roles in proptest::sample::subsequence(Role::ALL.to_vec(), 0..=Role::ALL.len()),
            extra in proptest::sample::subsequence(Permission::ALL.to_vec(), 0..=4),
        ) {
            let mut legacy = user(5, &email);
            legacy.name.clone_from(&name);
            let grants = AccountGrants {
                roles: roles.into_iter().collect(),
                extra: extra.into_iter().collect(),
            };
            let snapshot = legacy.revision_snapshot(&grants);
            prop_assert_eq!(&snapshot, &UserRevision::of(&name, Some(&email), true, &grants));
            let json = serde_json::to_value(&snapshot).expect("a snapshot");
            let fields: BTreeSet<&str> = json
                .as_object()
                .expect("an object")
                .keys()
                .map(String::as_str)
                .collect();
            prop_assert_eq!(
                fields,
                BTreeSet::from(["active", "email", "extra_permissions", "name", "roles"])
            );
            prop_assert!(!json.to_string().contains("$2y$"), "{}", json);
        }

        /// [`per_role`] has the 4 roles, whatever it counts, and counts each
        /// of `roles` once.
        #[test]
        fn per_role_counts_every_role_and_only_the_given_ones(
            roles in proptest::collection::vec(proptest::sample::select(Role::ALL.to_vec()), 0..30),
        ) {
            let counts = per_role(roles.iter().copied());
            prop_assert_eq!(
                counts.keys().copied().collect::<BTreeSet<_>>(),
                Role::ALL.into_iter().collect::<BTreeSet<_>>()
            );
            prop_assert_eq!(counts.values().sum::<usize>(), roles.len());
            for role in Role::ALL {
                let given = roles.iter().filter(|given| **given == role).count();
                prop_assert_eq!(counts[&role], given);
            }
        }

        /// V10 passes on the counts of what the import wrote, a dry run's
        /// refused rows left out, and fails when any one of them differs;
        /// the source side of the report adds up either way.
        #[test]
        fn v10_passes_exactly_on_the_counts_of_what_was_written(
            users in proptest::collection::btree_set(1usize..9, 0..8),
            assigned in proptest::collection::btree_set((1i64..5, 1i64..12), 0..20),
            granted in proptest::collection::btree_set(
                (proptest::sample::select(KEPT_PERMISSION_IDS.to_vec()), 1i64..12),
                0..10,
            ),
            refused_at in any::<u64>(),
            change in 0usize..4,
            role in proptest::sample::select(Role::ALL.to_vec()),
            by in 1usize..3,
        ) {
            let accounts = LegacyAccounts {
                users: users.iter().map(|n| user(*n, &format!("u{n}@example.test"))).collect(),
                user_roles: assigned.iter().map(|(role, user)| given(*role, *user)).collect(),
                user_permissions: granted
                    .iter()
                    .map(|(permission, user)| given(*permission, *user))
                    .collect(),
                ..no_accounts()
            };
            let checked = accounts.check().expect("no rule is broken");
            // Which rows a dry run refused: one bit each, the accounts from
            // bit 0, the assignments from bit 8 and the grants from bit 30.
            let refused = |at: usize| (refused_at >> at) & 1 == 1;
            let mut refusals = Vec::new();
            let mut written = AccountCounts {
                users: 0,
                other_hashes: 0,
                roles: per_role([]),
                grants: 0,
            };
            for (at, legacy) in accounts.users.iter().enumerate() {
                if refused(at) {
                    refusals.push(refusal(USERS, &RowKey::id(legacy.id.get().into())));
                } else {
                    written.users += 1;
                }
            }
            for (at, row) in checked.roles.iter().enumerate() {
                if refused(8 + at) {
                    refusals.push(refusal(USER_ROLES, &row.key));
                } else {
                    *written.roles.entry(row.given).or_default() += 1;
                }
            }
            for (at, row) in checked.permissions.iter().enumerate() {
                if refused(30 + at) {
                    refusals.push(refusal(USER_PERMISSIONS, &row.key));
                } else {
                    written.grants += 1;
                }
            }
            let refusals: Vec<&RowRefusal> = refusals.iter().collect();

            let (part, verified) = verify_accounts(&accounts, &checked, &refusals, written.clone());
            prop_assert_eq!(verified, Ok(()));
            prop_assert_eq!(part.v10, CheckOutcome::Passed);
            prop_assert_eq!(part.source_users, users.len());
            let with_role = users
                .iter()
                .filter(|n| assigned.iter().any(|(_, user)| usize::try_from(*user) == Ok(**n)))
                .count();
            prop_assert_eq!(part.without_role + with_role, users.len());
            prop_assert_eq!(part.source_grants, granted.len());
            for role in Role::ALL {
                let legacy = assigned.iter().filter(|(id, _)| *id == role.id()).count();
                let imported = checked.roles.iter().filter(|row| row.given == role).count();
                prop_assert_eq!(part.source_roles[&role], legacy);
                prop_assert_eq!(part.source_roles[&role], imported + part.orphans[&role]);
            }

            let mut other = written;
            match change {
                0 => other.users += by,
                1 => other.other_hashes += by,
                2 => *other.roles.entry(role).or_default() += by,
                _ => other.grants += by,
            }
            let (part, verified) = verify_accounts(&accounts, &checked, &refusals, other);
            prop_assert!(verified.is_err());
            prop_assert_eq!(part.v10, CheckOutcome::Failed);
        }

        /// Whatever the accounts and assignments are, every assignment is
        /// imported or dropped, and only an account that is there gets one.
        #[test]
        fn every_assignment_is_imported_or_an_orphan(
            users in proptest::collection::btree_set(1usize..9, 0..8),
            assigned in proptest::collection::btree_set((1i64..5, 1i64..12), 0..20),
        ) {
            let accounts = LegacyAccounts {
                users: users.iter().map(|n| user(*n, &format!("u{n}@example.test"))).collect(),
                user_roles: assigned.iter().map(|(role, user)| given(*role, *user)).collect(),
                ..no_accounts()
            };
            let checked = accounts.check().expect("no rule is broken");
            prop_assert_eq!(checked.roles.len() + checked.orphans.len(), assigned.len());
            for (role, user) in assigned {
                let there = usize::try_from(user).is_ok_and(|user| users.contains(&user));
                let role = Role::from_id(role).expect("1 to 4");
                prop_assert_eq!(checked.grants_of(user).roles.contains(&role), there);
            }
        }

        #[test]
        fn no_refusal_shows_an_account(secret in "[a-z]{12}") {
            let mut accounts = accounts();
            for legacy in &mut accounts.users {
                legacy.name.clone_from(&secret);
                legacy.email = format!("{secret}@example.test");
                legacy.password.clone_from(&secret);
            }
            accounts.user_roles[0].model_type.clone_from(&secret);
            accounts.roles[0].name.clone_from(&secret);
            accounts.permissions[0].name.clone_from(&secret);
            let refusal = accounts.check().expect_err("refused").to_string();
            prop_assert!(!refusal.contains(&secret), "{}", refusal);
        }
    }

    #[test]
    fn v4_expects_an_account_that_has_never_signed_in() {
        let at = |text: &str| text.parse::<DateTime<Utc>>().expect("an instant");
        let snapshot_at = at("2026-10-23T17:01:02Z");
        let mut account = user(5, "Egy@Example.test");
        account.updated_at = Some(at("2022-07-01T08:00:00Z"));
        let row = row_by_column(&USER_DIGESTS, account.expected_cells("a-pid", snapshot_at));
        assert_eq!(
            row,
            [
                ("id", DigestValue::Integer(5).into()),
                (
                    "pid",
                    ExpectedCell::Run(RunValue::AccountPid, DigestValue::text("a-pid"))
                ),
                ("email", DigestValue::text("Egy@Example.test").into()),
                ("name", DigestValue::text("Próba Elek").into()),
                ("password_hash", DigestValue::text(DUMMY_BCRYPT_HASH).into()),
                ("must_change_password", DigestValue::Flag(false).into()),
                ("temp_password_expires_at", DigestValue::Null.into()),
                ("temp_password_issued_by", DigestValue::Null.into()),
                ("token_version", DigestValue::Integer(0).into()),
                ("active", DigestValue::Flag(true).into()),
                ("last_login_at", DigestValue::Null.into()),
                ("totp_secret_encrypted", DigestValue::Null.into()),
                ("totp_enabled_at", DigestValue::Null.into()),
                ("totp_last_step", DigestValue::Null.into()),
                ("anonymised_at", DigestValue::Null.into()),
                // NULL in the source, so the run's instant.
                ("created_at", ExpectedCell::snapshot_at(snapshot_at)),
                (
                    "updated_at",
                    DigestValue::Instant(at("2022-07-01T08:00:00Z")).into()
                ),
            ]
        );
    }

    #[test]
    fn v11_expects_the_legacy_instants_and_the_runs_for_a_null() {
        let at = |text: &str| text.parse::<DateTime<Utc>>().expect("an instant");
        let snapshot_at = at("2026-10-23T17:01:02Z");
        let updated = at("2022-07-01T08:00:00Z");
        let mut account = user(5, "egy@example.test");
        account.updated_at = Some(updated);
        assert_eq!(USER_TIME_COLUMNS, ["created_at", "updated_at"]);
        assert_eq!(
            account.expected_times(snapshot_at),
            [
                SourceTime::Instant(snapshot_at),
                SourceTime::Instant(updated)
            ]
        );
    }

    #[test]
    fn v4_expects_a_role_by_the_codes_id_and_a_grant_by_its_name() {
        let checked = accounts().check().expect("as expected");
        let roles: Vec<_> = checked
            .roles
            .iter()
            .map(|role| row_by_column(&USER_ROLE_DIGESTS, role.role_cells()))
            .collect();
        let role = |user_id, role: Role| {
            [
                ("user_id", DigestValue::Integer(user_id).into()),
                ("role_id", DigestValue::Integer(role.id()).into()),
            ]
        };
        assert_eq!(
            roles,
            [
                role(5, Role::Writer),
                role(7, Role::Writer),
                role(5, Role::Supervisor),
            ]
        );
        let grants: Vec<_> = checked
            .permissions
            .iter()
            .map(|grant| row_by_column(&USER_PERMISSION_DIGESTS, grant.permission_cells()))
            .collect();
        let grant = |permission: &str| {
            [
                ("user_id", DigestValue::Integer(7).into()),
                ("permission", DigestValue::text(permission).into()),
            ]
        };
        assert_eq!(grants, [grant("edit events"), grant("edit canteens")]);
    }

    /// No report may hold a digest of these tables: an address, a role or a
    /// grant can be tried against it.
    #[test]
    fn the_account_tables_are_sealed() {
        for table in [USER_DIGESTS, USER_ROLE_DIGESTS, USER_PERMISSION_DIGESTS] {
            assert_eq!(table.detail, RowDetail::Sealed, "{}", table.table);
        }
    }

    #[test]
    fn v3_of_the_roles_looks_at_the_legacy_ids_and_the_codes() {
        let source = accounts();
        let (sequence, verified) = verify_roles_sequence(&source, 5, 5);
        assert_eq!(
            (sequence, verified),
            (
                RolesSequence {
                    next_id: Some(5),
                    v3: CheckOutcome::Passed,
                },
                Ok(())
            )
        );
        // A role that the old admin created and deleted, and one with a
        // greater id that is still there.
        let mut more = accounts();
        more.roles.push(LegacyName {
            id: id(8),
            ..more.roles[0].clone()
        });
        for (source, auto_increment, greatest) in [(&source, 7, 4), (&more, 5, 8)] {
            let (sequence, verified) = verify_roles_sequence(source, auto_increment, 5);
            assert_eq!(
                sequence,
                RolesSequence {
                    next_id: Some(5),
                    v3: CheckOutcome::Failed,
                }
            );
            assert_eq!(
                verified.expect_err("V3").to_string(),
                format!(
                    "refusing to import: V3 failed for `roles`: its sequence gives 5 next, but \
                     the greatest id is {greatest} and the legacy AUTO_INCREMENT is \
                     {auto_increment} (data-migration.md §10). The import does not write \
                     `roles`: the migration that seeds it sets its sequence (ADR 0007 §3)"
                )
            );
        }
        // Without a legacy role the code's own ids count.
        let none = LegacyAccounts {
            roles: Vec::new(),
            ..accounts()
        };
        assert!(verify_roles_sequence(&none, 1, 4).1.is_err());
        assert!(verify_roles_sequence(&none, 1, 5).1.is_ok());
    }

    proptest! {
        // The legacy texts are expected byte for byte, a missing instant is
        // the run's, and the public id is always a value of the run.
        #[test]
        fn v4_expects_the_texts_of_an_account_verbatim(
            texts in proptest::array::uniform4(any::<String>()),
            created in proptest::option::of(0_i64..2_000_000_000),
        ) {
            let [name, email, password, pid] = texts;
            let created_at = created.map(|at| DateTime::from_timestamp(at, 0).expect("in range"));
            let account = LegacyUser {
                name: name.clone(),
                password: password.clone(),
                created_at,
                ..user(5, &email)
            };
            let row = row_by_column(
                &USER_DIGESTS,
                account.expected_cells(&pid, DateTime::default()),
            );
            prop_assert_eq!(
                &row[1].1,
                &ExpectedCell::Run(RunValue::AccountPid, DigestValue::Text(pid))
            );
            for ((_, cell), text) in row[2..].iter().zip([email, name, password]) {
                prop_assert_eq!(cell, &DigestValue::Text(text).into());
            }
            prop_assert_eq!(
                &row[15].1,
                &created_at.map_or_else(
                    || ExpectedCell::snapshot_at(DateTime::default()),
                    |at| DigestValue::Instant(at).into()
                )
            );
        }

        // V3 of the roles is V3 of the greatest id that either side has.
        #[test]
        fn v3_of_the_roles_passes_exactly_past_every_role(
            legacy in proptest::collection::vec(1_usize..12, 0..5),
            auto_increment in 1_u64..14,
            next_id in 1_i64..14,
        ) {
            let mut source = accounts();
            let template = source.roles[0].clone();
            source.roles = legacy
                .iter()
                .map(|number| LegacyName { id: id(*number), ..template.clone() })
                .collect();
            let greatest = legacy.iter().max().copied().unwrap_or(0).max(Role::ALL.len());
            let (sequence, verified) = verify_roles_sequence(&source, auto_increment, next_id);
            let past = next_id > i64::try_from(greatest).expect("small")
                && next_id.unsigned_abs() >= auto_increment;
            prop_assert_eq!(verified.is_ok(), past);
            prop_assert_eq!(sequence.v3 == CheckOutcome::Passed, past);
            prop_assert_eq!(sequence.next_id, Some(next_id));
        }
    }
}
