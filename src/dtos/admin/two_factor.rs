//! Wire types of two-factor sign-in on the own account page, „Kétlépcsős
//! azonosítás” (ADR 0006 §6; parity AUTH-07, NEW-09).
//!
//! `POST /api/admin/account/totp/start` takes no body and answers a
//! [`TotpStartResponse`]: the new secret, once. `POST .../confirm` reads a
//! [`TotpConfirmRequest`] and `POST .../disable` a [`TotpDisableRequest`],
//! each with the current password and a code (ADR 0069 for the confirmation);
//! a turn-off takes a recovery code in place of the code
//! ([`SecondFactor`]). The confirmation answers the new recovery codes, once
//! ([`RecoveryCodesResponse`]), with the new session cookie, and the turn-off
//! answers `204` with it. `POST .../recovery-codes` reads a
//! [`RecoveryCodesRequest`], the password and a current code, and answers a
//! new set of recovery codes, once, in place of the old one. A code that is not six
//! digits is refused at its field before anything is checked
//! ([`code_format_envelope`]). A wrong code of a set-up is
//! [`wrong_setup_code_envelope`], which the sign-in throttle does not count;
//! one that should turn two-factor off is a failed attempt on it,
//! [`wrong_current_code_envelope`], as is a wrong code at the sign-in's TOTP
//! step. A wrong password is a failed attempt in every request
//! (`super::auth::wrong_current_password_envelope`), and so is a wrong
//! recovery code ([`wrong_recovery_code_envelope`]); a recovery code that is
//! not even ten characters of its alphabet is refused at its field first
//! ([`recovery_code_format_envelope`]).

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};
use ts_rs::TS;

use super::{
    error::{ErrorCode, ErrorEnvelope},
    write::{deserialize_object, field_error_envelope},
};
use crate::domain::{
    input::{FieldError, FieldRule},
    recovery_codes::{RECOVERY_CODE_FIELD, RecoveryCodeFormatError},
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

/// The second factor of the sign-in's TOTP step and of turning two-factor
/// sign-in off: the code that the authenticator app shows now, or one of the
/// account's recovery codes in its place (ADR 0006 §4, §6).
///
/// A body holds exactly one of the two members.
// Exported doc comment above. No `Debug` on purpose: a recovery code is a
// credential until it is used.
#[derive(Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/", untagged)]
pub enum SecondFactor {
    /// The code of the authenticator app.
    Code {
        /// The code the app shows now, as typed.
        code: String,
    },
    /// A recovery code, „Helyreállító kód”.
    RecoveryCode {
        /// One of the account's unused recovery codes, as typed.
        recovery_code: String,
    },
}

impl SecondFactor {
    /// The factor that a body's two members give, or `None` unless exactly
    /// one of them is there.
    ///
    /// - `code`: the `code` member, if the body has it.
    /// - `recovery_code`: the `recovery_code` member, if the body has it.
    #[must_use]
    pub fn from_members(code: Option<String>, recovery_code: Option<String>) -> Option<Self> {
        match (code, recovery_code) {
            (Some(code), None) => Some(Self::Code { code }),
            (None, Some(recovery_code)) => Some(Self::RecoveryCode { recovery_code }),
            _ => None,
        }
    }
}

/// Reads a member that may be left out but, when it is there, is a string:
/// `null` is refused, as for a member that may not be left out. With
/// `#[serde(default)]`, a member that is not there is `None`.
///
/// - `deserializer`: the member's value.
///
/// # Errors
///
/// serde's error for a value that is not a string.
pub(super) fn present_string<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    String::deserialize(deserializer).map(Some)
}

/// The error of a body that has both factors, or neither.
pub(super) const ONE_FACTOR: &str = "exactly one of the members code and recovery_code";

/// The body of `POST /api/admin/account/totp/disable`: the password and a
/// current code, or a recovery code in its place, which turn two-factor
/// sign-in off (ADR 0006 §6).
///
/// Read only from a JSON object with `current_password` and exactly one of
/// `code` and `recovery_code`, and no other member.
// Exported doc comment above. No `Debug` on purpose, as on `LoginRequest`:
// it would print the password.
#[derive(Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct TotpDisableRequest {
    /// The password the account has now, as typed.
    pub current_password: String,
    /// The code of the authenticator app, or a recovery code.
    #[ts(flatten)]
    pub factor: SecondFactor,
}

