//! The site settings of the public read API, `GET /api/v1/settings`
//! (public-api.md §6.13, §7.16; parity NEW-03, ADR 0019 §5).
//!
//! [`SiteSettings`] is the one object the endpoint answers: what the public
//! site's footer shows. Its members are the allow-list of ADR 0005: the five
//! fields of §6.13 and nothing else of the stored record, so neither its id
//! nor its version nor its audit columns reach the wire (the admin's
//! `crate::dtos::admin::site_settings::SiteSettingsResponse` has those).
//! [`Phone`] is one of its phone numbers, in display order.
//!
//! A field that nobody filled is `null` and `phones` is then `[]` (§7.16);
//! the admin's save stores empty text as NULL (parity SHR-09), so a stored
//! empty field reads the same as one that was never filled. Before the
//! record's first save the table holds no row, and the endpoint answers
//! [`SiteSettings::EMPTY`], the record with every field empty, as the admin
//! API does (research: DECISIONS R59 (D266)).
//!
//! Every `Option` field carries `#[schema(required = true)]`: serde always
//! writes it, as `null` when empty, and public-api.md §2.1 says every field
//! is present (docs/design/openapi-spike.md §3, rule 1). The doc comments of
//! the types and fields are published as the schemas' descriptions, for API
//! users (rule 5); notes for the Rust reader are `//` comments.

use serde::Serialize;
use utoipa::ToSchema;

use crate::domain::site_settings::Phone as StoredPhone;

/// The school's contact details that the site's footer shows: the postal
/// address, the phone numbers, the contact e-mail address, the e-mail
/// address for feedback about the website and the OM identifier. A field
/// that nobody filled is `null`, and `phones` is then `[]`.
// The members are in the order of public-api.md §6.13, which is also the
// order serde writes them in; the schema lists properties by name
// (`preserve_order` is off, `crate::controllers::v1::openapi`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SiteSettings {
    /// The postal address.
    #[schema(required = true)]
    pub address: Option<String>,
    /// The phone numbers, in display order; `[]` when there are none.
    pub phones: Vec<Phone>,
    /// The school's contact e-mail address, shown in the footer's contact
    /// block.
    #[schema(required = true)]
    pub contact_email: Option<String>,
    /// The e-mail address for feedback about the website, shown on the
    /// footer's bottom line.
    #[schema(required = true)]
    pub footer_email: Option<String>,
    /// The school's OM identifier in the Hungarian education register: six
    /// digits, sent as a string so that a leading zero is kept, for example
    /// `035992`.
    // Six digits by the table's CHECK `site_settings_om_identifier_format`;
    // §6.13 publishes no pattern, so the schema states none.
    #[schema(required = true)]
    pub om_identifier: Option<String>,
}

impl SiteSettings {
    /// The record with every field empty: what the endpoint answers before
    /// the record's first save, when the table holds no row (research:
    /// DECISIONS R59 (D266)). A stored record whose every field was cleared
    /// serializes to the same bytes, so both get the same `ETag`.
    pub const EMPTY: Self = Self {
        address: None,
        phones: Vec::new(),
        contact_email: None,
        footer_email: None,
        om_identifier: None,
    };
}

/// One phone number of the site settings.
// `label` comes first, as public-api.md §6.13 writes `Phone`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Phone {
    /// A caption shown with the number, for example `Titkárság`, or `null`
    /// for a number without one.
    #[schema(required = true)]
    pub label: Option<String>,
    /// The number as written, for example `56/514-953`.
    pub number: String,
}

