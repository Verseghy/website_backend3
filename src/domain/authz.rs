//! Roles, permissions and an account's effective permissions (ADR 0007
//! §1-§3).
//!
//! Why this module exists: ADR 0007 §3 keeps the role-to-permission mapping
//! out of the database. The mapping is the constant [`ROLE_PERMISSIONS`]
//! here, so every change to what a role may do is a reviewed code change. The
//! database holds only what an account was given: its roles (`user_roles`,
//! referencing the four `roles` rows that a migration seeds) and its extra
//! grants („Egyéni jogosultságok”, `user_permissions`, whose CHECK lists the
//! sixteen names of [`Permission`]). The admin route table's guard reads
//! both on every request (`open_session` in `controllers::admin::session`),
//! before the handler runs, and turns them into [`AccountGrants`] with
//! [`AccountGrants::from_stored`]; the permission checks and `/auth/me` work
//! from that value.
//!
//! The conventions this module embodies:
//!
//! - **The names are backend1's.** Permission identifiers stay in English
//!   exactly as backend1 wrote them, spaces included (`edit posts`), so the
//!   importer maps the legacy grants one to one and old notes stay readable
//!   (ADR 0007 §1, ADR 0021 §6). The admin UI shows Hungarian labels.
//! - **The role ids are backend1's.** 1 `writer`, 2 `secretary`,
//!   3 `supervisor`, 4 `admin` (ADR 0007 §3, ADR 0009).
//! - **Sixteen permissions, no more.** `edit newsletter` and `manage backups`
//!   are not created: the newsletter and the Backups screen are retired, and
//!   the maintainer confirmed both points, and `view logs` gating the global
//!   activity log and the global trash, on 2026-10-25 (ADR 0007, follow-up
//!   points 1-3; research: DECISIONS R9 (D06)).
//! - **The code and the schema agree.** Adding a role or a permission is a
//!   migration (a `roles` row, or a new CHECK on `user_permissions`) and a
//!   change here, in the same PR. `tests/migration/authz.rs` fails when the
//!   seeded rows or the CHECK differ from [`Role::ALL`] and
//!   [`Permission::ALL`].
//! - **Declaration order is the documented order.** The variants are declared
//!   in the order of ADR 0007's tables and derive `Ord`, so a
//!   [`BTreeSet`] of them, and every list built from one (the `/auth/me`
//!   answer), comes out in that order.
//!
//! [`Requirement`] is what an admin API route asks of the account that calls
//! it (ADR 0007 §5, "Deny by default"): the admin route table
//! (`controllers::admin::routes`) declares one for every route, and its
//! guard answers `403 forbidden` when [`Requirement::is_met_by`] says no.
//!
//! [`RESOURCE_ACCESS`] is the access table of ADR 0007 §4 in the admin UI's
//! words: for each ra-core resource, the [`AccessAction`]s the admin offers
//! on it and what each asks of the account. [`access_map`] turns it into an
//! account's access map, and [`session_access_map`] into the one that
//! `/auth/me` sends a session (ADR 0007 §7), so that the admin's
//! `authProvider.canAccess` answers from it without asking the server. The map only spares the UI a refused request: the route table
//! still decides every request itself. Each resource slice adds its row
//! here, together with its routes, and its cases in
//! `tests/fixtures/authz_cases.json`, the case table that the Rust test
//! (`tests/domain/authz_cases.rs`) and the admin's Vitest test run alike.
//!
//! The record-level rules of ADR 0007 §5 are functions of this module too:
//! the writer lock of published posts ([`may_edit_post`],
//! [`check_post_save`]), and the guards of §6 on an account: on its roles and
//! extra grants ([`check_grant_change`]), on whether it is active
//! ([`check_state_change`]), on issuing a credential for it
//! ([`check_credential_issue`], with ADR 0062's rule that a credential
//! reaches no account with more rights than its issuer), which
//! [`credential_still_stands`] asks again when the credential is used (when
//! a reset link is redeemed, and when a temporary password signs in: ADR 0062
//! §2, ADR 0070 §2), on clearing its sign-in lock ([`check_unlock`], with
//! the same rule for one's own account and for an account with more rights,
//! ADR 0071), and on resetting its two-factor sign-in
//! ([`check_two_factor_reset`]). All three compare two accounts' rights with
//! [`AccountGrants::holds_every_permission_of`]. The guards on its delete
//! join them with the slice that needs them.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use super::{posts::PostFlags, session::SessionScope};

/// A permission of ADR 0007 §1.
///
/// The variants are declared in the order of the ADR's table: backend1's
/// eight kept names first, then the four new ones for areas backend1 already
/// had, then the four release-1 permissions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Permission {
    /// `edit posts`: posts, including preview-token regeneration.
    EditPosts,
    /// `publish posts`: together with `edit posts`, publishing,
    /// unpublishing, „featured”, and any write to a published post.
    PublishPosts,
    /// `edit labels`: labels.
    EditLabels,
    /// `edit authors`: authors.
    EditAuthors,
    /// `edit events`: events.
    EditEvents,
    /// `edit canteens`: dishes and canteen days, the week editor included.
    EditCanteens,
    /// `edit colleagues`: colleagues.
    EditColleagues,
    /// `edit users`: users, the read-only roles and permissions lists, and
    /// the account actions of ADR 0006.
    EditUsers,
    /// `edit pages`: pages, including Clone.
    EditPages,
    /// `edit menu`: menu items, including reordering the tree.
    EditMenu,
    /// `manage media`: the media library.
    ManageMedia,
    /// `view logs`: the global activity log and the global trash.
    ViewLogs,
    /// `edit notices`: home-page notices (release 1).
    EditNotices,
    /// `edit banners`: partner banners (release 1).
    EditBanners,
    /// `edit site settings`: the site settings record (release 1).
    EditSiteSettings,
    /// `edit diaktoll`: Diáktoll issues (release 1).
    EditDiaktoll,
}

impl Permission {
    /// Every permission, in declaration order: the sixteen names that the
    /// `user_permissions` CHECK lists.
    pub const ALL: [Self; 16] = [
        Self::EditPosts,
        Self::PublishPosts,
        Self::EditLabels,
        Self::EditAuthors,
        Self::EditEvents,
        Self::EditCanteens,
        Self::EditColleagues,
        Self::EditUsers,
        Self::EditPages,
        Self::EditMenu,
        Self::ManageMedia,
        Self::ViewLogs,
        Self::EditNotices,
        Self::EditBanners,
        Self::EditSiteSettings,
        Self::EditDiaktoll,
    ];

    /// The permission's identifier: the value stored in
    /// `user_permissions.permission` and sent to the admin UI.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::EditPosts => "edit posts",
            Self::PublishPosts => "publish posts",
            Self::EditLabels => "edit labels",
            Self::EditAuthors => "edit authors",
            Self::EditEvents => "edit events",
            Self::EditCanteens => "edit canteens",
            Self::EditColleagues => "edit colleagues",
            Self::EditUsers => "edit users",
            Self::EditPages => "edit pages",
            Self::EditMenu => "edit menu",
            Self::ManageMedia => "manage media",
            Self::ViewLogs => "view logs",
            Self::EditNotices => "edit notices",
            Self::EditBanners => "edit banners",
            Self::EditSiteSettings => "edit site settings",
            Self::EditDiaktoll => "edit diaktoll",
        }
    }

    /// The roles whose row of [`ROLE_PERMISSIONS`] grants this permission, in
    /// id order: the „Jogosultságok” list shows them (parity RBAC-04).
    ///
    /// Never empty, because `admin` grants every permission (ADR 0007 §2).
    #[must_use]
    pub fn granting_roles(self) -> Vec<Role> {
        Role::ALL
            .into_iter()
            .filter(|role| role.permissions().contains(&self))
            .collect()
    }

    /// The permission whose identifier is exactly `name`, or `None`.
    ///
    /// - `name`: a stored or submitted permission identifier.
    ///
    /// The comparison is exact, as the database's CHECK is: `Edit posts`,
    /// `edit_posts` and `edit posts ` name no permission, and neither do the
    /// two names backend3 never creates, `edit newsletter` and
    /// `manage backups`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|permission| permission.name() == name)
    }
}

impl fmt::Display for Permission {
    /// Writes the identifier, for log lines and error messages.
    ///
    /// - `formatter`: where to write.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

/// A role of ADR 0007 §2, with backend1's id (ADR 0007 §3).
///
/// The variants are declared in id order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    /// `writer` (id 1): writes posts, with labels, authors and media.
    Writer,
    /// `secretary` (id 2): events, the canteen and colleagues.
    Secretary,
    /// `supervisor` (id 3): a writer who also publishes.
    Supervisor,
    /// `admin` (id 4): every permission, and the three things of ADR 0007 §2
    /// that are no permission (permanent delete, actions on other admin-role
    /// accounts, figures about individual people).
    Admin,
}

impl Role {
    /// Every role, in id order: the rows that the migration seeds into
    /// `roles`.
    pub const ALL: [Self; 4] = [Self::Writer, Self::Secretary, Self::Supervisor, Self::Admin];

    /// The role's id, `roles.id`, kept from backend1 (ADR 0007 §3).
    #[must_use]
    pub const fn id(self) -> i64 {
        match self {
            Self::Writer => 1,
            Self::Secretary => 2,
            Self::Supervisor => 3,
            Self::Admin => 4,
        }
    }

    /// The role's name, `roles.name`, kept from backend1.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Writer => "writer",
            Self::Secretary => "secretary",
            Self::Supervisor => "supervisor",
            Self::Admin => "admin",
        }
    }

    /// The role whose id is `id`, or `None`.
    ///
    /// - `id`: a `roles.id` or `user_roles.role_id` value.
    #[must_use]
    pub fn from_id(id: i64) -> Option<Self> {
        Self::ALL.into_iter().find(|role| role.id() == id)
    }

    /// The role whose name is exactly `name`, or `None`.
    ///
    /// - `name`: a role name, such as the legacy importer reads from
    ///   backend1 (ADR 0007 §9). The comparison is exact: `Admin` names no
    ///   role.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|role| role.name() == name)
    }

    /// The permissions this role grants: its row of [`ROLE_PERMISSIONS`].
    #[must_use]
    pub const fn permissions(self) -> &'static [Permission] {
        ROLE_PERMISSIONS[self.index()].1
    }

    /// The role's position in [`Role::ALL`] and in [`ROLE_PERMISSIONS`],
    /// which list the roles in the same order (a test pins both).
    const fn index(self) -> usize {
        match self {
            Self::Writer => 0,
            Self::Secretary => 1,
            Self::Supervisor => 2,
            Self::Admin => 3,
        }
    }
}

impl fmt::Display for Role {
    /// Writes the role's name, for log lines and error messages.
    ///
    /// - `formatter`: where to write.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

/// The role matrix of ADR 0007 §2: what each role grants, one row per role
/// in the order of [`Role::ALL`], each row in the order of
/// [`Permission::ALL`].
///
/// This constant is the whole mapping; no table holds it (ADR 0007 §3).
/// Changing a row changes ADR 0007 §2 and needs the maintainer's answer
/// (ADR 0007 §8): `edit pages`, `edit menu`, `view logs` and the four
/// release-1 permissions go to `admin` only, and other accounts get them as
/// extra grants.
pub const ROLE_PERMISSIONS: [(Role, &[Permission]); 4] = [
    (
        Role::Writer,
        &[
            Permission::EditPosts,
            Permission::EditLabels,
            Permission::EditAuthors,
            Permission::ManageMedia,
        ],
    ),
    (
        Role::Secretary,
        &[
            Permission::EditEvents,
            Permission::EditCanteens,
            Permission::EditColleagues,
        ],
    ),
    (
        Role::Supervisor,
        &[
            Permission::EditPosts,
            Permission::PublishPosts,
            Permission::EditLabels,
            Permission::EditAuthors,
            Permission::ManageMedia,
        ],
    ),
    // ADR 0007 §2 gives `admin` every permission, the release-1 ones
    // included (§8).
    (Role::Admin, &Permission::ALL),
];

/// An account's effective permissions: the union of the permission sets of
/// all its roles and its extra grants (ADR 0007 §3).
///
/// - `roles`: the roles the account holds; repeats change nothing.
/// - `extra`: the account's extra grants; repeats change nothing.
///
/// An account with no role and no extra grant holds no permission: it can
/// sign in and use only its own account (ADR 0006).
#[must_use]
pub fn effective_permissions(
    roles: impl IntoIterator<Item = Role>,
    extra: impl IntoIterator<Item = Permission>,
) -> BTreeSet<Permission> {
    roles
        .into_iter()
        .flat_map(|role| role.permissions().iter().copied())
        .chain(extra)
        .collect()
}

/// Whether an account with `roles` holds the `admin` role.
///
/// - `roles`: the roles the account holds.
///
/// Only the role counts, never the permissions: an account that holds all
/// sixteen permissions as extra grants is not an admin, because the three
/// things that only the `admin` role unlocks are not permissions, so no
/// extra grant can give them (ADR 0007 §2).
#[must_use]
pub fn is_admin(roles: impl IntoIterator<Item = Role>) -> bool {
    roles.into_iter().any(|role| role == Role::Admin)
}

/// What an account was given: its roles and its extra grants (ADR 0007 §3),
/// as the admin route table's guard reads them for a request.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccountGrants {
    /// The roles the account holds (`user_roles`).
    pub roles: BTreeSet<Role>,
    /// The account's extra grants, „Egyéni jogosultságok”
    /// (`user_permissions`).
    pub extra: BTreeSet<Permission>,
}

/// Why the stored roles or grants of an account do not match this module.
///
/// Either one is a defect, never a client error: the `user_roles` foreign
/// key admits only ids of the seeded `roles` rows, and the
/// `user_permissions` CHECK only the sixteen names, and
/// `tests/migration/authz.rs` holds both equal to the enums. A change to the
/// database made outside the migrations, or a migration without its code
/// change, is the only way to get here.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StoredGrantError {
    /// `user_roles` names a role id that [`Role`] does not define.
    #[error(
        "user_roles names the role id {0}, which no Role in src/domain/authz.rs has; the roles \
         table and the Role enum must list the same roles, changed together by a migration and \
         a code change (ADR 0007 §3)"
    )]
    UnknownRoleId(i64),
    /// `user_permissions` holds a name that [`Permission`] does not define.
    #[error(
        "user_permissions holds the permission {0:?}, which no Permission in \
         src/domain/authz.rs has; the CHECK user_permissions_permission_known and the \
         Permission enum must list the same names, changed together by a migration and a code \
         change (ADR 0007 §3)"
    )]
    UnknownPermission(String),
}

impl AccountGrants {
    /// Reads an account's stored roles and extra grants.
    ///
    /// - `role_ids`: the account's `user_roles.role_id` values.
    /// - `permissions`: the account's `user_permissions.permission` values.
    ///
    /// Repeats collapse; the order of the inputs does not matter.
    ///
    /// # Errors
    ///
    /// [`StoredGrantError`] for the first value, roles first, that names no
    /// [`Role`] or [`Permission`]. The caller answers `500`: guessing would
    /// either drop a permission the account was given or keep one the code
    /// does not know.
    pub fn from_stored<'a>(
        role_ids: impl IntoIterator<Item = i64>,
        permissions: impl IntoIterator<Item = &'a str>,
    ) -> Result<Self, StoredGrantError> {
        let roles = role_ids
            .into_iter()
            .map(|id| Role::from_id(id).ok_or(StoredGrantError::UnknownRoleId(id)))
            .collect::<Result<_, _>>()?;
        let extra = permissions
            .into_iter()
            .map(|name| {
                Permission::from_name(name)
                    .ok_or_else(|| StoredGrantError::UnknownPermission(name.to_owned()))
            })
            .collect::<Result<_, _>>()?;
        Ok(Self { roles, extra })
    }

    /// The account's effective permissions ([`effective_permissions`]), in
    /// the order of [`Permission::ALL`].
    #[must_use]
    pub fn effective(&self) -> BTreeSet<Permission> {
        effective_permissions(self.roles.iter().copied(), self.extra.iter().copied())
    }

    /// Whether the account holds the `admin` role ([`is_admin`]).
    #[must_use]
    pub fn is_admin(&self) -> bool {
        is_admin(self.roles.iter().copied())
    }

    /// Whether this account holds every effective permission of `other`,
    /// from its roles and its extra grants together (ADR 0062 §2): whether
    /// `other` has no more rights than this account.
    ///
    /// - `other`: the account whose permissions are compared, as stored.
    ///
    /// Where a permission comes from does not matter: a role's permissions
    /// held as extra grants count like the role. The `admin` role is no
    /// permission (ADR 0007 §2), so this never asks about it; the rules that
    /// call it ask about the role first. It is the one comparison of rights
    /// between two accounts, which [`check_credential_issue`] and
    /// [`check_unlock`] share (ADR 0071 §2), and [`check_two_factor_reset`]
    /// with them, so the three cannot drift apart.
    #[must_use]
    pub fn holds_every_permission_of(&self, other: &Self) -> bool {
        other.effective().is_subset(&self.effective())
    }
}

/// What an admin API route asks of the account that calls it (ADR 0007 §4,
/// §5).
///
/// Every `/api/admin` route is declared with one in the admin route table;
/// there is no default, so a route cannot be added without saying who may
/// call it. Only [`Requirement::Public`] lets a request in without a
/// session, and the route table's test lists the routes allowed to use it.
/// The others need a valid session first: a request without one is
/// answered `401` before any requirement is looked at (ADR 0007 §5, the
/// flowchart), so `403` always means "signed in, but not allowed".
///
/// The ADR's "or" rows (the labels and authors that `edit posts` may read
/// for the post form's pickers, the pages that `edit menu` may read for the
/// menu form's picker) are [`Requirement::AnyPermission`], and a route that
/// touches the resources of two rows (an image uploaded into the media
/// library for the body of a post) is [`Requirement::AllPermissions`]. Only
/// routes take the two; an [`ActionRule`] asks for the resource's own
/// permission alone (research: DECISIONS R35 (D153)).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Requirement {
    /// No session at all: the sign-in steps that issue one (ADR 0006 §3,
    /// §4), such as `POST /auth/login`.
    Public,
    /// Any account with a valid session, whatever it holds: the account's
    /// own screens („Fiókom”, ADR 0007 §4), and the dashboard, whose
    /// sections ask for their own permissions (ADR 0019 §6). The session
    /// check already refuses an inactive, trashed or anonymised account
    /// (ADR 0006 §1).
    AnyActiveUser,
    /// The `admin` role itself, which no extra grant gives: permanent
    /// delete and figures about individual people (ADR 0007 §2).
    AdminRole,
    /// One permission among the account's effective permissions
    /// (ADR 0007 §3, §4).
    Permission(Permission),
    /// At least one of these permissions among the account's effective
    /// permissions: an "or" row of ADR 0007 §4, such as the labels'
    /// list and read, which `edit labels` gives and `edit posts` gives for
    /// the post form's picker. An empty list is met by no account (deny by
    /// default, ADR 0007 §5), so a route that forgot its permissions is
    /// closed rather than open.
    AnyPermission(&'static [Permission]),
    /// Every one of these permissions among the account's effective
    /// permissions: a route that acts on two rows of ADR 0007 §4 at once, such
    /// as the editor's image upload, which asks for `manage media` and for
    /// `edit posts` or `edit pages` (editor.md §10.1). An empty list is met by
    /// no account either, for the reason that [`Self::AnyPermission`] gives.
    AllPermissions(&'static [Permission]),
}

impl Requirement {
    /// Whether a request must carry a valid session before this requirement
    /// is checked: every requirement but [`Requirement::Public`].
    #[must_use]
    pub const fn needs_session(self) -> bool {
        !matches!(self, Self::Public)
    }

    /// Whether an account with `grants` may call a route that asks for this
    /// requirement.
    ///
    /// - `grants`: the roles and extra grants that the session's account
    ///   holds, as the admin route table's guard read them for the request
    ///   (`open_session` in `controllers::admin::session`).
    ///
    /// [`Requirement::Public`] and [`Requirement::AnyActiveUser`] hold for
    /// every account; [`Requirement::AdminRole`] reads the role only, never
    /// the permissions ([`AccountGrants::is_admin`]); and
    /// [`Requirement::Permission`], [`Requirement::AnyPermission`] and
    /// [`Requirement::AllPermissions`] read the effective permissions, the
    /// union of the roles' sets and the extra grants.
    #[must_use]
    pub fn is_met_by(self, grants: &AccountGrants) -> bool {
        match self {
            Self::Public | Self::AnyActiveUser => true,
            Self::AdminRole => grants.is_admin(),
            Self::Permission(permission) => grants.effective().contains(&permission),
            Self::AnyPermission(permissions) => {
                let effective = grants.effective();
                permissions
                    .iter()
                    .any(|permission| effective.contains(permission))
            }
            Self::AllPermissions(permissions) => {
                let effective = grants.effective();
                !permissions.is_empty()
                    && permissions
                        .iter()
                        .all(|permission| effective.contains(permission))
            }
        }
    }
}

/// Writes the quoted names of `permissions`, each behind a separator, for the
/// [`Requirement`]s that hold a list.
///
/// - `formatter`: where to write.
/// - `permissions`: the list, in its order.
fn write_names(formatter: &mut fmt::Formatter<'_>, permissions: &[Permission]) -> fmt::Result {
    for (index, permission) in permissions.iter().enumerate() {
        let separator = if index == 0 { " " } else { ", " };
        write!(formatter, "{separator}{:?}", permission.name())?;
    }
    Ok(())
}

impl fmt::Display for Requirement {
    /// Writes the requirement in words, for log lines and test messages:
    /// `public`, `any active user`, `the admin role`,
    /// `the permission "edit posts"`,
    /// `any of the permissions "edit labels", "edit posts"` or
    /// `all of the permissions "edit posts", "manage media"`.
    ///
    /// - `formatter`: where to write.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Public => formatter.write_str("public"),
            Self::AnyActiveUser => formatter.write_str("any active user"),
            Self::AdminRole => formatter.write_str("the admin role"),
            Self::Permission(permission) => {
                write!(formatter, "the permission {:?}", permission.name())
            }
            Self::AnyPermission(permissions) => {
                formatter.write_str("any of the permissions")?;
                write_names(formatter, permissions)
            }
            Self::AllPermissions(permissions) => {
                formatter.write_str("all of the permissions")?;
                write_names(formatter, permissions)
            }
        }
    }
}

