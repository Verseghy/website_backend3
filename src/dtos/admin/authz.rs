//! Wire types of roles, permissions and access actions (ADR 0007 §1, §2,
//! §7).
//!
//! The admin UI receives an account's roles, effective permissions and access
//! map in `/auth/me` ([`super::auth::MeResponse`]), the four roles in
//! `GET /api/admin/roles` ([`RoleResponse`]), the sixteen permissions in
//! `GET /api/admin/permissions` ([`PermissionResponse`]), and an account's
//! roles and extra grants in the user editor, which also sends them back
//! (`super::users`). The values are the identifiers of `crate::domain::authz`,
//! in English exactly as stored (`edit posts`, `writer`) or as ra-core names
//! them (`list`), because identifiers stay in English and the admin shows
//! Hungarian labels for them (ADR 0021 §6).
//!
//! Domain types never derive ts-rs (ADR 0008 rule 6), so these enums mirror
//! the domain's and convert from them, and back where the admin sends them,
//! with an exhaustive `match`: a new domain variant does not compile until it
//! has its wire variant, and the tests below hold every wire spelling equal to
//! the domain's identifier.
//! The admin's runtime check of these values (`admin/src/auth/authz.ts`)
//! is typed against the generated unions in the same way.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::domain::authz;

/// A permission identifier (ADR 0007 §1), as `user_permissions` stores it.
// The doc comments here are exported into the TypeScript binding. Each
// variant names its spelling: `rename_all` cannot write the spaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub enum Permission {
    /// Posts.
    #[serde(rename = "edit posts")]
    EditPosts,
    /// Publishing posts and writing published ones, with `edit posts`.
    #[serde(rename = "publish posts")]
    PublishPosts,
    /// Labels.
    #[serde(rename = "edit labels")]
    EditLabels,
    /// Authors.
    #[serde(rename = "edit authors")]
    EditAuthors,
    /// Events.
    #[serde(rename = "edit events")]
    EditEvents,
    /// Dishes and canteen days.
    #[serde(rename = "edit canteens")]
    EditCanteens,
    /// Colleagues.
    #[serde(rename = "edit colleagues")]
    EditColleagues,
    /// Users, and the roles and permissions lists.
    #[serde(rename = "edit users")]
    EditUsers,
    /// Pages.
    #[serde(rename = "edit pages")]
    EditPages,
    /// Menu items.
    #[serde(rename = "edit menu")]
    EditMenu,
    /// The media library.
    #[serde(rename = "manage media")]
    ManageMedia,
    /// The global activity log and the global trash.
    #[serde(rename = "view logs")]
    ViewLogs,
    /// Home-page notices.
    #[serde(rename = "edit notices")]
    EditNotices,
    /// Partner banners.
    #[serde(rename = "edit banners")]
    EditBanners,
    /// The site settings.
    #[serde(rename = "edit site settings")]
    EditSiteSettings,
    /// Diáktoll issues.
    #[serde(rename = "edit diaktoll")]
    EditDiaktoll,
}

impl From<authz::Permission> for Permission {
    /// The wire spelling of a domain permission.
    ///
    /// - `permission`: the domain value.
    fn from(permission: authz::Permission) -> Self {
        match permission {
            authz::Permission::EditPosts => Self::EditPosts,
            authz::Permission::PublishPosts => Self::PublishPosts,
            authz::Permission::EditLabels => Self::EditLabels,
            authz::Permission::EditAuthors => Self::EditAuthors,
            authz::Permission::EditEvents => Self::EditEvents,
            authz::Permission::EditCanteens => Self::EditCanteens,
            authz::Permission::EditColleagues => Self::EditColleagues,
            authz::Permission::EditUsers => Self::EditUsers,
            authz::Permission::EditPages => Self::EditPages,
            authz::Permission::EditMenu => Self::EditMenu,
            authz::Permission::ManageMedia => Self::ManageMedia,
            authz::Permission::ViewLogs => Self::ViewLogs,
            authz::Permission::EditNotices => Self::EditNotices,
            authz::Permission::EditBanners => Self::EditBanners,
            authz::Permission::EditSiteSettings => Self::EditSiteSettings,
            authz::Permission::EditDiaktoll => Self::EditDiaktoll,
        }
    }
}

