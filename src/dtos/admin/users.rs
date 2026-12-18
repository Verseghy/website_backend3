//! Wire types of the admin accounts, „Felhasználók” (parity RBAC-02,
//! NEW-10).
//!
//! `GET /api/admin/users` answers a `ListResponse<UserResponse>`
//! (`super::list`), and `GET /api/admin/users/{id}` one [`UserResponse`].
//! The type is an allow-list: the password hash, the TOTP secret and its last
//! used step, the recovery codes, `token_version` and the session key `pid`
//! have no member here, so no answer can carry them (ADR 0005, ADR 0011 §4).
//! Of two-factor sign-in it says only whether it is on (`totp_enabled`), which
//! the account page needs for its reset.
//!
//! `POST /api/admin/users` reads a [`UserRequest`] and
//! `PUT /api/admin/users/{id}` a [`UserEditRequest`], which also holds the
//! roles and the extra grants (the write contract of `super::write`); both
//! answer the saved account as a [`UserResponse`]. An address that another
//! account has is answered with `super::account::email_taken_envelope`, a
//! change of one's own with [`own_email_envelope`], and a change of the roles
//! or the grants that a guard of ADR 0007 §6 refuses with
//! [`grant_refusal_envelope`].
//!
//! `POST /api/admin/users/{id}/deactivate` and `.../activate` read a
//! `super::write::VersionRequest`, the version of the account that the editor
//! saw (ADR 0064), and answer the account, or the guard that refuses the change
//! ([`state_refusal_envelope`]). `POST /api/admin/users/bulk-deactivate` reads
//! and answers what a resource's bulk delete does (`super::trash`).
//!
//! `POST /api/admin/users/{id}/totp-reset` reads no body: an account event
//! states no version (ADR 0064). It answers the account, with two-factor off,
//! or the guard that refuses the reset ([`two_factor_reset_refusal_envelope`]).
//!
//! `DELETE /api/admin/users/{id}` and `POST /api/admin/users/{id}/restore`
//! answer the account too, or the same guards' refusal, and the bulk delete
//! and restore of the list are `super::trash`'s. The list of the trash
//! (`trashed=true`) sends each account with `deleted`, when and by whom it was
//! deleted; no other answer has the member.
//!
//! `GET /api/admin/users/{id}/sign-in-lock` answers the account's sign-in lock
//! as a [`SignInLockResponse`], and `POST /api/admin/users/{id}/unlock`, which
//! reads no body, the same after it has cleared the lock, or the guard that
//! refuses it ([`unlock_refusal_envelope`]). The lock is a read of its own, not
//! a member of [`UserResponse`]: every answer of that shape would have to read
//! the sign-in throttle, the list's rows included, and an answer without it
//! would put an account's page in ra-core's cache with a wrong lock.

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use super::{
    authz::{Permission, Role},
    error::{ErrorCode, ErrorEnvelope},
    trash::DeletionResponse,
    write::deserialize_object,
};
use crate::domain::{
    authz::{
        AccountGrants, GrantGuard, GrantList, GrantRefusal, StateGuard, TwoFactorResetGuard,
        UnlockGuard,
    },
    throttle::Locked,
    users::{EMAIL_FIELD, EXTRA_PERMISSIONS_FIELD, ROLES_FIELD},
};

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
    /// Whether two-factor sign-in is on, so that a sign-in asks for a code
    /// after the password (ADR 0006 §6). A set-up that no code has confirmed
    /// yet does not count. The account page offers its reset only while it is
    /// on.
    pub totp_enabled: bool,
    /// The last sign-in, as an RFC 3339 instant in UTC; `null` when the
    /// account has never signed in to backend3.
    #[ts(type = "string | null")]
    pub last_login_at: Option<DateTime<Utc>>,
    /// When the account was moved to the trash, as an RFC 3339 instant in
    /// UTC; `null` for a live account. The list holds live accounts only,
    /// unless it shows the trash.
    #[ts(type = "string | null")]
    pub deleted_at: Option<DateTime<Utc>>,
    /// The version of the record that this answer shows, its `updated_at` as an
    /// RFC 3339 instant in UTC: an update and an activation or deactivation
    /// of the account send it back unchanged as `version` (ADR 0064). Compare
    /// it only for equality, as text.
    #[ts(type = "string")]
    pub version: DateTime<Utc>,
    /// When and by whom it was deleted: only in the list of the trash.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub deleted: Option<DeletionResponse>,
}

/// An account's sign-in lock, „Bejelentkezési zárolás”: whether failed
/// sign-ins lock its e-mail address now, and until when (ADR 0023 §3).
///
/// Only the account's own lock: a client address whose failures fill its
/// window stays locked for every account, and clearing the account's lock
/// leaves it so.
// The doc comments here and on the field are exported into the TypeScript
// binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct SignInLockResponse {
    /// When the lock ends, as an RFC 3339 instant in UTC; `null` when the
    /// account is not locked. From that instant on the account may sign in
    /// again, and the next failures lock it for longer.
    #[ts(type = "string | null")]
    pub locked_until: Option<DateTime<Utc>>,
}