/// An action that the admin UI asks `authProvider.canAccess` about on an
/// ra-core resource (ADR 0007 §7).
///
/// The first five are ra-core's own (its page components and the kit's
/// sidebar ask for `list`, `show`, `create` and `edit`; backend3's button
/// wrappers ask for `delete`); the last four are backend3's. The variants
/// are declared in the ADR's order and derive `Ord`, so an access map lists
/// a resource's actions in that order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AccessAction {
    /// `list`: the resource's list screen and its entry in the sidebar.
    List,
    /// `show`: one record, read only.
    Show,
    /// `create`: a new record (Clone is a create, ADR 0007 §4).
    Create,
    /// `edit`: an update of a record (reordering and reverting to a
    /// revision are updates, ADR 0007 §4).
    Edit,
    /// `delete`: the soft delete into the trash, „lomtár” (ADR 0011).
    Delete,
    /// `publish`: publishing and unpublishing (posts, ADR 0007 §4).
    Publish,
    /// `restore`: „Visszaállítás” from the trash (ADR 0011).
    Restore,
    /// `purge`: permanent delete from the trash, „Végleges törlés”, which
    /// only the `admin` role may do (ADR 0007 §2).
    Purge,
    /// `history`: one record's revisions, „Előzmények”, which ask for the
    /// resource's list permission (ADR 0007 §4).
    History,
}

impl AccessAction {
    /// Every action, in declaration order.
    pub const ALL: [Self; 9] = [
        Self::List,
        Self::Show,
        Self::Create,
        Self::Edit,
        Self::Delete,
        Self::Publish,
        Self::Restore,
        Self::Purge,
        Self::History,
    ];

    /// The action's name, as ra-core passes it to `canAccess` and as
    /// `/auth/me` sends it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Show => "show",
            Self::Create => "create",
            Self::Edit => "edit",
            Self::Delete => "delete",
            Self::Publish => "publish",
            Self::Restore => "restore",
            Self::Purge => "purge",
            Self::History => "history",
        }
    }

    /// The action whose name is exactly `name`, or `None`.
    ///
    /// - `name`: an action name as ra-core passes it to `canAccess`.
    ///
    /// The comparison is exact: `List` and `list ` name no action, and
    /// neither does an action that ra-core may ask about but backend3 never
    /// offers, such as `export` or `clone`. An access check of such a name
    /// is refused.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.name() == name)
    }
}

impl fmt::Display for AccessAction {
    /// Writes the action's name, for log lines and test messages.
    ///
    /// - `formatter`: where to write.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

/// What one action of a resource asks of the account: every requirement in
/// [`ActionRule::requires`] (ADR 0007 §4).
///
/// More than one requirement is how the ADR's "also need" reads: publishing
/// a post asks for `edit posts` and `publish posts`. A row never carries an
/// "or" of ADR 0007 §4 (the labels and authors that `edit posts` may read for
/// the post form's pickers, the pages that `edit menu` may read for the menu
/// form): it asks only for the resource's own permission, and the other
/// permission goes on the routes the picker calls, whose
/// [`Requirement::AnyPermission`] (recipe 10 of the project skill) lets it
/// in. Asked whether such a row should carry the "or" too, so that an
/// account that holds only the picker's permission also sees the list screen
/// and is offered the resource's `history`, the maintainer answered "The row
/// asks for the resource's own permission; the "or" stays on the routes" on
/// 2026-11-15 (research: DECISIONS R35 (D153)). The picker is no screen of
/// the resource, so rules stay plain all-of lists. The labels' row does so
/// first: `edit posts` alone does not put „Címkék” in the sidebar. A row may
/// offer an action to fewer accounts than its routes let in, never to more
/// (the route table's tests check that).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ActionRule {
    /// The action the rule is about.
    pub action: AccessAction,
    /// What the account must meet, all of it. Never empty in the table (a
    /// test of [`RESOURCE_ACCESS`] says so); an empty list allows nothing.
    pub requires: &'static [Requirement],
}

impl ActionRule {
    /// A rule for `action` that asks for every requirement of `requires`.
    ///
    /// - `action`: the action.
    /// - `requires`: what the account must meet, all of it.
    #[must_use]
    pub const fn new(action: AccessAction, requires: &'static [Requirement]) -> Self {
        Self { action, requires }
    }

    /// Whether an account with `grants` may take this action.
    ///
    /// - `grants`: the account's roles and extra grants.
    ///
    /// Every requirement must be met ([`Requirement::is_met_by`]). A rule
    /// without requirements allows nothing: deny by default (ADR 0007 §5),
    /// so a row that forgot its requirement hides the action instead of
    /// offering it to everyone.
    #[must_use]
    pub fn is_met_by(&self, grants: &AccountGrants) -> bool {
        !self.requires.is_empty()
            && self
                .requires
                .iter()
                .all(|requirement| requirement.is_met_by(grants))
    }
}

/// One row of the access table: an ra-core resource and the rule of each
/// action the admin offers on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ResourceAccess {
    /// The ra-core resource name, as `<Resource name>` registers it and as
    /// the access map's key: lower-case letters, digits, `-` and `_`,
    /// starting with a letter (a test of [`RESOURCE_ACCESS`] says so).
    pub resource: &'static str,
    /// The resource's actions, each at most once. An action that the row
    /// does not list is never offered.
    pub rules: &'static [ActionRule],
}

/// The access table of ADR 0007 §4, one row per ra-core resource, in the
/// order the resources are added.
///
/// Each resource slice adds its row here in the PR that mounts its first
/// routes, with the requirements that its routes carry in the route table,
/// and adds the cases of its row to `tests/fixtures/authz_cases.json`,
/// whose Rust test fails until every row has a case that allows and a case
/// that refuses. The rows so far:
///
/// - `labels`: `list` and `show`, the list and record reads that `edit
///   labels` gives. Their routes also let in `edit posts` for the post
///   form's label picker (ADR 0007 §4), which is no screen of the resource,
///   so `edit posts` alone is not offered them, as the maintainer answered
///   (research: DECISIONS R35 (D153); [`ActionRule`] says why).
///   `create` and `edit`, the label writes, and `delete` and `restore`, the
///   way into the trash and back, ask for `edit labels` as their routes do;
///   `purge`, the permanent delete, asks for the `admin` role (ADR 0007 §2).
///   `history`, the history panel, asks for what `list` asks for, and so do
///   its routes, which no picker calls.
/// - `roles` and `permissions`: `list` only, for `edit users`. Both lists are
///   read-only, because roles and permissions are defined in this module
///   (ADR 0007 §3), and neither has a record page.
/// - `authors`: `list`, `show`, `create`, `edit`, `delete`, `restore` and
///   `history`, for `edit authors`, and `purge`, for the `admin` role. The
///   list and record routes also let in `edit posts` for the post form's
///   author picker, which is no screen, as for the labels (D153).
/// - `users`: `list`, `show`, `create`, `edit`, `delete`, `restore` and
///   `history`, for `edit users`, and `purge`, the permanent delete that
///   anonymises an account (ADR 0011 §6), for the `admin` role. Deactivating
///   an account and activating it come with `edit`: whose account is a record
///   rule, [`check_state_change`], which the steps of the trash ask too. So
///   does clearing its sign-in lock, whose record rule is [`check_unlock`],
///   and so does resetting its two-factor sign-in, whose record rule is
///   [`check_two_factor_reset`].
/// - `media`: the media library, all of it for `manage media` (ADR 0015 §5):
///   `list` browses the folders and `create` makes one. Uploads, renames and
///   the trash add their actions with their routes.
/// - `posts`: `list`, `show`, `create`, `edit`, `delete`, `restore` and
///   `history`, for `edit posts`, `publish`, for `edit posts` and `publish
///   posts`: to set or clear `published` and `featured`, which the create
///   and the update do (ADR 0018 §1.2), and `purge`, for the `admin` role.
///   Which post an account may edit, move to the trash or restore is a
///   record rule, [`may_edit_post`].
/// - `pages`: `list`, `show`, `create`, `edit`, `delete`, `restore` and
///   `history`, for `edit pages` (ADR 0018 §2.5), and `purge`, for the
///   `admin` role (ADR 0011 §6). The routes of `list` and `show` also let in
///   `edit menu` for the menu form's page picker, which is no screen, as for
///   the labels (D153). The copy of a page (Clone, ADR 0018 §2.4) is a
///   `create` (ADR 0007 §4) and needs no action of its own, and the read of
///   the menu items that link a page, which the page form's warning names
///   before the page is hidden, is part of `edit`.
/// - `menu_items`: `list`, `show`, `create`, `edit`, `delete`, `restore` and
///   `history`, for `edit menu` (ADR 0018 §3.3: "Every menu operation requires
///   `edit menu`"), the „Információk menü” screen, and `purge`, for the
///   `admin` role (ADR 0011 §6). The tree is a `list` and a move an `edit`.
/// - `colleagues`: `list`, `show`, `create`, `edit`, `delete`, `restore` and
///   `history`, for `edit colleagues`, the secretary's permission (ADR 0007
///   §4), the „Munkatársak” screen, the image upload among the edits, and
///   `purge`, for the `admin` role (ADR 0011 §6).
/// - `events`: `list`, `show`, `create`, `edit`, `delete`, `restore` and
///   `history`, for `edit events`, the secretary's permission (ADR 0007 §4),
///   the „Események” screen, and `purge`, for the `admin` role (ADR 0011
///   §6).
/// - `notices`: `list`, `show`, `create`, `edit`, `delete`, `restore` and
///   `history`, for `edit notices`, a permission of the `admin` role alone
///   in release 1 (ADR 0007 §4), the „Értesítések” screen, and `purge`, for
///   the `admin` role (ADR 0011 §6).
/// - `dishes`: `list`, `show`, `create`, `edit`, `delete`, `restore` and
///   `history`, for `edit canteens` („Menza szerkesztése”), which covers the
///   dishes and the canteen days (ADR 0007 §4, ADR 0018 §4.8), the „Ételek”
///   screen, and `purge`, for the `admin` role (ADR 0011 §6).
/// - `canteen_weeks`: `list` and `edit`, for `edit canteens` (ADR 0018
///   §4.8), the week view „Heti étlap” (§4.2), a screen of its own without
///   a table, whose routes are under `/canteen-weeks`: `list` opens it from
///   the sidebar and reads its weeks, and `edit` is the week save (§4.4),
///   which writes several canteen days in one request. Each of those days
///   is also checked against the `canteen_days` row's `create`, `edit` or
///   `delete` (ADR 0007 §4: "each day is checked"; [`allows`]), which ask
///   for the same permission. Its links open the single-day form, which
///   the `canteen_days` row covers.
/// - `banners`: `list`, `show`, `create`, `edit`, `delete`, `restore` and
///   `history`, for `edit banners` („Partnerbannerek szerkesztése”, ADR 0007
///   §4), the „Partnerbannerek” screen, and `purge`, for the `admin` role.
///   „Fel” and „Le”, the move of a banner, come with `edit`, as a menu
///   item's move does. The form's image picker reads the media library,
///   whose `media` row asks for `manage media` of its own.
/// - `canteen_days`: `list`, `show`, `create`, `edit`, `delete`, `restore`
///   and `history`, for `edit canteens` (ADR 0018 §4.8), the „Menzanapok”
///   screen, its single-day form and its trash, and `purge`, for the `admin`
///   role (ADR 0011 §6), under the table's name while its routes are under
///   `/canteen-days`. The week save asks this row about each day that it
///   creates, changes or moves to the trash.
/// - `site_settings`: `list`, `edit` and `history`, for `edit site
///   settings` (ADR 0007 §4, ADR 0019 §5), the „Oldalbeállítások” screen.
///   `list` opens it from the sidebar and reads the one record, `edit` saves
///   it. The record cannot be created, deleted or restored (ADR 0007 §4:
///   "the settings record cannot be deleted"), so the row offers none of
///   those, and no `show`: the screen is the form.
/// - `diaktoll_issues`: `list`, `show`, `create`, `edit`, `delete`, `restore`
///   and `history`, for `edit diaktoll` („Diáktoll-számok szerkesztése”,
///   ADR 0007 §4), and `purge`, for the `admin` role: the „Diáktoll-számok”
///   screen, under the table's name while its routes are under
///   `/diaktoll-issues`. ADR 0019 §5 adds `manage media` to editing them,
///   because their files come from the media library: the media library's
///   own routes ask for it, and the screen offers its file pickers only with
///   it, so the row asks only for `edit diaktoll`.
/// - `trash`: the global trash (ADR 0011 §6, §8): `list` and `restore` for
///   `view logs`, and `purge` for the `admin` role. A record's restore also
///   needs the `restore` of its own resource, so the screen asks about both.
/// - `activity`: `list` only, the activity log of all records, for `view
///   logs`. One record's entries are part of its resource's `history`.
///
/// A type of record has one name everywhere: its ra-core resource name is its
/// table's name, the `entity_type` of its revisions and activity entries (ADR
/// 0011 §4), such as `menu_items`, also where its routes are under
/// `/menu-items`. The activity log and the global trash find a record's pages,
/// labels and access row by it.
///
/// The tests of this module hold every row to the shape of ADR 0007 §4:
/// unique resource names in `snake_case`, each
/// action once with at least one requirement and never
/// [`Requirement::Public`], `purge` only with the `admin` role, and
/// `history` with exactly the requirements of `list`.
///
/// The slice also marks each route the admin calls for an action with
/// `AdminRoute::serving` in the admin route table
/// (`controllers::admin::routes`), whose tests hold the rows to the routes:
/// every action of a row needs a route that serves it, a route may serve
/// only an action that a row offers, and a row may offer an action only to
/// accounts that every route serving it lets in, so the sidebar never
/// shows an entry that answers `403`.
pub const RESOURCE_ACCESS: &[ResourceAccess] = &[
    ResourceAccess {
        resource: "labels",
        rules: &[
            ActionRule::new(
                AccessAction::List,
                &[Requirement::Permission(Permission::EditLabels)],
            ),
            ActionRule::new(
                AccessAction::Show,
                &[Requirement::Permission(Permission::EditLabels)],
            ),
            ActionRule::new(
                AccessAction::Create,
                &[Requirement::Permission(Permission::EditLabels)],
            ),
            ActionRule::new(
                AccessAction::Edit,
                &[Requirement::Permission(Permission::EditLabels)],
            ),
            ActionRule::new(
                AccessAction::Delete,
                &[Requirement::Permission(Permission::EditLabels)],
            ),
            ActionRule::new(
                AccessAction::Restore,
                &[Requirement::Permission(Permission::EditLabels)],
            ),
            ActionRule::new(AccessAction::Purge, &[Requirement::AdminRole]),
            ActionRule::new(
                AccessAction::History,
                &[Requirement::Permission(Permission::EditLabels)],
            ),
        ],
    },
    ResourceAccess {
        resource: "roles",
        rules: &[ActionRule::new(
            AccessAction::List,
            &[Requirement::Permission(Permission::EditUsers)],
        )],
    },
    ResourceAccess {
        resource: "permissions",
        rules: &[ActionRule::new(
            AccessAction::List,
            &[Requirement::Permission(Permission::EditUsers)],
        )],
    },
    ResourceAccess {
        resource: "authors",
        rules: &[
            ActionRule::new(
                AccessAction::List,
                &[Requirement::Permission(Permission::EditAuthors)],
            ),
            ActionRule::new(
                AccessAction::Show,
                &[Requirement::Permission(Permission::EditAuthors)],
            ),
            ActionRule::new(
                AccessAction::Create,
                &[Requirement::Permission(Permission::EditAuthors)],
            ),
            ActionRule::new(
                AccessAction::Edit,
                &[Requirement::Permission(Permission::EditAuthors)],
            ),
            ActionRule::new(
                AccessAction::Delete,
                &[Requirement::Permission(Permission::EditAuthors)],
            ),
            ActionRule::new(
                AccessAction::Restore,
                &[Requirement::Permission(Permission::EditAuthors)],
            ),
            ActionRule::new(AccessAction::Purge, &[Requirement::AdminRole]),
            ActionRule::new(
                AccessAction::History,
                &[Requirement::Permission(Permission::EditAuthors)],
            ),
        ],
    },
    ResourceAccess {
        resource: "users",
        rules: &[
            ActionRule::new(
                AccessAction::List,
                &[Requirement::Permission(Permission::EditUsers)],
            ),
            ActionRule::new(
                AccessAction::Show,
                &[Requirement::Permission(Permission::EditUsers)],
            ),
            ActionRule::new(
                AccessAction::Create,
                &[Requirement::Permission(Permission::EditUsers)],
            ),
            ActionRule::new(
                AccessAction::Edit,
                &[Requirement::Permission(Permission::EditUsers)],
            ),
            ActionRule::new(
                AccessAction::Delete,
                &[Requirement::Permission(Permission::EditUsers)],
            ),
            ActionRule::new(
                AccessAction::Restore,
                &[Requirement::Permission(Permission::EditUsers)],
            ),
            // An account's permanent delete is its anonymisation (ADR 0011
            // §6), for the `admin` role as every other purge.
            ActionRule::new(AccessAction::Purge, &[Requirement::AdminRole]),
            ActionRule::new(
                AccessAction::History,
                &[Requirement::Permission(Permission::EditUsers)],
            ),
        ],
    },
    ResourceAccess {
        resource: "media",
        rules: &[
            ActionRule::new(
                AccessAction::List,
                &[Requirement::Permission(Permission::ManageMedia)],
            ),
            ActionRule::new(
                AccessAction::Create,
                &[Requirement::Permission(Permission::ManageMedia)],
            ),
            // A rename or a move of a file or a folder (ADR 0015 §5).
            ActionRule::new(
                AccessAction::Edit,
                &[Requirement::Permission(Permission::ManageMedia)],
            ),
            // The media trash (ADR 0015 §5, ADR 0011 §6, ADR 0111): a delete
            // and a restore with `manage media`, the permanent delete with the
            // `admin` role.
            ActionRule::new(
                AccessAction::Delete,
                &[Requirement::Permission(Permission::ManageMedia)],
            ),
            ActionRule::new(
                AccessAction::Restore,
                &[Requirement::Permission(Permission::ManageMedia)],
            ),
            ActionRule::new(AccessAction::Purge, &[Requirement::AdminRole]),
        ],
    },
    ResourceAccess {
        resource: "posts",
        rules: &[
            ActionRule::new(
                AccessAction::List,
                &[Requirement::Permission(Permission::EditPosts)],
            ),
            ActionRule::new(
                AccessAction::Show,
                &[Requirement::Permission(Permission::EditPosts)],
            ),
            ActionRule::new(
                AccessAction::Create,
                &[Requirement::Permission(Permission::EditPosts)],
            ),
            // A published post also asks for `publish posts`: `may_edit_post`.
            ActionRule::new(
                AccessAction::Edit,
                &[Requirement::Permission(Permission::EditPosts)],
            ),
            // As for `edit`, the writer lock: `may_edit_post`.
            ActionRule::new(
                AccessAction::Delete,
                &[Requirement::Permission(Permission::EditPosts)],
            ),
            ActionRule::new(
                AccessAction::Publish,
                &[
                    Requirement::Permission(Permission::EditPosts),
                    Requirement::Permission(Permission::PublishPosts),
                ],
            ),
            // As for `edit`, the writer lock: `may_edit_post`.
            ActionRule::new(
                AccessAction::Restore,
                &[Requirement::Permission(Permission::EditPosts)],
            ),
            ActionRule::new(AccessAction::Purge, &[Requirement::AdminRole]),
            ActionRule::new(
                AccessAction::History,
                &[Requirement::Permission(Permission::EditPosts)],
            ),
        ],
    },
    ResourceAccess {
        resource: "pages",
        rules: &[
            ActionRule::new(
                AccessAction::List,
                &[Requirement::Permission(Permission::EditPages)],
            ),
            ActionRule::new(
                AccessAction::Show,
                &[Requirement::Permission(Permission::EditPages)],
            ),
            ActionRule::new(
                AccessAction::Create,
                &[Requirement::Permission(Permission::EditPages)],
            ),
            ActionRule::new(
                AccessAction::Edit,
                &[Requirement::Permission(Permission::EditPages)],
            ),
            ActionRule::new(
                AccessAction::Delete,
                &[Requirement::Permission(Permission::EditPages)],
            ),
            ActionRule::new(
                AccessAction::Restore,
                &[Requirement::Permission(Permission::EditPages)],
            ),
            ActionRule::new(AccessAction::Purge, &[Requirement::AdminRole]),
            ActionRule::new(
                AccessAction::History,
                &[Requirement::Permission(Permission::EditPages)],
            ),
        ],
    },
    ResourceAccess {
        resource: "menu_items",
        rules: &[
            ActionRule::new(
                AccessAction::List,
                &[Requirement::Permission(Permission::EditMenu)],
            ),
            ActionRule::new(
                AccessAction::Show,
                &[Requirement::Permission(Permission::EditMenu)],
            ),
            ActionRule::new(
                AccessAction::Create,
                &[Requirement::Permission(Permission::EditMenu)],
            ),
            ActionRule::new(
                AccessAction::Edit,
                &[Requirement::Permission(Permission::EditMenu)],
            ),
            ActionRule::new(
                AccessAction::Delete,
                &[Requirement::Permission(Permission::EditMenu)],
            ),
            ActionRule::new(
                AccessAction::Restore,
                &[Requirement::Permission(Permission::EditMenu)],
            ),
            ActionRule::new(AccessAction::Purge, &[Requirement::AdminRole]),
            ActionRule::new(
                AccessAction::History,
                &[Requirement::Permission(Permission::EditMenu)],
            ),
        ],
    },
    ResourceAccess {
        resource: "colleagues",
        rules: &[
            ActionRule::new(
                AccessAction::List,
                &[Requirement::Permission(Permission::EditColleagues)],
            ),
            ActionRule::new(
                AccessAction::Show,
                &[Requirement::Permission(Permission::EditColleagues)],
            ),
            ActionRule::new(
                AccessAction::Create,
                &[Requirement::Permission(Permission::EditColleagues)],
            ),
            ActionRule::new(
                AccessAction::Edit,
                &[Requirement::Permission(Permission::EditColleagues)],
            ),
            ActionRule::new(
                AccessAction::Delete,
                &[Requirement::Permission(Permission::EditColleagues)],
            ),
            ActionRule::new(
                AccessAction::Restore,
                &[Requirement::Permission(Permission::EditColleagues)],
            ),
            ActionRule::new(AccessAction::Purge, &[Requirement::AdminRole]),
            ActionRule::new(
                AccessAction::History,
                &[Requirement::Permission(Permission::EditColleagues)],
            ),
        ],
    },
    ResourceAccess {
        resource: "events",
        rules: &[
            ActionRule::new(
                AccessAction::List,
                &[Requirement::Permission(Permission::EditEvents)],
            ),
            ActionRule::new(
                AccessAction::Show,
                &[Requirement::Permission(Permission::EditEvents)],
            ),
            ActionRule::new(
                AccessAction::Create,
                &[Requirement::Permission(Permission::EditEvents)],
            ),
            ActionRule::new(
                AccessAction::Edit,
                &[Requirement::Permission(Permission::EditEvents)],
            ),
            ActionRule::new(
                AccessAction::Delete,
                &[Requirement::Permission(Permission::EditEvents)],
            ),
            ActionRule::new(
                AccessAction::Restore,
                &[Requirement::Permission(Permission::EditEvents)],
            ),
            ActionRule::new(AccessAction::Purge, &[Requirement::AdminRole]),
            ActionRule::new(
                AccessAction::History,
                &[Requirement::Permission(Permission::EditEvents)],
            ),
        ],
    },
    ResourceAccess {
        resource: "notices",
        rules: &[
            ActionRule::new(
                AccessAction::List,
                &[Requirement::Permission(Permission::EditNotices)],
            ),
            ActionRule::new(
                AccessAction::Show,
                &[Requirement::Permission(Permission::EditNotices)],
            ),
            ActionRule::new(
                AccessAction::Create,
                &[Requirement::Permission(Permission::EditNotices)],
            ),
            ActionRule::new(
                AccessAction::Edit,
                &[Requirement::Permission(Permission::EditNotices)],
            ),
            ActionRule::new(
                AccessAction::Delete,
                &[Requirement::Permission(Permission::EditNotices)],
            ),
            ActionRule::new(
                AccessAction::Restore,
                &[Requirement::Permission(Permission::EditNotices)],
            ),
            ActionRule::new(AccessAction::Purge, &[Requirement::AdminRole]),
            ActionRule::new(
                AccessAction::History,
                &[Requirement::Permission(Permission::EditNotices)],
            ),
        ],
    },
    ResourceAccess {
        resource: "dishes",
        rules: &[
            ActionRule::new(
                AccessAction::List,
                &[Requirement::Permission(Permission::EditCanteens)],
            ),
            ActionRule::new(
                AccessAction::Show,
                &[Requirement::Permission(Permission::EditCanteens)],
            ),
            ActionRule::new(
                AccessAction::Create,
                &[Requirement::Permission(Permission::EditCanteens)],
            ),
            ActionRule::new(
                AccessAction::Edit,
                &[Requirement::Permission(Permission::EditCanteens)],
            ),
            ActionRule::new(
                AccessAction::Delete,
                &[Requirement::Permission(Permission::EditCanteens)],
            ),
            ActionRule::new(
                AccessAction::Restore,
                &[Requirement::Permission(Permission::EditCanteens)],
            ),
            ActionRule::new(AccessAction::Purge, &[Requirement::AdminRole]),
            ActionRule::new(
                AccessAction::History,
                &[Requirement::Permission(Permission::EditCanteens)],
            ),
        ],
    },
    ResourceAccess {
        resource: "canteen_weeks",
        rules: &[
            ActionRule::new(
                AccessAction::List,
                &[Requirement::Permission(Permission::EditCanteens)],
            ),
            ActionRule::new(
                AccessAction::Edit,
                &[Requirement::Permission(Permission::EditCanteens)],
            ),
        ],
    },
    ResourceAccess {
        resource: "banners",
        rules: &[
            ActionRule::new(
                AccessAction::List,
                &[Requirement::Permission(Permission::EditBanners)],
            ),
            ActionRule::new(
                AccessAction::Show,
                &[Requirement::Permission(Permission::EditBanners)],
            ),
            ActionRule::new(
                AccessAction::Create,
                &[Requirement::Permission(Permission::EditBanners)],
            ),
            ActionRule::new(
                AccessAction::Edit,
                &[Requirement::Permission(Permission::EditBanners)],
            ),
            ActionRule::new(
                AccessAction::Delete,
                &[Requirement::Permission(Permission::EditBanners)],
            ),
            ActionRule::new(
                AccessAction::Restore,
                &[Requirement::Permission(Permission::EditBanners)],
            ),
            ActionRule::new(AccessAction::Purge, &[Requirement::AdminRole]),
            ActionRule::new(
                AccessAction::History,
                &[Requirement::Permission(Permission::EditBanners)],
            ),
        ],
    },
    ResourceAccess {
        resource: "canteen_days",
        rules: &[
            ActionRule::new(
                AccessAction::List,
                &[Requirement::Permission(Permission::EditCanteens)],
            ),
            ActionRule::new(
                AccessAction::Show,
                &[Requirement::Permission(Permission::EditCanteens)],
            ),
            ActionRule::new(
                AccessAction::Create,
                &[Requirement::Permission(Permission::EditCanteens)],
            ),
            ActionRule::new(
                AccessAction::Edit,
                &[Requirement::Permission(Permission::EditCanteens)],
            ),
            ActionRule::new(
                AccessAction::Delete,
                &[Requirement::Permission(Permission::EditCanteens)],
            ),
            ActionRule::new(
                AccessAction::Restore,
                &[Requirement::Permission(Permission::EditCanteens)],
            ),
            ActionRule::new(AccessAction::Purge, &[Requirement::AdminRole]),
            ActionRule::new(
                AccessAction::History,
                &[Requirement::Permission(Permission::EditCanteens)],
            ),
        ],
    },
    ResourceAccess {
        resource: "site_settings",
        rules: &[
            ActionRule::new(
                AccessAction::List,
                &[Requirement::Permission(Permission::EditSiteSettings)],
            ),
            ActionRule::new(
                AccessAction::Edit,
                &[Requirement::Permission(Permission::EditSiteSettings)],
            ),
            ActionRule::new(
                AccessAction::History,
                &[Requirement::Permission(Permission::EditSiteSettings)],
            ),
        ],
    },
    ResourceAccess {
        resource: "diaktoll_issues",
        rules: &[
            ActionRule::new(
                AccessAction::List,
                &[Requirement::Permission(Permission::EditDiaktoll)],
            ),
            ActionRule::new(
                AccessAction::Show,
                &[Requirement::Permission(Permission::EditDiaktoll)],
            ),
            ActionRule::new(
                AccessAction::Create,
                &[Requirement::Permission(Permission::EditDiaktoll)],
            ),
            ActionRule::new(
                AccessAction::Edit,
                &[Requirement::Permission(Permission::EditDiaktoll)],
            ),
            ActionRule::new(
                AccessAction::Delete,
                &[Requirement::Permission(Permission::EditDiaktoll)],
            ),
            ActionRule::new(
                AccessAction::Restore,
                &[Requirement::Permission(Permission::EditDiaktoll)],
            ),
            ActionRule::new(AccessAction::Purge, &[Requirement::AdminRole]),
            ActionRule::new(
                AccessAction::History,
                &[Requirement::Permission(Permission::EditDiaktoll)],
            ),
        ],
    },
    ResourceAccess {
        resource: "trash",
        rules: &[
            ActionRule::new(
                AccessAction::List,
                &[Requirement::Permission(Permission::ViewLogs)],
            ),
            ActionRule::new(
                AccessAction::Restore,
                &[Requirement::Permission(Permission::ViewLogs)],
            ),
            ActionRule::new(AccessAction::Purge, &[Requirement::AdminRole]),
        ],
    },
    ResourceAccess {
        resource: "activity",
        rules: &[ActionRule::new(
            AccessAction::List,
            &[Requirement::Permission(Permission::ViewLogs)],
        )],
    },
];