impl From<Permission> for authz::Permission {
    /// The domain permission that a request names.
    ///
    /// - `permission`: the wire value.
    fn from(permission: Permission) -> Self {
        match permission {
            Permission::EditPosts => Self::EditPosts,
            Permission::PublishPosts => Self::PublishPosts,
            Permission::EditLabels => Self::EditLabels,
            Permission::EditAuthors => Self::EditAuthors,
            Permission::EditEvents => Self::EditEvents,
            Permission::EditCanteens => Self::EditCanteens,
            Permission::EditColleagues => Self::EditColleagues,
            Permission::EditUsers => Self::EditUsers,
            Permission::EditPages => Self::EditPages,
            Permission::EditMenu => Self::EditMenu,
            Permission::ManageMedia => Self::ManageMedia,
            Permission::ViewLogs => Self::ViewLogs,
            Permission::EditNotices => Self::EditNotices,
            Permission::EditBanners => Self::EditBanners,
            Permission::EditSiteSettings => Self::EditSiteSettings,
            Permission::EditDiaktoll => Self::EditDiaktoll,
        }
    }
}

/// A role (ADR 0007 §2), by its name in `roles`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../admin/src/bindings/")]
pub enum Role {
    /// Writes posts, with labels, authors and media.
    Writer,
    /// Events, the canteen and colleagues.
    Secretary,
    /// A writer who also publishes.
    Supervisor,
    /// Every permission, and what only the admin role unlocks.
    Admin,
}

impl From<authz::Role> for Role {
    /// The wire spelling of a domain role.
    ///
    /// - `role`: the domain value.
    fn from(role: authz::Role) -> Self {
        match role {
            authz::Role::Writer => Self::Writer,
            authz::Role::Secretary => Self::Secretary,
            authz::Role::Supervisor => Self::Supervisor,
            authz::Role::Admin => Self::Admin,
        }
    }
}

impl From<Role> for authz::Role {
    /// The domain role that a request names.
    ///
    /// - `role`: the wire value.
    fn from(role: Role) -> Self {
        match role {
            Role::Writer => Self::Writer,
            Role::Secretary => Self::Secretary,
            Role::Supervisor => Self::Supervisor,
            Role::Admin => Self::Admin,
        }
    }
}

/// An action the admin UI checks on an ra-core resource (ADR 0007 §7):
/// ra-core's `list`, `show`, `create`, `edit` and `delete`, and backend3's
/// `publish`, `restore`, `purge` and `history`.
// Exported doc comments here and on the variants. The name keeps the
// binding apart from the activity log's actions (ADR 0011 §5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../admin/src/bindings/")]
pub enum AccessAction {
    /// The list screen and the sidebar entry.
    List,
    /// One record, read only.
    Show,
    /// A new record.
    Create,
    /// An update of a record.
    Edit,
    /// The soft delete into the trash.
    Delete,
    /// Publishing and unpublishing.
    Publish,
    /// Restoring from the trash.
    Restore,
    /// Permanent delete from the trash (the admin role only).
    Purge,
    /// One record's history.
    History,
}

impl From<authz::AccessAction> for AccessAction {
    /// The wire spelling of a domain action.
    ///
    /// - `action`: the domain value.
    fn from(action: authz::AccessAction) -> Self {
        match action {
            authz::AccessAction::List => Self::List,
            authz::AccessAction::Show => Self::Show,
            authz::AccessAction::Create => Self::Create,
            authz::AccessAction::Edit => Self::Edit,
            authz::AccessAction::Delete => Self::Delete,
            authz::AccessAction::Publish => Self::Publish,
            authz::AccessAction::Restore => Self::Restore,
            authz::AccessAction::Purge => Self::Purge,
            authz::AccessAction::History => Self::History,
        }
    }
}

/// A role in the roles list (`GET /api/admin/roles`): what it grants, and how
/// many accounts hold it.
// The doc comments here and on the fields are exported into the TypeScript
// binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct RoleResponse {
    /// The role's id, kept from backend1.
    #[ts(type = "number")]
    pub id: i64,
    /// The role.
    pub name: Role,
    /// The permissions the role grants, in the order of ADR 0007 §1.
    pub permissions: Vec<Permission>,
    /// How many accounts hold the role, deactivated ones included; trashed
    /// and anonymised accounts are not counted.
    #[ts(type = "number")]
    pub user_count: u64,
}

impl RoleResponse {
    /// The list's row of `role`.
    ///
    /// - `role`: the role, whose permissions the code defines.
    /// - `user_count`: how many live accounts hold it.
    #[must_use]
    pub fn new(role: authz::Role, user_count: u64) -> Self {
        Self {
            id: role.id(),
            name: role.into(),
            permissions: role.permissions().iter().copied().map(Into::into).collect(),
            user_count,
        }
    }
}

