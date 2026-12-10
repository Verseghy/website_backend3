//! Wire types of the browser sign-in, `POST /api/admin/auth/login`
//! (ADR 0006 §4), and of its TOTP step, `POST /api/admin/auth/totp`
//! ([`LoginTotpRequest`]), of the scripts' sign-in, `POST /api/admin/auth/token`
//! (ADR 0006 §3), of the signed-in account, `GET /api/admin/auth/me`
//! (ADR 0007 §7), and of the own password change,
//! `POST /api/admin/auth/change-password` (ADR 0006 §6).
//!
//! The sign-in response names the next step of the sign-in and never carries
//! the session token: the token travels only in the `HttpOnly` session cookie
//! (ADR 0006 §3, "The browser login endpoint never returns the token in the
//! response body"). A script's sign-in is the one answer that carries a
//! token, [`TokenResponse`], for its `Authorization: Bearer` header; the
//! admin UI never calls it. [`MeResponse`] tells the admin UI who is signed
//! in and what the session may do; it never carries a secret column of the
//! account (ADR 0005, ADR 0011 §4).

use std::{collections::BTreeMap, fmt};

use chrono::{DateTime, Utc};
use loco_rs::prelude::Uuid;
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{Error as _, MapAccess, Visitor, value::MapAccessDeserializer},
};
use ts_rs::TS;

// The domain's scope and grants only: DTOs depend on `domain/` and on no
// model (ADR 0008, "Allowed dependencies"). The handler takes the account's
// columns apart and passes them in.
use super::{
    authz::{AccessAction, Permission, Role},
    error::{ErrorCode, ErrorEnvelope, ErrorParam},
    two_factor::{ONE_FACTOR, SecondFactor, present_string},
    write::deserialize_object,
};
use crate::domain::{
    authz::{AccessMap, AccountGrants, ResourceAccess, session_access_map},
    password_rule::{MAX_PASSWORD_CHARS, MIN_PASSWORD_CHARS, PasswordRuleError},
    password_step::PasswordStep,
    session,
};

/// The body of a browser sign-in: the account's e-mail address and password.
///
/// Read only from a JSON object with exactly these two string members.
// No `Debug` on purpose: a derived one would print the password, and without
// it a `tracing` call that tries to log the request does not compile.
#[derive(Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct LoginRequest {
    /// The e-mail address, compared without regard to case.
    pub email: String,
    /// The password as typed.
    pub password: String,
}

/// The members of a [`LoginRequest`], read by serde's derive.
///
/// The derive refuses a missing, repeated or wrongly typed member, and
/// `deny_unknown_fields` an unknown one, so a typo in a client is refused
/// rather than silently ignored (research: DECISIONS R15 (D74)).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LoginFields {
    email: String,
    password: String,
}

/// Reads a [`LoginRequest`] from a map, and from nothing else.
struct LoginRequestVisitor;

impl<'de> Visitor<'de> for LoginRequestVisitor {
    type Value = LoginRequest;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON object with the members email and password")
    }

    /// Hands the map, unread, to the derived [`LoginFields`].
    ///
    /// - `map`: the members of the JSON object, read one by one.
    ///
    /// `MapAccessDeserializer` lets the derive read the members as they are
    /// parsed. A body is refused at the name of its first unknown or repeated
    /// member, before that member's value is parsed, and only the values of
    /// `email` and `password` are ever kept.
    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<LoginRequest, A::Error> {
        let LoginFields { email, password } =
            LoginFields::deserialize(MapAccessDeserializer::new(map))?;
        Ok(LoginRequest { email, password })
    }
}

impl<'de> Deserialize<'de> for LoginRequest {
    /// Reads the request from a JSON object only.
    ///
    /// - `deserializer`: the JSON body.
    ///
    /// serde's derive also reads a struct from an array of its field values
    /// in order, so `["a@example.test", "pw"]` would sign in. The visitor
    /// implements only `visit_map`, so anything but an object is refused.
    ///
    /// It streams on purpose. Reading a `serde_json::Map` or `Value` first
    /// would build the whole body in memory, many times its size for a body
    /// of empty arrays, before any member is checked; the endpoint takes
    /// unauthenticated bodies up to the request body limit. It would also
    /// keep the last of two members with the same name, where a proxy that
    /// reads the first would see another address.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(LoginRequestVisitor)
    }
}

/// The body of a script's sign-in: the account's e-mail address and
/// password, and the code that the authenticator app shows now when the
/// account has two-factor sign-in on (ADR 0006 §3).
///
/// Read only from a JSON object with the string members `email` and
/// `password`, an optional `code`, and no other member. White space in the
/// code is dropped; what is left must be six digits, whatever the account.
/// An account without two-factor sign-in needs no code, and one that is sent
/// for it is not checked any further.
// The doc comment above is exported into the TypeScript binding. No `Debug`
// on purpose, as on `LoginRequest`: it would print the password and the code.
#[derive(Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct TokenRequest {
    /// The e-mail address, compared without regard to case.
    pub email: String,
    /// The password as typed.
    pub password: String,
    /// The code the authenticator app shows now, as typed. Left out, `null`,
    /// empty or only white space, it is no code.
    #[ts(optional)]
    pub code: Option<String>,
}

/// The members of a [`TokenRequest`], read by serde's derive, which refuses
/// any other member, a repeated one and a missing `email` or `password`.
/// A missing `code` is `None`, as is `null`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TokenFields {
    email: String,
    password: String,
    code: Option<String>,
}