impl From<Option<Locked>> for SignInLockResponse {
    /// The wire form of the lock that runs, if any.
    ///
    /// - `locked`: the lock, from the throttle's rules over the stored
    ///   counter.
    fn from(locked: Option<Locked>) -> Self {
        Self {
            locked_until: locked.map(|locked| locked.until),
        }
    }
}

/// The body of a new account, `POST /api/admin/users`: its name and e-mail
/// address. It starts without a role or an extra permission.
///
/// Read only from a JSON object with exactly these two string members: any
/// other member, such as `roles`, is refused, so send only these. The server
/// trims the name (1 to 191 characters) and the address (at most 254).
// The doc comment above is exported into the TypeScript binding.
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

/// The body of an account edit, `PUT /api/admin/users/{id}`: its name, its
/// e-mail address and everything it was given.
///
/// Read only from a JSON object with exactly these members: any other member
/// of the record is refused, so send only these. The server trims the two
/// texts, as for a new account. Both lists replace the stored ones, so send
/// back what stays. An edit of the signed-in account itself must send its
/// address, roles and extra permissions back as they are.
// The doc comments here and on the fields are exported into the TypeScript
// binding. The credentials and the state of an account have routes of their
// own. A list is required, not optional: a body that forgot one must not take
// everything away, nor leave a revert half done.
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct UserEditRequest {
    /// The person's name.
    pub name: String,
    /// The address the person signs in with.
    pub email: String,
    /// The roles the account is to hold, in any order.
    pub roles: BTreeSet<Role>,
    /// The permissions the account is to hold beside its roles, in any order.
    pub extra_permissions: BTreeSet<Permission>,
}

impl UserEditRequest {
    /// What the account is to hold, in the domain's words.
    #[must_use]
    pub fn grants(&self) -> AccountGrants {
        AccountGrants {
            roles: self.roles.iter().copied().map(Into::into).collect(),
            extra: self
                .extra_permissions
                .iter()
                .copied()
                .map(Into::into)
                .collect(),
        }
    }
}

/// The members of a [`UserEditRequest`], read as [`UserFields`] are. serde
/// refuses a role or a permission that does not exist.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UserEditFields {
    name: String,
    email: String,
    roles: BTreeSet<Role>,
    extra_permissions: BTreeSet<Permission>,
}

impl<'de> Deserialize<'de> for UserEditRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let UserEditFields {
            name,
            email,
            roles,
            extra_permissions,
        } = deserialize_object(
            deserializer,
            "a JSON object with the members name, email, roles and extra_permissions",
        )?;
        Ok(Self {
            name,
            email,
            roles,
            extra_permissions,
        })
    }
}

/// The admin error envelope of a change of an account's roles or extra grants
/// that a guard of ADR 0007 §6 refuses: a `403` with the guard's own code
/// (§5).
///
/// - `refusal`: the guard, and the list whose change it refused. `field` names
///   that list, so the form shows the message at its checklist.
#[must_use]
pub fn grant_refusal_envelope(refusal: GrantRefusal) -> ErrorEnvelope {
    let code = match refusal.guard {
        GrantGuard::OwnAccount => ErrorCode::UserOwnGrants,
        GrantGuard::AdminRole => ErrorCode::UserAdminRole,
        GrantGuard::NotHeld => ErrorCode::UserGrantNotHeld,
        GrantGuard::LastAdmin => ErrorCode::UserLastAdmin,
    };
    let field = match refusal.list {
        GrantList::Roles => ROLES_FIELD,
        GrantList::Extra => EXTRA_PERMISSIONS_FIELD,
    };
    ErrorEnvelope {
        field: Some(field.to_owned()),
        ..ErrorEnvelope::new(code)
    }
}

/// The admin error envelope of a deactivation, an activation, a delete or a
/// restore that a guard of ADR 0007 §6 refuses: a `403` with the guard's own
/// code. It has no `field`, because no input asked for it.
///
/// - `guard`: the guard.
#[must_use]
pub fn state_refusal_envelope(guard: StateGuard) -> ErrorEnvelope {
    ErrorEnvelope::new(match guard {
        StateGuard::OwnAccount => ErrorCode::UserOwnState,
        StateGuard::AdminAccount => ErrorCode::UserAdminAccount,
        StateGuard::LastAdmin => ErrorCode::UserLastAdmin,
    })
}