/// The record-level rule of a post edit, and of its move to the trash and
/// its restore (ADR 0007 §5, ADR 0018 §1.2): whether an account that may
/// edit posts may edit this one.
///
/// - `published`: whether the post is published, as stored; for a post in
///   the trash, whether it was published when it was deleted, which a
///   restore brings back.
/// - `grants`: the account's roles and extra grants.
///
/// A draft may be edited, trashed and restored by every such account, a
/// published post only with `publish posts`: the writer lock covers every
/// write path (ADR 0018 §1.2, "Removing published posts"). The admin's
/// `RECORD_RULES` (`admin/src/auth/access.ts`) mirrors this rule; the case
/// table (`tests/fixtures/authz_cases.json`) holds the two together. A save
/// asks [`check_post_save`], which also looks at what it would store.
#[must_use]
pub fn may_edit_post(published: bool, grants: &AccountGrants) -> bool {
    !published || Requirement::Permission(Permission::PublishPosts).is_met_by(grants)
}

/// Why [`check_post_save`] refused a post save: a `403` each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum PostSaveRefusal {
    /// The post is published, or the save would publish it.
    #[error("publishing a post and saving a published one need `publish posts`")]
    PublishedLocked,
    /// The save would change whether the post is featured.
    #[error("featuring a post, or no longer featuring it, needs `publish posts`")]
    FeaturedRequiresPublish,
}

/// The record-level rule of a post save, the writer lock (ADR 0007 §5, ADR
/// 0018 §1.2): whether an account that may edit posts may store `submitted`
/// over `stored`.
///
/// - `grants`: the account's roles and extra grants.
/// - `stored`: the post's flags as stored; those of a new draft
///   ([`PostFlags::default`]) for a create.
/// - `submitted`: the flags that the save would store.
///
/// With `publish posts` every save may. Without it, neither side may be
/// published, so a writer can neither publish a post nor touch or unpublish a
/// published one, and `featured` must stay as it is. The admin always sends
/// both flags, so an unchanged one needs no permission.
///
/// # Errors
///
/// The [`PostSaveRefusal`], the one about `published` first.
pub fn check_post_save(
    grants: &AccountGrants,
    stored: PostFlags,
    submitted: PostFlags,
) -> Result<(), PostSaveRefusal> {
    if !may_edit_post(stored.published || submitted.published, grants) {
        return Err(PostSaveRefusal::PublishedLocked);
    }
    if stored.featured != submitted.featured
        && !Requirement::Permission(Permission::PublishPosts).is_met_by(grants)
    {
        return Err(PostSaveRefusal::FeaturedRequiresPublish);
    }
    Ok(())
}

/// A change of an account's roles and extra grants, as the user editor asks
/// for it: what [`check_grant_change`] decides.
#[derive(Debug, Clone, Copy)]
pub struct GrantChange<'a> {
    /// What the account that makes the change holds.
    pub actor: &'a AccountGrants,
    /// Whether it changes itself.
    pub own_account: bool,
    /// What the changed account holds, as stored.
    pub stored: &'a AccountGrants,
    /// What it would hold.
    pub new: &'a AccountGrants,
}

impl GrantChange<'_> {
    /// Whether the change takes the `admin` role from the account: only then
    /// does the last admin matter ([`GrantGuard::LastAdmin`]).
    #[must_use]
    pub fn removes_admin_role(&self) -> bool {
        self.stored.is_admin() && !self.new.is_admin()
    }
}

/// A guard of ADR 0007 §6 on an account's roles and extra grants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrantGuard {
    /// Nobody changes their own roles or extra grants.
    OwnAccount,
    /// Only a holder of the `admin` role assigns or removes that role, or
    /// changes another role of an account that holds it (§2, "role changes
    /// to, accounts that hold the `admin` role"; research: DECISIONS R49
    /// (D213)).
    AdminRole,
    /// An added role or extra grant gives a permission that the actor does
    /// not hold.
    NotHeld,
    /// The last active, live holder of the `admin` role keeps it. The stored
    /// accounts decide it, so the caller does
    /// (`models::users::Model::is_last_admin`), after
    /// [`check_grant_change`] has passed.
    LastAdmin,
}

/// Which of an account's two lists a [`GrantGuard`] refused a change of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrantList {
    /// The roles.
    Roles,
    /// The extra grants.
    Extra,
}

/// Why an account's roles or extra grants may not be changed as asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GrantRefusal {
    /// The guard that refused it.
    pub guard: GrantGuard,
    /// The list that the editor has to put back.
    pub list: GrantList,
}

/// The guards of ADR 0007 §6 on a change of an account's roles and extra
/// grants, but for the last admin's ([`GrantGuard::LastAdmin`]).
///
/// - `change`: who changes what.
///
/// Only a difference is looked at, so a save that sends both lists back as
/// they are passes, whatever they hold: an editor without `edit posts` still
/// renames a writer. Taking another account's role or grant away asks for
/// nothing but the admin-role guard, because nobody gains a permission by it,
/// so access is taken away without waiting for an admin, also a permission
/// that the actor does not hold ("Yes, as built", research: DECISIONS R49
/// (D214)).
///
/// Any change of the roles of an account that holds the `admin` role, or
/// will, is an admin's, the other roles' included ([`GrantGuard::AdminRole`]):
/// ADR 0007 §6 names only assigning and removing the `admin` role, §2 "role
/// changes to" such an account, and the maintainer chose the wider reading
/// ("No, only an admin", research: DECISIONS R49 (D213)). Its extra grants
/// are not guarded so: an admin holds every permission anyway, and only a
/// held one is given.
///
/// The admin's `RECORD_RULES` (`admin/src/auth/access.ts`) mirrors this rule
/// for one role or one permission at a time, which comes to the same: a change
/// passes exactly when each of its differences passes alone. The case table
/// (`tests/fixtures/authz_cases.json`) holds the two together.
///
/// # Errors
///
/// The first refusal, in the order of [`GrantGuard`], the roles before the
/// extra grants.
pub fn check_grant_change(change: GrantChange<'_>) -> Result<(), GrantRefusal> {
    let GrantChange {
        actor,
        own_account,
        stored,
        new,
    } = change;
    let refused = |guard, list| Err(GrantRefusal { guard, list });
    let roles_differ = stored.roles != new.roles;
    if own_account && roles_differ {
        return refused(GrantGuard::OwnAccount, GrantList::Roles);
    }
    if own_account && stored.extra != new.extra {
        return refused(GrantGuard::OwnAccount, GrantList::Extra);
    }
    if roles_differ && (stored.is_admin() || new.is_admin()) && !actor.is_admin() {
        return refused(GrantGuard::AdminRole, GrantList::Roles);
    }
    let held = actor.effective();
    let mut given = new.roles.difference(&stored.roles);
    if given.any(|role| !role.permissions().iter().all(|given| held.contains(given))) {
        return refused(GrantGuard::NotHeld, GrantList::Roles);
    }
    if !new
        .extra
        .difference(&stored.extra)
        .all(|given| held.contains(given))
    {
        return refused(GrantGuard::NotHeld, GrantList::Extra);
    }
    Ok(())
}

/// Why an account may not issue a credential for another one
/// ([`check_credential_issue`]). Each has its own error code (ADR 0007 §6,
/// ADR 0062).
///
/// The variants are declared in the order in which the rule asks them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialGuard {
    /// The account is the issuer's own (ADR 0062 §1).
    OwnAccount,
    /// The account has the `admin` role, and the issuer does not (ADR 0007
    /// §6).
    AdminAccount,
    /// The account holds a permission, through a role or an extra grant, that
    /// the issuer does not hold (ADR 0062 §2).
    MoreRights,
}

/// The record-level rule of issuing a credential, a reset link or a temporary
/// password, for an account: whether an account with `edit users` may issue
/// one for this account (ADR 0006 §5, ADR 0007 §6, ADR 0062).
///
/// - `issuer`: the roles and grants of the account that issues it.
/// - `own_account`: whether the issuer's own account gets it. It may not
///   (ADR 0062 §1): a change of one's own password takes the current one
///   (ADR 0006 §6), which a credential of one's own would get around.
/// - `target`: the roles and grants of the account that gets it, as stored.
///
/// Whoever issues a credential sees it and could sign in with it, so it
/// reaches only an account whose every effective permission, from its roles
/// and its extra grants, the issuer holds too (ADR 0062 §2,
/// [`AccountGrants::holds_every_permission_of`]): the same bound as giving a
/// role or a grant ([`check_grant_change`]). The `admin` role is
/// asked about on its own, before that, because it unlocks what no
/// permission gives (ADR 0007 §2): an account with every permission as extra
/// grants still issues none for an admin.
///
/// The admin's `RECORD_RULES` (`admin/src/auth/access.ts`) mirrors this rule;
/// the case table (`tests/fixtures/authz_cases.json`) holds the two together.
/// The redemption of a reset link and a sign-in with a temporary password
/// ask it again, through [`credential_still_stands`], with the grants of both
/// accounts at that time (ADR 0062 §2, ADR 0070 §2).
///
/// # Errors
///
/// The [`CredentialGuard`] that refuses it, the first in declaration order:
/// the own account, then the `admin` role, then the permissions.
pub fn check_credential_issue(
    issuer: &AccountGrants,
    own_account: bool,
    target: &AccountGrants,
) -> Result<(), CredentialGuard> {
    if own_account {
        Err(CredentialGuard::OwnAccount)
    } else if target.is_admin() && !issuer.is_admin() {
        Err(CredentialGuard::AdminAccount)
    } else if !issuer.holds_every_permission_of(target) {
        Err(CredentialGuard::MoreRights)
    } else {
        Ok(())
    }
}

/// A guard of ADR 0007 §6 on whether an account is active or in the trash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateGuard {
    /// Nobody deactivates or deletes their own account.
    OwnAccount,
    /// Only a holder of the `admin` role deactivates or deletes an account
    /// that holds it, or activates or restores it again.
    AdminAccount,
    /// The last active, live holder of the `admin` role stays active and out
    /// of the trash. The stored accounts decide it, so the caller does
    /// (`models::users::Model::is_last_admin`), after [`check_state_change`]
    /// has passed.
    LastAdmin,
}

/// The guards of ADR 0007 §6 on deactivating an account and on moving it to
/// the trash, and on activating or restoring it again, but for the last
/// admin's ([`StateGuard::LastAdmin`]).
///
/// - `actor`: what the account that makes the change holds.
/// - `own_account`: whether it changes itself.
/// - `target`: what the changed account holds, as stored.
///
/// The activation asks for the same, because the account actions on an admin
/// are an admin's (ADR 0007 §2): otherwise any `edit users` holder could bring
/// back an admin that an admin had shut out. ADR 0007 §6 names only the
/// deactivation and the delete, and the maintainer confirmed the activation
/// too ("No, only an admin", research: DECISIONS R49 (D213)). A restore brings
/// an admin back as the activation does, so it asks for the same. An own
/// account that could be activated or restored has no session to ask with.
///
/// The permanent delete of an account, its anonymisation (ADR 0011 §6), asks
/// the same, as the restore does, under the account's row lock. There the
/// guards are a defence only: its route needs the `admin` role, so
/// [`StateGuard::AdminAccount`] never refuses it, and the session check
/// refuses an account in the trash, so [`StateGuard::OwnAccount`] refuses it
/// only when another admin moves the actor's own account to the trash after
/// the actor's request was let in (ADR 0007 §6, "No self-changes").
///
/// The admin's `RECORD_RULES` (`admin/src/auth/access.ts`) mirrors this rule;
/// the case table (`tests/fixtures/authz_cases.json`) holds the two together.
///
/// # Errors
///
/// The [`StateGuard`] that refuses it, the own account's first.
pub fn check_state_change(
    actor: &AccountGrants,
    own_account: bool,
    target: &AccountGrants,
) -> Result<(), StateGuard> {
    if own_account {
        Err(StateGuard::OwnAccount)
    } else if target.is_admin() && !actor.is_admin() {
        Err(StateGuard::AdminAccount)
    } else {
        Ok(())
    }
}

/// Why an account may not clear a sign-in lock ([`check_unlock`]). Each guard
/// has its own error code (ADR 0007 §6: "Each guard has its own error
/// message").
///
/// The variants are declared in the order in which the rule asks them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnlockGuard {
    /// The lock is the account's own: it is cleared by another account
    /// manager, or runs out (ADR 0071 §1).
    OwnAccount,
    /// The account has the `admin` role, and the account that clears its lock
    /// does not (ADR 0006 §5, ADR 0007 §6).
    AdminAccount,
    /// The account holds a permission, through a role or an extra grant, that
    /// the account that clears its lock does not hold (ADR 0071 §2).
    MoreRights,
}