impl<'de> Deserialize<'de> for TokenRequest {
    /// Reads the request from a JSON object only, streamed, as a
    /// [`LoginRequest`] is read ([`deserialize_object`]; the `Deserialize`
    /// of [`LoginRequest`] says why the sign-ins read their bodies that way).
    /// So every body that the browser sign-in refuses, the token refuses
    /// too, but one that adds a `code` to the browser's two members, and
    /// both answer it the same `422 invalid_body`.
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let TokenFields {
            email,
            password,
            code,
        } = deserialize_object(
            deserializer,
            "a JSON object with the members email and password and, for an account with \
             two-factor sign-in on, code",
        )?;
        Ok(Self {
            email,
            password,
            code,
        })
    }
}

/// The answer to a script's sign-in: a Bearer token of a full `admin`
/// session, and when it expires.
///
/// The script sends the token in the `Authorization: Bearer` header of its
/// requests. The token has the browser session's two-hour lifetime and is
/// never refreshed: after `expires_at` the script signs in again.
// No `Debug` on purpose: a derived one would print the token, and without
// it a `tracing` call that tries to log the answer does not compile.
#[derive(Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct TokenResponse {
    /// The session token, a JWT.
    pub token: String,
    /// When the token expires, as an RFC 3339 instant in UTC.
    #[ts(type = "string")]
    pub expires_at: DateTime<Utc>,
}

/// The body of the own password change: the current password and the new
/// one.
///
/// Read only from a JSON object with exactly these two string members.
// No `Debug` on purpose, as on `LoginRequest`: it would print the passwords.
#[derive(Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct ChangePasswordRequest {
    /// The password the account has now, as typed.
    pub current_password: String,
    /// The password it gets, as typed, with a length in `PasswordLimits`.
    pub new_password: String,
}

/// The members of a [`ChangePasswordRequest`], read by serde's derive, which
/// refuses any other member.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChangePasswordFields {
    current_password: String,
    new_password: String,
}

impl<'de> Deserialize<'de> for ChangePasswordRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let ChangePasswordFields {
            current_password,
            new_password,
        } = deserialize_object(
            deserializer,
            "a JSON object with the members current_password and new_password",
        )?;
        Ok(Self {
            current_password,
            new_password,
        })
    }
}

/// The body of the sign-in's TOTP step, `POST /api/admin/auth/totp`: the
/// code that the authenticator app shows now, or one of the account's
/// recovery codes in its place (ADR 0006 §4, §6).
///
/// Read only from a JSON object with exactly one of the members `code` and
/// `recovery_code` and no other. White space in the code is dropped; what is
/// left must be six digits. A recovery code is read as
/// `crate::domain::recovery_codes` says. The sign-in it completes comes in
/// the `__Host-admin_mfa` cookie, never in the body.
// Exported doc comment above. No `Debug`, as on `SecondFactor`.
#[derive(Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct LoginTotpRequest(pub SecondFactor);

/// The members of a [`LoginTotpRequest`], read by serde's derive, which
/// refuses any other member.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LoginTotpFields {
    #[serde(default, deserialize_with = "present_string")]
    code: Option<String>,
    #[serde(default, deserialize_with = "present_string")]
    recovery_code: Option<String>,
}

impl<'de> Deserialize<'de> for LoginTotpRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let LoginTotpFields {
            code,
            recovery_code,
        } = deserialize_object(
            deserializer,
            "a JSON object with the member code or recovery_code",
        )?;
        SecondFactor::from_members(code, recovery_code)
            .map(Self)
            .ok_or_else(|| D::Error::custom(ONE_FACTOR))
    }
}

/// How many characters a new password may have, counted as Unicode
/// characters after NFC normalisation.
///
/// Never sent. Each field's type is the limit itself, so the admin's own
/// constant, which its password forms show, compiles only with the server's
/// numbers.
// ADR 0006 §6: "The admin UI shows the same limit, read from the generated
// types". `#[ts(type)]` takes only a literal, so the test
// `the_password_limits_are_those_of_the_rule` holds the two to the rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct PasswordLimits {
    /// The fewest characters.
    #[ts(type = "12")]
    pub min: usize,
    /// The most characters.
    #[ts(type = "128")]
    pub max: usize,
}

/// The `422` envelope of a new password that the password rule refuses
/// (ADR 0006 §6, ADR 0021 §4).
///
/// - `error`: what the rule found.
/// - `field`: the request member that holds the new password.
#[must_use]
pub fn password_rule_envelope(error: PasswordRuleError, field: &str) -> ErrorEnvelope {
    let (code, name, limit) = match error {
        PasswordRuleError::TooShort => (ErrorCode::PasswordTooShort, "min", MIN_PASSWORD_CHARS),
        PasswordRuleError::TooLong => (ErrorCode::PasswordTooLong, "max", MAX_PASSWORD_CHARS),
    };
    // Both limits are small constants; the fallback only keeps the conversion
    // total.
    let limit = ErrorParam::Number(i64::try_from(limit).unwrap_or(i64::MAX));
    ErrorEnvelope {
        field: Some(field.to_owned()),
        params: BTreeMap::from([(name.to_owned(), limit)]),
        ..ErrorEnvelope::new(code)
    }
}

/// The `401 invalid_credentials` envelope of an own password change whose
/// current password is wrong, on the field `current_password`.
///
/// The code is the sign-in's, not `unauthorized`: the session holds, so the
/// admin shows the error at the input and asks nobody to sign in again.
#[must_use]
pub fn wrong_current_password_envelope() -> ErrorEnvelope {
    ErrorEnvelope {
        description: "The current password is wrong".to_owned(),
        field: Some("current_password".to_owned()),
        ..ErrorEnvelope::new(ErrorCode::InvalidCredentials)
    }
}