impl From<StoredPhone> for Phone {
    /// The wire form of a stored phone: its label and number as the save
    /// stored them, already trimmed, an empty label as `None` (parity
    /// SHR-09).
    ///
    /// - `phone`: one phone of the stored record.
    fn from(phone: StoredPhone) -> Self {
        Self {
            label: phone.label,
            number: phone.number,
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::{Value, json};
    use utoipa::PartialSchema;

    use super::*;

    #[test]
    fn the_empty_record_has_every_field_null_and_no_phone() {
        assert_eq!(
            serde_json::to_string(&SiteSettings::EMPTY).expect("serializes"),
            r#"{"address":null,"phones":[],"contactEmail":null,"footerEmail":null,"omIdentifier":null}"#
        );
    }

    #[test]
    fn a_filled_record_serializes_in_camel_case_with_its_phones_in_order() {
        let settings = SiteSettings {
            address: Some("9999 Próbafalva, Minta utca 5.".to_owned()),
            phones: vec![
                Phone {
                    label: Some("Titkárság".to_owned()),
                    number: "56/555-0100".to_owned(),
                },
                Phone {
                    label: None,
                    number: "20/555-0199".to_owned(),
                },
            ],
            contact_email: Some("iroda@example.test".to_owned()),
            footer_email: None,
            om_identifier: Some("012345".to_owned()),
        };
        // The exact bytes: field order of §6.13, UTF-8 written as it is
        // (public-api.md §2.1), and the identifier as a string with its
        // leading zero.
        assert_eq!(
            serde_json::to_string(&settings).expect("serializes"),
            concat!(
                r#"{"address":"9999 Próbafalva, Minta utca 5.","#,
                r#""phones":[{"label":"Titkárság","number":"56/555-0100"},"#,
                r#"{"label":null,"number":"20/555-0199"}],"#,
                r#""contactEmail":"iroda@example.test","footerEmail":null,"#,
                r#""omIdentifier":"012345"}"#
            )
        );
    }

    #[test]
    fn a_stored_phone_keeps_its_label_and_number() {
        assert_eq!(
            Phone::from(StoredPhone {
                number: "+36 (56) 555-0100".to_owned(),
                label: Some("Portás".to_owned()),
            }),
            Phone {
                label: Some("Portás".to_owned()),
                number: "+36 (56) 555-0100".to_owned(),
            }
        );
        assert_eq!(
            Phone::from(StoredPhone {
                number: "20/555-0199".to_owned(),
                label: None,
            })
            .label,
            None
        );
    }

    /// The property names of `schema`, sorted, and its required ones.
    fn properties(schema: &Value) -> (Vec<String>, Vec<String>) {
        let mut names: Vec<String> = schema["properties"]
            .as_object()
            .expect("properties")
            .keys()
            .cloned()
            .collect();
        names.sort();
        let mut required: Vec<String> = schema["required"]
            .as_array()
            .expect("required")
            .iter()
            .map(|name| name.as_str().expect("a name").to_owned())
            .collect();
        required.sort();
        (names, required)
    }

    #[test]
    fn the_schemas_require_exactly_the_fields_of_section_6_13() {
        let settings = serde_json::to_value(SiteSettings::schema()).expect("serializes");
        let (names, required) = properties(&settings);
        assert_eq!(
            names,
            [
                "address",
                "contactEmail",
                "footerEmail",
                "omIdentifier",
                "phones"
            ]
        );
        assert_eq!(required, names, "every field is always present (§2.1)");
        assert_eq!(
            settings["properties"]["phones"]["items"]["$ref"],
            "#/components/schemas/Phone"
        );
        for nullable in ["address", "contactEmail", "footerEmail", "omIdentifier"] {
            assert_eq!(
                settings["properties"][nullable]["type"],
                json!(["string", "null"]),
                "{nullable}"
            );
        }
        let phone = serde_json::to_value(Phone::schema()).expect("serializes");
        let (names, required) = properties(&phone);
        assert_eq!(names, ["label", "number"]);
        assert_eq!(required, names);
        assert_eq!(
            phone["properties"]["label"]["type"],
            json!(["string", "null"])
        );
        assert_eq!(phone["properties"]["number"]["type"], "string");
    }

    /// An optional text of up to 12 characters, accents and quotes included.
    fn text() -> impl Strategy<Value = Option<String>> {
        proptest::option::of("[a-zA-Z0-9áéőű \"\\\\/+()-]{0,12}")
    }

    /// A phone with a number of the stored form and an optional label.
    fn phone() -> impl Strategy<Value = StoredPhone> {
        ("[0-9][0-9 +()/-]{0,15}", text()).prop_map(|(number, label)| StoredPhone { number, label })
    }

    proptest! {
        #[test]
        fn every_record_serializes_with_the_five_fields_and_its_phones_in_order(
            address in text(),
            phones in proptest::collection::vec(phone(), 0..=10),
            contact_email in text(),
            footer_email in text(),
            om_identifier in proptest::option::of("[0-9]{6}"),
        ) {
            let settings = SiteSettings {
                address: address.clone(),
                phones: phones.iter().cloned().map(Phone::from).collect(),
                contact_email: contact_email.clone(),
                footer_email: footer_email.clone(),
                om_identifier: om_identifier.clone(),
            };
            let value = serde_json::to_value(&settings).expect("serializes");
            let wire_phones: Vec<Value> = phones
                .iter()
                .map(|phone| json!({ "label": phone.label, "number": phone.number }))
                .collect();
            prop_assert_eq!(
                value,
                json!({
                    "address": address,
                    "phones": wire_phones,
                    "contactEmail": contact_email,
                    "footerEmail": footer_email,
                    "omIdentifier": om_identifier,
                })
            );
        }
    }
}
