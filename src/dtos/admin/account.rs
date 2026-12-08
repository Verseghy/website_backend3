//! Wire types of the own account, „Fiókom” (parity AUTH-07; ADR 0006 §7).
//!
//! `PUT /api/admin/account` reads an [`AccountRequest`] and answers the saved
//! account as the `MeResponse` of `GET /api/admin/auth/me` (`super::auth`).
//! A wrong current password is answered with
//! `super::auth::wrong_current_password_envelope`, and an address that another
//! account has with [`email_taken_envelope`].

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer};
use ts_rs::TS;

use super::{
    error::{ErrorCode, ErrorEnvelope, ErrorParam},
    write::deserialize_object,
};
use crate::domain::users::EMAIL_FIELD;

/// The body of the own account's save: the name, the e-mail address, and for
/// a new address the current password.
///
/// Read only from a JSON object with these members and no other. The server
/// trims the name (1 to 191 characters) and the address (at most 254). A save
/// that keeps the address needs no password, and one sent with it is not
/// checked.
// The doc comment above is exported into the TypeScript binding. It is not
// read inside an `UpdateRequest`: the page has no history to revert from.
// No `Debug` on purpose, as on `LoginRequest`: it would print the password.
#[derive(Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct AccountRequest {
    /// The person's name.
    pub name: String,
    /// The address the person signs in with.
    pub email: String,
    /// The password the account has now, as typed.
    #[ts(optional)]
    pub current_password: Option<String>,
}

/// The members of an [`AccountRequest`], read by serde's derive, which
/// refuses any other member.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AccountFields {
    name: String,
    email: String,
    current_password: Option<String>,
}

impl<'de> Deserialize<'de> for AccountRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let AccountFields {
            name,
            email,
            current_password,
        } = deserialize_object(
            deserializer,
            "a JSON object with the members name, email and, for a new address, \
             current_password",
        )?;
        Ok(Self {
            name,
            email,
            current_password,
        })
    }
}

/// The admin error envelope for an e-mail address that another account has
/// (`409 user.email_taken`, ADR 0021 §4).
///
/// - `email`: the address as sent, trimmed, which the Hungarian message
///   shows.
///
/// `field` is `email`, so the form shows the message at that input. The
/// addresses compare without regard to case, and an account in the trash
/// keeps its address: the unique index `users_lower_email_key` decides
/// (ADR 0011 §3).
#[must_use]
pub fn email_taken_envelope(email: &str) -> ErrorEnvelope {
    ErrorEnvelope {
        field: Some(EMAIL_FIELD.to_owned()),
        params: BTreeMap::from([("email".to_owned(), ErrorParam::Text(email.to_owned()))]),
        ..ErrorEnvelope::new(ErrorCode::UserEmailTaken)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::domain::users::{CURRENT_PASSWORD_FIELD, NAME_FIELD};

    #[test]
    fn a_request_has_the_name_the_address_and_perhaps_the_password() {
        let body = json!({
            NAME_FIELD: " Anna ",
            EMAIL_FIELD: "anna@example.test",
            CURRENT_PASSWORD_FIELD: " x ",
        });
        let request: AccountRequest = serde_json::from_value(body).expect("valid");
        // Read as sent: trimming and checking are the domain's.
        assert_eq!(request.name, " Anna ");
        assert_eq!(request.email, "anna@example.test");
        assert_eq!(request.current_password.as_deref(), Some(" x "));
        for body in [
            r#"{"name":"a","email":"b"}"#,
            r#"{"name":"a","email":"b","current_password":null}"#,
        ] {
            let request: AccountRequest = serde_json::from_str(body).expect(body);
            assert!(request.current_password.is_none(), "{body}");
        }
    }

    #[test]
    fn a_request_refuses_every_other_member_and_shape() {
        // SHR-10: what only the user editor may change, and what nobody may.
        for extra in ["id", "active", "roles", "grants", "token_version", "Name"] {
            let mut body = json!({"name": "a", "email": "b"});
            body[extra] = json!(1);
            let error = serde_json::from_value::<AccountRequest>(body).err();
            let error = error.expect(extra).to_string();
            assert!(
                error.contains(&format!("unknown field `{extra}`")),
                "{error}"
            );
        }
        for body in [
            r#"{"name":"a"}"#,
            r#"{"email":"b"}"#,
            r#"{"name":null,"email":"b"}"#,
            r#"{"name":"a","email":5}"#,
            r#"{"name":"a","email":"b","email":"c"}"#,
            r#"{"name":"a","email":"b","current_password":5}"#,
            r#"["a","b",null]"#,
            "null",
        ] {
            assert!(
                serde_json::from_str::<AccountRequest>(body).is_err(),
                "{body}"
            );
        }
    }

    #[test]
    fn the_password_is_optional_in_typescript() {
        let declaration = AccountRequest::decl(&ts_rs::Config::default());
        assert!(
            declaration.contains("current_password?: string"),
            "{declaration}"
        );
    }

    #[test]
    fn a_taken_address_is_a_409_on_the_address_as_sent() {
        let envelope = email_taken_envelope("Anna@example.test");
        assert_eq!(envelope.error.status(), 409);
        assert_eq!(
            serde_json::to_value(&envelope).expect("serializes"),
            json!({
                "error": "user.email_taken",
                "description": ErrorCode::UserEmailTaken.default_description(),
                "field": "email",
                "params": {"email": "Anna@example.test"},
            })
        );
    }
}