/// The `422 password.unchanged` envelope of a forced password change whose new
/// password is the current one again, on the field `new_password` (ADR 0061
/// §1).
///
/// Only an answer to a right current password: to anybody else it would tell
/// that the guess was right.
#[must_use]
pub fn unchanged_password_envelope() -> ErrorEnvelope {
    ErrorEnvelope {
        field: Some("new_password".to_owned()),
        ..ErrorEnvelope::new(ErrorCode::PasswordUnchanged)
    }
}

/// The step the sign-in continues with after a correct password.
///
/// `done`: the full session cookie is set. `change_password`: the cookie
/// opens only the forced password change. `totp`: two-factor sign-in is on,
/// and `POST /api/admin/auth/totp` with the authenticator app's code comes
/// next; the `__Host-admin_mfa` cookie carries the sign-in there, and no
/// session cookie is set yet (ADR 0006 §4). The TOTP step answers `done` or
/// `change_password`, never `totp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../admin/src/bindings/")]
pub enum LoginStep {
    /// Signed in: the session cookie is set.
    Done,
    /// The account must set a new password first: the session cookie is a
    /// `password_change` one.
    ChangePassword,
    /// The password is right and two-factor sign-in is on: the code comes
    /// next, with the `mfa` cookie, which lasts five minutes.
    Totp,
}

impl From<PasswordStep> for LoginStep {
    /// The wire spelling of how a sign-in goes on.
    ///
    /// - `step`: what the right password opened.
    fn from(step: PasswordStep) -> Self {
        match step {
            PasswordStep::Done => Self::Done,
            PasswordStep::ChangePassword => Self::ChangePassword,
        }
    }
}

/// The answer to a successful sign-in: the next step, and no token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct LoginResponse {
    /// What the admin UI does next.
    pub step: LoginStep,
}

/// What the signed-in session may do (ADR 0006 §1, §4).
///
/// `admin`: a full session. `password_change`: the account must set a new
/// password first, and only the own-account endpoints `auth/me`,
/// `auth/change-password` and `auth/logout` answer it.
// The doc comment above is exported into the TypeScript binding. The token's
// third scope, `mfa`, is left out on purpose: no route that reports a
// session accepts an `mfa` token (only the two-factor step reads one, from
// its own cookie), so the admin UI never sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../admin/src/bindings/")]
pub enum SessionScope {
    /// A full session.
    Admin,
    /// Only the password change, `auth/me` and logout.
    PasswordChange,
}

/// What [`MeResponse`] says of the account's own row, beside who it is and what
/// it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccountState {
    /// Whether the account's `totp_enabled_at` is set.
    pub totp_enabled: bool,
    /// The account's `updated_at`, the version that a save of „Fiókom” is
    /// based on (ADR 0064).
    pub version: DateTime<Utc>,
}

/// The signed-in account and its session, the answer of
/// `GET /api/admin/auth/me`.
///
/// The admin UI reads it after sign-in and on every reload, to show who is
/// signed in, to send a `password_change` session to the password form, and
/// to hide what the account may not use. The server decides every access
/// itself; these fields only spare the UI a refused request (ADR 0007 §7).
// Exported doc comment above.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct MeResponse {
    /// The account's public id, a UUID; the database id is never sent.
    pub pid: String,
    /// The account's display name.
    pub name: String,
    /// The e-mail address the account signs in with.
    pub email: String,
    /// What this session may do.
    pub scope: SessionScope,
    /// The roles the account holds, in id order (writer, secretary,
    /// supervisor, admin); empty for an account with no role.
    pub roles: Vec<Role>,
    /// The account's effective permissions: those of its roles and its
    /// extra grants together, each once, in the order of ADR 0007 §1.
    pub permissions: Vec<Permission>,
    /// Whether the account holds the `admin` role, which unlocks what no
    /// permission gives: permanent delete, actions on other admin-role
    /// accounts and figures about individual people (ADR 0007 §2). All
    /// sixteen permissions as extra grants still make no admin.
    pub is_admin: bool,
    /// What this session may do on each ra-core resource: the resource
    /// name, and the actions in the order of `AccessAction`. A resource on
    /// which the session may do nothing is left out, and a
    /// `password_change` session, which reaches no resource, gets `{}`.
    /// `authProvider.canAccess` answers from it without asking the server.
    pub access: BTreeMap<String, Vec<AccessAction>>,
    /// Whether two-factor sign-in is on for the account (ADR 0006 §6), so
    /// that „Fiókom” offers to turn it on or off. A set-up that no code has
    /// confirmed yet does not count.
    pub totp_enabled: bool,
    /// The version of the account that this answer shows, its `updated_at` as
    /// an RFC 3339 instant in UTC: a save of „Fiókom” sends it back unchanged
    /// as `version` (ADR 0064). Compare it only for equality, as text.
    #[ts(type = "string")]
    pub version: DateTime<Utc>,
}

/// Why a [`MeResponse`] could not be built. Either one is a defect, never a
/// client error: the session check and the `users` CHECK constraints rule
/// both out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum MeResponseError {
    /// The account has no e-mail address. The anonymisation CHECKs of
    /// `users` allow that only on an anonymised row, which the session check
    /// refuses (ADR 0006 §7).
    #[error(
        "the signed-in account has no e-mail address, which only an anonymised account may \
         lack, and the session check refuses those (ADR 0006 §7)"
    )]
    NoEmail,
    /// The session's scope is `mfa`, which no route that reports a session
    /// accepts (ADR 0006 §4).
    #[error(
        "an mfa token opens no session that auth/me reports; only the two-factor step reads one \
         (ADR 0006 §4)"
    )]
    MfaScope,
}

