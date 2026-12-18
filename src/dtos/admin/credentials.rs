//! Wire types of the credentials that are issued for another account
//! (ADR 0006 §5): the one-time reset link and the temporary password.
//! `POST /api/admin/users/{id}/reset-link` answers a [`ResetLinkResponse`],
//! `POST /api/admin/auth/reset-password`, which uses the link, takes a
//! [`ResetPasswordRequest`], and `POST /api/admin/users/{id}/temporary-password`
//! answers a [`TemporaryPasswordResponse`].

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use super::write::deserialize_object;

/// A new one-time reset link, „Jelszó-visszaállító link”.
///
/// This answer is the only place that ever shows the link: the server stores
/// the hash of its token, so no request can read the link again.
// The doc comment above is exported into the TypeScript binding. No `Debug`
// on purpose, as on `TokenResponse`: it would print the credential.
#[derive(Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct ResetLinkResponse {
    /// The whole address, to be handed to the person.
    pub link: String,
    /// When the link stops working, as an RFC 3339 instant in UTC.
    #[ts(type = "string")]
    pub expires_at: DateTime<Utc>,
}

/// A new temporary password, „Ideiglenes jelszó”.
///
/// This answer is the only place that ever shows the password: the server
/// stores its Argon2id hash, so no request can read it again. The person signs
/// in with it and must then choose a password of their own: until they do, and
/// until it expires, it opens only that password change.
// The doc comment above is exported into the TypeScript binding. No `Debug`
// on purpose, as on `ResetLinkResponse`: it would print the credential.
#[derive(Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct TemporaryPasswordResponse {
    /// The password, 16 characters from digits and capital letters without
    /// look-alikes, to be handed to the person.
    pub password: String,
    /// When the password stops opening the password change, as an RFC 3339
    /// instant in UTC.
    #[ts(type = "string")]
    pub expires_at: DateTime<Utc>,
}

/// The body that sets a new password with a one-time reset link.
///
/// Read only from a JSON object with exactly these two string members.
// No `Debug` on purpose, as on `LoginRequest`: it would print the token and
// the password.
#[derive(Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct ResetPasswordRequest {
    /// The token from the link's fragment.
    pub token: String,
    /// The password the account gets, as typed, with a length in
    /// `PasswordLimits`.
    pub new_password: String,
}

/// The members of a [`ResetPasswordRequest`], read by serde's derive, which
/// refuses any other member.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ResetPasswordFields {
    token: String,
    new_password: String,
}

impl<'de> Deserialize<'de> for ResetPasswordRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let ResetPasswordFields {
            token,
            new_password,
        } = deserialize_object(
            deserializer,
            "a JSON object with the members token and new_password",
        )?;
        Ok(Self {
            token,
            new_password,
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_link_is_sent_with_its_expiry() {
        let response = ResetLinkResponse {
            link: "https://admin.example.test/admin/jelszo-visszaallitas#token=a".to_owned(),
            expires_at: "2026-12-10T10:00:00Z".parse().expect("RFC 3339"),
        };
        assert_eq!(
            serde_json::to_value(response).expect("serializes"),
            json!({
                "link": "https://admin.example.test/admin/jelszo-visszaallitas#token=a",
                "expires_at": "2026-12-10T10:00:00Z",
            })
        );
    }

    #[test]
    fn a_temporary_password_is_sent_with_its_expiry() {
        let response = TemporaryPasswordResponse {
            password: "ABCDEFGHJKLMNPQR".to_owned(),
            expires_at: "2026-12-13T10:00:00Z".parse().expect("RFC 3339"),
        };
        assert_eq!(
            serde_json::to_value(response).expect("serializes"),
            json!({
                "password": "ABCDEFGHJKLMNPQR",
                "expires_at": "2026-12-13T10:00:00Z",
            })
        );
    }

    #[test]
    fn a_reset_has_exactly_a_token_and_a_new_password() {
        let request: ResetPasswordRequest =
            serde_json::from_value(json!({ "token": "a", "new_password": "új" })).expect("valid");
        assert_eq!(
            (request.token.as_str(), request.new_password.as_str()),
            ("a", "új")
        );
        for invalid in [
            r#"{"token":"a"}"#,
            r#"{"new_password":"b"}"#,
            r#"{"token":1,"new_password":"b"}"#,
            r#"{"token":"a","new_password":"b","email":"c"}"#,
            r#"{"token":"a","token":"c","new_password":"b"}"#,
            r#"["a","b"]"#,
        ] {
            assert!(
                serde_json::from_str::<ResetPasswordRequest>(invalid).is_err(),
                "{invalid}"
            );
        }
    }
}
