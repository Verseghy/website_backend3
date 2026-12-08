//! Wire types of the admin accounts, „Felhasználók” (parity RBAC-02,
//! NEW-10).
//!
//! `GET /api/admin/users` answers a `ListResponse<UserResponse>`
//! (`super::list`), and `GET /api/admin/users/{id}` one [`UserResponse`].
//! The type is an allow-list: the password hash, the TOTP columns, the
//! recovery codes, `token_version` and the session key `pid` have no member
//! here, so no answer can carry them (ADR 0005, ADR 0011 §4).
//!
//! `POST /api/admin/users` and `PUT /api/admin/users/{id}` read a
//! [`UserRequest`] (the write contract of `super::write`) and answer the saved
//! account as a [`UserResponse`]. An address that another account has is
//! answered with `super::account::email_taken_envelope`, and a change of one's
//! own with [`own_email_envelope`].

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use super::{
    authz::{Permission, Role},
    error::{ErrorCode, ErrorEnvelope},
    write::deserialize_object,
};
use crate::domain::users::EMAIL_FIELD;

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

/// The body of an account save, `POST /api/admin/users` (create) and
/// `PUT /api/admin/users/{id}` (edit): the account's name and e-mail address.
///
/// Read only from a JSON object with exactly these two string members: any
/// other member, such as the record's `roles`, is refused, so send only these.
/// The server trims the name (1 to 191 characters) and the address (at most
/// 254). An edit of the signed-in account itself must send its address back as
/// it is.
// The doc comment above is exported into the TypeScript binding. Roles,
// grants, credentials and the state of an account have routes of their own.
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct UserRequest {
    /// The person's name.
    pub name: String,
    /// The address the person signs in with.
    pub email: String,
}

/// The members of a [`UserRequest`], read by serde's derive, which refuses any
/// other member.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UserFields {
    name: String,
    email: String,
}

impl<'de> Deserialize<'de> for UserRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let UserFields { name, email } = deserialize_object(
            deserializer,
            "a JSON object with the members name and email",
        )?;
        Ok(Self { name, email })
    }
}

/// The admin error envelope for a save in the user editor that changes the
/// e-mail address of the account that makes it (`403 user.own_email`,
/// `crate::domain::users::changes_own_email`).
///
/// `field` is `email`, so the form shows the message at that input.
#[must_use]
pub fn own_email_envelope() -> ErrorEnvelope {
    ErrorEnvelope {
        field: Some(EMAIL_FIELD.to_owned()),
        ..ErrorEnvelope::new(ErrorCode::UserOwnEmail)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{domain::users::NAME_FIELD, dtos::admin::write::UpdateRequest};

    #[test]
    fn a_request_is_exactly_the_name_and_the_address_as_sent() {
        let body = json!({NAME_FIELD: " Anna ", EMAIL_FIELD: " anna@example.test"});
        let request: UserRequest = serde_json::from_value(body.clone()).expect("valid");
        // Trimming and checking are the domain's.
        let expected = UserRequest {
            name: " Anna ".to_owned(),
            email: " anna@example.test".to_owned(),
        };
        assert_eq!(request, expected);
        let mut revert = body;
        revert["revert_of"] = json!(3);
        let update: UpdateRequest<UserRequest> = serde_json::from_value(revert).expect("a revert");
        assert_eq!((update.fields, update.revert_of), (expected, Some(3)));
    }

    #[test]
    fn a_request_refuses_every_other_member_and_shape() {
        // SHR-10: the rest of the record, and what no route writes.
        for extra in [
            "id",
            "active",
            "roles",
            "grants",
            "extra_permissions",
            "password",
            "password_hash",
            "token_version",
            "pid",
            "revert_of",
            "Email",
        ] {
            let mut body = json!({"name": "a", "email": "b"});
            body[extra] = json!(1);
            let error = serde_json::from_value::<UserRequest>(body).expect_err(extra);
            let expected = format!("unknown field `{extra}`");
            assert!(error.to_string().contains(&expected), "{error}");
        }
        for body in [
            r#"{"name":"a"}"#,
            r#"{"email":"b"}"#,
            r#"{"name":null,"email":"b"}"#,
            r#"{"name":"a","email":5}"#,
            r#"{"name":"a","email":"b","email":"c"}"#,
            r#"["a","b"]"#,
            "null",
        ] {
            assert!(serde_json::from_str::<UserRequest>(body).is_err(), "{body}");
        }
    }

    #[test]
    fn the_refusal_of_the_own_address_names_the_field() {
        let envelope = own_email_envelope();
        assert_eq!(envelope.error, ErrorCode::UserOwnEmail);
        assert_eq!(envelope.field.as_deref(), Some(EMAIL_FIELD));
        assert!(envelope.params.is_empty());
    }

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
