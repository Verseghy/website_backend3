//! Wire types of the admin accounts, „Felhasználók” (parity RBAC-02,
//! NEW-10).
//!
//! `GET /api/admin/users` answers a `ListResponse<UserResponse>`
//! (`super::list`), and `GET /api/admin/users/{id}` one [`UserResponse`].
//! The type is an allow-list: the password hash, the TOTP columns, the
//! recovery codes, `token_version` and the session key `pid` have no member
//! here, so no answer can carry them (ADR 0005, ADR 0011 §4).

use chrono::{DateTime, Utc};
use serde::Serialize;
use ts_rs::TS;

use super::authz::{Permission, Role};

/// An account as the account list and the account's own page show it.
///
/// Its field names are the ones the account list sorts on (`sort=name`,
/// `sort=email`, `sort=active`, `sort=last_login_at`, `sort=id`).
// The doc comments here and on the fields are exported into the TypeScript
// binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct UserResponse {
    /// The account's id.
    #[ts(type = "number")]
    pub id: i64,
    /// The person's name.
    pub name: String,
    /// The address the person signs in with.
    pub email: String,
    /// The account's roles, in the order of ADR 0007 §2.
    pub roles: Vec<Role>,
    /// The permissions the account was given beside its roles, in the order
    /// of ADR 0007 §1.
    pub extra_permissions: Vec<Permission>,
    /// Whether the account may sign in; `false` for a deactivated one.
    pub active: bool,
    /// The last sign-in, as an RFC 3339 instant in UTC; `null` when the
    /// account has never signed in to backend3.
    #[ts(type = "string | null")]
    pub last_login_at: Option<DateTime<Utc>>,
    /// When the account was moved to the trash, as an RFC 3339 instant in
    /// UTC; `null` for a live account. The list holds live accounts only.
    #[ts(type = "string | null")]
    pub deleted_at: Option<DateTime<Utc>>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn an_account_serializes_its_allow_listed_members_only() {
        let at = |text: &str| text.parse::<DateTime<Utc>>().expect("RFC 3339");
        let account = UserResponse {
            id: 7,
            name: "Próba Szerkesztő".to_owned(),
            email: "proba@example.test".to_owned(),
            roles: vec![Role::Writer],
            extra_permissions: vec![Permission::ViewLogs],
            active: true,
            last_login_at: Some(at("2026-10-24T12:05:00Z")),
            deleted_at: None,
        };
        assert_eq!(
            serde_json::to_value(account).expect("serializes"),
            json!({
                "id": 7,
                "name": "Próba Szerkesztő",
                "email": "proba@example.test",
                "roles": ["writer"],
                "extra_permissions": ["view logs"],
                "active": true,
                "last_login_at": "2026-10-24T12:05:00Z",
                "deleted_at": null,
            })
        );
    }

    #[test]
    fn the_instants_are_nullable_strings_in_typescript() {
        let declaration = UserResponse::decl(&ts_rs::Config::default());
        for member in ["last_login_at", "deleted_at"] {
            assert!(
                declaration.contains(&format!("{member}: string | null")),
                "{declaration}"
            );
        }
    }
}