/// The members of a [`TotpDisableRequest`], read by serde's derive, which
/// refuses any other member.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DisableFields {
    current_password: String,
    #[serde(default, deserialize_with = "present_string")]
    code: Option<String>,
    #[serde(default, deserialize_with = "present_string")]
    recovery_code: Option<String>,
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
            recovery_code,
        } = deserialize_object(
            deserializer,
            "a JSON object with the members current_password and code or recovery_code",
        )?;
        let factor = SecondFactor::from_members(code, recovery_code)
            .ok_or_else(|| D::Error::custom(ONE_FACTOR))?;
        Ok(Self {
            current_password,
            factor,
        })
    }
}

/// The body of `POST /api/admin/account/totp/recovery-codes`: the password
/// and a current code of the authenticator app, which replace the account's
/// recovery codes with a new set (ADR 0006 §6).
///
/// Read only from a JSON object with these members and no other. A recovery
/// code cannot stand in for the code here: the new set is for an account
/// that still has its app.
// Exported doc comment above. No `Debug` on purpose: it would print the
// password.
#[derive(Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct RecoveryCodesRequest {
    /// The password the account has now, as typed.
    pub current_password: String,
    /// The code the app shows now, as typed.
    pub code: String,
}

impl<'de> Deserialize<'de> for RecoveryCodesRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why), with the members of a
    /// [`TotpConfirmRequest`].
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

/// A new set of recovery codes, „Helyreállító kódok”, shown once: the answer
/// of `POST /api/admin/account/totp/confirm` and of
/// `POST /api/admin/account/totp/recovery-codes` (ADR 0006 §6).
///
/// Each code works once, at the sign-in's TOTP step or to turn two-factor
/// sign-in off, in place of the authenticator app's code. The server keeps
/// only their Argon2id hashes, so no later answer shows them again; a new
/// set replaces the old one.
// Exported doc comment above. No `Debug` on purpose: it holds credentials.
#[derive(Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct RecoveryCodesResponse {
    /// The ten codes, each ten lower-case letters and digits of Crockford's
    /// base32 alphabet, without separators. A code is read back in either
    /// case, with white space and hyphens anywhere.
    pub recovery_codes: Vec<String>,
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

/// The `422` envelope of a recovery code that was refused before it was
/// compared, on the field `recovery_code`: `field_required` for nothing but
/// white space and hyphens, and `totp.recovery_code_malformed` for anything
/// that is not ten characters of its alphabet.
///
/// - `error`: what [`crate::domain::recovery_codes::typed_recovery_code`]
///   found.
///
/// Neither is counted on the sign-in throttle, as for a code that is not six
/// digits: nothing was compared.
#[must_use]
pub fn recovery_code_format_envelope(error: RecoveryCodeFormatError) -> ErrorEnvelope {
    match error {
        RecoveryCodeFormatError::Empty => {
            field_error_envelope(&FieldError::new(RECOVERY_CODE_FIELD, FieldRule::Required))
        }
        RecoveryCodeFormatError::Malformed => ErrorEnvelope {
            field: Some(RECOVERY_CODE_FIELD.to_owned()),
            ..ErrorEnvelope::new(ErrorCode::TotpRecoveryCodeMalformed)
        },
    }
}