/// The record-level rule of „Zárolás feloldása”: whether an account with `edit
/// users` may clear the sign-in lock that failed sign-ins put on this
/// account's e-mail address (ADR 0006 §5, ADR 0023 §3, ADR 0071).
///
/// - `actor`: the roles and grants of the account that clears it.
/// - `own_account`: whether the lock is the actor's own. It may not clear it.
/// - `target`: the roles and grants of the locked account, as stored.
///
/// Nobody clears their own lock, an admin included (ADR 0071 §1): the checks
/// of the current password on one's own account page count on the same lock
/// as the sign-in (ADR 0023 §3, ADR 0065), so that whoever reaches an open
/// session learns no more about the password than a sign-in would. ADR 0071
/// §1 extends ADR 0007 §6's "No self-changes" row to the unlock, as ADR 0062
/// §1 extends it to credentials.
///
/// Only the `admin` role clears an admin's lock (ADR 0007 §6): every permission
/// as an extra grant is still not the role (§2). Whether the account is live is
/// the caller's check, which answers `404` first.
///
/// Last, the lock of an account with more rights than the actor stays
/// (ADR 0071 §2): the actor must hold every effective permission of the
/// account, from its roles and its extra grants, with the comparison of the
/// credentials ([`AccountGrants::holds_every_permission_of`], ADR 0062 §2).
/// The lock is part of what protects the account's password, so an account
/// manager lifts it for exactly the accounts for which they may issue a
/// credential: the guards and their order are [`check_credential_issue`]'s,
/// each with a refusal of its own that names the unlock.
///
/// The admin's `RECORD_RULES` (`admin/src/auth/access.ts`) mirrors this rule;
/// the case table (`tests/fixtures/authz_cases.json`) holds the two together.
///
/// # Errors
///
/// The [`UnlockGuard`] that refuses it, the first in declaration order:
/// [`UnlockGuard::OwnAccount`] for the actor's own lock,
/// [`UnlockGuard::AdminAccount`] for an account with the `admin` role when
/// `actor` does not hold it, and [`UnlockGuard::MoreRights`] for an account
/// with a permission that `actor` lacks.
pub fn check_unlock(
    actor: &AccountGrants,
    own_account: bool,
    target: &AccountGrants,
) -> Result<(), UnlockGuard> {
    if own_account {
        Err(UnlockGuard::OwnAccount)
    } else if target.is_admin() && !actor.is_admin() {
        Err(UnlockGuard::AdminAccount)
    } else if !actor.holds_every_permission_of(target) {
        Err(UnlockGuard::MoreRights)
    } else {
        Ok(())
    }
}

/// Why an account may not reset another account's two-factor sign-in
/// ([`check_two_factor_reset`]). Each has its own error code (ADR 0007 §6:
/// "Each guard has its own error message").
///
/// The variants are declared in the order in which the rule asks them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TwoFactorResetGuard {
    /// The two-factor sign-in is the actor's own. It is turned off on the own
    /// account page, with the password and a code (ADR 0006 §6, ADR 0078
    /// §1).
    OwnAccount,
    /// The account has the `admin` role, and the actor does not (ADR 0006 §5,
    /// ADR 0007 §6).
    AdminAccount,
    /// The account holds a permission, through a role or an extra grant, that
    /// the actor does not hold: ADR 0062 §2's comparison, which ADR 0078 §1
    /// applies to a reset.
    MoreRights,
}

/// The record-level rule of „Kétlépcsős azonosítás alaphelyzetbe állítása”:
/// whether an account with `edit users` may reset another account's
/// two-factor sign-in, which clears its secret and its recovery codes (ADR
/// 0006 §6, "Lost device and lost codes").
///
/// - `actor`: the roles and grants of the account that resets it.
/// - `own_account`: whether the two-factor sign-in is the actor's own.
/// - `target`: the roles and grants of the account whose two-factor sign-in
///   is reset, as stored.
///
/// Its three guards, asked in this order (ADR 0078 §1):
///
/// 1. Not one's own. One's own two-factor sign-in is turned off on the own
///    account page, with the current password and a current code or a
///    recovery code (ADR 0006 §6, "Turning it off"), and a reset of one's own
///    would get around both checks, for example at an unlocked computer.
///    Nobody issues a credential for their own account (ADR 0062 §1), for
///    the same reason.
/// 2. An admin's only with the `admin` role (ADR 0006 §5, ADR 0007 §6): every
///    permission as an extra grant is still not the role (ADR 0007 §2).
/// 3. Only for an account none of whose effective permissions, from its roles
///    and its extra grants, the actor lacks: the comparison of ADR 0062 §2,
///    [`AccountGrants::holds_every_permission_of`], as in
///    [`check_credential_issue`] and [`check_unlock`]. A reset shows the
///    actor nothing with which to sign in, but it removes the account's
///    second factor, so that its password, guessed or stolen, signs in alone
///    afterwards: it helps a password guess at least as much as clearing a
///    sign-in lock does, which the maintainer put under the same comparison
///    ("Yes, the same rule as for reset links", research: DECISIONS R53
///    (D235); ADR 0071 §2).
///
/// Whether the account is live, and whether its two-factor sign-in is on,
/// are the caller's checks.
///
/// The admin's `RECORD_RULES` (`admin/src/auth/access.ts`) mirrors this rule;
/// the case table (`tests/fixtures/authz_cases.json`) holds the two together.
///
/// # Errors
///
/// The [`TwoFactorResetGuard`] that refuses it, the first in declaration
/// order: the own account, then the `admin` role, then the permissions.
pub fn check_two_factor_reset(
    actor: &AccountGrants,
    own_account: bool,
    target: &AccountGrants,
) -> Result<(), TwoFactorResetGuard> {
    if own_account {
        Err(TwoFactorResetGuard::OwnAccount)
    } else if target.is_admin() && !actor.is_admin() {
        Err(TwoFactorResetGuard::AdminAccount)
    } else if !actor.holds_every_permission_of(target) {
        Err(TwoFactorResetGuard::MoreRights)
    } else {
        Ok(())
    }
}

/// Whether a credential that an account issued may still be used: whether
/// that account could issue it again now (ADR 0062 §2, as ADR 0070 §2 amends
/// it). The redemption of a reset link asks it, and so does a sign-in with a
/// temporary password, at its password step.
///
/// - `issuer`: the roles and grants that the issuer holds now. The caller has
///   checked that the issuer is live and active.
/// - `own_account`: whether the credential is for the issuer's own account.
/// - `target`: the roles and grants that the account of the credential holds
///   now.
///
/// The issue asked for `edit users` and [`check_credential_issue`]. Both are
/// asked again when the credential is used, because it works for a day (a
/// reset link) or for three (a temporary password): an account that became
/// an admin meanwhile or gained a permission that the issuer lacks, or an
/// issuer who is no longer one, would otherwise turn it into a way around
/// ADR 0007 §6 and ADR 0062 §2.
#[must_use]
pub fn credential_still_stands(
    issuer: &AccountGrants,
    own_account: bool,
    target: &AccountGrants,
) -> bool {
    Requirement::Permission(Permission::EditUsers).is_met_by(issuer)
        && check_credential_issue(issuer, own_account, target).is_ok()
}

/// An account's access map: for each resource, the actions the account may
/// take, in [`AccessAction`] order (ADR 0007 §7).
///
/// A resource on which the account may take no action is left out, so an
/// account with no role and no grant has an empty map.
pub type AccessMap = BTreeMap<&'static str, BTreeSet<AccessAction>>;

/// The access map of an account with `grants` over `table`.
///
/// - `table`: the access rows; [`RESOURCE_ACCESS`] in the application, a
///   probe table in the tests.
/// - `grants`: the account's roles and extra grants, as the route table's
///   guard read them for the request.
///
/// An action is in the map exactly when its [`ActionRule::is_met_by`]
/// holds, so the map agrees with the route table as long as each row asks
/// for what its routes ask for. Rows are read in order; the tests of
/// [`RESOURCE_ACCESS`] rule out a resource or an action listed twice.
#[must_use]
pub fn access_map(table: &[ResourceAccess], grants: &AccountGrants) -> AccessMap {
    let mut map = AccessMap::new();
    for row in table {
        let allowed: BTreeSet<AccessAction> = row
            .rules
            .iter()
            .filter(|rule| rule.is_met_by(grants))
            .map(|rule| rule.action)
            .collect();
        if !allowed.is_empty() {
            map.entry(row.resource).or_default().extend(allowed);
        }
    }
    map
}

/// Whether an account with `grants` may take `action` on `resource` by
/// `table`: one entry of its [`access_map`], asked without building the
/// map.
///
/// - `table`: the access rows; [`RESOURCE_ACCESS`] in the application, a
///   probe table in the tests.
/// - `resource`: the ra-core resource, as the row names it.
/// - `action`: the action.
/// - `grants`: the account's roles and extra grants, as the route table's
///   guard read them for the request.
///
/// A handler asks it when one request writes records of another resource
/// than its route's: the week save checks each canteen day that it writes
/// against the `canteen_days` row (ADR 0007 §4: "the week editor writes
/// several days in one request; each day is checked"). A resource or an
/// action that the table does not list is refused: deny by default
/// (ADR 0007 §5).
#[must_use]
pub fn allows(
    table: &[ResourceAccess],
    resource: &str,
    action: AccessAction,
    grants: &AccountGrants,
) -> bool {
    table
        .iter()
        .filter(|row| row.resource == resource)
        .flat_map(|row| row.rules)
        .any(|rule| rule.action == action && rule.is_met_by(grants))
}

/// The access map that `/auth/me` sends a session of `scope`: the
/// account's [`access_map`] over `table` for a full `admin` session, and an
/// empty map for every other scope.
///
/// - `scope`: the session's scope, as the session check granted it.
/// - `table`: the access rows; [`RESOURCE_ACCESS`] in the application, a
///   probe table in the tests.
/// - `grants`: the account's roles and extra grants, as the route table's
///   guard read them for the request.
///
/// A `password_change` session reaches only the own-account routes of
/// ADR 0006 §4: the route table answers it `401` on every resource route,
/// so a sidebar entry would sign the user out instead of opening a screen.
/// An `mfa` session reaches no admin route at all. Neither is offered
/// anything, whatever the account holds.
#[must_use]
pub fn session_access_map(
    scope: SessionScope,
    table: &[ResourceAccess],
    grants: &AccountGrants,
) -> AccessMap {
    match scope {
        SessionScope::Admin => access_map(table, grants),
        SessionScope::PasswordChange | SessionScope::Mfa => AccessMap::new(),
    }
}

#[cfg(test)]
mod tests {
    use proptest::{prelude::*, sample::subsequence};

    use super::*;

    #[test]
    fn the_permission_names_are_the_sixteen_of_adr_0007() {
        assert_eq!(
            Permission::ALL.map(Permission::name),
            [
                "edit posts",
                "publish posts",
                "edit labels",
                "edit authors",
                "edit events",
                "edit canteens",
                "edit colleagues",
                "edit users",
                "edit pages",
                "edit menu",
                "manage media",
                "view logs",
                "edit notices",
                "edit banners",
                "edit site settings",
                "edit diaktoll",
            ]
        );
        // ALL is in declaration order, so sorted sets follow the ADR's table.
        assert!(Permission::ALL.is_sorted());
        for permission in Permission::ALL {
            assert_eq!(permission.to_string(), permission.name());
        }
    }

    #[test]
    fn the_retired_names_are_not_permissions() {
        // ADR 0007 follow-up points 1 and 2, confirmed by the maintainer
        // (research: DECISIONS R9 (D06)).
        for retired in ["edit newsletter", "manage backups"] {
            assert_eq!(Permission::from_name(retired), None, "{retired}");
        }
    }

    #[test]
    fn from_name_is_exact() {
        for permission in Permission::ALL {
            assert_eq!(Permission::from_name(permission.name()), Some(permission));
        }
        for near_miss in [
            "Edit posts",
            "edit_posts",
            "edit posts ",
            " edit posts",
            "edit  posts",
            "editposts",
            "edit post",
            "",
        ] {
            assert_eq!(Permission::from_name(near_miss), None, "{near_miss:?}");
        }
    }

    #[test]
    fn the_roles_keep_backend1_s_ids_and_names() {
        assert_eq!(
            Role::ALL.map(|role| (role.id(), role.name())),
            [
                (1, "writer"),
                (2, "secretary"),
                (3, "supervisor"),
                (4, "admin")
            ]
        );
        assert!(Role::ALL.is_sorted());
        for role in Role::ALL {
            assert_eq!(Role::from_id(role.id()), Some(role));
            assert_eq!(Role::from_name(role.name()), Some(role));
            assert_eq!(role.to_string(), role.name());
        }
        for id in [0, 5, -1, i64::MIN, i64::MAX] {
            assert_eq!(Role::from_id(id), None, "{id}");
        }
        for name in ["Admin", "admin ", "administrator", ""] {
            assert_eq!(Role::from_name(name), None, "{name:?}");
        }
    }

    /// ADR 0007 §2's table, transcribed row by row: for each permission, the
    /// roles with a ✓ (writer, secretary, supervisor, admin).
    const MATRIX: [(Permission, [bool; 4]); 16] = [
        (Permission::EditPosts, [true, false, true, true]),
        (Permission::PublishPosts, [false, false, true, true]),
        (Permission::EditLabels, [true, false, true, true]),
        (Permission::EditAuthors, [true, false, true, true]),
        (Permission::EditEvents, [false, true, false, true]),
        (Permission::EditCanteens, [false, true, false, true]),
        (Permission::EditColleagues, [false, true, false, true]),
        (Permission::EditUsers, [false, false, false, true]),
        (Permission::EditPages, [false, false, false, true]),
        (Permission::EditMenu, [false, false, false, true]),
        (Permission::ManageMedia, [true, false, true, true]),
        (Permission::ViewLogs, [false, false, false, true]),
        (Permission::EditNotices, [false, false, false, true]),
        (Permission::EditBanners, [false, false, false, true]),
        (Permission::EditSiteSettings, [false, false, false, true]),
        (Permission::EditDiaktoll, [false, false, false, true]),
    ];

    #[test]
    fn the_mapping_is_the_role_matrix_of_adr_0007() {
        assert_eq!(MATRIX.map(|(permission, _)| permission), Permission::ALL);
        for (permission, granted) in MATRIX {
            for (role, expected) in Role::ALL.into_iter().zip(granted) {
                assert_eq!(
                    role.permissions().contains(&permission),
                    expected,
                    "{role} / {permission}"
                );
            }
        }
    }

    #[test]
    fn the_granting_roles_are_the_ticked_columns_of_the_role_matrix() {
        for (permission, granted) in MATRIX {
            let expected: Vec<Role> = Role::ALL
                .into_iter()
                .zip(granted)
                .filter_map(|(role, granted)| granted.then_some(role))
                .collect();
            assert_eq!(permission.granting_roles(), expected, "{permission}");
            assert!(expected.contains(&Role::Admin), "{permission}");
        }
    }

    #[test]
    fn the_mapping_lists_each_role_once_in_order_without_repeats() {
        assert_eq!(ROLE_PERMISSIONS.map(|(role, _)| role), Role::ALL);
        for (index, role) in Role::ALL.into_iter().enumerate() {
            assert_eq!(role.index(), index, "{role}");
            assert_eq!(role.permissions(), ROLE_PERMISSIONS[index].1, "{role}");
            // Strictly increasing: in ADR order, and no permission twice.
            assert!(
                role.permissions().windows(2).all(|pair| pair[0] < pair[1]),
                "{role}"
            );
        }
    }

    #[test]
    fn no_role_and_no_grant_hold_no_permission() {
        assert_eq!(effective_permissions([], []), BTreeSet::new());
        let nothing = AccountGrants::default();
        assert_eq!(nothing.effective(), BTreeSet::new());
        assert!(!nothing.is_admin());
    }

    #[test]
    fn the_effective_set_is_the_union_of_roles_and_grants() {
        assert_eq!(
            effective_permissions([Role::Secretary], [Permission::ManageMedia]),
            BTreeSet::from([
                Permission::EditEvents,
                Permission::EditCanteens,
                Permission::EditColleagues,
                Permission::ManageMedia,
            ])
        );
        // backend1's two-role accounts keep both roles (ADR 0007 §9).
        assert_eq!(
            effective_permissions([Role::Writer, Role::Secretary], []),
            BTreeSet::from([
                Permission::EditPosts,
                Permission::EditLabels,
                Permission::EditAuthors,
                Permission::EditEvents,
                Permission::EditCanteens,
                Permission::EditColleagues,
                Permission::ManageMedia,
            ])
        );
        // A grant that a role already gives adds nothing.
        assert_eq!(
            effective_permissions([Role::Writer], [Permission::EditPosts]),
            effective_permissions([Role::Writer], [])
        );
        assert_eq!(
            effective_permissions([Role::Admin], []),
            BTreeSet::from(Permission::ALL)
        );
    }

    #[test]
    fn only_the_admin_role_makes_an_admin() {
        assert!(is_admin([Role::Admin]));
        assert!(is_admin([Role::Writer, Role::Admin]));
        for role in [Role::Writer, Role::Secretary, Role::Supervisor] {
            assert!(!is_admin([role]), "{role}");
        }
        assert!(!is_admin([]));
        // Every permission as an extra grant is still no admin (ADR 0007 §2).
        let granted_everything = AccountGrants {
            roles: BTreeSet::new(),
            extra: BTreeSet::from(Permission::ALL),
        };
        assert_eq!(
            granted_everything.effective(),
            BTreeSet::from(Permission::ALL)
        );
        assert!(!granted_everything.is_admin());
    }

    #[test]
    fn stored_values_are_read_as_sets() {
        assert_eq!(
            AccountGrants::from_stored([4, 1, 4], ["edit events", "view logs", "edit events"]),
            Ok(AccountGrants {
                roles: BTreeSet::from([Role::Writer, Role::Admin]),
                extra: BTreeSet::from([Permission::EditEvents, Permission::ViewLogs]),
            })
        );
        assert_eq!(
            AccountGrants::from_stored([], []),
            Ok(AccountGrants::default())
        );
    }

    #[test]
    fn an_unknown_stored_value_is_refused_with_what_to_fix() {
        assert_eq!(
            AccountGrants::from_stored([1, 5], ["edit posts"]),
            Err(StoredGrantError::UnknownRoleId(5))
        );
        assert_eq!(
            AccountGrants::from_stored([1], ["edit posts", "edit newsletter"]),
            Err(StoredGrantError::UnknownPermission(
                "edit newsletter".to_owned()
            ))
        );
        // Roles are read first.
        assert_eq!(
            AccountGrants::from_stored([0], ["manage backups"]),
            Err(StoredGrantError::UnknownRoleId(0))
        );
        let role = StoredGrantError::UnknownRoleId(5).to_string();
        assert!(role.contains("role id 5"), "{role}");
        assert!(role.contains("roles table and the Role enum"), "{role}");
        let permission = StoredGrantError::UnknownPermission("x y".to_owned()).to_string();
        assert!(permission.contains("permission \"x y\""), "{permission}");
        assert!(
            permission.contains("user_permissions_permission_known"),
            "{permission}"
        );
    }

    /// The grants of an account with `roles` and the extra grants `extra`.
    fn account(roles: &[Role], extra: &[Permission]) -> AccountGrants {
        AccountGrants {
            roles: roles.iter().copied().collect(),
            extra: extra.iter().copied().collect(),
        }
    }

    /// What [`check_grant_change`] says about a change of another account.
    fn change_of_another(
        actor: &AccountGrants,
        stored: &AccountGrants,
        new: &AccountGrants,
    ) -> Result<(), GrantRefusal> {
        check_grant_change(GrantChange {
            actor,
            own_account: false,
            stored,
            new,
        })
    }

    /// The refusal of `list` by `guard`.
    const fn refused(guard: GrantGuard, list: GrantList) -> Result<(), GrantRefusal> {
        Err(GrantRefusal { guard, list })
    }

    #[test]
    fn nobody_changes_their_own_roles_or_grants() {
        let stored = account(&[Role::Admin], &[Permission::ViewLogs]);
        let own = |new: &AccountGrants| {
            check_grant_change(GrantChange {
                actor: &stored,
                own_account: true,
                stored: &stored,
                new,
            })
        };
        assert_eq!(own(&stored), Ok(()));
        // Neither given nor taken away, the admin role's holder included.
        let (roles, extra) = (
            refused(GrantGuard::OwnAccount, GrantList::Roles),
            refused(GrantGuard::OwnAccount, GrantList::Extra),
        );
        let logs = &[Permission::ViewLogs];
        assert_eq!(own(&account(&[], logs)), roles);
        assert_eq!(own(&account(&[Role::Admin, Role::Writer], logs)), roles);
        assert_eq!(own(&account(&[Role::Writer], &[])), roles);
        assert_eq!(own(&account(&[Role::Admin], &[])), extra);
        assert_eq!(
            own(&account(
                &[Role::Admin],
                &[Permission::ViewLogs, Permission::EditMenu]
            )),
            extra
        );
    }

    #[test]
    fn only_an_admin_gives_or_takes_the_admin_role() {
        let nothing = AccountGrants::default();
        let admin = account(&[Role::Admin], &[]);
        let writing_admin = account(&[Role::Admin, Role::Writer], &[]);
        // Every permission as an extra grant is still not the role.
        let everything = account(&[], &Permission::ALL);
        for (stored, new) in [
            (&nothing, &admin),
            (&admin, &nothing),
            (&admin, &writing_admin),
            (&writing_admin, &admin),
        ] {
            assert_eq!(change_of_another(&admin, stored, new), Ok(()));
            assert_eq!(
                change_of_another(&everything, stored, new),
                refused(GrantGuard::AdminRole, GrantList::Roles),
                "{stored:?} {new:?}"
            );
        }
        // ADR 0007 §2 and §6 keep an admin's roles, not its extra grants.
        let with_logs = account(&[Role::Admin], &[Permission::ViewLogs]);
        assert_eq!(change_of_another(&everything, &admin, &with_logs), Ok(()));
        assert_eq!(change_of_another(&everything, &with_logs, &admin), Ok(()));
    }

    #[test]
    fn each_role_is_given_only_by_who_holds_all_of_it() {
        // Every actor with one role or with one role's permissions as extra
        // grants, against every role but `admin`, which the test above has.
        let not_held = refused(GrantGuard::NotHeld, GrantList::Roles);
        for actor_role in Role::ALL {
            for role in [Role::Writer, Role::Secretary, Role::Supervisor] {
                let expected = if actor_role == Role::Admin
                    || actor_role == role
                    || (actor_role == Role::Supervisor && role == Role::Writer)
                {
                    Ok(())
                } else {
                    not_held
                };
                let given = account(&[role], &[]);
                for actor in [
                    account(&[actor_role], &[]),
                    account(&[], actor_role.permissions()),
                ] {
                    assert_eq!(
                        change_of_another(&actor, &AccountGrants::default(), &given),
                        expected,
                        "{actor:?} {role}"
                    );
                }
            }
        }
    }