impl TryFrom<session::SessionScope> for SessionScope {
    type Error = MeResponseError;

    /// The wire spelling of a session's scope.
    ///
    /// - `scope`: the scope that the session check granted.
    ///
    /// # Errors
    ///
    /// [`MeResponseError::MfaScope`] for an `mfa` scope, which the wire type
    /// leaves out (its definition says why).
    fn try_from(scope: session::SessionScope) -> Result<Self, MeResponseError> {
        match scope {
            session::SessionScope::Admin => Ok(Self::Admin),
            session::SessionScope::PasswordChange => Ok(Self::PasswordChange),
            session::SessionScope::Mfa => Err(MeResponseError::MfaScope),
        }
    }
}

impl MeResponse {
    /// Builds the answer for a signed-in account from its allow-listed
    /// columns and what it holds.
    ///
    /// - `pid`: the account's public id (`users.pid`).
    /// - `name`: the account's display name (`users.name`).
    /// - `email`: the account's e-mail address (`users.email`), which only
    ///   an anonymised account lacks.
    /// - `scope`: the session's scope, which the route accepted.
    /// - `grants`: the account's roles and extra grants, as the session
    ///   extractor read them for this request; the answer carries the roles,
    ///   the effective permissions, the admin flag and the access map
    ///   computed from them.
    /// - `table`: the access table the map is computed from:
    ///   `domain::authz::RESOURCE_ACCESS` in the application (the `auth/me`
    ///   handler passes it), a probe table in the tests.
    /// - `state`: whether two-factor sign-in is on, and the version of the
    ///   account's row.
    ///
    /// It takes these values, never the account's row, so nothing else can
    /// go out: not the password hash, the TOTP secret or the database id
    /// (ADR 0005, ADR 0011 §4). The extra grants are not sent apart from the
    /// effective set: the admin needs what the account may do, not where
    /// each permission came from.
    ///
    /// The access map is [`session_access_map`]'s: the account's map over
    /// `table` for an `admin` session, and an empty one for a
    /// `password_change` session, which the route table opens only to the
    /// three own-account routes of ADR 0006 §4, so that every resource
    /// route answers it `401` and a sidebar entry there would sign the user
    /// out instead of opening a screen.
    ///
    /// # Errors
    ///
    /// [`MeResponseError::NoEmail`] when `email` is `None`, and
    /// [`MeResponseError::MfaScope`] for an `mfa` scope. The route table's
    /// guard of `auth/me` lets neither through.
    pub fn new(
        pid: Uuid,
        name: String,
        email: Option<String>,
        scope: session::SessionScope,
        grants: &AccountGrants,
        table: &[ResourceAccess],
        state: AccountState,
    ) -> Result<Self, MeResponseError> {
        let access = wire_access_map(session_access_map(scope, table, grants));
        let scope = SessionScope::try_from(scope)?;
        let email = email.ok_or(MeResponseError::NoEmail)?;
        // Both sets are ordered by the domain enums' declaration order, so
        // the lists come out in id order and in ADR 0007 §1 order, and the
        // access map's actions in `AccessAction` order.
        Ok(Self {
            pid: pid.to_string(),
            name,
            email,
            scope,
            roles: grants.roles.iter().copied().map(Role::from).collect(),
            permissions: grants
                .effective()
                .into_iter()
                .map(Permission::from)
                .collect(),
            is_admin: grants.is_admin(),
            access,
            totp_enabled: state.totp_enabled,
            version: state.version,
        })
    }
}