/// The `401 invalid_credentials` envelope of a recovery code that is none of
/// the account's unused ones, on the field `recovery_code`: at the sign-in's
/// TOTP step, or to turn two-factor off.
///
/// A failed attempt on the sign-in throttle, as a wrong code is
/// ([`wrong_current_code_envelope`]), and what holds stays as there.
#[must_use]
pub fn wrong_recovery_code_envelope() -> ErrorEnvelope {
    ErrorEnvelope {
        description: "The recovery code is wrong or was used already".to_owned(),
        field: Some(RECOVERY_CODE_FIELD.to_owned()),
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
    fn the_recovery_codes_answer_holds_the_codes_only() {
        let answer = RecoveryCodesResponse {
            recovery_codes: vec!["0123456789".to_owned(), "abcdefghjk".to_owned()],
        };
        assert_eq!(
            serde_json::to_value(answer).expect("JSON"),
            json!({ "recovery_codes": ["0123456789", "abcdefghjk"] })
        );
    }

    /// The factor of `disable`, as its members.
    fn members(factor: &SecondFactor) -> (Option<&str>, Option<&str>) {
        match factor {
            SecondFactor::Code { code } => (Some(code), None),
            SecondFactor::RecoveryCode { recovery_code } => (None, Some(recovery_code)),
        }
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
        assert_eq!(disable.current_password, " x ");
        assert_eq!(members(&disable.factor), (Some("1"), None));
        let regenerate: RecoveryCodesRequest =
            serde_json::from_value(json!({ "current_password": " z ", "code": "2" }))
                .expect("valid");
        assert_eq!(
            (
                regenerate.current_password.as_str(),
                regenerate.code.as_str()
            ),
            (" z ", "2")
        );
        // The three bodies refuse the same bodies.
        for body in [
            json!({}),
            json!({ "code": "123456" }),
            json!({ "current_password": "x" }),
            json!({ "current_password": null, "code": "123456" }),
            json!({ "current_password": "x", "code": 123_456 }),
            json!({ "current_password": "x", "code": null }),
            json!({ "current_password": "x", "code": "123456", "secret": "X" }),
            json!({ "current_password": "x", "code": "123456", "enabled": false }),
            json!(["x", "123456"]),
            json!("123456"),
        ] {
            let refused = serde_json::from_value::<TotpConfirmRequest>(body.clone());
            assert!(refused.is_err(), "confirm: {body}");
            let refused = serde_json::from_value::<TotpDisableRequest>(body.clone());
            assert!(refused.is_err(), "disable: {body}");
            let refused = serde_json::from_value::<RecoveryCodesRequest>(body.clone());
            assert!(refused.is_err(), "recovery codes: {body}");
        }
    }

    #[test]
    fn a_turn_off_takes_a_recovery_code_in_place_of_the_code() {
        let disable: TotpDisableRequest = serde_json::from_value(
            json!({ "current_password": "x", "recovery_code": " abcde-fghjk " }),
        )
        .expect("valid");
        assert_eq!(members(&disable.factor), (None, Some(" abcde-fghjk ")));
        for body in [
            // Both, or neither, or a null in place of one.
            json!({ "current_password": "x", "code": "1", "recovery_code": "a" }),
            json!({ "current_password": "x", "recovery_code": null }),
            json!({ "current_password": "x", "code": null, "recovery_code": "a" }),
            json!({ "current_password": "x", "recovery_code": 1 }),
        ] {
            let refused = serde_json::from_value::<TotpDisableRequest>(body.clone());
            assert!(refused.is_err(), "disable: {body}");
        }
        // Only the turn-off takes one: the other two need the app's code.
        let body = json!({ "current_password": "x", "recovery_code": "a" });
        assert!(serde_json::from_value::<TotpConfirmRequest>(body.clone()).is_err());
        assert!(serde_json::from_value::<RecoveryCodesRequest>(body).is_err());
    }

    #[test]
    fn a_second_factor_is_exactly_one_member() {
        let code = SecondFactor::from_members(Some("1".to_owned()), None);
        assert!(matches!(code, Some(SecondFactor::Code { code }) if code == "1"));
        let recovery = SecondFactor::from_members(None, Some("a".to_owned()));
        assert!(matches!(
            recovery,
            Some(SecondFactor::RecoveryCode { recovery_code }) if recovery_code == "a"
        ));
        assert!(SecondFactor::from_members(None, None).is_none());
        assert!(SecondFactor::from_members(Some("1".to_owned()), Some("a".to_owned())).is_none());
    }

    #[test]
    fn a_code_is_refused_at_its_field() {
        let body = |envelope: ErrorEnvelope| serde_json::to_value(envelope).expect("JSON");
        let required = body(code_format_envelope(CodeFormatError::Empty));
        assert_eq!(
            (&required["error"], &required["field"]),
            (&json!("field_required"), &json!("code"))
        );
        let required = body(recovery_code_format_envelope(
            RecoveryCodeFormatError::Empty,
        ));
        assert_eq!(
            (&required["error"], &required["field"]),
            (&json!("field_required"), &json!("recovery_code"))
        );
        for (envelope, code, status, field) in [
            (
                code_format_envelope(CodeFormatError::NotSixDigits),
                "totp.code_malformed",
                422,
                "code",
            ),
            (wrong_setup_code_envelope(), "totp.code_wrong", 422, "code"),
            (
                wrong_current_code_envelope(),
                "invalid_credentials",
                401,
                "code",
            ),
            (
                recovery_code_format_envelope(RecoveryCodeFormatError::Malformed),
                "totp.recovery_code_malformed",
                422,
                "recovery_code",
            ),
            (
                wrong_recovery_code_envelope(),
                "invalid_credentials",
                401,
                "recovery_code",
            ),
        ] {
            assert_eq!(envelope.error.status(), status, "{code}");
            let sent = body(envelope);
            assert_eq!(
                (&sent["error"], &sent["field"], &sent["params"]),
                (&json!(code), &json!(field), &json!({}))
            );
            assert!(matches!(&sent["description"], Value::String(text) if !text.is_empty()));
        }
    }
}
