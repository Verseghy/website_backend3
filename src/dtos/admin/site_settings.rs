//! Wire types of the site settings, „Oldalbeállítások” (parity NEW-03; ADR
//! 0019 §5).
//!
//! `GET /api/admin/site-settings` answers the one record as a
//! [`SiteSettingsResponse`], the empty record before its first save.
//! `PUT /api/admin/site-settings` reads a [`SiteSettingsRequest`] inside the
//! write contract's `super::write::UpdateRequest` (only its declared members,
//! from a JSON object only, parity SHR-10; the version the save is based on,
//! ADR 0064) and answers the saved record. There is no create and no delete:
//! the record cannot be deleted (ADR 0007 §4).
//!
//! A refused field is answered with [`site_settings_input_envelope`]: the
//! shared field envelope for the rules every resource shares, and the
//! settings' own codes for the phone list's length, a phone number's
//! format (its characters and its digit) and the OM identifier's format. A
//! refusal of one phone's field names it by its path, such as
//! `phones.2.number`, which the admin form shows the message at (ADR 0021
//! §4: the request field the error belongs to, spelt as the DTO serialises
//! it).

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use super::{
    error::{ErrorCode, ErrorEnvelope, ErrorParam},
    write::{deserialize_object, field_error_envelope},
};
use crate::domain::site_settings::{PHONES_MAX, Phone, PhoneDraft, SiteSettingsInputError};

/// One phone number of the site settings, in display order: as the admin
/// reads it, and as a save sends it.
///
/// A save sends `number` and may leave `label` out or send `null` for a
/// number without a label; any other member is refused. The server trims
/// both: the number then has 1 to 32 characters of the digits, the space
/// and `+ ( ) / -`, at least one of them a digit, the label at most 64
/// characters.
// The doc comment above is exported into the TypeScript binding. The
// members are spelt as `domain::site_settings::NUMBER_FIELD` and
// `LABEL_FIELD`; the tests below hold the two together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct SitePhone {
    /// The number as written, for example `56/514-953`.
    pub number: String,
    /// The label shown with the number, for example „Titkárság”, or `null`.
    pub label: Option<String>,
}

impl From<Phone> for SitePhone {
    /// The wire's phone of a stored one.
    ///
    /// - `phone`: the stored phone.
    fn from(phone: Phone) -> Self {
        Self {
            number: phone.number,
            label: phone.label,
        }
    }
}

impl SitePhone {
    /// The phone as sent, for the domain's check
    /// (`crate::domain::site_settings::SiteSettingsInput::check`).
    #[must_use]
    pub fn draft(&self) -> PhoneDraft<'_> {
        PhoneDraft {
            number: &self.number,
            label: self.label.as_deref(),
        }
    }
}

/// The members of a [`SitePhone`] in a request, read by serde's derive,
/// which refuses a missing number, a repeated or wrongly typed member and,
/// through `deny_unknown_fields`, an unknown one (parity SHR-10).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PhoneFields {
    number: String,
    // A left-out label is `null`, as every optional text is (SHR-09).
    label: Option<String>,
}

impl<'de> Deserialize<'de> for SitePhone {
    /// Reads a phone from a JSON object only (`deserialize_object` says
    /// why).
    ///
    /// - `deserializer`: the phone's JSON value.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let PhoneFields { number, label } = deserialize_object(
            deserializer,
            "a JSON object with the member number, and perhaps label",
        )?;
        Ok(Self { number, label })
    }
}

/// The site settings as the admin reads them, on the „Oldalbeállítások”
/// screen: what the public site's footer shows.
///
/// Before the first save every text is `null`, `phones` is `[]` and
/// `version` is `1970-01-01T00:00:00Z`, the version of a record that was
/// never saved, which a first save sends back like any other version.
// The doc comment above is exported into the TypeScript binding. The audit
// columns are left out: the history panel reads them from the revisions
// (ADR 0011 §8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct SiteSettingsResponse {
    /// The record's id, always 1: the one record.
    #[ts(type = "number")]
    pub id: i64,
    /// The postal address.
    pub address: Option<String>,
    /// The phone numbers, in display order; `[]` when there are none.
    pub phones: Vec<SitePhone>,
    /// The contact e-mail of the footer's contact block.
    pub contact_email: Option<String>,
    /// The website-feedback e-mail of the footer's bottom line.
    pub footer_email: Option<String>,
    /// The school's OM identifier, six digits with its leading zeros, such
    /// as `035992`.
    pub om_identifier: Option<String>,
    /// The version of the record that this answer shows, its `updated_at` as
    /// an RFC 3339 instant in UTC: an update sends it back unchanged as
    /// `version` (ADR 0064). Compare it only for equality, as text.
    #[ts(type = "string")]
    pub version: DateTime<Utc>,
}