/// The wire form of a domain access map: the same resources, each with its
/// actions in `AccessAction` order.
///
/// - `map`: the map that [`session_access_map`] computed.
fn wire_access_map(map: AccessMap) -> BTreeMap<String, Vec<AccessAction>> {
    map.into_iter()
        .map(|(resource, actions)| {
            (
                resource.to_owned(),
                actions.into_iter().map(AccessAction::from).collect(),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Why `body` is not a [`LoginRequest`]; panics when it is one.
    ///
    /// - `body`: the JSON text to read.
    ///
    /// `expect_err` would need `LoginRequest: Debug`, which it lacks on
    /// purpose (its definition says why).
    fn refusal(body: &str) -> serde_json::Error {
        match serde_json::from_str::<LoginRequest>(body) {
            Ok(_) => panic!("accepted: {body}"),
            Err(error) => error,
        }
    }

    #[test]
    fn a_request_has_exactly_email_and_password() {
        let request: LoginRequest =
            serde_json::from_value(json!({ "email": "a@example.test", "password": "pw" }))
                .expect("valid");
        assert_eq!(
            (request.email.as_str(), request.password.as_str()),
            ("a@example.test", "pw")
        );
        for invalid in [
            json!({ "email": "a@example.test" }),
            json!({ "password": "pw" }),
            json!({ "email": "a@example.test", "password": 5 }),
            json!({ "email": "a@example.test", "password": "pw", "remember": true }),
            json!(["a@example.test", "pw"]),
        ] {
            assert!(
                serde_json::from_value::<LoginRequest>(invalid.clone()).is_err(),
                "{invalid}"
            );
        }
    }

    #[test]
    fn a_repeated_member_is_refused_whichever_copy_is_right() {
        // The derive refuses a second `email` or `password`; a map read
        // first would keep the last copy and sign in with it.
        for body in [
            r#"{"email":"b@example.test","password":"x","email":"a@example.test","password":"pw"}"#,
            r#"{"email":"a@example.test","password":"pw","email":"b@example.test","password":"x"}"#,
            r#"{"email":"a@example.test","email":"a@example.test","password":"pw"}"#,
            r#"{"email":"a@example.test","password":"pw","password":"pw"}"#,
        ] {
            let error = refusal(body);
            assert!(
                error.to_string().contains("duplicate field"),
                "{body}: {error}"
            );
        }
    }

    #[test]
    fn a_body_is_refused_at_its_first_unknown_member_without_reading_on() {
        // What follows the unknown member is not JSON at all. A data error
        // that names the member, rather than a syntax error further on,
        // shows that nothing after it was parsed, let alone kept: the
        // property that bounds the memory of a large hostile body.
        for body in [
            r#"{"x": this is not JSON"#,
            r#"{"email":"a@example.test","password":"pw","x":[[],[],"#,
        ] {
            let error = refusal(body);
            assert_eq!(
                error.classify(),
                serde_json::error::Category::Data,
                "{body}: {error}"
            );
            assert!(
                error.to_string().contains("unknown field `x`"),
                "{body}: {error}"
            );
        }
    }

    #[test]
    fn anything_but_an_object_is_refused() {
        for body in [
            r#"["a@example.test","pw"]"#,
            r#""a@example.test""#,
            "5",
            "null",
            "true",
        ] {
            let error = refusal(body);
            assert_eq!(
                error.classify(),
                serde_json::error::Category::Data,
                "{body}: {error}"
            );
        }
    }

    /// Why `body` is not a [`TokenRequest`]; panics when it is one, as
    /// [`refusal`] does for a [`LoginRequest`].
    fn token_refusal(body: &str) -> serde_json::Error {
        match serde_json::from_str::<TokenRequest>(body) {
            Ok(_) => panic!("accepted: {body}"),
            Err(error) => error,
        }
    }

    #[test]
    fn a_token_request_has_email_and_password_and_an_optional_code() {
        for (body, code) in [
            (
                json!({ "email": "szkript@example.test", "password": "pw" }),
                None,
            ),
            (
                json!({ "email": "szkript@example.test", "password": "pw", "code": null }),
                None,
            ),
            // Read as sent: dropping the white space, and reading a blank
            // code as none, is the domain's (`optional_typed_code`).
            (
                json!({ "email": "szkript@example.test", "password": "pw", "code": " 123 456 " }),
                Some(" 123 456 "),
            ),
            (
                json!({ "code": "", "password": "pw", "email": "szkript@example.test" }),
                Some(""),
            ),
        ] {
            let request: TokenRequest = serde_json::from_value(body.clone()).expect("valid");
            assert_eq!(
                (
                    request.email.as_str(),
                    request.password.as_str(),
                    request.code.as_deref()
                ),
                ("szkript@example.test", "pw", code),
                "{body}"
            );
        }
    }

    #[test]
    fn a_token_request_refuses_every_body_that_a_login_request_refuses_but_a_code() {
        // The body that the browser sign-in refuses only for its `code`.
        let with_code = r#"{"email":"a@example.test","password":"pw","code":"123456"}"#;
        let _ = refusal(with_code);
        assert!(serde_json::from_str::<TokenRequest>(with_code).is_ok());
        // Every other body that the browser sign-in refuses, the token
        // refuses too, for the same kind of reason: the two answer the same
        // `422 invalid_body`, whose envelope holds no serde message.
        for body in [
            r#"{"email":"a@example.test"}"#,
            r#"{"password":"pw"}"#,
            r#"{"email":"a@example.test","password":5}"#,
            r#"{"email":"a@example.test","password":"pw","remember":true}"#,
            r#"{"email":"a@example.test","password":"pw","email":"b@example.test"}"#,
            r#"{"x": this is not JSON"#,
            r#"["a@example.test","pw"]"#,
            r#""a@example.test""#,
            "null",
        ] {
            assert_eq!(
                token_refusal(body).classify(),
                refusal(body).classify(),
                "{body}"
            );
        }
        // And the code's own: not a string, repeated, or beside an unknown
        // member, which is refused at its name without reading on, as at the
        // browser sign-in.
        for body in [
            r#"{"email":"a@example.test","password":"pw","code":123456}"#,
            r#"{"email":"a@example.test","password":"pw","code":["123456"]}"#,
            r#"{"email":"a@example.test","password":"pw","code":"1","code":"123456"}"#,
            r#"{"email":"a@example.test","password":"pw","code":"123456","recovery_code":"x"}"#,
        ] {
            let error = token_refusal(body);
            assert_eq!(
                error.classify(),
                serde_json::error::Category::Data,
                "{body}"
            );
        }
        let error = token_refusal(r#"{"email":"a@example.test","code":"1","x":[[],[],"#);
        assert_eq!(error.classify(), serde_json::error::Category::Data);
        assert!(error.to_string().contains("unknown field `x`"), "{error}");
    }

    #[test]
    fn a_token_response_holds_the_token_and_its_expiry_only() {
        let expires_at = DateTime::parse_from_rfc3339("2026-11-02T11:00:00Z")
            .expect("RFC 3339")
            .with_timezone(&Utc);
        assert_eq!(
            serde_json::to_string(&TokenResponse {
                token: "a.b.c".to_owned(),
                expires_at,
            })
            .expect("serializes"),
            r#"{"token":"a.b.c","expires_at":"2026-11-02T11:00:00Z"}"#
        );
    }

    #[test]
    fn a_password_change_request_has_exactly_the_two_passwords() {
        let request: ChangePasswordRequest =
            serde_json::from_value(json!({ "current_password": "régi", "new_password": "új" }))
                .expect("valid");
        assert_eq!(
            (
                request.current_password.as_str(),
                request.new_password.as_str()
            ),
            ("régi", "új")
        );
        for invalid in [
            r#"{"current_password":"a"}"#,
            r#"{"new_password":"b"}"#,
            r#"{"current_password":"a","new_password":null}"#,
            r#"{"current_password":"a","new_password":"b","email":"c"}"#,
            r#"{"current_password":"a","new_password":"b","new_password":"c"}"#,
            r#"["a","b"]"#,
        ] {
            assert!(
                serde_json::from_str::<ChangePasswordRequest>(invalid).is_err(),
                "{invalid}"
            );
        }
    }

    #[test]
    fn a_totp_step_request_has_exactly_the_code_or_a_recovery_code() {
        let request: LoginTotpRequest =
            serde_json::from_value(json!({ "code": " 123 456 " })).expect("valid");
        // Read as sent: dropping the white space is the domain's.
        assert!(matches!(
            request,
            LoginTotpRequest(SecondFactor::Code { code }) if code == " 123 456 "
        ));
        let request: LoginTotpRequest =
            serde_json::from_value(json!({ "recovery_code": "abcde-fghjk" })).expect("valid");
        assert!(matches!(
            request,
            LoginTotpRequest(SecondFactor::RecoveryCode { recovery_code })
                if recovery_code == "abcde-fghjk"
        ));
        for invalid in [
            r"{}",
            r#"{"code":123456}"#,
            r#"{"code":null}"#,
            r#"{"recovery_code":null}"#,
            r#"{"recovery_code":1}"#,
            r#"{"code":"123456","code":"654321"}"#,
            r#"{"recovery_code":"a","recovery_code":"b"}"#,
            r#"{"code":"123456","recovery_code":"x"}"#,
            r#"{"code":null,"recovery_code":"x"}"#,
            r#"{"code":"123456","email":"a@example.test"}"#,
            r#"["123456"]"#,
            r#""123456""#,
            "null",
        ] {
            assert!(
                serde_json::from_str::<LoginTotpRequest>(invalid).is_err(),
                "{invalid}"
            );
        }
    }

    #[test]
    fn the_password_envelopes_name_the_field_and_the_limit() {
        for (error, code, params, description) in [
            (
                PasswordRuleError::TooShort,
                "password.too_short",
                json!({ "min": 12 }),
                "The new password has fewer than 12 characters",
            ),
            (
                PasswordRuleError::TooLong,
                "password.too_long",
                json!({ "max": 128 }),
                "The new password has more than 128 characters",
            ),
        ] {
            assert_eq!(
                serde_json::to_value(password_rule_envelope(error, "new_password"))
                    .expect("serializes"),
                json!({
                    "error": code,
                    "description": description,
                    "field": "new_password",
                    "params": params
                })
            );
        }
        assert_eq!(
            serde_json::to_value(wrong_current_password_envelope()).expect("serializes"),
            json!({
                "error": "invalid_credentials",
                "description": "The current password is wrong",
                "field": "current_password",
                "params": {}
            })
        );
        assert_eq!(
            serde_json::to_value(unchanged_password_envelope()).expect("serializes"),
            json!({
                "error": "password.unchanged",
                "description": "The new password is the same as the current one",
                "field": "new_password",
                "params": {}
            })
        );
    }

    #[test]
    fn the_password_limits_are_those_of_the_rule() {
        let limits = PasswordLimits::decl(&ts_rs::Config::default());
        for field in [
            format!("min: {MIN_PASSWORD_CHARS},"),
            format!("max: {MAX_PASSWORD_CHARS},"),
        ] {
            assert!(limits.contains(&field), "{field}: {limits}");
        }
    }

    #[test]
    fn the_response_names_the_step_only() {
        for (step, body) in [
            (PasswordStep::Done, r#"{"step":"done"}"#),
            (
                PasswordStep::ChangePassword,
                r#"{"step":"change_password"}"#,
            ),
        ] {
            let response = LoginResponse { step: step.into() };
            let json = serde_json::to_string(&response).expect("serializes");
            assert_eq!(json, body);
        }
        // The password step of an account with two-factor on.
        let totp = LoginResponse {
            step: LoginStep::Totp,
        };
        assert_eq!(
            serde_json::to_string(&totp).expect("serializes"),
            r#"{"step":"totp"}"#
        );
    }

    /// An invented account's public id.
    const PID: &str = "0b9c6a1e-3f2d-4c5b-8a79-6e5d4c3b2a19";

    /// The version of the probe account.
    const VERSION: &str = "2026-12-09T08:15:30.123456Z";

    fn version() -> DateTime<Utc> {
        VERSION.parse().expect("an RFC 3339 instant")
    }

    /// [`MeResponse::new`] for the invented account with `email` and
    /// `scope`, holding no role and no grant.
    fn me(
        email: Option<&str>,
        scope: session::SessionScope,
    ) -> Result<MeResponse, MeResponseError> {
        me_holding(email, scope, &AccountGrants::default())
    }

    /// A probe access table in the shape of ADR 0007 §4, so that the access
    /// map's tests here can fail while the application's table is still
    /// empty: a list for `edit posts`, a publish that also needs `publish
    /// posts`, and a purge for the `admin` role. Invented names: no resource
    /// slice owns them. Every action needs something, so an account with no
    /// role and no grant gets `{}`.
    const PROBE_ACCESS: &[ResourceAccess] = {
        use crate::domain::authz::{
            AccessAction as A, ActionRule, Permission as P, Requirement as Q,
        };
        &[ResourceAccess {
            resource: "probe-posts",
            rules: &[
                ActionRule::new(A::List, &[Q::Permission(P::EditPosts)]),
                ActionRule::new(
                    A::Publish,
                    &[Q::Permission(P::EditPosts), Q::Permission(P::PublishPosts)],
                ),
                ActionRule::new(A::Purge, &[Q::AdminRole]),
            ],
        }]
    };

    /// [`MeResponse::new`] for the invented account with `email`, `scope`
    /// and `grants`, over [`PROBE_ACCESS`].
    fn me_holding(
        email: Option<&str>,
        scope: session::SessionScope,
        grants: &AccountGrants,
    ) -> Result<MeResponse, MeResponseError> {
        MeResponse::new(
            Uuid::parse_str(PID).expect("a UUID"),
            "Próba Szerkesztő".to_owned(),
            email.map(str::to_owned),
            scope,
            grants,
            PROBE_ACCESS,
            AccountState {
                totp_enabled: false,
                version: version(),
            },
        )
    }

    #[test]
    fn the_wire_scope_is_the_domain_scope_without_mfa() {
        assert_eq!(
            SessionScope::try_from(session::SessionScope::Admin),
            Ok(SessionScope::Admin)
        );
        assert_eq!(
            SessionScope::try_from(session::SessionScope::PasswordChange),
            Ok(SessionScope::PasswordChange)
        );
        assert_eq!(
            SessionScope::try_from(session::SessionScope::Mfa),
            Err(MeResponseError::MfaScope)
        );
        // The wire spelling is the claim's, so the admin UI and the token
        // name a scope alike.
        for scope in [
            session::SessionScope::Admin,
            session::SessionScope::PasswordChange,
        ] {
            let wire = SessionScope::try_from(scope).expect("not mfa");
            assert_eq!(
                serde_json::to_value(wire).expect("serializes"),
                json!(scope.claim())
            );
        }
    }

    #[test]
    fn me_sends_the_given_columns_and_the_scope_only() {
        let admin = me(
            Some("szerkeszto@example.test"),
            session::SessionScope::Admin,
        )
        .expect("an address and a full session");
        assert_eq!(
            serde_json::to_value(&admin).expect("serializes"),
            json!({
                "pid": PID,
                "name": "Próba Szerkesztő",
                "email": "szerkeszto@example.test",
                "scope": "admin",
                "roles": [],
                "permissions": [],
                "is_admin": false,
                "access": {},
                "totp_enabled": false,
                "version": VERSION,
            })
        );
        // The flag and the version are the ones that the caller read from the
        // row.
        let enrolled = MeResponse::new(
            Uuid::parse_str(PID).expect("a UUID"),
            "Próba Szerkesztő".to_owned(),
            Some("szerkeszto@example.test".to_owned()),
            session::SessionScope::Admin,
            &AccountGrants::default(),
            PROBE_ACCESS,
            AccountState {
                totp_enabled: true,
                version: version(),
            },
        )
        .expect("an address and a full session");
        assert_eq!(
            enrolled,
            MeResponse {
                totp_enabled: true,
                ..admin
            }
        );
        let password_change = me(
            Some("szerkeszto@example.test"),
            session::SessionScope::PasswordChange,
        )
        .expect("an address and a password_change session");
        assert_eq!(password_change.scope, SessionScope::PasswordChange);
        assert_eq!(
            serde_json::to_value(password_change.scope).expect("serializes"),
            json!("password_change")
        );
    }

    #[test]
    fn me_sends_the_roles_the_effective_permissions_and_the_admin_flag() {
        use crate::domain::authz::{Permission as P, Role as R};

        // Roles in id order, permissions once each in ADR 0007 §1 order:
        // a supervisor's five, then the extra grants, edit posts (which the
        // role already gives) only once.
        let holding = AccountGrants {
            roles: [R::Supervisor, R::Secretary].into(),
            extra: [P::EditDiaktoll, P::EditPosts].into(),
        };
        let body = serde_json::to_value(
            me_holding(
                Some("szerkeszto@example.test"),
                session::SessionScope::Admin,
                &holding,
            )
            .expect("valid"),
        )
        .expect("serializes");
        assert_eq!(body["roles"], json!(["secretary", "supervisor"]));
        assert_eq!(
            body["permissions"],
            json!([
                "edit posts",
                "publish posts",
                "edit labels",
                "edit authors",
                "edit events",
                "edit canteens",
                "edit colleagues",
                "manage media",
                "edit diaktoll"
            ])
        );
        assert_eq!(body["is_admin"], json!(false));

        // The admin role: every permission and the flag.
        let admin = me_holding(
            Some("szerkeszto@example.test"),
            session::SessionScope::Admin,
            &AccountGrants {
                roles: [R::Admin].into(),
                extra: [].into(),
            },
        )
        .expect("valid");
        assert_eq!(admin.roles, [Role::Admin]);
        assert_eq!(
            admin.permissions,
            P::ALL.map(Permission::from).to_vec(),
            "every permission"
        );
        assert!(admin.is_admin);

        // Every permission as an extra grant: no admin (ADR 0007 §2).
        let granted = me_holding(
            Some("szerkeszto@example.test"),
            session::SessionScope::PasswordChange,
            &AccountGrants {
                roles: [].into(),
                extra: P::ALL.into(),
            },
        )
        .expect("valid");
        assert_eq!(granted.roles, Vec::<Role>::new());
        assert_eq!(granted.permissions.len(), 16);
        assert!(!granted.is_admin);
    }

    #[test]
    fn me_sends_the_access_map_of_an_admin_session() {
        use crate::domain::authz::Role as R;

        // ADR 0007 §2: a writer edits posts, a supervisor also publishes
        // them, and only the admin role purges.
        for (roles, expected) in [
            (&[][..], json!({})),
            (&[R::Secretary][..], json!({})),
            (&[R::Writer][..], json!({"probe-posts": ["list"]})),
            (
                &[R::Supervisor][..],
                json!({"probe-posts": ["list", "publish"]}),
            ),
            (
                &[R::Admin][..],
                json!({"probe-posts": ["list", "publish", "purge"]}),
            ),
        ] {
            let grants = AccountGrants {
                roles: roles.iter().copied().collect(),
                extra: [].into(),
            };
            let me = me_holding(
                Some("szerkeszto@example.test"),
                session::SessionScope::Admin,
                &grants,
            )
            .expect("valid");
            assert_eq!(
                serde_json::to_value(&me.access).expect("serializes"),
                expected,
                "{roles:?}"
            );
        }
    }

    #[test]
    fn a_password_change_session_reaches_no_resource() {
        use crate::domain::authz::{Permission as P, Role as R};

        // ADR 0006 §4: such a session reaches only auth/me,
        // auth/change-password and auth/logout, so it is offered nothing,
        // whatever the account holds.
        let everything = AccountGrants {
            roles: [R::Admin].into(),
            extra: P::ALL.into(),
        };
        let me = me_holding(
            Some("szerkeszto@example.test"),
            session::SessionScope::PasswordChange,
            &everything,
        )
        .expect("valid");
        assert_eq!(me.access, BTreeMap::new());
        assert!(me.is_admin, "the account's own facts are still sent");
        // The same account in a full session is offered the whole probe
        // row, so the empty map above is the scope's doing.
        let full = me_holding(
            Some("szerkeszto@example.test"),
            session::SessionScope::Admin,
            &everything,
        )
        .expect("valid");
        assert_eq!(
            serde_json::to_value(&full.access).expect("serializes"),
            json!({"probe-posts": ["list", "publish", "purge"]})
        );
    }

    #[test]
    fn the_wire_access_map_keeps_the_resources_and_the_action_order() {
        use crate::domain::authz::{AccessAction as A, AccessMap};

        let map = AccessMap::from([
            ("probe-b", [A::History, A::List, A::Purge].into()),
            ("probe-a", [A::Edit].into()),
        ]);
        assert_eq!(
            serde_json::to_value(wire_access_map(map)).expect("serializes"),
            json!({
                "probe-a": ["edit"],
                "probe-b": ["list", "purge", "history"]
            })
        );
        assert_eq!(wire_access_map(AccessMap::new()), BTreeMap::new());
    }

    #[test]
    fn me_refuses_an_mfa_scope_and_an_account_without_an_address() {
        assert_eq!(
            me(Some("szerkeszto@example.test"), session::SessionScope::Mfa),
            Err(MeResponseError::MfaScope)
        );
        assert_eq!(
            me(None, session::SessionScope::Admin),
            Err(MeResponseError::NoEmail)
        );
        // The scope is checked first: an mfa session names its own defect.
        assert_eq!(
            me(None, session::SessionScope::Mfa),
            Err(MeResponseError::MfaScope)
        );
        // The messages say why it cannot happen, for the 500's log line.
        assert!(MeResponseError::NoEmail.to_string().contains("anonymised"));
        assert!(
            MeResponseError::MfaScope
                .to_string()
                .contains("two-factor step")
        );
    }

    #[test]
    fn typescript_declarations() {
        let config = ts_rs::Config::default();
        assert_eq!(
            SessionScope::decl(&config),
            r#"type SessionScope = "admin" | "password_change";"#
        );
        let me = MeResponse::decl(&config);
        for field in [
            "pid: string",
            "name: string",
            "email: string",
            "scope: SessionScope",
            "roles: Array<Role>",
            "permissions: Array<Permission>",
            "is_admin: boolean",
            "access: { [key in string]: Array<AccessAction> }",
            "totp_enabled: boolean",
        ] {
            assert!(me.contains(field), "{field}: {me}");
        }
        assert_eq!(
            LoginStep::decl(&config),
            r#"type LoginStep = "done" | "change_password" | "totp";"#
        );
        assert_eq!(
            LoginTotpRequest::decl(&config),
            "type LoginTotpRequest = SecondFactor;"
        );
        // Two objects of one member each, with the members' doc comments.
        let factor = SecondFactor::decl(&config);
        let (code, recovery_code) = factor
            .split_once("} | {")
            .unwrap_or_else(|| panic!("a union of two objects: {factor}"));
        assert!(
            code.starts_with("type SecondFactor = {") && code.contains("code: string,"),
            "{factor}"
        );
        assert!(
            recovery_code.contains("recovery_code: string,") && !recovery_code.contains("} | {"),
            "{factor}"
        );
        let response = LoginResponse::decl(&config);
        assert!(response.contains("step: LoginStep"), "{response}");
        let request = LoginRequest::decl(&config);
        assert!(
            request.contains("email: string") && request.contains("password: string"),
            "{request}"
        );
        let token_request = TokenRequest::decl(&config);
        for field in ["email: string", "password: string", "code?: string"] {
            assert!(token_request.contains(field), "{field}: {token_request}");
        }
        let change = ChangePasswordRequest::decl(&config);
        assert!(
            change.contains("current_password: string") && change.contains("new_password: string"),
            "{change}"
        );
        // The instant is a string on the wire (ADR 0005 §3).
        let token = TokenResponse::decl(&config);
        assert!(
            token.contains("token: string") && token.contains("expires_at: string"),
            "{token}"
        );
    }
}
