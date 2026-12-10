//! Wire types of two-factor sign-in on the own account page, „Kétlépcsős
//! azonosítás” (ADR 0006 §6; parity AUTH-07, NEW-09).
//!
//! `POST /api/admin/account/totp/start` takes no body and answers a
//! [`TotpStartResponse`]: the new secret, once. `POST .../confirm` reads a
//! [`TotpConfirmRequest`] and `POST .../disable` a [`TotpDisableRequest`],
//! each with the current password and a code (ADR 0069 for the confirmation);
//! both answer `204` with the new session cookie. A code that is not six
//! digits is refused at its field before anything is checked
//! ([`code_format_envelope`]). A wrong code of a set-up is
//! [`wrong_setup_code_envelope`], which the sign-in throttle does not count;
//! one that should turn two-factor off is a failed attempt on it,
//! [`wrong_current_code_envelope`], as is a wrong code at the sign-in's TOTP
//! step. A wrong password is a failed attempt in both requests
//! (`super::auth::wrong_current_password_envelope`).

use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use super::{
    error::{ErrorCode, ErrorEnvelope},
    write::{deserialize_object, field_error_envelope},
};
use crate::domain::{
    input::{FieldError, FieldRule},
    totp_enrolment::{CODE_FIELD, CodeFormatError},
};

/// A new two-factor secret, shown once: the answer of
/// `POST /api/admin/account/totp/start`.
///
/// The admin draws `otpauth_uri` as a QR code for an authenticator app and
/// shows `secret` as text for an app that takes it typed in. Two-factor
/// sign-in stays off until a code from the app confirms it.
// The doc comment above is exported into the TypeScript binding. No `Debug`
// on purpose: it holds the secret, which must never reach a log.
#[derive(Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct TotpStartResponse {
    /// The `otpauth://totp/...` URI of the secret, with the issuer, the
    /// account's e-mail address, SHA-1, 6 digits and 30 seconds.
    pub otpauth_uri: String,
    /// The secret as RFC 4648 base32 text without padding: 32 upper-case
    /// letters and digits 2 to 7.
    pub secret: String,
}

/// The body of `POST /api/admin/account/totp/confirm`: the password and one
/// code from the authenticator app, which turn two-factor sign-in on
/// (ADR 0006 §6, as ADR 0069 amends it).
///
/// Read only from a JSON object with these members and no other. White
/// space in the code is dropped; what is left must be six digits.
// Exported doc comment above. No `Debug` on purpose, as on
// `TotpDisableRequest`: it would print the password.
#[derive(Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct TotpConfirmRequest {
    /// The password the account has now, as typed.
    pub current_password: String,
    /// The code the app shows now, as typed.
    pub code: String,
}

/// The members of a [`TotpConfirmRequest`], read by serde's derive, which
/// refuses any other member.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfirmFields {
    current_password: String,
    code: String,
}

impl<'de> Deserialize<'de> for TotpConfirmRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let ConfirmFields {
            current_password,
            code,
        } = deserialize_object(
            deserializer,
            "a JSON object with the members current_password and code",
        )?;
        Ok(Self {
            current_password,
            code,
        })
    }
}

/// The body of `POST /api/admin/account/totp/disable`: the password and a
/// current code, which turn two-factor sign-in off (ADR 0006 §6).
///
/// Read only from a JSON object with these members and no other.
// Exported doc comment above. No `Debug` on purpose, as on `LoginRequest`:
// it would print the password.
#[derive(Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct TotpDisableRequest {
    /// The password the account has now, as typed.
    pub current_password: String,
    /// The code the authenticator app shows now, as typed.
    pub code: String,
}

/// The members of a [`TotpDisableRequest`], read by serde's derive, which
/// refuses any other member.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DisableFields {
    current_password: String,
    code: String,
}

impl<'de> Deserialize<'de> for TotpDisableRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let DisableFields {
            current_password,
            code,
        } = deserialize_object(
            deserializer,
            "a JSON object with the members current_password and code",
        )?;
        Ok(Self {
            current_password,
            code,
        })
    }
}

/// The `422` envelope of a code that was refused before it was compared, on
/// the field `code`: `field_required` for nothing but white space, and
/// `totp.code_malformed` for anything that is not six digits.
///
/// - `error`: what [`crate::domain::totp_enrolment::typed_code`] found.
#[must_use]
pub fn code_format_envelope(error: CodeFormatError) -> ErrorEnvelope {
    match error {
        CodeFormatError::Empty => {
            field_error_envelope(&FieldError::new(CODE_FIELD, FieldRule::Required))
        }
        CodeFormatError::NotSixDigits => ErrorEnvelope {
            field: Some(CODE_FIELD.to_owned()),
            ..ErrorEnvelope::new(ErrorCode::TotpCodeMalformed)
        },
    }
}