/// The body of a site settings save, `PUT /api/admin/site-settings`: the
/// record's five writable fields.
///
/// Read only from a JSON object with these members: any other member, such
/// as the record's `id`, is refused. `phones` is required, `[]` for none, so
/// a client that does not know it cannot clear the list. A text member left
/// out is `null`, which clears the field. The server trims every text; empty
/// text is `null`. The limits: the address 255 characters, at most 10
/// phones, both e-mails a valid address of at most 254 characters, the OM
/// identifier exactly six digits.
// The doc comment above is exported into the TypeScript binding. The
// members are spelt as `domain::site_settings::ADDRESS_FIELD` and the other
// field constants, the `field` of a refusal; the tests below hold the two
// together.
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct SiteSettingsRequest {
    /// The postal address.
    pub address: Option<String>,
    /// The phone numbers, in display order.
    pub phones: Vec<SitePhone>,
    /// The contact e-mail.
    pub contact_email: Option<String>,
    /// The website-feedback e-mail.
    pub footer_email: Option<String>,
    /// The OM identifier.
    pub om_identifier: Option<String>,
}

/// The members of a [`SiteSettingsRequest`], read by serde's derive.
///
/// The derive refuses a missing `phones`, a repeated or wrongly typed
/// member, a phone that [`SitePhone`] refuses and, through
/// `deny_unknown_fields`, an unknown member (parity SHR-10; research:
/// DECISIONS R15 (D74)).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SiteSettingsFields {
    address: Option<String>,
    // Required, as a post's labels are: a script that does not know the
    // member must not take the numbers off the site.
    phones: Vec<SitePhone>,
    contact_email: Option<String>,
    footer_email: Option<String>,
    om_identifier: Option<String>,
}

impl<'de> Deserialize<'de> for SiteSettingsRequest {
    /// Reads the request from a JSON object only (`deserialize_object` says
    /// why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let SiteSettingsFields {
            address,
            phones,
            contact_email,
            footer_email,
            om_identifier,
        } = deserialize_object(
            deserializer,
            "a JSON object with the members address, phones, contact_email, footer_email and \
             om_identifier",
        )?;
        Ok(Self {
            address,
            phones,
            contact_email,
            footer_email,
            om_identifier,
        })
    }
}