/// A permission in the permissions list (`GET /api/admin/permissions`): the
/// roles that grant it, and how many accounts hold it as an extra grant.
// The doc comments here and on the fields are exported into the TypeScript
// binding. ra-core needs an `id` on every record, and no table gives a
// permission a number, so the identifier is the id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct PermissionResponse {
    /// The permission; its identifier is the record's id.
    pub id: Permission,
    /// The roles that grant the permission, in id order.
    pub roles: Vec<Role>,
    /// How many accounts hold the permission as an extra grant, whatever
    /// their roles give them, deactivated ones included; trashed and
    /// anonymised accounts are not counted.
    #[ts(type = "number")]
    pub extra_user_count: u64,
}

impl PermissionResponse {
    /// The list's row of `permission`.
    ///
    /// - `permission`: the permission, whose granting roles the code
    ///   defines.
    /// - `extra_user_count`: how many live accounts hold it as an extra
    ///   grant.
    #[must_use]
    pub fn new(permission: authz::Permission, extra_user_count: u64) -> Self {
        Self {
            id: permission.into(),
            roles: permission
                .granting_roles()
                .into_iter()
                .map(Into::into)
                .collect(),
            extra_user_count,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn every_permission_is_sent_and_read_as_its_stored_identifier() {
        for permission in authz::Permission::ALL {
            let name = json!(permission.name());
            assert_eq!(
                serde_json::to_value(Permission::from(permission)).expect("serializes"),
                name
            );
            let read: Permission = serde_json::from_value(name).expect("a known name");
            assert_eq!(authz::Permission::from(read), permission);
        }
    }

    #[test]
    fn every_role_is_sent_and_read_as_its_stored_name() {
        for role in authz::Role::ALL {
            let name = json!(role.name());
            assert_eq!(
                serde_json::to_value(Role::from(role)).expect("serializes"),
                name
            );
            let read: Role = serde_json::from_value(name).expect("a known name");
            assert_eq!(authz::Role::from(read), role);
        }
    }

    #[test]
    fn every_access_action_is_sent_as_its_domain_name() {
        for action in authz::AccessAction::ALL {
            assert_eq!(
                serde_json::to_value(AccessAction::from(action)).expect("serializes"),
                json!(action.name()),
                "{action}"
            );
        }
        // The wire enum keeps the domain's order, which the access map's
        // lists follow.
        let wire: Vec<AccessAction> = authz::AccessAction::ALL
            .into_iter()
            .map(AccessAction::from)
            .collect();
        assert!(wire.is_sorted());
    }

    #[test]
    fn a_role_is_sent_with_its_permissions_and_its_user_count() {
        assert_eq!(
            serde_json::to_value(RoleResponse::new(authz::Role::Secretary, 3)).expect("serializes"),
            json!({
                "id": 2,
                "name": "secretary",
                "permissions": ["edit events", "edit canteens", "edit colleagues"],
                "user_count": 3,
            })
        );
    }

    #[test]
    fn a_permission_is_sent_with_its_roles_and_its_extra_grant_count() {
        assert_eq!(
            serde_json::to_value(PermissionResponse::new(authz::Permission::PublishPosts, 1))
                .expect("serializes"),
            json!({
                "id": "publish posts",
                "roles": ["supervisor", "admin"],
                "extra_user_count": 1,
            })
        );
    }

    #[test]
    fn the_list_rows_have_no_bigint_in_typescript() {
        // ADR 0005 §3: no 64-bit integer becomes a `bigint`.
        let config = ts_rs::Config::default();
        for declaration in [
            RoleResponse::decl(&config),
            PermissionResponse::decl(&config),
        ] {
            assert!(declaration.contains("user_count: number"), "{declaration}");
            assert!(!declaration.contains("bigint"), "{declaration}");
        }
    }

    #[test]
    fn typescript_declarations() {
        let config = ts_rs::Config::default();
        let actions: Vec<String> = authz::AccessAction::ALL
            .iter()
            .map(|action| format!("\"{}\"", action.name()))
            .collect();
        assert_eq!(
            AccessAction::decl(&config),
            format!("type AccessAction = {};", actions.join(" | "))
        );
        let names: Vec<String> = authz::Permission::ALL
            .iter()
            .map(|permission| format!("\"{}\"", permission.name()))
            .collect();
        assert_eq!(
            Permission::decl(&config),
            format!("type Permission = {};", names.join(" | "))
        );
        assert_eq!(
            Role::decl(&config),
            r#"type Role = "writer" | "secretary" | "supervisor" | "admin";"#
        );
    }
}