/// The admin error envelope of „Zárolás feloldása” that a guard of
/// `check_unlock` refuses: a `403` with the guard's own code. It has no
/// `field`, because no input asked for it.
///
/// - `guard`: the guard.
#[must_use]
pub fn unlock_refusal_envelope(guard: UnlockGuard) -> ErrorEnvelope {
    ErrorEnvelope::new(match guard {
        UnlockGuard::OwnAccount => ErrorCode::UserOwnUnlock,
        UnlockGuard::AdminAccount => ErrorCode::UserAdminUnlock,
        UnlockGuard::MoreRights => ErrorCode::UserMoreRightsUnlock,
    })
}

/// The admin error envelope of a two-factor reset that a guard refuses
/// (`crate::domain::authz::check_two_factor_reset`): a `403` with the guard's
/// own code, `user.own_totp_reset`, `user.admin_account` or
/// `user.more_rights`, the last two shared with a credential's refusal. It
/// has no `field`, because no input asked for it.
///
/// - `guard`: the guard.
#[must_use]
pub fn two_factor_reset_refusal_envelope(guard: TwoFactorResetGuard) -> ErrorEnvelope {
    ErrorEnvelope::new(match guard {
        TwoFactorResetGuard::OwnAccount => ErrorCode::UserOwnTotpReset,
        TwoFactorResetGuard::AdminAccount => ErrorCode::UserAdminAccount,
        TwoFactorResetGuard::MoreRights => ErrorCode::UserMoreRights,
    })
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
    use crate::{
        domain::{authz, users::NAME_FIELD},
        dtos::admin::{history::ActorResponse, write::UpdateRequest},
    };

    #[test]
    fn a_request_is_exactly_the_name_and_the_address_as_sent() {
        let body = json!({NAME_FIELD: " Anna ", EMAIL_FIELD: " anna@example.test"});
        let request: UserRequest = serde_json::from_value(body).expect("valid");
        // Trimming and checking are the domain's.
        let expected = UserRequest {
            name: " Anna ".to_owned(),
            email: " anna@example.test".to_owned(),
        };
        assert_eq!(request, expected);
    }

    #[test]
    fn an_edit_also_holds_both_lists_as_sets() {
        let update: UpdateRequest<UserEditRequest> = serde_json::from_value(json!({
            NAME_FIELD: " Anna ",
            EMAIL_FIELD: "anna@example.test",
            ROLES_FIELD: ["secretary", "writer", "secretary"],
            EXTRA_PERMISSIONS_FIELD: ["view logs"],
            "revert_of": 3,
            "version": "2026-12-09T08:00:00.000001Z",
        }))
        .expect("a revert");
        assert_eq!(update.revert_of, Some(3));
        assert_eq!(
            update.based_on.version().to_rfc3339(),
            "2026-12-09T08:00:00.000001+00:00"
        );
        assert!(!update.based_on.overwrites());
        assert_eq!(update.fields.name, " Anna ");
        assert_eq!(update.fields.email, "anna@example.test");
        assert_eq!(
            update.fields.grants(),
            AccountGrants {
                roles: [authz::Role::Writer, authz::Role::Secretary].into(),
                extra: [authz::Permission::ViewLogs].into(),
            }
        );
    }

    #[test]
    fn an_edit_refuses_a_missing_list_an_unknown_name_and_every_other_member() {
        let valid = json!({"name": "a", "email": "b", "roles": [], "extra_permissions": []});
        assert!(serde_json::from_value::<UserEditRequest>(valid.clone()).is_ok());
        for member in ["name", "email", "roles", "extra_permissions"] {
            let mut body = valid.clone();
            body.as_object_mut().expect("an object").remove(member);
            assert!(
                serde_json::from_value::<UserEditRequest>(body).is_err(),
                "without {member}"
            );
        }
        for (member, value) in [
            ("roles", json!(["Writer"])),
            ("roles", json!(["edit posts"])),
            ("roles", json!([4])),
            ("roles", json!(null)),
            ("extra_permissions", json!(["edit newsletter"])),
            ("extra_permissions", json!("view logs")),
            ("grants", json!([])),
            ("active", json!(true)),
            ("password_hash", json!("x")),
        ] {
            let mut body = valid.clone();
            body[member] = value;
            assert!(
                serde_json::from_value::<UserEditRequest>(body.clone()).is_err(),
                "{body}"
            );
        }
        assert!(serde_json::from_str::<UserEditRequest>(r#"["a","b",[],[]]"#).is_err());
    }

    #[test]
    fn each_guard_has_a_code_of_its_own_at_the_refused_list() {
        for (guard, code) in [
            (GrantGuard::OwnAccount, ErrorCode::UserOwnGrants),
            (GrantGuard::AdminRole, ErrorCode::UserAdminRole),
            (GrantGuard::NotHeld, ErrorCode::UserGrantNotHeld),
            (GrantGuard::LastAdmin, ErrorCode::UserLastAdmin),
        ] {
            for (list, field) in [
                (GrantList::Roles, ROLES_FIELD),
                (GrantList::Extra, EXTRA_PERMISSIONS_FIELD),
            ] {
                let envelope = grant_refusal_envelope(GrantRefusal { guard, list });
                assert_eq!(envelope.error, code);
                assert_eq!(envelope.field.as_deref(), Some(field));
                assert!(envelope.params.is_empty());
            }
        }
    }

    #[test]
    fn a_refused_state_change_has_the_guard_s_code_and_no_field() {
        for (guard, code) in [
            (StateGuard::OwnAccount, ErrorCode::UserOwnState),
            (StateGuard::AdminAccount, ErrorCode::UserAdminAccount),
            (StateGuard::LastAdmin, ErrorCode::UserLastAdmin),
        ] {
            assert_eq!(state_refusal_envelope(guard), ErrorEnvelope::new(code));
        }
    }

    #[test]
    fn a_refused_two_factor_reset_has_the_guard_s_code_and_no_field() {
        for (guard, code) in [
            (TwoFactorResetGuard::OwnAccount, ErrorCode::UserOwnTotpReset),
            (
                TwoFactorResetGuard::AdminAccount,
                ErrorCode::UserAdminAccount,
            ),
            (TwoFactorResetGuard::MoreRights, ErrorCode::UserMoreRights),
        ] {
            assert_eq!(
                two_factor_reset_refusal_envelope(guard),
                ErrorEnvelope::new(code)
            );
        }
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
    fn a_refused_unlock_has_its_guard_s_own_code_and_no_field() {
        assert_eq!(
            unlock_refusal_envelope(UnlockGuard::OwnAccount),
            ErrorEnvelope::new(ErrorCode::UserOwnUnlock)
        );
        assert_eq!(
            unlock_refusal_envelope(UnlockGuard::AdminAccount),
            ErrorEnvelope::new(ErrorCode::UserAdminUnlock)
        );
        assert_eq!(
            unlock_refusal_envelope(UnlockGuard::MoreRights),
            ErrorEnvelope::new(ErrorCode::UserMoreRightsUnlock)
        );
        // Not the codes of the other account actions on one's own or an
        // admin's account, or of a credential for an account with more
        // rights, whose messages speak of those actions.
        assert_ne!(ErrorCode::UserOwnUnlock, ErrorCode::UserOwnCredential);
        assert_ne!(ErrorCode::UserOwnUnlock, ErrorCode::UserOwnState);
        assert_ne!(ErrorCode::UserAdminUnlock, ErrorCode::UserAdminAccount);
        assert_ne!(ErrorCode::UserMoreRightsUnlock, ErrorCode::UserMoreRights);
    }

    #[test]
    fn a_lock_is_its_end_or_null() {
        let until = "2026-12-10T08:04:00Z"
            .parse::<DateTime<Utc>>()
            .expect("RFC 3339");
        let locked = SignInLockResponse::from(Some(Locked { until }));
        assert_eq!(
            serde_json::to_value(locked).expect("serializes"),
            json!({"locked_until": "2026-12-10T08:04:00Z"})
        );
        let none = SignInLockResponse::from(None);
        assert_eq!(
            serde_json::to_value(none).expect("serializes"),
            json!({"locked_until": null})
        );
        let declaration = SignInLockResponse::decl(&ts_rs::Config::default());
        assert!(
            declaration.contains("locked_until: string | null"),
            "{declaration}"
        );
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
            totp_enabled: true,
            last_login_at: Some(at("2026-10-24T12:05:00Z")),
            deleted_at: None,
            version: at("2026-12-09T08:15:30.000001Z"),
            deleted: None,
        };
        let mut stored = json!({
            "id": 7,
            "name": "Próba Szerkesztő",
            "email": "proba@example.test",
            "roles": ["writer"],
            "extra_permissions": ["view logs"],
            "active": true,
            "totp_enabled": true,
            "last_login_at": "2026-10-24T12:05:00Z",
            "deleted_at": null,
            "version": "2026-12-09T08:15:30.000001Z",
        });
        assert_eq!(serde_json::to_value(&account).expect("serializes"), stored);

        // The list of the trash adds when and by whom.
        let trashed = UserResponse {
            active: false,
            deleted_at: Some(at("2026-11-15T08:30:00Z")),
            deleted: Some(DeletionResponse {
                at: at("2026-11-15T08:30:00Z"),
                by: ActorResponse::System,
            }),
            ..account
        };
        stored["active"] = json!(false);
        stored["deleted_at"] = json!("2026-11-15T08:30:00Z");
        stored["deleted"] = json!({"at": "2026-11-15T08:30:00Z", "by": {"kind": "system"}});
        assert_eq!(serde_json::to_value(&trashed).expect("serializes"), stored);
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