/// The `422 totp.code_wrong` envelope of a set-up's code that is not the
/// new secret's code now, on the field `code`.
///
/// Not a failed sign-in, also after a right password (research: DECISIONS
/// R51 (D227), as built): the session holder has the secret, so the code
/// guards nothing, and a mistyped code or a clock that is off by more than
/// a step is all it tells.
#[must_use]
pub fn wrong_setup_code_envelope() -> ErrorEnvelope {
    ErrorEnvelope {
        field: Some(CODE_FIELD.to_owned()),
        ..ErrorEnvelope::new(ErrorCode::TotpCodeWrong)
    }
}

/// The `401 invalid_credentials` envelope of a current code that is wrong or
/// used already, on the field `code`: one that should turn two-factor off, or
/// complete a sign-in at its TOTP step (`POST /api/admin/auth/totp`,
/// ADR 0006 §4).
///
/// The code is the sign-in's, as for a wrong current password
/// (`super::auth::wrong_current_password_envelope`): the attempt counts on
/// the sign-in throttle. What holds stays: the session of a turn-off, and the
/// `mfa` cookie of the TOTP step, so the admin shows the error at the input
/// and asks nobody to start again.
#[must_use]
pub fn wrong_current_code_envelope() -> ErrorEnvelope {
    ErrorEnvelope {
        description: "The code is wrong or was used already".to_owned(),
        field: Some(CODE_FIELD.to_owned()),
        ..ErrorEnvelope::new(ErrorCode::InvalidCredentials)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    #[test]
    fn the_answer_holds_the_uri_and_the_secret_only() {
        let answer = TotpStartResponse {
            otpauth_uri: "otpauth://totp/a:b?secret=X".to_owned(),
            secret: "X".to_owned(),
        };
        assert_eq!(
            serde_json::to_value(answer).expect("JSON"),
            json!({ "otpauth_uri": "otpauth://totp/a:b?secret=X", "secret": "X" })
        );
    }

    #[test]
    fn the_requests_are_read_from_their_members_only() {
        let confirm: TotpConfirmRequest =
            serde_json::from_value(json!({ "current_password": " y ", "code": " 123 456 " }))
                .expect("valid");
        // Read as sent: dropping the white space is the domain's, and a
        // password is never trimmed.
        assert_eq!(
            (confirm.current_password.as_str(), confirm.code.as_str()),
            (" y ", " 123 456 ")
        );
        let disable: TotpDisableRequest =
            serde_json::from_value(json!({ "current_password": " x ", "code": "1" }))
                .expect("valid");
        assert_eq!(
            (disable.current_password.as_str(), disable.code.as_str()),
            (" x ", "1")
        );
        // The two bodies have the same members and the same refusals.
        for body in [
            json!({}),
            json!({ "code": "123456" }),
            json!({ "current_password": "x" }),
            json!({ "current_password": null, "code": "123456" }),
            json!({ "current_password": "x", "code": 123_456 }),
            json!({ "current_password": "x", "code": "123456", "secret": "X" }),
            json!({ "current_password": "x", "code": "123456", "enabled": false }),
            json!(["x", "123456"]),
            json!("123456"),
        ] {
            let refused = serde_json::from_value::<TotpConfirmRequest>(body.clone());
            assert!(refused.is_err(), "confirm: {body}");
            let refused = serde_json::from_value::<TotpDisableRequest>(body.clone());
            assert!(refused.is_err(), "disable: {body}");
        }
    }

    #[test]
    fn a_code_is_refused_at_its_field() {
        let body = |envelope: ErrorEnvelope| serde_json::to_value(envelope).expect("JSON");
        let required = body(code_format_envelope(CodeFormatError::Empty));
        assert_eq!(
            (&required["error"], &required["field"]),
            (&json!("field_required"), &json!("code"))
        );
        for (envelope, code, status) in [
            (
                code_format_envelope(CodeFormatError::NotSixDigits),
                "totp.code_malformed",
                422,
            ),
            (wrong_setup_code_envelope(), "totp.code_wrong", 422),
            (wrong_current_code_envelope(), "invalid_credentials", 401),
        ] {
            assert_eq!(envelope.error.status(), status, "{code}");
            let sent = body(envelope);
            assert_eq!(
                (&sent["error"], &sent["field"], &sent["params"]),
                (&json!(code), &json!("code"), &json!({}))
            );
            assert!(matches!(&sent["description"], Value::String(text) if !text.is_empty()));
        }
    }
}