    #[test]
    fn an_extra_grant_is_given_only_by_who_holds_it_and_taken_by_every_editor() {
        let editor = account(&[Role::Writer], &[Permission::EditUsers]);
        let nothing = AccountGrants::default();
        for permission in Permission::ALL {
            let given = account(&[], &[permission]);
            let expected = if editor.effective().contains(&permission) {
                Ok(())
            } else {
                refused(GrantGuard::NotHeld, GrantList::Extra)
            };
            assert_eq!(
                change_of_another(&editor, &nothing, &given),
                expected,
                "{permission}"
            );
            assert_eq!(change_of_another(&editor, &given, &nothing), Ok(()));
        }
        // A role that the actor does not hold may be taken away too, and is
        // named first when both lists are refused.
        let secretary = account(&[Role::Secretary], &[]);
        assert_eq!(change_of_another(&editor, &secretary, &nothing), Ok(()));
        assert_eq!(
            change_of_another(
                &editor,
                &nothing,
                &account(&[Role::Secretary], &[Permission::ViewLogs])
            ),
            refused(GrantGuard::NotHeld, GrantList::Roles)
        );
    }

    #[test]
    fn only_a_change_that_takes_the_admin_role_asks_about_the_last_admin() {
        let admin = account(&[Role::Admin, Role::Writer], &[]);
        let writer = account(&[Role::Writer], &Permission::ALL);
        for (stored, new, removes) in [
            (&admin, &writer, true),
            (&admin, &admin, false),
            (&writer, &admin, false),
            (&writer, &writer, false),
        ] {
            let change = GrantChange {
                actor: &admin,
                own_account: false,
                stored,
                new,
            };
            assert_eq!(change.removes_admin_role(), removes, "{stored:?} {new:?}");
        }
    }

    #[test]
    fn an_account_s_state_is_changed_by_others_and_an_admin_s_by_admins() {
        let admin = account(&[Role::Admin], &[]);
        let editor = account(&[Role::Writer], &[Permission::EditUsers]);
        // Every permission as an extra grant is still not the role.
        let everything = account(&[], &Permission::ALL);
        for (actor, target, expected) in [
            (&admin, &admin, Ok(())),
            (&admin, &editor, Ok(())),
            (&editor, &editor, Ok(())),
            (&editor, &everything, Ok(())),
            (&editor, &admin, Err(StateGuard::AdminAccount)),
            (&everything, &admin, Err(StateGuard::AdminAccount)),
        ] {
            assert_eq!(
                check_state_change(actor, false, target),
                expected,
                "{actor:?} {target:?}"
            );
            assert_eq!(
                check_state_change(actor, true, target),
                Err(StateGuard::OwnAccount)
            );
        }
    }

    #[test]
    fn an_admin_s_lock_is_cleared_by_admins_and_any_other_by_whoever_holds_its_rights() {
        let admin = account(&[Role::Admin], &[]);
        let editor = account(&[Role::Writer], &[Permission::EditUsers]);
        // Every permission as an extra grant is still not the role.
        let everything = account(&[], &Permission::ALL);
        let nothing = account(&[], &[]);
        for (actor, target, expected) in [
            (&admin, &admin, Ok(())),
            (&admin, &editor, Ok(())),
            (&admin, &everything, Ok(())),
            (&admin, &nothing, Ok(())),
            (&editor, &editor, Ok(())),
            (&editor, &nothing, Ok(())),
            (&everything, &everything, Ok(())),
            (&everything, &editor, Ok(())),
            (&editor, &everything, Err(UnlockGuard::MoreRights)),
            (&nothing, &editor, Err(UnlockGuard::MoreRights)),
            // The role's guard answers first, also for an actor who lacks
            // the admin's permissions too.
            (&editor, &admin, Err(UnlockGuard::AdminAccount)),
            (&everything, &admin, Err(UnlockGuard::AdminAccount)),
            (&nothing, &admin, Err(UnlockGuard::AdminAccount)),
        ] {
            assert_eq!(
                check_unlock(actor, false, target),
                expected,
                "{actor:?} {target:?}"
            );
        }
    }

    #[test]
    fn a_lock_needs_every_permission_of_the_account_from_wherever_it_comes() {
        let manager = |extra: &[Permission]| {
            let mut extra = extra.to_vec();
            extra.push(Permission::EditUsers);
            account(&[], &extra)
        };
        let writer = account(&[Role::Writer], &[]);
        let unlock =
            |actor: &AccountGrants, target: &AccountGrants| check_unlock(actor, false, target);
        // A role of the account is covered by the actor's role or grants.
        assert_eq!(
            unlock(&manager(Role::Writer.permissions()), &writer),
            Ok(())
        );
        let supervisor = account(
            &[Role::Supervisor, Role::Secretary],
            &[Permission::EditUsers],
        );
        assert_eq!(unlock(&supervisor, &writer), Ok(()));
        // One permission of the role that the actor lacks is enough to refuse.
        let without_media = manager(&[
            Permission::EditPosts,
            Permission::EditLabels,
            Permission::EditAuthors,
        ]);
        assert_eq!(
            unlock(&without_media, &writer),
            Err(UnlockGuard::MoreRights)
        );
        // An extra grant of the account counts like a role's permission.
        let logs = account(&[], &[Permission::ViewLogs]);
        assert_eq!(unlock(&manager(&[]), &logs), Err(UnlockGuard::MoreRights));
        assert_eq!(unlock(&manager(&[Permission::ViewLogs]), &logs), Ok(()));
        // As much as the actor, or less: `edit users` of the account is a
        // permission like the others.
        assert_eq!(unlock(&manager(&[]), &manager(&[])), Ok(()));
        assert_eq!(unlock(&manager(&[]), &account(&[], &[])), Ok(()));
    }

    #[test]
    fn the_unlock_guards_are_asked_in_their_order() {
        let admin = account(&[Role::Admin], &[]);
        let manager = account(&[], &[Permission::EditUsers]);
        // One's own lock first, whatever the grants say; then the role,
        // before the permissions that the admin also has more of.
        assert_eq!(
            check_unlock(&manager, true, &admin),
            Err(UnlockGuard::OwnAccount)
        );
        assert_eq!(
            check_unlock(&manager, false, &admin),
            Err(UnlockGuard::AdminAccount)
        );
        let writer = account(&[Role::Writer], &[]);
        assert_eq!(
            check_unlock(&manager, true, &writer),
            Err(UnlockGuard::OwnAccount)
        );
        assert_eq!(
            check_unlock(&manager, false, &writer),
            Err(UnlockGuard::MoreRights)
        );
    }

    #[test]
    fn holding_every_permission_of_an_account_reads_roles_and_grants_alike() {
        let writer = account(&[Role::Writer], &[]);
        let as_grants = account(&[], Role::Writer.permissions());
        let nothing = account(&[], &[]);
        let admin = account(&[Role::Admin], &[]);
        let everything = account(&[], &Permission::ALL);
        for (holder, other, expected) in [
            // A role and its permissions as extra grants are the same rights.
            (&writer, &as_grants, true),
            (&as_grants, &writer, true),
            // Everybody holds what an account with nothing has.
            (&nothing, &nothing, true),
            (&writer, &nothing, true),
            (&nothing, &writer, false),
            // The admin role is no permission: every permission as an extra
            // grant holds an admin's permissions, and the rules ask about the
            // role on their own.
            (&everything, &admin, true),
            (&admin, &everything, true),
            (&writer, &everything, false),
        ] {
            assert_eq!(
                holder.holds_every_permission_of(other),
                expected,
                "{holder:?} {other:?}"
            );
        }
    }

    #[test]
    fn nobody_clears_their_own_lock_and_that_refusal_comes_first() {
        let admin = account(&[Role::Admin], &[]);
        let editor = account(&[Role::Writer], &[Permission::EditUsers]);
        let everything = account(&[], &Permission::ALL);
        // An admin's own lock too, and before the admin guard would answer.
        for (actor, target) in [
            (&admin, &admin),
            (&editor, &editor),
            (&everything, &everything),
            (&editor, &admin),
        ] {
            assert_eq!(
                check_unlock(actor, true, target),
                Err(UnlockGuard::OwnAccount),
                "{actor:?} {target:?}"
            );
        }
    }

    proptest! {
        /// ADR 0007 §6 and ADR 0071 read from their words, in their order:
        /// one's own lock never, an admin's only with the role, and any other
        /// account's only when none of its permissions, from its roles and
        /// its extra grants, is one that the actor lacks (the route has asked
        /// for `edit users`).
        #[test]
        fn a_lock_is_refused_by_the_first_guard_whose_words_hold(
            (actor_roles, actor_extra) in (roles(), grants()),
            own_account in any::<bool>(),
            (target_roles, target_extra) in (roles(), grants()),
        ) {
            let actor = account(&actor_roles, &actor_extra);
            let target = account(&target_roles, &target_extra);
            let held = actor.effective();
            let lacks_one = target.effective().iter().any(|permission| !held.contains(permission));
            let expected = if own_account {
                Err(UnlockGuard::OwnAccount)
            } else if target_roles.contains(&Role::Admin)
                && !actor_roles.contains(&Role::Admin)
            {
                Err(UnlockGuard::AdminAccount)
            } else if lacks_one {
                Err(UnlockGuard::MoreRights)
            } else {
                Ok(())
            };
            prop_assert_eq!(check_unlock(&actor, own_account, &target), expected);
            // One's own lock stays whatever anybody holds.
            prop_assert_eq!(
                check_unlock(&actor, true, &target),
                Err(UnlockGuard::OwnAccount)
            );
            // Every permission as an extra grant never stands in for the role,
            // and the role clears every other account's lock.
            let granted = account(&[], &Permission::ALL);
            prop_assert_eq!(
                check_unlock(&granted, false, &target).is_ok(),
                !target_roles.contains(&Role::Admin)
            );
            let admin = account(&[Role::Admin], &actor_extra);
            prop_assert_eq!(check_unlock(&admin, false, &target), Ok(()));
        }

        /// ADR 0071 §2: a lock is cleared for exactly the accounts for which
        /// a credential may be issued, and each refusal answers for the same
        /// guard, so the two rules cannot drift apart.
        #[test]
        fn a_lock_is_cleared_exactly_where_a_credential_may_be_issued(
            (actor_roles, actor_extra) in (roles(), grants()),
            own_account in any::<bool>(),
            (target_roles, target_extra) in (roles(), grants()),
        ) {
            let actor = account(&actor_roles, &actor_extra);
            let target = account(&target_roles, &target_extra);
            let credential = check_credential_issue(&actor, own_account, &target);
            let expected = credential.map_err(|guard| match guard {
                CredentialGuard::OwnAccount => UnlockGuard::OwnAccount,
                CredentialGuard::AdminAccount => UnlockGuard::AdminAccount,
                CredentialGuard::MoreRights => UnlockGuard::MoreRights,
            });
            prop_assert_eq!(check_unlock(&actor, own_account, &target), expected);
        }

        /// A role or a grant more for the actor never refuses an unlock that
        /// was allowed; one more for the account never allows one that was
        /// refused.
        #[test]
        fn more_for_the_actor_never_refuses_and_more_for_the_account_never_allows_an_unlock(
            (actor_roles, actor_extra) in (roles(), grants()),
            (target_roles, target_extra) in (roles(), grants()),
            added_role in role(),
            added_permission in permission(),
        ) {
            let actor = account(&actor_roles, &actor_extra);
            let target = account(&target_roles, &target_extra);
            let allowed = check_unlock(&actor, false, &target).is_ok();
            for (role, permission) in [(Some(added_role), None), (None, Some(added_permission))] {
                let more = with(&actor, role, permission);
                if allowed {
                    prop_assert!(check_unlock(&more, false, &target).is_ok(), "{more:?}");
                }
                let more = with(&target, role, permission);
                if !allowed {
                    prop_assert!(check_unlock(&actor, false, &more).is_err(), "{more:?}");
                }
            }
        }

        /// The comparison is the subset of the effective permissions,
        /// whatever gives them, and every account holds its own and those of
        /// any account with fewer roles and grants.
        #[test]
        fn holding_every_permission_is_the_subset_of_the_effective_permissions(
            (roles, extra) in (roles(), grants()),
            (other_roles, other_extra) in (roles(), grants()),
        ) {
            let holder = account(&roles, &extra);
            let other = account(&other_roles, &other_extra);
            prop_assert_eq!(
                holder.holds_every_permission_of(&other),
                other.effective().is_subset(&holder.effective())
            );
            prop_assert!(holder.holds_every_permission_of(&holder));
            let both = AccountGrants {
                roles: &holder.roles | &other.roles,
                extra: &holder.extra | &other.extra,
            };
            prop_assert!(both.holds_every_permission_of(&holder));
            prop_assert!(both.holds_every_permission_of(&other));
            // A role's permissions held as extra grants count like the role.
            let as_grants = account(&[], &Vec::from_iter(holder.effective()));
            prop_assert!(as_grants.holds_every_permission_of(&holder));
            prop_assert!(holder.holds_every_permission_of(&as_grants));
        }
    }

    proptest! {
        /// The admin asks about one role or permission at a time
        /// (`RECORD_RULES`), and the server about the whole change.
        #[test]
        fn a_change_passes_exactly_when_each_of_its_differences_does(
            (actor_roles, actor_extra) in (roles(), grants()),
            (stored_roles, stored_extra) in (roles(), grants()),
            (new_roles, new_extra) in (roles(), grants()),
            own_account in any::<bool>(),
        ) {
            let actor = account(&actor_roles, &actor_extra);
            let stored = account(&stored_roles, &stored_extra);
            let new = account(&new_roles, &new_extra);
            let check = |new: &AccountGrants| {
                check_grant_change(GrantChange {
                    actor: &actor,
                    own_account,
                    stored: &stored,
                    new,
                })
            };
            let roles = stored.roles.symmetric_difference(&new.roles).map(|role| AccountGrants {
                roles: &stored.roles ^ &BTreeSet::from([*role]),
                ..stored.clone()
            });
            let extra = stored.extra.symmetric_difference(&new.extra).map(|grant| AccountGrants {
                extra: &stored.extra ^ &BTreeSet::from([*grant]),
                ..stored.clone()
            });
            let alone = roles.chain(extra).all(|one| check(&one).is_ok());
            prop_assert_eq!(check(&new).is_ok(), alone);
        }

        /// ADR 0007 §6: no sequence of saves by an editor without the `admin`
        /// role gives anybody more than the editor holds.
        #[test]
        fn a_non_admin_gives_no_permission_beyond_their_own(
            (actor_roles, actor_extra) in (roles(), grants()),
            (stored_roles, stored_extra) in (roles(), grants()),
            (new_roles, new_extra) in (roles(), grants()),
        ) {
            let actor = account(&actor_roles, &actor_extra);
            let stored = account(&stored_roles, &stored_extra);
            let new = account(&new_roles, &new_extra);
            if change_of_another(&actor, &stored, &new).is_ok() {
                let allowed = &actor.effective() | &stored.effective();
                prop_assert!(new.effective().is_subset(&allowed));
                prop_assert!(actor.is_admin() || new.is_admin() == stored.is_admin());
            }
            // And what stays as it is may always be saved.
            prop_assert_eq!(change_of_another(&actor, &stored, &stored), Ok(()));
        }
    }

    #[test]
    fn only_public_lets_a_request_in_without_a_session() {
        assert!(!Requirement::Public.needs_session());
        for requirement in [
            Requirement::AnyActiveUser,
            Requirement::AdminRole,
            Requirement::Permission(Permission::EditPosts),
            Requirement::AnyPermission(&[Permission::EditLabels, Permission::EditPosts]),
            Requirement::AnyPermission(&[]),
            Requirement::AllPermissions(&[Permission::EditPosts, Permission::ManageMedia]),
            Requirement::AllPermissions(&[]),
        ] {
            assert!(requirement.needs_session(), "{requirement}");
        }
    }

    #[test]
    fn any_permission_is_met_by_one_of_its_permissions_from_a_role_or_a_grant() {
        // ADR 0007 §4: labels are read with `edit labels`, or with
        // `edit posts` for the post form's picker.
        const PICKER: Requirement =
            Requirement::AnyPermission(&[Permission::EditLabels, Permission::EditPosts]);
        // Every permission, in a static, so that each one-element slice of
        // it below is `'static`.
        static EVERY: [Permission; 16] = Permission::ALL;
        for (grants, expected) in [
            (account(&[Role::Writer], &[]), true),
            (account(&[Role::Supervisor], &[]), true),
            (account(&[Role::Admin], &[]), true),
            (account(&[], &[Permission::EditPosts]), true),
            (account(&[], &[Permission::EditLabels]), true),
            (account(&[Role::Secretary], &[]), false),
            (
                account(&[Role::Secretary], &[Permission::EditAuthors]),
                false,
            ),
            (AccountGrants::default(), false),
        ] {
            assert_eq!(PICKER.is_met_by(&grants), expected, "{grants:?}");
        }
        // An empty list lets nobody in, not even the admin role with every
        // grant: deny by default.
        let everything = account(&[Role::Admin], &Permission::ALL);
        assert!(!Requirement::AnyPermission(&[]).is_met_by(&everything));
        // One permission in the list reads like `Permission`.
        for single in &EVERY {
            let one = std::slice::from_ref(single);
            let permission = *single;
            for grants in [account(&[Role::Writer], &[]), account(&[], &[permission])] {
                assert_eq!(
                    Requirement::AnyPermission(one).is_met_by(&grants),
                    Requirement::Permission(permission).is_met_by(&grants),
                    "{permission}"
                );
            }
        }
    }

    #[test]
    fn all_permissions_need_every_one_of_them_from_roles_and_grants_together() {
        // editor.md §10.1: an image for a post's body needs `edit posts` and
        // `manage media`.
        const UPLOAD: Requirement =
            Requirement::AllPermissions(&[Permission::EditPosts, Permission::ManageMedia]);
        for (grants, expected) in [
            (account(&[Role::Writer], &[]), true),
            (account(&[Role::Supervisor], &[]), true),
            (account(&[Role::Admin], &[]), true),
            (
                account(&[], &[Permission::EditPosts, Permission::ManageMedia]),
                true,
            ),
            (account(&[], &[Permission::EditPosts]), false),
            (account(&[], &[Permission::ManageMedia]), false),
            // One of the two from the role is not enough, and neither is the
            // role's lack made up by another permission.
            (
                account(&[Role::Secretary], &[Permission::ManageMedia]),
                false,
            ),
            (
                account(
                    &[Role::Secretary],
                    &[Permission::ManageMedia, Permission::EditPosts],
                ),
                true,
            ),
            (AccountGrants::default(), false),
        ] {
            assert_eq!(UPLOAD.is_met_by(&grants), expected, "{grants:?}");
        }
        // A route that forgot its permissions is closed, though "all of
        // none" would let everybody in.
        let everything = account(&[Role::Admin], &Permission::ALL);
        assert!(!Requirement::AllPermissions(&[]).is_met_by(&everything));
    }