/// The admin error envelope of a settings save that the domain refused
/// (`422`, ADR 0021 §4).
///
/// - `error`: the refusal of
///   `crate::domain::site_settings::SiteSettingsInput::check`.
///
/// A shared rule gets the shared field envelope, its `field` the refused
/// one's path ([`SiteSettingsInputError::field`]): `phones.1.label` for the
/// label of the second phone. The settings' own rules get their dotted
/// codes: `site_settings.too_many_phones` with the limit as `max`,
/// `site_settings.phone_invalid` and `site_settings.om_identifier_invalid`.
#[must_use]
pub fn site_settings_input_envelope(error: &SiteSettingsInputError) -> ErrorEnvelope {
    let (code, params) = match error {
        SiteSettingsInputError::Field(error) => return field_error_envelope(error),
        SiteSettingsInputError::Phone { error: field, .. } => {
            return ErrorEnvelope {
                description: error.to_string(),
                field: Some(error.field()),
                ..field_error_envelope(field)
            };
        }
        SiteSettingsInputError::TooManyPhones => (
            ErrorCode::SiteSettingsTooManyPhones,
            BTreeMap::from([(
                "max".to_owned(),
                // A small constant; the fallback only keeps the conversion
                // total.
                ErrorParam::Number(i64::try_from(PHONES_MAX).unwrap_or(i64::MAX)),
            )]),
        ),
        SiteSettingsInputError::PhoneNumberInvalid { .. } => {
            (ErrorCode::SiteSettingsPhoneInvalid, BTreeMap::new())
        }
        SiteSettingsInputError::OmIdentifierInvalid => {
            (ErrorCode::SiteSettingsOmIdentifierInvalid, BTreeMap::new())
        }
    };
    ErrorEnvelope {
        description: error.to_string(),
        field: Some(error.field()),
        params,
        ..ErrorEnvelope::new(code)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::domain::{
        input::{FieldError, FieldRule},
        site_settings::{
            ADDRESS_FIELD, CONTACT_EMAIL_FIELD, FOOTER_EMAIL_FIELD, LABEL_FIELD, NUMBER_FIELD,
            OM_IDENTIFIER_FIELD, PHONES_FIELD,
        },
    };

    /// A body with every member.
    fn body() -> Value {
        json!({
            ADDRESS_FIELD: "6000 Kecskemét, Dózsa György út 3.",
            PHONES_FIELD: [
                {NUMBER_FIELD: "56/514-953", LABEL_FIELD: "Titkárság"},
                {NUMBER_FIELD: "20/540-4896", LABEL_FIELD: null},
            ],
            CONTACT_EMAIL_FIELD: "iroda@example.test",
            FOOTER_EMAIL_FIELD: null,
            OM_IDENTIFIER_FIELD: "035992",
        })
    }

    #[test]
    fn the_record_serializes_with_its_fields_and_version() {
        let record = SiteSettingsResponse {
            id: 1,
            address: Some("6000 Kecskemét".to_owned()),
            phones: vec![SitePhone {
                number: "56/514-953".to_owned(),
                label: None,
            }],
            contact_email: None,
            footer_email: Some("web@example.test".to_owned()),
            om_identifier: Some("035992".to_owned()),
            version: "2026-12-11T08:15:30.123456Z".parse().expect("RFC 3339"),
        };
        assert_eq!(
            serde_json::to_value(&record).expect("serializes"),
            json!({
                "id": 1,
                "address": "6000 Kecskemét",
                "phones": [{"number": "56/514-953", "label": null}],
                "contact_email": null,
                "footer_email": "web@example.test",
                "om_identifier": "035992",
                "version": "2026-12-11T08:15:30.123456Z",
            })
        );
    }

    #[test]
    fn a_request_has_exactly_the_five_fields() {
        let request: SiteSettingsRequest = serde_json::from_value(body()).expect("valid");
        // Read as sent: trimming and checking are the domain's.
        assert_eq!(
            request,
            SiteSettingsRequest {
                address: Some("6000 Kecskemét, Dózsa György út 3.".to_owned()),
                phones: vec![
                    SitePhone {
                        number: "56/514-953".to_owned(),
                        label: Some("Titkárság".to_owned()),
                    },
                    SitePhone {
                        number: "20/540-4896".to_owned(),
                        label: None,
                    },
                ],
                contact_email: Some("iroda@example.test".to_owned()),
                footer_email: None,
                om_identifier: Some("035992".to_owned()),
            }
        );
        assert_eq!(
            request.phones[0].draft(),
            PhoneDraft {
                number: "56/514-953",
                label: Some("Titkárság"),
            }
        );
        // A left-out text and a left-out label are `null`.
        let short: SiteSettingsRequest =
            serde_json::from_value(json!({"phones": [{"number": "1"}]})).expect("valid");
        assert_eq!(
            short,
            SiteSettingsRequest {
                address: None,
                phones: vec![SitePhone {
                    number: "1".to_owned(),
                    label: None,
                }],
                contact_email: None,
                footer_email: None,
                om_identifier: None,
            }
        );
    }

    #[test]
    fn a_request_refuses_every_member_it_does_not_declare() {
        // SHR-10: what ra-core's record holds besides the fields (`id`,
        // `version` outside an update), the audit columns, the public API's
        // spelling and a typo.
        for extra in [
            "id",
            "version",
            "created_by",
            "updated_at",
            "contactEmail",
            "omIdentifier",
            "Address",
        ] {
            let mut request = body();
            request[extra] = json!(1);
            let error = serde_json::from_value::<SiteSettingsRequest>(request).expect_err(extra);
            assert!(
                error
                    .to_string()
                    .contains(&format!("unknown field `{extra}`")),
                "{extra}: {error}"
            );
        }
        // A phone too.
        for extra in ["id", "position", "Number"] {
            let mut request = body();
            request["phones"][0][extra] = json!(1);
            assert!(
                serde_json::from_value::<SiteSettingsRequest>(request).is_err(),
                "{extra}"
            );
        }
    }

    #[test]
    fn a_request_refuses_a_missing_list_a_mistyped_member_and_non_objects() {
        for body in [
            "{}",
            r#"{"address":"x"}"#,
            r#"{"phones":null}"#,
            r#"{"phones":{}}"#,
            r#"{"phones":["56/514-953"]}"#,
            r#"{"phones":[{"label":"Titkárság"}]}"#,
            r#"{"phones":[{"number":null}]}"#,
            r#"{"phones":[{"number":56514953}]}"#,
            r#"{"phones":[{"number":"1","number":"2"}]}"#,
            r#"{"phones":[["1","x"]]}"#,
            r#"{"phones":[],"om_identifier":35992}"#,
            r#"{"phones":[],"address":"a","address":"b"}"#,
            "[[],null,null,null,null]",
            "null",
        ] {
            assert!(
                serde_json::from_str::<SiteSettingsRequest>(body).is_err(),
                "{body}"
            );
        }
    }

    #[test]
    fn the_bindings_have_a_number_id_and_the_phone_list() {
        let response = SiteSettingsResponse::decl(&ts_rs::Config::default());
        assert!(response.contains("id: number"), "{response}");
        assert!(response.contains("phones: Array<SitePhone>"), "{response}");
        assert!(
            response.contains("om_identifier: string | null"),
            "{response}"
        );
        assert!(!response.contains("bigint"), "{response}");
        let phone = SitePhone::decl(&ts_rs::Config::default());
        assert!(phone.contains("number: string"), "{phone}");
        assert!(phone.contains("label: string | null"), "{phone}");
        let request = SiteSettingsRequest::decl(&ts_rs::Config::default());
        assert!(request.contains("phones: Array<SitePhone>"), "{request}");
        assert!(!request.contains("version"), "{request}");
    }

    #[test]
    fn a_refusal_names_the_field_and_the_settings_codes() {
        let cases = [
            (
                SiteSettingsInputError::Field(FieldError::new(
                    ADDRESS_FIELD,
                    FieldRule::TooLong { max: 255 },
                )),
                json!({
                    "error": "field_too_long",
                    "description": "address is longer than 255 characters once trimmed",
                    "field": "address",
                    "params": {"max": 255},
                }),
            ),
            (
                SiteSettingsInputError::TooManyPhones,
                json!({
                    "error": "site_settings.too_many_phones",
                    "description": "phones holds more than 10 phone numbers",
                    "field": "phones",
                    "params": {"max": 10},
                }),
            ),
            (
                SiteSettingsInputError::Phone {
                    index: 1,
                    error: FieldError::new(LABEL_FIELD, FieldRule::TooLong { max: 64 }),
                },
                json!({
                    "error": "field_too_long",
                    "description": "phones.1.label is longer than 64 characters once trimmed",
                    "field": "phones.1.label",
                    "params": {"max": 64},
                }),
            ),
            (
                SiteSettingsInputError::Phone {
                    index: 0,
                    error: FieldError::new(NUMBER_FIELD, FieldRule::Required),
                },
                json!({
                    "error": "field_required",
                    "description": "phones.0.number is required, but it is empty or only white \
                                    space",
                    "field": "phones.0.number",
                    "params": {},
                }),
            ),
            (
                SiteSettingsInputError::PhoneNumberInvalid { index: 2 },
                json!({
                    "error": "site_settings.phone_invalid",
                    "description": "phones.2.number must hold at least one digit, and only the \
                                    digits, spaces and the characters + ( ) / -",
                    "field": "phones.2.number",
                    "params": {},
                }),
            ),
            (
                SiteSettingsInputError::OmIdentifierInvalid,
                json!({
                    "error": "site_settings.om_identifier_invalid",
                    "description": "om_identifier must be exactly 6 digits",
                    "field": "om_identifier",
                    "params": {},
                }),
            ),
        ];
        for (error, expected) in cases {
            let envelope = site_settings_input_envelope(&error);
            assert_eq!(envelope.error.status(), 422, "{error}");
            assert_eq!(
                serde_json::to_value(&envelope).expect("serializes"),
                expected
            );
        }
    }
}