    #[test]
    fn the_labels_row_offers_purge_to_the_admin_role_and_the_rest_to_edit_labels_only() {
        // ADR 0007 §4: `edit labels` lists, shows, creates, edits, deletes
        // and restores labels and reads their history; only the admin role
        // deletes one for good, so no set of grants does.
        // `edit posts` reads them for the post form's picker, which is no
        // screen, so the access map offers it none of the labels' actions
        // (the read routes still let it in, the write routes do not).
        let labels = |grants: &AccountGrants| -> Vec<&'static str> {
            access_map(RESOURCE_ACCESS, grants)
                .get("labels")
                .map(|actions| actions.iter().map(|action| action.name()).collect())
                .unwrap_or_default()
        };
        let editor = [
            "list", "show", "create", "edit", "delete", "restore", "history",
        ];
        for grants in [
            account(&[Role::Writer], &[]),
            account(&[Role::Supervisor], &[]),
            account(&[], &[Permission::EditLabels]),
            account(&[], &Permission::ALL),
        ] {
            assert_eq!(labels(&grants), editor, "{grants:?}");
        }
        assert_eq!(
            labels(&account(&[Role::Admin], &[])),
            [
                "list", "show", "create", "edit", "delete", "restore", "purge", "history",
            ]
        );
        for grants in [
            account(&[], &[Permission::EditPosts]),
            account(&[Role::Secretary], &[]),
            AccountGrants::default(),
        ] {
            assert!(labels(&grants).is_empty(), "{grants:?}");
        }
    }

    #[test]
    fn the_posts_row_offers_the_screens_to_edit_posts_and_publish_with_publish_posts_too() {
        // ADR 0007 §4: `publish posts` alone opens no post screen. The trash's
        // delete and restore come with `edit posts`, and the writer lock on a
        // published post is a record rule (`may_edit_post`); the permanent
        // delete is the `admin` role's (ADR 0007 §2).
        let writer = [
            "list", "show", "create", "edit", "delete", "restore", "history",
        ]
        .as_slice();
        let publisher = [
            "list", "show", "create", "edit", "delete", "publish", "restore", "history",
        ]
        .as_slice();
        let admin = [
            "list", "show", "create", "edit", "delete", "publish", "restore", "purge", "history",
        ]
        .as_slice();
        let both = [Permission::EditPosts, Permission::PublishPosts];
        for (grants, expected) in [
            (account(&[Role::Writer], &[]), writer),
            (account(&[], &[Permission::EditPosts]), writer),
            (
                account(&[Role::Writer], &[Permission::PublishPosts]),
                publisher,
            ),
            (account(&[Role::Supervisor], &[]), publisher),
            (account(&[Role::Admin], &[]), admin),
            (account(&[], &both), publisher),
            (account(&[], &Permission::ALL), publisher),
            (
                account(&[], &[Permission::PublishPosts, Permission::EditAuthors]),
                &[],
            ),
            (account(&[Role::Secretary], &[]), &[]),
            (AccountGrants::default(), &[]),
        ] {
            let offered: Vec<&str> = access_map(RESOURCE_ACCESS, &grants)
                .get("posts")
                .into_iter()
                .flatten()
                .map(|action| action.name())
                .collect();
            assert_eq!(offered, expected, "{grants:?}");
        }
    }

    #[test]
    fn a_published_post_is_edited_with_publish_posts_only() {
        let writer = account(&[Role::Writer], &[]);
        assert!(may_edit_post(false, &writer));
        assert!(!may_edit_post(true, &writer));
        for publisher in [
            account(&[Role::Supervisor], &[]),
            account(&[Role::Admin], &[]),
            account(&[Role::Writer], &[Permission::PublishPosts]),
        ] {
            assert!(may_edit_post(false, &publisher), "{publisher:?}");
            assert!(may_edit_post(true, &publisher), "{publisher:?}");
        }
    }

    #[test]
    fn a_credential_is_issued_for_others_and_for_admins_by_admins() {
        let admin = account(&[Role::Admin], &[]);
        // Every permission at once is still not the role.
        let all_permissions = account(&[], &Permission::ALL);
        let editor = account(&[Role::Writer], &[Permission::EditUsers]);
        for (issuer, target, expected) in [
            (&admin, &admin, Ok(())),
            (&admin, &editor, Ok(())),
            (&admin, &all_permissions, Ok(())),
            (&editor, &editor, Ok(())),
            (&all_permissions, &editor, Ok(())),
            (&editor, &all_permissions, Err(CredentialGuard::MoreRights)),
            // The role's guard answers first, also for an issuer who lacks
            // the admin's permissions too.
            (&editor, &admin, Err(CredentialGuard::AdminAccount)),
            (&all_permissions, &admin, Err(CredentialGuard::AdminAccount)),
        ] {
            assert_eq!(
                check_credential_issue(issuer, false, target),
                expected,
                "{issuer:?} for {target:?}"
            );
            assert_eq!(
                check_credential_issue(issuer, true, target),
                Err(CredentialGuard::OwnAccount)
            );
        }
    }

    #[test]
    fn a_credential_needs_every_permission_of_the_account_from_wherever_it_comes() {
        let manager = |extra: &[Permission]| {
            let mut extra = extra.to_vec();
            extra.push(Permission::EditUsers);
            account(&[], &extra)
        };
        let writer = account(&[Role::Writer], &[]);
        let issue = |issuer: &AccountGrants, target: &AccountGrants| {
            check_credential_issue(issuer, false, target)
        };
        // A role of the account is covered by the issuer's role or grants.
        assert_eq!(issue(&manager(Role::Writer.permissions()), &writer), Ok(()));
        let supervisor = account(
            &[Role::Supervisor, Role::Secretary],
            &[Permission::EditUsers],
        );
        assert_eq!(issue(&supervisor, &writer), Ok(()));
        // One permission of the role that the issuer lacks is enough to refuse.
        let without_media = manager(&[
            Permission::EditPosts,
            Permission::EditLabels,
            Permission::EditAuthors,
        ]);
        assert_eq!(
            issue(&without_media, &writer),
            Err(CredentialGuard::MoreRights)
        );
        // An extra grant of the account counts like a role's permission.
        let logs = account(&[], &[Permission::ViewLogs]);
        assert_eq!(
            issue(&manager(&[]), &logs),
            Err(CredentialGuard::MoreRights)
        );
        assert_eq!(issue(&manager(&[Permission::ViewLogs]), &logs), Ok(()));
        // `edit users` of the account is a permission like the others.
        assert_eq!(issue(&manager(&[]), &manager(&[])), Ok(()));
        // An account with nothing gets one from every account manager.
        assert_eq!(issue(&manager(&[]), &account(&[], &[])), Ok(()));
    }

    #[test]
    fn the_credential_guards_are_asked_in_their_order() {
        let admin = account(&[Role::Admin], &[]);
        let manager = account(&[], &[Permission::EditUsers]);
        // The own account first, whatever the grants say: its message tells
        // what to do instead.
        assert_eq!(
            check_credential_issue(&manager, true, &admin),
            Err(CredentialGuard::OwnAccount)
        );
        assert_eq!(
            check_credential_issue(&manager, false, &admin),
            Err(CredentialGuard::AdminAccount)
        );
    }

    #[test]
    fn a_credential_stands_while_its_issuer_could_issue_it_again() {
        let admin = account(&[Role::Admin], &[]);
        let editor = account(&[Role::Writer], &[Permission::EditUsers]);
        let writer = account(&[Role::Writer], &[]);
        let writer_with_logs = account(&[Role::Writer], &[Permission::ViewLogs]);
        for (issuer, target, expected) in [
            (&admin, &admin, true),
            (&admin, &writer, true),
            (&admin, &writer_with_logs, true),
            (&editor, &writer, true),
            // The account became an admin, or its issuer is none any more.
            (&editor, &admin, false),
            // The account gained a permission that the issuer lacks
            // (ADR 0062 §2).
            (&editor, &writer_with_logs, false),
            // The issuer lost `edit users`.
            (&writer, &writer, false),
            (&writer, &admin, false),
        ] {
            assert_eq!(
                credential_still_stands(issuer, false, target),
                expected,
                "{issuer:?} for {target:?}"
            );
            assert!(!credential_still_stands(issuer, true, target));
        }
    }

    #[test]
    fn the_writer_lock_decides_every_pair_of_stored_and_submitted_flags() {
        let locked = Err(PostSaveRefusal::PublishedLocked);
        let featured = Err(PostSaveRefusal::FeaturedRequiresPublish);
        let flags = |published, featured| PostFlags {
            featured,
            published,
        };
        // Stored and submitted (published, featured), and a writer's answer.
        for (stored, submitted, writer_s) in [
            ((false, false), (false, false), Ok(())),
            ((false, false), (false, true), featured),
            ((false, false), (true, false), locked),
            ((false, false), (true, true), locked),
            ((false, true), (false, false), featured),
            ((false, true), (false, true), Ok(())),
            ((false, true), (true, false), locked),
            ((false, true), (true, true), locked),
            ((true, false), (false, false), locked),
            ((true, false), (false, true), locked),
            ((true, false), (true, false), locked),
            ((true, false), (true, true), locked),
            ((true, true), (false, false), locked),
            ((true, true), (false, true), locked),
            ((true, true), (true, false), locked),
            ((true, true), (true, true), locked),
        ] {
            let stored = flags(stored.0, stored.1);
            let submitted = flags(submitted.0, submitted.1);
            for (grants, expected) in [
                (account(&[Role::Writer], &[]), writer_s),
                (account(&[], &[Permission::EditPosts]), writer_s),
                (
                    account(&[Role::Writer], &[Permission::PublishPosts]),
                    Ok(()),
                ),
                (account(&[Role::Supervisor], &[]), Ok(())),
                (account(&[Role::Admin], &[]), Ok(())),
            ] {
                assert_eq!(
                    check_post_save(&grants, stored, submitted),
                    expected,
                    "{stored:?} -> {submitted:?}, {grants:?}"
                );
            }
        }
    }

    #[test]
    fn the_pages_row_offers_the_screens_to_edit_pages_and_the_purge_to_admins() {
        // ADR 0007 §4; `edit menu` reads pages only through the menu form's
        // picker, which is no screen (D153). The permanent delete asks for
        // the `admin` role, which no permission stands in for (§2, ADR 0011
        // §6).
        let editor = [
            AccessAction::List,
            AccessAction::Show,
            AccessAction::Create,
            AccessAction::Edit,
            AccessAction::Delete,
            AccessAction::Restore,
            AccessAction::History,
        ];
        let with_purge = || BTreeSet::from_iter(editor.into_iter().chain([AccessAction::Purge]));
        for (grants, expected) in [
            (account(&[Role::Admin], &[]), Some(with_purge())),
            (
                account(&[], &[Permission::EditPages]),
                Some(BTreeSet::from(editor)),
            ),
            (account(&[], &Permission::ALL), Some(BTreeSet::from(editor))),
            (account(&[Role::Supervisor], &[Permission::EditMenu]), None),
            (account(&[Role::Writer], &[]), None),
            (AccountGrants::default(), None),
        ] {
            assert_eq!(
                access_map(RESOURCE_ACCESS, &grants).get("pages"),
                expected.as_ref(),
                "{grants:?}"
            );
        }
    }

    #[test]
    fn the_colleagues_row_offers_the_screens_to_edit_colleagues_and_the_purge_to_admins() {
        // ADR 0007 §2, §4: the secretary and the admin hold `edit
        // colleagues`; the writer and the supervisor do not. The permanent
        // delete asks for the `admin` role, which no permission stands in for
        // (§2, ADR 0011 §6).
        let editor: &[&str] = &[
            "list", "show", "create", "edit", "delete", "restore", "history",
        ];
        let admin: &[&str] = &[
            "list", "show", "create", "edit", "delete", "restore", "purge", "history",
        ];
        for (grants, expected) in [
            (account(&[Role::Secretary], &[]), editor),
            (account(&[Role::Admin], &[]), admin),
            (account(&[], &[Permission::EditColleagues]), editor),
            (account(&[], &Permission::ALL), editor),
            (account(&[Role::Writer], &[]), &[]),
            (account(&[Role::Supervisor], &[]), &[]),
            (
                account(&[], &[Permission::EditEvents, Permission::EditCanteens]),
                &[],
            ),
            (AccountGrants::default(), &[]),
        ] {
            let offered: Vec<&str> = access_map(RESOURCE_ACCESS, &grants)
                .get("colleagues")
                .map(|actions| actions.iter().map(|action| action.name()).collect())
                .unwrap_or_default();
            assert_eq!(offered, expected, "{grants:?}");
        }
    }

    #[test]
    fn the_events_row_offers_the_screens_to_edit_events_and_the_purge_to_admins() {
        // ADR 0007 §2, §4: the secretary and the admin hold `edit events`;
        // the writer and the supervisor do not. The permanent delete asks
        // for the `admin` role, which no permission stands in for (§2,
        // ADR 0011 §6).
        let editor: &[&str] = &[
            "list", "show", "create", "edit", "delete", "restore", "history",
        ];
        let admin: &[&str] = &[
            "list", "show", "create", "edit", "delete", "restore", "purge", "history",
        ];
        for (grants, expected) in [
            (account(&[Role::Secretary], &[]), editor),
            (account(&[Role::Admin], &[]), admin),
            (account(&[], &[Permission::EditEvents]), editor),
            (account(&[], &Permission::ALL), editor),
            (account(&[Role::Writer], &[]), &[]),
            (account(&[Role::Supervisor], &[]), &[]),
            (
                account(&[], &[Permission::EditColleagues, Permission::EditCanteens]),
                &[],
            ),
            (AccountGrants::default(), &[]),
        ] {
            let offered: Vec<&str> = access_map(RESOURCE_ACCESS, &grants)
                .get("events")
                .map(|actions| actions.iter().map(|action| action.name()).collect())
                .unwrap_or_default();
            assert_eq!(offered, expected, "{grants:?}");
        }
    }

    #[test]
    fn the_notices_row_offers_the_screens_to_edit_notices_and_the_purge_to_admins() {
        // ADR 0007 §2, §4: in release 1 only the `admin` role holds `edit
        // notices`, and an extra grant of it opens the screens to another
        // account; the purge asks for the `admin` role, which no permission
        // stands in for (§2, ADR 0011 §6).
        let editor: &[&str] = &[
            "list", "show", "create", "edit", "delete", "restore", "history",
        ];
        let admin: &[&str] = &[
            "list", "show", "create", "edit", "delete", "restore", "purge", "history",
        ];
        for (grants, expected) in [
            (account(&[Role::Admin], &[]), admin),
            (account(&[], &[Permission::EditNotices]), editor),
            (
                account(&[Role::Secretary], &[Permission::EditNotices]),
                editor,
            ),
            (account(&[], &Permission::ALL), editor),
            (account(&[Role::Writer], &[]), &[]),
            (account(&[Role::Secretary], &[]), &[]),
            (account(&[Role::Supervisor], &[]), &[]),
            (
                account(&[], &[Permission::EditEvents, Permission::EditSiteSettings]),
                &[],
            ),
            (AccountGrants::default(), &[]),
        ] {
            let offered: Vec<&str> = access_map(RESOURCE_ACCESS, &grants)
                .get("notices")
                .map(|actions| actions.iter().map(|action| action.name()).collect())
                .unwrap_or_default();
            assert_eq!(offered, expected, "{grants:?}");
        }
    }

    #[test]
    fn the_dishes_row_offers_the_screens_to_edit_canteens_and_the_purge_to_admins() {
        // ADR 0007 §2, §4, ADR 0018 §4.8: the secretary and the admin hold
        // `edit canteens`, which covers the dishes, their trash included;
        // the writer and the supervisor do not. The permanent delete asks
        // for the `admin` role, which no permission stands in for (§2,
        // ADR 0011 §6).
        let editor: &[&str] = &[
            "list", "show", "create", "edit", "delete", "restore", "history",
        ];
        let admin: &[&str] = &[
            "list", "show", "create", "edit", "delete", "restore", "purge", "history",
        ];
        for (grants, expected) in [
            (account(&[Role::Secretary], &[]), editor),
            (account(&[Role::Admin], &[]), admin),
            (account(&[], &[Permission::EditCanteens]), editor),
            (account(&[], &Permission::ALL), editor),
            (account(&[Role::Writer], &[]), &[]),
            (account(&[Role::Supervisor], &[]), &[]),
            (
                account(&[], &[Permission::EditEvents, Permission::EditColleagues]),
                &[],
            ),
            (AccountGrants::default(), &[]),
        ] {
            let offered: Vec<&str> = access_map(RESOURCE_ACCESS, &grants)
                .get("dishes")
                .map(|actions| actions.iter().map(|action| action.name()).collect())
                .unwrap_or_default();
            assert_eq!(offered, expected, "{grants:?}");
        }
    }

    #[test]
    fn the_canteen_weeks_row_offers_the_week_view_and_its_save_to_edit_canteens_only() {
        // ADR 0018 §4.8: `edit canteens` covers the week editor, which the
        // secretary and the admin hold and the writer and the supervisor do
        // not: `list` reads the weeks and `edit` saves one (§4.4). The row
        // names the screen, not its hyphenated routes.
        let editor: &[&str] = &["list", "edit"];
        for (grants, expected) in [
            (account(&[Role::Secretary], &[]), editor),
            (account(&[Role::Admin], &[]), editor),
            (account(&[], &[Permission::EditCanteens]), editor),
            (account(&[], &Permission::ALL), editor),
            (account(&[Role::Writer], &[]), &[]),
            (account(&[Role::Supervisor], &[]), &[]),
            (
                account(&[], &[Permission::EditEvents, Permission::EditColleagues]),
                &[],
            ),
            (AccountGrants::default(), &[]),
        ] {
            let map = access_map(RESOURCE_ACCESS, &grants);
            let offered: Vec<&str> = map
                .get("canteen_weeks")
                .map(|actions| actions.iter().map(|action| action.name()).collect())
                .unwrap_or_default();
            assert_eq!(offered, expected, "{grants:?}");
            assert!(!map.contains_key("canteen-weeks"), "{grants:?}");
        }
    }

    #[test]
    fn the_canteen_days_row_offers_the_screens_to_edit_canteens_and_the_purge_to_admins() {
        // ADR 0007 §2, §4, ADR 0018 §4.8: the secretary and the admin hold
        // `edit canteens`, which covers the dishes and the canteen days,
        // their trash included; the writer and the supervisor do not. The
        // permanent delete asks for the `admin` role, which no permission
        // stands in for (§2, ADR 0011 §6). The row is under the table's
        // name.
        let canteen_editor: &[&str] = &[
            "list", "show", "create", "edit", "delete", "restore", "history",
        ];
        let admin: &[&str] = &[
            "list", "show", "create", "edit", "delete", "restore", "purge", "history",
        ];
        for (grants, expected) in [
            (account(&[Role::Secretary], &[]), canteen_editor),
            (account(&[Role::Admin], &[]), admin),
            (account(&[], &[Permission::EditCanteens]), canteen_editor),
            (account(&[], &Permission::ALL), canteen_editor),
            (account(&[Role::Writer], &[]), &[]),
            (account(&[Role::Supervisor], &[]), &[]),
            (
                account(&[], &[Permission::EditEvents, Permission::EditColleagues]),
                &[],
            ),
            (AccountGrants::default(), &[]),
        ] {
            let map = access_map(RESOURCE_ACCESS, &grants);
            let offered: Vec<&str> = map
                .get("canteen_days")
                .map(|actions| actions.iter().map(|action| action.name()).collect())
                .unwrap_or_default();
            assert_eq!(offered, expected, "{grants:?}");
            assert!(!map.contains_key("canteen-days"), "{grants:?}");
        }
    }

    #[test]
    fn the_diaktoll_row_offers_purge_to_the_admin_role_and_the_rest_to_edit_diaktoll() {
        // ADR 0007 §2, §4: `edit diaktoll` is a release-1 permission that
        // only the admin role holds; anyone else gets it as an extra grant.
        // The row is under the table's name. `manage media` adds nothing to
        // it: the screen asks for it beside the row (the row's comment).
        let editor: &[&str] = &[
            "list", "show", "create", "edit", "delete", "restore", "history",
        ];
        let admin: &[&str] = &[
            "list", "show", "create", "edit", "delete", "restore", "purge", "history",
        ];
        for (grants, expected) in [
            (account(&[Role::Admin], &[]), admin),
            (account(&[], &[Permission::EditDiaktoll]), editor),
            (
                account(&[], &[Permission::EditDiaktoll, Permission::ManageMedia]),
                editor,
            ),
            (account(&[], &Permission::ALL), editor),
            (account(&[Role::Writer], &[]), &[]),
            (account(&[Role::Secretary], &[]), &[]),
            (account(&[Role::Supervisor], &[]), &[]),
            (account(&[], &[Permission::ManageMedia]), &[]),
            (AccountGrants::default(), &[]),
        ] {
            let map = access_map(RESOURCE_ACCESS, &grants);
            let offered: Vec<&str> = map
                .get("diaktoll_issues")
                .map(|actions| actions.iter().map(|action| action.name()).collect())
                .unwrap_or_default();
            assert_eq!(offered, expected, "{grants:?}");
            assert!(!map.contains_key("diaktoll-issues"), "{grants:?}");
        }
    }

    #[test]
    fn the_authors_row_offers_purge_to_the_admin_role_and_the_rest_to_edit_authors_only() {
        // ADR 0007 §2, §4; `edit posts` reads authors only through the post
        // form's picker, which is no screen (D153).
        let editor: &[&str] = &[
            "list", "show", "create", "edit", "delete", "restore", "history",
        ];
        let admin: &[&str] = &[
            "list", "show", "create", "edit", "delete", "restore", "purge", "history",
        ];
        for (grants, expected) in [
            (account(&[Role::Writer], &[]), editor),
            (account(&[Role::Supervisor], &[]), editor),
            (account(&[], &[Permission::EditAuthors]), editor),
            (account(&[], &Permission::ALL), editor),
            (account(&[Role::Admin], &[]), admin),
            (
                account(&[], &[Permission::EditPosts, Permission::EditLabels]),
                &[],
            ),
            (account(&[Role::Secretary], &[]), &[]),
            (AccountGrants::default(), &[]),
        ] {
            let offered: Vec<&str> = access_map(RESOURCE_ACCESS, &grants)
                .get("authors")
                .map(|actions| actions.iter().map(|action| action.name()).collect())
                .unwrap_or_default();
            assert_eq!(offered, expected, "{grants:?}");
        }
    }

    #[test]
    fn the_users_row_offers_purge_to_the_admin_role_and_the_rest_to_edit_users_only() {
        // ADR 0007 §2, §4, §5; the purge is the anonymisation (ADR 0011 §6).
        let editor: &[&str] = &[
            "list", "show", "create", "edit", "delete", "restore", "history",
        ];
        let admin: &[&str] = &[
            "list", "show", "create", "edit", "delete", "restore", "purge", "history",
        ];
        let everything_else: Vec<Permission> = Permission::ALL
            .into_iter()
            .filter(|permission| *permission != Permission::EditUsers)
            .collect();
        for (grants, expected) in [
            (account(&[], &[Permission::EditUsers]), editor),
            (account(&[], &Permission::ALL), editor),
            (account(&[Role::Admin], &[]), admin),
            (account(&[], &everything_else), &[]),
            (account(&[Role::Supervisor, Role::Secretary], &[]), &[]),
            (AccountGrants::default(), &[]),
        ] {
            let offered: Vec<&str> = access_map(RESOURCE_ACCESS, &grants)
                .get("users")
                .map(|actions| actions.iter().map(|action| action.name()).collect())
                .unwrap_or_default();
            assert_eq!(offered, expected, "{grants:?}");
        }
    }

    #[test]
    fn the_roles_and_permissions_lists_are_offered_to_edit_users_only() {
        // ADR 0007 §4: both lists ask for `edit users`, and neither has a
        // write, not even for the admin role.
        let everything_else: Vec<Permission> = Permission::ALL
            .into_iter()
            .filter(|permission| *permission != Permission::EditUsers)
            .collect();
        for (grants, expected) in [
            (account(&[Role::Admin], &[]), true),
            (account(&[], &[Permission::EditUsers]), true),
            (account(&[], &everything_else), false),
            (account(&[Role::Supervisor, Role::Secretary], &[]), false),
            (AccountGrants::default(), false),
        ] {
            let map = access_map(RESOURCE_ACCESS, &grants);
            for resource in ["roles", "permissions"] {
                assert_eq!(
                    map.get(resource),
                    expected
                        .then(|| BTreeSet::from([AccessAction::List]))
                        .as_ref(),
                    "{resource}: {grants:?}"
                );
            }
        }
    }

    #[test]
    fn an_account_with_nothing_meets_only_public_and_any_active_user() {
        // ADR 0007 §3: no role and no grant, so only the own account.
        let nothing = AccountGrants::default();
        assert!(Requirement::Public.is_met_by(&nothing));
        assert!(Requirement::AnyActiveUser.is_met_by(&nothing));
        assert!(!Requirement::AdminRole.is_met_by(&nothing));
        for permission in Permission::ALL {
            assert!(
                !Requirement::Permission(permission).is_met_by(&nothing),
                "{permission}"
            );
        }
    }

    #[test]
    fn a_role_meets_the_permissions_of_its_row_only() {
        // ADR 0007 §2: a writer edits posts but does not publish them.
        let writer = account(&[Role::Writer], &[]);
        assert!(Requirement::Permission(Permission::EditPosts).is_met_by(&writer));
        assert!(!Requirement::Permission(Permission::PublishPosts).is_met_by(&writer));
        assert!(!Requirement::AdminRole.is_met_by(&writer));
        // An extra grant counts like a role's permission (ADR 0007 §3).
        let secretary_with_menu = account(&[Role::Secretary], &[Permission::EditMenu]);
        assert!(Requirement::Permission(Permission::EditMenu).is_met_by(&secretary_with_menu));
        assert!(Requirement::Permission(Permission::EditEvents).is_met_by(&secretary_with_menu));
        assert!(!Requirement::Permission(Permission::EditPages).is_met_by(&secretary_with_menu));
    }

    #[test]
    fn every_extra_grant_still_does_not_make_an_admin() {
        // ADR 0007 §2: the three things the admin role unlocks are not
        // permissions, so no extra grant gives them.
        let every_grant = account(&[], &Permission::ALL);
        assert!(!Requirement::AdminRole.is_met_by(&every_grant));
        for permission in Permission::ALL {
            assert!(Requirement::Permission(permission).is_met_by(&every_grant));
        }
        assert!(Requirement::AdminRole.is_met_by(&account(&[Role::Admin], &[])));
    }

    #[test]
    fn requirements_read_in_words() {
        assert_eq!(Requirement::Public.to_string(), "public");
        assert_eq!(Requirement::AnyActiveUser.to_string(), "any active user");
        assert_eq!(Requirement::AdminRole.to_string(), "the admin role");
        assert_eq!(
            Requirement::Permission(Permission::EditSiteSettings).to_string(),
            r#"the permission "edit site settings""#
        );
        assert_eq!(
            Requirement::AnyPermission(&[Permission::EditLabels, Permission::EditPosts])
                .to_string(),
            r#"any of the permissions "edit labels", "edit posts""#
        );
        assert_eq!(
            Requirement::AnyPermission(&[Permission::EditMenu]).to_string(),
            r#"any of the permissions "edit menu""#
        );
        assert_eq!(
            Requirement::AllPermissions(&[Permission::EditPosts, Permission::ManageMedia])
                .to_string(),
            r#"all of the permissions "edit posts", "manage media""#
        );
    }

    /// One to four permissions, in any order. The empty list, which no
    /// account meets, has its own unit tests. The slices are leaked to get
    /// the `'static` slice that a [`Requirement`] holds; a test process ends
    /// soon.
    fn permission_list() -> impl Strategy<Value = &'static [Permission]> {
        subsequence(Permission::ALL.to_vec(), 1..=4)
            .prop_shuffle()
            .prop_map(|permissions| &*Vec::leak(permissions))
    }

    /// Any requirement but one with an empty list.
    fn requirement() -> impl Strategy<Value = Requirement> {
        prop_oneof![
            Just(Requirement::Public),
            Just(Requirement::AnyActiveUser),
            Just(Requirement::AdminRole),
            permission().prop_map(Requirement::Permission),
            permission_list().prop_map(Requirement::AnyPermission),
            permission_list().prop_map(Requirement::AllPermissions),
        ]
    }

    /// Any set of roles.
    fn roles() -> impl Strategy<Value = Vec<Role>> {
        subsequence(Role::ALL.to_vec(), 0..=Role::ALL.len())
    }

    /// Any set of extra grants.
    fn grants() -> impl Strategy<Value = Vec<Permission>> {
        subsequence(Permission::ALL.to_vec(), 0..=Permission::ALL.len())
    }

    /// Any role.
    fn role() -> impl Strategy<Value = Role> {
        proptest::sample::select(Role::ALL.to_vec())
    }

    /// Any permission.
    fn permission() -> impl Strategy<Value = Permission> {
        proptest::sample::select(Permission::ALL.to_vec())
    }

    proptest! {
        /// A credential that its issuer could not issue now never stands: it
        /// stands only for an issuer with `edit users`, for an account with
        /// no more rights than the issuer (ADR 0062 §2), and where the issue
        /// would pass.
        #[test]
        fn a_credential_stands_only_where_the_issue_would_pass(
            (issuer_roles, issuer_extra) in (roles(), grants()),
            (target_roles, target_extra) in (roles(), grants()),
            own_account in any::<bool>(),
        ) {
            let issuer = account(&issuer_roles, &issuer_extra);
            let target = account(&target_roles, &target_extra);
            if credential_still_stands(&issuer, own_account, &target) {
                prop_assert!(issuer.effective().contains(&Permission::EditUsers));
                // ADR 0062 §2: the account has no more rights than the issuer.
                prop_assert!(target.effective().is_subset(&issuer.effective()));
                prop_assert_eq!(check_credential_issue(&issuer, own_account, &target), Ok(()));
            }
        }

        #[test]
        fn the_admin_role_holds_every_permission(roles in roles(), grants in grants()) {
            let mut roles = roles;
            roles.push(Role::Admin);
            prop_assert_eq!(
                effective_permissions(roles.iter().copied(), grants),
                BTreeSet::from(Permission::ALL)
            );
            prop_assert!(is_admin(roles));
        }

        #[test]
        fn adding_a_role_or_a_grant_never_removes_a_permission(
            roles in roles(),
            grants in grants(),
            added_role in role(),
            added_grant in permission(),
        ) {
            let before = effective_permissions(roles.iter().copied(), grants.iter().copied());
            let with_role = effective_permissions(
                roles.iter().copied().chain([added_role]),
                grants.iter().copied(),
            );
            let with_grant = effective_permissions(
                roles.iter().copied(),
                grants.iter().copied().chain([added_grant]),
            );
            prop_assert!(before.is_subset(&with_role));
            prop_assert!(before.is_subset(&with_grant));
            // And it adds what it confers.
            prop_assert!(added_role.permissions().iter().all(|p| with_role.contains(p)));
            prop_assert!(with_grant.contains(&added_grant));
        }

        #[test]
        fn only_publish_posts_opens_the_writer_lock(
            roles in roles(),
            grants in grants(),
            (stored_published, stored_featured) in any::<(bool, bool)>(),
            (published, featured) in any::<(bool, bool)>(),
        ) {
            let account = account(&roles, &grants);
            let may_publish = account.effective().contains(&Permission::PublishPosts);
            let stored = PostFlags {
                featured: stored_featured,
                published: stored_published,
            };
            let unlocked = !stored_published && !published && stored_featured == featured;
            prop_assert_eq!(
                check_post_save(&account, stored, PostFlags { featured, published }).is_ok(),
                may_publish || unlocked
            );
            prop_assert_eq!(may_edit_post(published, &account), may_publish || !published);
        }

        #[test]
        fn a_permission_is_held_exactly_when_a_role_or_a_grant_gives_it(
            roles in roles(),
            grants in grants(),
        ) {
            let effective = effective_permissions(roles.iter().copied(), grants.iter().copied());
            for permission in Permission::ALL {
                let given = grants.contains(&permission)
                    || roles.iter().any(|role| role.permissions().contains(&permission));
                prop_assert_eq!(effective.contains(&permission), given, "{}", permission);
            }
            // Nothing yields nothing; anything else yields something, since
            // every role grants at least one permission.
            prop_assert_eq!(effective.is_empty(), roles.is_empty() && grants.is_empty());
        }

        #[test]
        fn is_admin_reads_the_role_and_never_the_grants(roles in roles(), grants in grants()) {
            let account = AccountGrants {
                roles: roles.iter().copied().collect(),
                extra: grants.into_iter().collect(),
            };
            prop_assert_eq!(account.is_admin(), roles.contains(&Role::Admin));
            prop_assert_eq!(
                account.effective(),
                effective_permissions(account.roles.iter().copied(), account.extra.iter().copied())
            );
        }

        #[test]
        fn a_requirement_is_met_exactly_as_adr_0007_reads_it(
            roles in roles(),
            grants in grants(),
            requirement in requirement(),
        ) {
            let account = account(&roles, &grants);
            let given = |permission: &Permission| {
                grants.contains(permission)
                    || roles.iter().any(|role| role.permissions().contains(permission))
            };
            let expected = match requirement {
                Requirement::Public | Requirement::AnyActiveUser => true,
                Requirement::AdminRole => roles.contains(&Role::Admin),
                Requirement::Permission(permission) => given(&permission),
                Requirement::AnyPermission(permissions) => permissions.iter().any(given),
                Requirement::AllPermissions(permissions) => permissions.iter().all(given),
            };
            prop_assert_eq!(requirement.is_met_by(&account), expected, "{}", requirement);
            // The admin role meets every requirement (it holds every
            // permission, ADR 0007 §2).
            let mut with_admin = account.clone();
            with_admin.roles.insert(Role::Admin);
            prop_assert!(requirement.is_met_by(&with_admin), "{}", requirement);
        }

        #[test]
        fn adding_a_role_or_a_grant_never_takes_a_route_away(
            roles in roles(),
            grants in grants(),
            added_role in role(),
            added_grant in permission(),
            requirement in requirement(),
        ) {
            // A role change applies on the next request (ADR 0007 §5); giving
            // more never refuses what was allowed.
            let before = account(&roles, &grants);
            let mut with_role = before.clone();
            with_role.roles.insert(added_role);
            let mut with_grant = before.clone();
            with_grant.extra.insert(added_grant);
            if requirement.is_met_by(&before) {
                prop_assert!(requirement.is_met_by(&with_role), "{}", requirement);
                prop_assert!(requirement.is_met_by(&with_grant), "{}", requirement);
            }
            // And a grant of the asked permission, of any one of the
            // permissions an "or" asks for, or of all of those that a route on
            // two rows asks for, always lets the account in.
            let enough: Vec<&[Permission]> = match &requirement {
                Requirement::Permission(permission) => vec![std::slice::from_ref(permission)],
                Requirement::AnyPermission(permissions) => permissions.chunks(1).collect(),
                Requirement::AllPermissions(permissions) => vec![permissions],
                _ => Vec::new(),
            };
            for permissions in enough {
                let granted = account(&[], permissions);
                prop_assert!(requirement.is_met_by(&granted), "{}", requirement);
            }
        }

        #[test]
        fn from_name_knows_exactly_the_sixteen_names(name in "\\PC{0,24}") {
            let known = Permission::ALL.iter().any(|permission| permission.name() == name);
            match Permission::from_name(&name) {
                Some(permission) => {
                    prop_assert!(known);
                    prop_assert_eq!(permission.name(), name.as_str());
                }
                None => prop_assert!(!known),
            }
        }

        #[test]
        fn a_changed_letter_makes_no_permission_name(
            index in 0usize..16,
            position in 0usize..18,
            letter in proptest::char::range(' ', '~'),
        ) {
            let name = Permission::ALL[index].name();
            let position = position % name.len();
            let mut changed: Vec<char> = name.chars().collect();
            prop_assume!(changed[position] != letter);
            changed[position] = letter;
            let changed: String = changed.into_iter().collect();
            prop_assume!(Permission::ALL.iter().all(|p| p.name() != changed));
            prop_assert_eq!(Permission::from_name(&changed), None);
        }

        #[test]
        fn role_lookups_know_exactly_the_four_roles(id in any::<i64>(), name in "\\PC{0,12}") {
            match Role::from_id(id) {
                Some(role) => prop_assert_eq!(role.id(), id),
                None => prop_assert!(!(1..=4).contains(&id)),
            }
            match Role::from_name(&name) {
                Some(role) => prop_assert_eq!(role.name(), name.as_str()),
                None => prop_assert!(Role::ALL.iter().all(|role| role.name() != name)),
            }
        }

        #[test]
        fn stored_values_round_trip(
            roles in roles(),
            grants in grants(),
            repeats in 1usize..3,
        ) {
            // Repeated and shuffled (reversed) inputs give the same sets.
            let role_ids: Vec<i64> = roles.iter().rev().map(|role| role.id()).collect();
            let names: Vec<&str> = grants.iter().rev().map(|grant| grant.name()).collect();
            let read = AccountGrants::from_stored(
                role_ids.iter().copied().cycle().take(role_ids.len() * repeats),
                names.iter().copied().cycle().take(names.len() * repeats),
            );
            prop_assert_eq!(
                read,
                Ok(AccountGrants {
                    roles: roles.into_iter().collect(),
                    extra: grants.into_iter().collect(),
                })
            );
        }

        #[test]
        fn an_unknown_stored_value_is_never_dropped(
            roles in roles(),
            grants in grants(),
            unknown_id in any::<i64>().prop_filter("not a role id", |id| !(1..=4).contains(id)),
            unknown_name in "\\PC{0,24}".prop_filter("not a permission", |name| {
                Permission::from_name(name).is_none()
            }),
            at in any::<prop::sample::Index>(),
        ) {
            let mut role_ids: Vec<i64> = roles.iter().map(|role| role.id()).collect();
            role_ids.insert(at.index(role_ids.len() + 1), unknown_id);
            prop_assert_eq!(
                AccountGrants::from_stored(role_ids, grants.iter().map(|grant| grant.name())),
                Err(StoredGrantError::UnknownRoleId(unknown_id))
            );
            let mut names: Vec<&str> = grants.iter().map(|grant| grant.name()).collect();
            names.insert(at.index(names.len() + 1), &unknown_name);
            prop_assert_eq!(
                AccountGrants::from_stored(roles.iter().map(|role| role.id()), names),
                Err(StoredGrantError::UnknownPermission(unknown_name.clone()))
            );
        }
    }

    /// `grants` with `role` and `permission` added.
    fn with(
        grants: &AccountGrants,
        role: Option<Role>,
        permission: Option<Permission>,
    ) -> AccountGrants {
        let mut more = grants.clone();
        more.roles.extend(role);
        more.extra.extend(permission);
        more
    }

    // The credential guards (ADR 0007 §6, ADR 0062).
    proptest! {
        /// ADR 0062 read from its words: not for one's own account, for an
        /// admin's only with the role, and otherwise for an account none of
        /// whose permissions the issuer lacks.
        #[test]
        fn a_credential_is_refused_by_the_first_guard_whose_words_hold(
            (issuer_roles, issuer_extra) in (roles(), grants()),
            (target_roles, target_extra) in (roles(), grants()),
        ) {
            let issuer = account(&issuer_roles, &issuer_extra);
            let target = account(&target_roles, &target_extra);
            let held = issuer.effective();
            let lacks_one = target.effective().iter().any(|permission| !held.contains(permission));
            let expected = if target.is_admin() && !issuer.is_admin() {
                Err(CredentialGuard::AdminAccount)
            } else if lacks_one {
                Err(CredentialGuard::MoreRights)
            } else {
                Ok(())
            };
            prop_assert_eq!(check_credential_issue(&issuer, false, &target), expected);
            prop_assert_eq!(
                check_credential_issue(&issuer, true, &target),
                Err(CredentialGuard::OwnAccount)
            );
        }

        /// The account itself, one with more roles or grants, and an admin
        /// issue a credential for any other account that holds what it holds.
        #[test]
        fn whoever_holds_at_least_as_much_issues_one(
            (roles, extra) in (roles(), grants()),
            (more_roles, more_extra) in (roles(), grants()),
        ) {
            let target = account(&roles, &extra);
            let more = account(&more_roles, &more_extra);
            let issuer = AccountGrants {
                roles: &target.roles | &more.roles,
                extra: &target.extra | &more.extra,
            };
            let promoted = with(&issuer, Some(Role::Admin), None);
            let admin = account(&[Role::Admin], &[]);
            for issuer in [&target, &issuer, &promoted, &admin] {
                prop_assert_eq!(check_credential_issue(issuer, false, &target), Ok(()));
            }
        }

        /// A role or a grant more for the issuer never refuses a credential
        /// that was allowed; one more for the account never allows one that
        /// was refused.
        #[test]
        fn more_for_the_issuer_never_refuses_and_more_for_the_account_never_allows(
            (issuer_roles, issuer_extra) in (roles(), grants()),
            (target_roles, target_extra) in (roles(), grants()),
            added_role in role(),
            added_permission in permission(),
        ) {
            let issuer = account(&issuer_roles, &issuer_extra);
            let target = account(&target_roles, &target_extra);
            let allowed = check_credential_issue(&issuer, false, &target).is_ok();
            for (role, permission) in [(Some(added_role), None), (None, Some(added_permission))] {
                let more = with(&issuer, role, permission);
                if allowed {
                    prop_assert!(check_credential_issue(&more, false, &target).is_ok(), "{more:?}");
                }
                let more = with(&target, role, permission);
                if !allowed {
                    prop_assert!(check_credential_issue(&issuer, false, &more).is_err(), "{more:?}");
                }
            }
        }

        /// ADR 0062 §2's reason: a credential reaches exactly the accounts
        /// whose roles and extra grants its issuer could have given to an
        /// account with nothing (ADR 0007 §6), so whoever signs in with it
        /// can do nothing that the issuer could not have let others do.
        #[test]
        fn a_credential_reaches_exactly_what_its_issuer_could_give(
            (issuer_roles, issuer_extra) in (roles(), grants()),
            (target_roles, target_extra) in (roles(), grants()),
        ) {
            let issuer = account(&issuer_roles, &issuer_extra);
            let target = account(&target_roles, &target_extra);
            let could_give = check_grant_change(GrantChange {
                actor: &issuer,
                own_account: false,
                stored: &AccountGrants::default(),
                new: &target,
            });
            prop_assert_eq!(
                check_credential_issue(&issuer, false, &target).is_ok(),
                could_give.is_ok()
            );
        }
    }

    // The guards of a two-factor reset (ADR 0006 §6, ADR 0078 §1): the own
    // account, the admin guard of ADR 0006 §5 and ADR 0007 §6, and ADR 0062
    // §2's comparison.

    #[test]
    fn a_reset_reaches_admins_by_admins_and_others_by_whoever_holds_their_permissions() {
        let admin = account(&[Role::Admin], &[]);
        let manager = account(&[], &[Permission::EditUsers]);
        // Every permission as an extra grant is still not the role.
        let everything = account(&[], &Permission::ALL);
        let supervisor = account(&[Role::Supervisor], &[Permission::ViewLogs]);
        let writer_manager = account(&[Role::Writer], &[Permission::EditUsers]);
        let nothing = account(&[], &[]);
        for (actor, target, expected) in [
            (&admin, &admin, Ok(())),
            (&admin, &manager, Ok(())),
            (&admin, &everything, Ok(())),
            (&admin, &supervisor, Ok(())),
            (&manager, &manager, Ok(())),
            (&manager, &nothing, Ok(())),
            (&everything, &supervisor, Ok(())),
            (&writer_manager, &account(&[Role::Writer], &[]), Ok(())),
            // A permission that the actor lacks refuses it, from a role or
            // an extra grant (ADR 0062 §2).
            (&manager, &supervisor, Err(TwoFactorResetGuard::MoreRights)),
            (&manager, &everything, Err(TwoFactorResetGuard::MoreRights)),
            (
                &manager,
                &account(&[], &[Permission::ViewLogs]),
                Err(TwoFactorResetGuard::MoreRights),
            ),
            (
                &writer_manager,
                &supervisor,
                Err(TwoFactorResetGuard::MoreRights),
            ),
            // The role's guard answers first, also for an actor who lacks the
            // admin's permissions too.
            (&manager, &admin, Err(TwoFactorResetGuard::AdminAccount)),
            (&everything, &admin, Err(TwoFactorResetGuard::AdminAccount)),
            (&supervisor, &admin, Err(TwoFactorResetGuard::AdminAccount)),
        ] {
            assert_eq!(
                check_two_factor_reset(actor, false, target),
                expected,
                "{actor:?} {target:?}"
            );
        }
    }

    #[test]
    fn nobody_resets_their_own_two_factor_sign_in_an_admin_included() {
        let admin = account(&[Role::Admin], &[]);
        let manager = account(&[], &[Permission::EditUsers]);
        let supervisor = account(&[Role::Supervisor], &[]);
        // One's own first, also before the role's guard and the comparison:
        // its message says what to do instead.
        for (actor, target) in [
            (&admin, &admin),
            (&manager, &manager),
            (&manager, &admin),
            (&manager, &supervisor),
        ] {
            assert_eq!(
                check_two_factor_reset(actor, true, target),
                Err(TwoFactorResetGuard::OwnAccount),
                "{actor:?} {target:?}"
            );
        }
    }

    proptest! {
        /// A reset is refused exactly where a credential is, and for the same
        /// reason, but for the code of one's own account: the comparison of
        /// ADR 0062 §2 guards it as the maintainer had it guard clearing a
        /// sign-in lock (research: DECISIONS R53 (D235)).
        #[test]
        fn a_reset_is_refused_where_a_credential_is_and_for_the_same_reason(
            (actor_roles, actor_extra) in (roles(), grants()),
            (target_roles, target_extra) in (roles(), grants()),
            own_account in any::<bool>(),
        ) {
            let actor = account(&actor_roles, &actor_extra);
            let target = account(&target_roles, &target_extra);
            let expected = check_credential_issue(&actor, own_account, &target).map_err(|guard| {
                match guard {
                    CredentialGuard::OwnAccount => TwoFactorResetGuard::OwnAccount,
                    CredentialGuard::AdminAccount => TwoFactorResetGuard::AdminAccount,
                    CredentialGuard::MoreRights => TwoFactorResetGuard::MoreRights,
                }
            });
            prop_assert_eq!(check_two_factor_reset(&actor, own_account, &target), expected);
        }

        /// One's own is refused whatever either account holds, and another
        /// account's two-factor sign-in is reset exactly when its roles and
        /// extra grants are what the actor could have given to an account
        /// with nothing (ADR 0007 §6): a reset helps nobody into more rights
        /// than its actor could give.
        #[test]
        fn a_reset_reaches_exactly_what_its_actor_could_give(
            (actor_roles, actor_extra) in (roles(), grants()),
            (target_roles, target_extra) in (roles(), grants()),
        ) {
            let actor = account(&actor_roles, &actor_extra);
            let target = account(&target_roles, &target_extra);
            prop_assert_eq!(
                check_two_factor_reset(&actor, true, &target),
                Err(TwoFactorResetGuard::OwnAccount)
            );
            let could_give = check_grant_change(GrantChange {
                actor: &actor,
                own_account: false,
                stored: &AccountGrants::default(),
                new: &target,
            });
            prop_assert_eq!(
                check_two_factor_reset(&actor, false, &target).is_ok(),
                could_give.is_ok()
            );
        }

        /// A role or a grant more for the actor never refuses a reset that
        /// was allowed; one more for the account never allows one that was
        /// refused.
        #[test]
        fn more_for_the_actor_never_refuses_a_reset_and_more_for_the_account_never_allows_one(
            (actor_roles, actor_extra) in (roles(), grants()),
            (target_roles, target_extra) in (roles(), grants()),
            added_role in role(),
            added_permission in permission(),
        ) {
            let actor = account(&actor_roles, &actor_extra);
            let target = account(&target_roles, &target_extra);
            let allowed = check_two_factor_reset(&actor, false, &target).is_ok();
            for (role, permission) in [(Some(added_role), None), (None, Some(added_permission))] {
                let more = with(&actor, role, permission);
                if allowed {
                    prop_assert!(check_two_factor_reset(&more, false, &target).is_ok(), "{more:?}");
                }
                let more = with(&target, role, permission);
                if !allowed {
                    prop_assert!(check_two_factor_reset(&actor, false, &more).is_err(), "{more:?}");
                }
            }
        }
    }

    // The access table and the access map (ADR 0007 §4, §7).

    #[test]
    fn the_action_names_are_ra_core_s_five_and_backend3_s_four() {
        assert_eq!(
            AccessAction::ALL.map(AccessAction::name),
            [
                "list", "show", "create", "edit", "delete", "publish", "restore", "purge",
                "history"
            ]
        );
        // ALL is in declaration order, so an access map lists the actions
        // in the ADR's order.
        assert!(AccessAction::ALL.is_sorted());
        for action in AccessAction::ALL {
            assert_eq!(AccessAction::from_name(action.name()), Some(action));
            assert_eq!(action.to_string(), action.name());
        }
        // ra-core may ask about actions that backend3 never offers, and
        // about other spellings: none of them is an action.
        for other in [
            "List", "list ", " list", "read", "update", "export", "clone", "*", "",
        ] {
            assert_eq!(AccessAction::from_name(other), None, "{other:?}");
        }
    }

    const EDIT_POSTS: Requirement = Requirement::Permission(Permission::EditPosts);
    const PUBLISH_POSTS: Requirement = Requirement::Permission(Permission::PublishPosts);
    const EDIT_EVENTS: Requirement = Requirement::Permission(Permission::EditEvents);

    /// A probe table in the shape of ADR 0007 §4: a resource with all nine
    /// actions and the two-permission `publish`, a resource with two, and a
    /// resource that any active user may read. Invented names: no resource
    /// slice owns them.
    const PROBE_TABLE: &[ResourceAccess] = &[
        ResourceAccess {
            resource: "probe_posts",
            rules: &[
                ActionRule::new(AccessAction::List, &[EDIT_POSTS]),
                ActionRule::new(AccessAction::Show, &[EDIT_POSTS]),
                ActionRule::new(AccessAction::Create, &[EDIT_POSTS]),
                ActionRule::new(AccessAction::Edit, &[EDIT_POSTS]),
                ActionRule::new(AccessAction::Delete, &[EDIT_POSTS]),
                ActionRule::new(AccessAction::Publish, &[EDIT_POSTS, PUBLISH_POSTS]),
                ActionRule::new(AccessAction::Restore, &[EDIT_POSTS]),
                ActionRule::new(AccessAction::Purge, &[Requirement::AdminRole]),
                ActionRule::new(AccessAction::History, &[EDIT_POSTS]),
            ],
        },
        ResourceAccess {
            resource: "probe_events",
            rules: &[
                ActionRule::new(AccessAction::Edit, &[EDIT_EVENTS]),
                ActionRule::new(AccessAction::List, &[EDIT_EVENTS]),
            ],
        },
        ResourceAccess {
            resource: "probe_account",
            rules: &[ActionRule::new(
                AccessAction::Show,
                &[Requirement::AnyActiveUser],
            )],
        },
    ];

    /// Whether `name` is an ra-core resource name the table accepts: one that
    /// can be a table's name, so never with a hyphen ([`RESOURCE_ACCESS`]).
    fn is_resource_name(name: &str) -> bool {
        let mut chars = name.chars();
        chars.next().is_some_and(|first| first.is_ascii_lowercase())
            && chars.all(|rest| rest.is_ascii_lowercase() || rest.is_ascii_digit() || rest == '_')
    }

    /// What is wrong with `table` against ADR 0007 §4, one line per defect;
    /// empty for a table in the ADR's shape.
    fn table_problems(table: &[ResourceAccess]) -> Vec<String> {
        let mut problems = Vec::new();
        let mut seen = BTreeSet::new();
        for row in table {
            let resource = row.resource;
            if !seen.insert(resource) {
                problems.push(format!("{resource:?}: the resource has two rows"));
            }
            if !is_resource_name(resource) {
                problems.push(format!(
                    "{resource:?}: not an ra-core resource name (the table's name: lower-case \
                     letters, digits and _, starting with a letter)"
                ));
            }
            if row.rules.is_empty() {
                problems.push(format!("{resource:?}: the row offers no action"));
            }
            let mut actions = BTreeSet::new();
            for rule in row.rules {
                let action = rule.action;
                if !actions.insert(action) {
                    problems.push(format!("{resource:?}/{action}: the action is listed twice"));
                }
                if rule.requires.is_empty() {
                    problems.push(format!("{resource:?}/{action}: no requirement"));
                }
                if rule.requires.contains(&Requirement::Public) {
                    problems.push(format!(
                        "{resource:?}/{action}: public, but every resource action needs a session"
                    ));
                }
            }
            let requires = |wanted: AccessAction| {
                row.rules
                    .iter()
                    .find(|rule| rule.action == wanted)
                    .map(|rule| rule.requires)
            };
            if requires(AccessAction::Purge)
                .is_some_and(|purge| !purge.contains(&Requirement::AdminRole))
            {
                problems.push(format!(
                    "{resource:?}/purge: permanent delete needs the admin role (ADR 0007 §2)"
                ));
            }
            if let Some(history) = requires(AccessAction::History)
                && requires(AccessAction::List) != Some(history)
            {
                problems.push(format!(
                    "{resource:?}/history: a record's history asks for the resource's list \
                     permission (ADR 0007 §4)"
                ));
            }
        }
        problems
    }

    #[test]
    fn the_access_table_has_the_shape_of_adr_0007_section_4() {
        assert_eq!(table_problems(RESOURCE_ACCESS), Vec::<String>::new());
        assert_eq!(table_problems(PROBE_TABLE), Vec::<String>::new());
    }

    /// A table row with `resource` and `rules`, for the defect cases.
    const fn row(resource: &'static str, rules: &'static [ActionRule]) -> ResourceAccess {
        ResourceAccess { resource, rules }
    }

    #[test]
    fn the_table_check_names_every_defect() {
        const LIST: ActionRule = ActionRule::new(AccessAction::List, &[EDIT_POSTS]);
        const SHOW_FOR_NOBODY: ActionRule = ActionRule::new(AccessAction::Show, &[]);
        const SHOW_IN_PUBLIC: ActionRule =
            ActionRule::new(AccessAction::Show, &[Requirement::Public]);
        const PURGE_BY_PERMISSION: ActionRule = ActionRule::new(AccessAction::Purge, &[EDIT_POSTS]);
        const HISTORY_ASKING_MORE: ActionRule =
            ActionRule::new(AccessAction::History, &[EDIT_POSTS, PUBLISH_POSTS]);
        const HISTORY: ActionRule = ActionRule::new(AccessAction::History, &[EDIT_POSTS]);
        let defects: [(&[ResourceAccess], &str); 12] = [
            (&[row("twice", &[LIST]), row("twice", &[LIST])], "two rows"),
            (&[row("Labels", &[LIST])], "not an ra-core resource name"),
            (&[row("", &[LIST])], "not an ra-core resource name"),
            (&[row("1labels", &[LIST])], "not an ra-core resource name"),
            (&[row("lab els", &[LIST])], "not an ra-core resource name"),
            (
                &[row("menu-items", &[LIST])],
                "not an ra-core resource name",
            ),
            (&[row("none", &[])], "offers no action"),
            (&[row("repeat", &[LIST, LIST])], "listed twice"),
            (&[row("empty", &[SHOW_FOR_NOBODY])], "no requirement"),
            (
                &[row("open", &[SHOW_IN_PUBLIC])],
                "every resource action needs a session",
            ),
            (
                &[row("purge", &[PURGE_BY_PERMISSION])],
                "needs the admin role",
            ),
            (
                &[row("history", &[LIST, HISTORY_ASKING_MORE])],
                "list permission",
            ),
        ];
        for (table, defect) in defects {
            let problems = table_problems(table);
            assert!(
                problems.iter().any(|problem| problem.contains(defect)),
                "{defect}: {problems:?}"
            );
        }
        // A history without a list is a defect too.
        let problems = table_problems(&[row("orphan", &[HISTORY])]);
        assert!(
            problems.iter().any(|problem| problem.contains("orphan")),
            "{problems:?}"
        );
        // And the names the table accepts.
        for name in ["labels", "canteen_days", "a1"] {
            assert!(is_resource_name(name), "{name}");
        }
    }

    #[test]
    fn a_rule_asks_for_every_requirement_and_an_empty_one_allows_nothing() {
        let publish = ActionRule::new(AccessAction::Publish, &[EDIT_POSTS, PUBLISH_POSTS]);
        // ADR 0007 §2: a writer edits posts but does not publish them; a
        // supervisor does both.
        assert!(!publish.is_met_by(&account(&[Role::Writer], &[])));
        assert!(publish.is_met_by(&account(&[Role::Supervisor], &[])));
        // `publish posts` alone is not enough: publishing needs `edit posts`
        // too (ADR 0007 §1).
        assert!(!publish.is_met_by(&account(&[], &[Permission::PublishPosts])));
        assert!(publish.is_met_by(&account(&[Role::Writer], &[Permission::PublishPosts])));
        // Deny by default, whoever asks.
        let empty = ActionRule::new(AccessAction::Show, &[]);
        assert!(!empty.is_met_by(&account(&[Role::Admin], &Permission::ALL)));
        assert!(!empty.is_met_by(&AccountGrants::default()));
    }

    /// The access map over [`PROBE_TABLE`] as resource and action names.
    fn probe_map(grants: &AccountGrants) -> Vec<(&'static str, Vec<&'static str>)> {
        access_map(PROBE_TABLE, grants)
            .into_iter()
            .map(|(resource, actions)| {
                (
                    resource,
                    actions.into_iter().map(AccessAction::name).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn allows_asks_one_rule_of_one_row_and_refuses_what_no_row_lists() {
        let writer = account(&[Role::Writer], &[]);
        assert!(allows(
            PROBE_TABLE,
            "probe_posts",
            AccessAction::Edit,
            &writer
        ));
        // ADR 0007 §2: publishing needs `publish posts` too.
        assert!(!allows(
            PROBE_TABLE,
            "probe_posts",
            AccessAction::Publish,
            &writer
        ));
        // Deny by default: an action that the row does not list, and a
        // resource that no row names, are refused even to the admin role.
        let admin = account(&[Role::Admin], &Permission::ALL);
        assert!(!allows(
            PROBE_TABLE,
            "probe_events",
            AccessAction::Delete,
            &admin
        ));
        assert!(!allows(
            PROBE_TABLE,
            "probe_labels",
            AccessAction::List,
            &admin
        ));
        assert!(allows(
            PROBE_TABLE,
            "probe_account",
            AccessAction::Show,
            &writer
        ));
        assert!(!allows(
            PROBE_TABLE,
            "probe_events",
            AccessAction::Edit,
            &writer
        ));
    }

    #[test]
    fn the_access_map_lists_what_each_account_may_do() {
        // A writer: every post action but publish and purge, in the ADR's
        // order (not the row's), and the any-active-user resource.
        assert_eq!(
            probe_map(&account(&[Role::Writer], &[])),
            [
                ("probe_account", vec!["show"]),
                (
                    "probe_posts",
                    vec![
                        "list", "show", "create", "edit", "delete", "restore", "history"
                    ]
                ),
            ]
        );
        // A supervisor also publishes.
        assert_eq!(
            probe_map(&account(&[Role::Supervisor], &[]))[1],
            (
                "probe_posts",
                vec![
                    "list", "show", "create", "edit", "delete", "publish", "restore", "history"
                ]
            )
        );
        // A secretary sees the events, listed in the ADR's order.
        assert_eq!(
            probe_map(&account(&[Role::Secretary], &[])),
            [
                ("probe_account", vec!["show"]),
                ("probe_events", vec!["list", "edit"]),
            ]
        );
        // The admin role: every action of every row, purge included.
        let admin = access_map(PROBE_TABLE, &account(&[Role::Admin], &[]));
        for row in PROBE_TABLE {
            let every: BTreeSet<AccessAction> = row.rules.iter().map(|rule| rule.action).collect();
            assert_eq!(admin.get(row.resource), Some(&every), "{}", row.resource);
        }
        // Every permission as an extra grant: everything but purge, which
        // only the admin role gives (ADR 0007 §2).
        let granted = access_map(PROBE_TABLE, &account(&[], &Permission::ALL));
        assert!(!granted["probe_posts"].contains(&AccessAction::Purge));
        assert_eq!(granted["probe_posts"].len(), 8);
        // No role and no grant: only what any active user may do. A
        // resource without an allowed action is left out.
        assert_eq!(
            probe_map(&AccountGrants::default()),
            [("probe_account", vec!["show"])]
        );
        assert_eq!(
            access_map(&PROBE_TABLE[..2], &AccountGrants::default()),
            AccessMap::new()
        );
    }

    #[test]
    fn only_a_full_session_is_offered_the_account_s_access() {
        // A full session: the account's map, whatever it holds.
        for grants in [
            AccountGrants::default(),
            account(&[Role::Writer], &[]),
            account(&[Role::Admin], &Permission::ALL),
        ] {
            assert_eq!(
                session_access_map(SessionScope::Admin, PROBE_TABLE, &grants),
                access_map(PROBE_TABLE, &grants),
                "{grants:?}"
            );
        }
        // ADR 0006 §4: a password_change session reaches only the own
        // account's routes, and an mfa one no admin route, so neither is
        // offered anything, not even what any active user may do, and not
        // for the admin role with every grant.
        let everything = account(&[Role::Admin], &Permission::ALL);
        assert!(!access_map(PROBE_TABLE, &everything).is_empty());
        for scope in [SessionScope::PasswordChange, SessionScope::Mfa] {
            assert_eq!(
                session_access_map(scope, PROBE_TABLE, &everything),
                AccessMap::new(),
                "{scope:?}"
            );
            assert_eq!(
                session_access_map(scope, PROBE_TABLE, &AccountGrants::default()),
                AccessMap::new(),
                "{scope:?}"
            );
        }
    }

    #[test]
    fn the_application_table_gives_an_account_with_nothing_nothing() {
        // ADR 0007 §3: no role and no grant, so only the own account, which
        // is no ra-core resource.
        assert_eq!(
            access_map(RESOURCE_ACCESS, &AccountGrants::default()),
            AccessMap::new()
        );
        // And the admin role gets every action of every row.
        let admin = access_map(RESOURCE_ACCESS, &account(&[Role::Admin], &[]));
        for row in RESOURCE_ACCESS {
            assert_eq!(
                admin.get(row.resource).map(BTreeSet::len),
                Some(row.rules.len()),
                "{}",
                row.resource
            );
        }
    }

    /// Any requirement but [`Requirement::Public`], which no resource action
    /// carries.
    fn session_requirement() -> impl Strategy<Value = Requirement> {
        requirement().prop_filter("a resource action needs a session", |requirement| {
            requirement.needs_session()
        })
    }

    /// Any action.
    fn access_action() -> impl Strategy<Value = AccessAction> {
        proptest::sample::select(AccessAction::ALL.to_vec())
    }

    /// Any access table over three resource names, a name possibly twice,
    /// each rule with up to three requirements. The rows are leaked to get
    /// the `'static` slices of the real table; a test process ends soon.
    fn table() -> impl Strategy<Value = &'static [ResourceAccess]> {
        let rule = (
            access_action(),
            proptest::collection::vec(session_requirement(), 0..=3),
        )
            .prop_map(|(action, requires)| ActionRule::new(action, Vec::leak(requires)));
        let row = (
            proptest::sample::select(vec!["alpha", "beta", "gamma"]),
            proptest::collection::vec(rule, 0..=6),
        )
            .prop_map(|(resource, rules)| ResourceAccess {
                resource,
                rules: Vec::leak(rules),
            });
        proptest::collection::vec(row, 0..=4).prop_map(|rows| &*Vec::leak(rows))
    }

    proptest! {
        #[test]
        fn the_access_map_holds_exactly_the_rules_the_account_meets(
            table in table(),
            roles in roles(),
            grants in grants(),
        ) {
            let account = account(&roles, &grants);
            let map = access_map(table, &account);
            for (resource, actions) in &map {
                // Only resources of the table, never with an empty list.
                prop_assert!(table.iter().any(|row| row.resource == *resource));
                prop_assert!(!actions.is_empty(), "{}", resource);
            }
            for row in table {
                for rule in row.rules {
                    let expected = !rule.requires.is_empty()
                        && rule.requires.iter().all(|requirement| requirement.is_met_by(&account));
                    prop_assert_eq!(rule.is_met_by(&account), expected);
                    if expected {
                        prop_assert!(map[row.resource].contains(&rule.action));
                    }
                }
            }
            // An action in the map comes from a rule the account meets.
            for (resource, actions) in &map {
                for action in actions {
                    prop_assert!(table.iter().any(|row| {
                        row.resource == *resource
                            && row.rules.iter().any(|rule| {
                                rule.action == *action && rule.is_met_by(&account)
                            })
                    }), "{}/{}", resource, action);
                }
            }
        }

        #[test]
        fn allows_answers_what_the_access_map_holds(
            table in table(),
            roles in roles(),
            grants in grants(),
            resource in proptest::sample::select(vec!["alpha", "beta", "gamma", "delta"]),
            action in access_action(),
        ) {
            // One entry of the map, asked without the map; `delta` is in no
            // table, so it is always refused.
            let account = account(&roles, &grants);
            let map = access_map(table, &account);
            let expected = map.get(resource).is_some_and(|actions| actions.contains(&action));
            prop_assert_eq!(allows(table, resource, action, &account), expected);
        }

        #[test]
        fn the_week_save_writes_only_days_that_its_account_may_write(
            roles in roles(),
            grants in grants(),
        ) {
            // ADR 0007 §4: the week editor writes several days in one
            // request, and each day is checked against the `canteen_days`
            // row. The week save's own rule must imply each of the actions
            // that it takes there, so that an account that the route lets
            // in is never refused a day.
            let account = account(&roles, &grants);
            if allows(RESOURCE_ACCESS, "canteen_weeks", AccessAction::Edit, &account) {
                for action in [AccessAction::Create, AccessAction::Edit, AccessAction::Delete] {
                    prop_assert!(
                        allows(RESOURCE_ACCESS, "canteen_days", action, &account),
                        "{:?}", action
                    );
                }
            }
        }

        #[test]
        fn adding_a_role_or_a_grant_never_takes_an_action_away(
            table in table(),
            roles in roles(),
            grants in grants(),
            added_role in role(),
            added_grant in permission(),
        ) {
            let before = access_map(table, &account(&roles, &grants));
            let mut more_roles = roles.clone();
            more_roles.push(added_role);
            let mut more_grants = grants.clone();
            more_grants.push(added_grant);
            for after in [
                access_map(table, &account(&more_roles, &grants)),
                access_map(table, &account(&roles, &more_grants)),
            ] {
                for (resource, actions) in &before {
                    prop_assert!(actions.is_subset(&after[resource]), "{}", resource);
                }
            }
        }

        #[test]
        fn the_admin_role_gets_every_action_that_has_a_requirement(
            table in table(),
            roles in roles(),
            grants in grants(),
        ) {
            let mut roles = roles;
            roles.push(Role::Admin);
            let map = access_map(table, &account(&roles, &grants));
            for row in table {
                for rule in row.rules.iter().filter(|rule| !rule.requires.is_empty()) {
                    prop_assert!(map[row.resource].contains(&rule.action));
                }
            }
        }

        #[test]
        fn the_access_map_reads_only_what_the_requirements_read(
            table in table(),
            roles in roles(),
            grants in grants(),
        ) {
            // Two accounts with the same effective permissions and the same
            // admin flag get the same map, however they got them: the
            // admin UI receives only those two (ADR 0007 §7), and the case
            // table describes an account by them.
            let account = account(&roles, &grants);
            let effective: Vec<Permission> = account.effective().into_iter().collect();
            let admin_roles: &[Role] = if account.is_admin() { &[Role::Admin] } else { &[] };
            let flattened = self::account(admin_roles, &effective);
            prop_assert_eq!(access_map(table, &account), access_map(table, &flattened));
        }

        #[test]
        fn a_session_is_offered_its_account_s_map_only_in_full_scope(
            table in table(),
            roles in roles(),
            grants in grants(),
            scope in proptest::sample::select(vec![
                SessionScope::Admin,
                SessionScope::PasswordChange,
                SessionScope::Mfa,
            ]),
        ) {
            let account = account(&roles, &grants);
            let offered = session_access_map(scope, table, &account);
            if scope == SessionScope::Admin {
                prop_assert_eq!(offered, access_map(table, &account));
            } else {
                prop_assert!(offered.is_empty(), "{:?}: {:?}", scope, offered);
            }
        }

        #[test]
        fn from_name_knows_exactly_the_nine_actions(name in "\\PC{0,10}") {
            match AccessAction::from_name(&name) {
                Some(action) => prop_assert_eq!(action.name(), name.as_str()),
                None => prop_assert!(AccessAction::ALL.iter().all(|action| action.name() != name)),
            }
        }
    }
}
