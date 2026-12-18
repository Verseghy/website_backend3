//! The wire side of the admin write contract (parity SHR-10, SHR-13;
//! ADR 0005, ADR 0021 §4): how every create and update reads its request
//! body, and how it answers a field that its validation refused.
//!
//! - **Only declared fields** (SHR-10). A request DTO reads exactly its own
//!   members: its derived field struct carries `deny_unknown_fields`, and
//!   [`deserialize_object`] hands it the members of a JSON object and of
//!   nothing else. A body with an unknown member (an `id`, a `created_by`, a
//!   typo), a repeated member, a missing required one, a member of the wrong
//!   type, or a body that is not a JSON object, is refused whole as
//!   `422 invalid_body` (`controllers::admin::json_rejection_response`)
//!   before any field is checked or written, so a write can never set a
//!   column that its DTO does not declare.
//! - **A left-out optional text is `null`** (SHR-09). It is stored as NULL
//!   (`crate::domain::input::optional_text`), by an update too: a save
//!   replaces every field of the DTO, so leaving the member out clears the
//!   column and never keeps the stored text.
//! - **A field error, never a server error** (SHR-13). The handler checks the
//!   DTO's fields with the resource's domain rules, which mirror every
//!   column limit (`crate::domain::input`), and answers the first refused
//!   field with [`field_error_envelope`]: a `422` whose `field` is the
//!   member and whose `params` fill the Hungarian message (ADR 0021 §4).
//! - **An update may be a revert** (ADR 0011 §4). Every update reads its DTO
//!   inside an [`UpdateRequest`], which takes one more member, `revert_of`:
//!   the revision that the editor loaded into the form. The DTO itself does
//!   not declare it, so a create refuses it like any unknown member. One that
//!   names no revision of the record is [`revert_of_envelope`].
//! - **An update states its version** (ADR 0064). Every update also takes
//!   `version`, the record's `updated_at` as the form read it, and perhaps
//!   `overwrite`, which [`UpdateRequest`] reads beside the DTO; an image upload
//!   of an existing record and a state step send the same members as a
//!   [`VersionRequest`]. A save over a version that changed meanwhile is
//!   [`record_changed_envelope`].
//!
//! The field codes belong to no resource, so they are `snake_case`
//! (ADR 0021 §4): every resource's name, title or colour is refused with the
//! same code and message, and its limit travels in `params`. A rule of one
//! resource (`label.name_taken`, `post.date_required`) gets a dotted code of
//! its own, in that resource's DTO module.

use std::{collections::BTreeMap, fmt, marker::PhantomData};

use chrono::{DateTime, Utc};
use serde::{
    Deserialize, Deserializer,
    de::{
        DeserializeSeed, Error, IntoDeserializer, MapAccess, Visitor, value::MapAccessDeserializer,
    },
};
use ts_rs::TS;

use super::error::{ErrorCode, ErrorEnvelope, ErrorParam};
use crate::domain::{
    input::{FieldError, FieldRule},
    revision::UnknownRevertOf,
    stale_save::{BasedOn, OVERWRITE_FIELD, RecordChanged, VERSION_FIELD},
};

/// Reads `F`, a request DTO's derived field struct, from a JSON object, and
/// from nothing else.
///
/// - `deserializer`: the request body.
/// - `expecting`: what the body must be, for serde's error message, such as
///   "a JSON object with the members name and color".
///
/// serde's derived `Deserialize` also reads a struct from a JSON array of
/// its field values in order, so `["Hírek", "#1E88E5"]` would be a label.
/// The visitor implements only `visit_map`, so anything but an object is
/// refused.
///
/// It streams, as `dtos::admin::auth::LoginRequest` does: the derive reads
/// the members as they are parsed (`MapAccessDeserializer`), refuses a body
/// at the name of its first unknown or repeated member, before that
/// member's value is parsed, and keeps only the declared values. Reading a
/// `serde_json::Map` or `Value` first would build the whole body in memory
/// before any member is checked, and keep the last of two members with the
/// same name (recipe 1 step 6 of the project skill).
///
/// # Errors
///
/// serde's error for a body that is not a JSON object, or whose members the
/// derive of `F` refuses.
pub fn deserialize_object<'de, D, F>(
    deserializer: D,
    expecting: &'static str,
) -> Result<F, D::Error>
where
    D: Deserializer<'de>,
    F: Deserialize<'de>,
{
    deserializer.deserialize_map(ObjectOnly {
        expecting,
        fields: PhantomData,
    })
}

/// The visitor of [`deserialize_object`]: a map, handed unread to `F`.
struct ObjectOnly<F> {
    /// What the body must be, for serde's error message.
    expecting: &'static str,
    /// The field struct it reads; `fn() -> F` keeps the visitor `Send` and
    /// `Sync` whatever `F` is.
    fields: PhantomData<fn() -> F>,
}

impl<'de, F: Deserialize<'de>> Visitor<'de> for ObjectOnly<F> {
    type Value = F;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.expecting)
    }

    /// Hands the map, unread, to the derive of `F`.
    ///
    /// - `map`: the members of the JSON object, read one by one.
    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<F, A::Error> {
        F::deserialize(MapAccessDeserializer::new(map))
    }
}

/// The member of an [`UpdateRequest`] that names the revision a revert was
/// loaded from, which its DTO does not declare.
const REVERT_OF: &str = "revert_of";

/// The body of an update: the resource's request DTO, the version of the
/// record that the form read (`version`, the record's `updated_at`, and
/// `overwrite: true` to save over a newer one on purpose; ADR 0064), and for
/// a revert the number of the revision whose values the editor loaded into
/// the form.
// serde-flatten would buffer the members before the DTO sees them, and does
// not work with `deny_unknown_fields`; ts-rs cannot flatten a type parameter,
// so the TypeScript type is written out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, TS)]
#[ts(
    export,
    export_to = "../admin/src/bindings/",
    bound = "F: TS",
    type = "F & { version: string, overwrite?: boolean, revert_of?: number }"
)]
pub struct UpdateRequest<F> {
    /// The resource's request DTO, read exactly as a create reads it.
    pub fields: F,
    /// The `revert_of` member, unchecked: `models::revisions::record_save`
    /// compares it with the record's revisions. `None` when the body has none.
    pub revert_of: Option<i32>,
    /// The version that the update is based on, from the members `version`
    /// and `overwrite`: `models::stale_save` compares it with the stored one
    /// on the locked row.
    pub based_on: BasedOn,
}

impl<'de, F: Deserialize<'de>> Deserialize<'de> for UpdateRequest<F> {
    /// Reads the DTO's members, `version`, `overwrite` and `revert_of`, in any
    /// order, from a JSON object.
    ///
    /// - `deserializer`: the request body.
    ///
    /// Every rule of [`deserialize_object`] holds: the DTO still refuses the
    /// first member that it does not declare. `version` is required, an RFC
    /// 3339 instant; `overwrite` is a boolean and may be left out; a repeated
    /// member of the three, a `null` or a value of another type is refused
    /// too.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(UpdateVisitor(PhantomData))
    }
}

/// The visitor of an [`UpdateRequest`].
struct UpdateVisitor<F>(PhantomData<fn() -> F>);

impl<'de, F: Deserialize<'de>> Visitor<'de> for UpdateVisitor<F> {
    type Value = UpdateRequest<F>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON object")
    }

    /// Hands the DTO every member but the update's own, as it is parsed.
    ///
    /// - `map`: the members of the JSON object, read one by one.
    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        let mut own = UpdateMembers::default();
        let fields = F::deserialize(MapAccessDeserializer::new(TakeUpdateMembers {
            map,
            own: &mut own,
        }))?;
        let version = own
            .version
            .ok_or_else(|| A::Error::missing_field(VERSION_FIELD))?;
        Ok(UpdateRequest {
            fields,
            revert_of: own.revert_of,
            based_on: BasedOn::new(version, own.overwrite.unwrap_or(false)),
        })
    }
}

/// The members of an update that its DTO does not declare, as they were read.
#[derive(Default)]
struct UpdateMembers {
    /// `revert_of`, once it was read.
    revert_of: Option<i32>,
    /// `version`, once it was read.
    version: Option<DateTime<Utc>>,
    /// `overwrite`, once it was read.
    overwrite: Option<bool>,
}

/// Reads the value of one of the update's own members into `slot`.
///
/// - `map`: the members of the JSON object, at the member's value.
/// - `slot`: where the value goes.
/// - `name`: the member's name, for the error of a repeated one.
fn take_once<'de, A: MapAccess<'de>, T: Deserialize<'de>>(
    map: &mut A,
    slot: &mut Option<T>,
    name: &'static str,
) -> Result<(), A::Error> {
    if slot.is_some() {
        return Err(A::Error::duplicate_field(name));
    }
    *slot = Some(map.next_value()?);
    Ok(())
}

/// The members of a JSON object without the update's own, which it keeps.
struct TakeUpdateMembers<'a, A> {
    /// The members of the object.
    map: A,
    /// The update's own members, once they were read.
    own: &'a mut UpdateMembers,
}

impl<'de, A: MapAccess<'de>> MapAccess<'de> for TakeUpdateMembers<'_, A> {
    type Error = A::Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, A::Error> {
        while let Some(name) = self.map.next_key::<String>()? {
            match name.as_str() {
                REVERT_OF => take_once(&mut self.map, &mut self.own.revert_of, REVERT_OF)?,
                VERSION_FIELD => take_once(&mut self.map, &mut self.own.version, VERSION_FIELD)?,
                OVERWRITE_FIELD => {
                    take_once(&mut self.map, &mut self.own.overwrite, OVERWRITE_FIELD)?;
                }
                _ => return seed.deserialize(name.into_deserializer()).map(Some),
            }
        }
        Ok(None)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, A::Error> {
        self.map.next_value_seed(seed)
    }
}

/// The body of a step that changes an existing record without a form of
/// fields: an image upload's first part, `fields`, and the body of a state
/// step, such as an account's deactivation. It names the version of the
/// record that the editor saw (ADR 0064).
///
/// Read only from a JSON object with these members and no other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct VersionRequest {
    /// The record's `updated_at` as the editor read it, an RFC 3339 instant.
    pub version: DateTime<Utc>,
    /// `true` to change the record even when it was saved again after
    /// `version`.
    #[ts(optional)]
    pub overwrite: Option<bool>,
}

impl VersionRequest {
    /// What the step is based on.
    #[must_use]
    pub fn based_on(&self) -> BasedOn {
        BasedOn::new(self.version, self.overwrite.unwrap_or(false))
    }
}

/// The members of a [`VersionRequest`], read by serde's derive, which refuses
/// any other member.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VersionFields {
    version: DateTime<Utc>,
    overwrite: Option<bool>,
}

impl<'de> Deserialize<'de> for VersionRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body or part.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let VersionFields { version, overwrite } = deserialize_object(
            deserializer,
            "a JSON object with the member version and perhaps overwrite",
        )?;
        Ok(Self { version, overwrite })
    }
}

/// The admin error envelope of a save whose record was saved again after the
/// version that the save is based on: `409 record_changed`, with no field
/// (ADR 0064 §3).
///
/// - `error`: the refusal, from `models::stale_save::record_changed`.
///
/// The English `description` names both versions; the Hungarian message
/// needs neither, so `params` is empty.
#[must_use]
pub fn record_changed_envelope(error: RecordChanged) -> ErrorEnvelope {
    ErrorEnvelope {
        description: error.to_string(),
        ..ErrorEnvelope::new(ErrorCode::RecordChanged)
    }
}

/// The admin error envelope of an update whose `revert_of` names no revision
/// of its record: a `422` on that member.
///
/// - `error`: the refusal, from `models::revisions::unknown_revert_of`.
#[must_use]
pub fn revert_of_envelope(error: UnknownRevertOf) -> ErrorEnvelope {
    ErrorEnvelope {
        description: error.to_string(),
        field: Some(REVERT_OF.to_owned()),
        ..ErrorEnvelope::new(ErrorCode::InvalidRevertOf)
    }
}

/// The admin error envelope for a field that a write's validation refused
/// (ADR 0021 §4).
///
/// - `error`: the refused field and the rule it broke.
///
/// The status is `422`. `field` is the member as the request DTO spells it,
/// so the form shows the message at that input; the English `description`
/// names the field and the rule; `params` holds what the Hungarian message
/// needs, `max` (in characters) for a text that is too long, `min` for one that
/// is too short, `max_year` for a day that cannot be stored, `min` and `max`
/// for a whole number outside its range, `folder` for a file of the media
/// library outside the field's folder, and nothing for the other rules.
#[must_use]
pub fn field_error_envelope(error: &FieldError) -> ErrorEnvelope {
    let (code, params) = match error.rule {
        FieldRule::Required => (ErrorCode::FieldRequired, BTreeMap::new()),
        FieldRule::TooLong { max } => (
            ErrorCode::FieldTooLong,
            // Every limit is a small constant; the fallback only keeps the
            // conversion total.
            BTreeMap::from([(
                "max".to_owned(),
                ErrorParam::Number(i64::try_from(max).unwrap_or(i64::MAX)),
            )]),
        ),
        FieldRule::TooShort { min } => (
            ErrorCode::FieldTooShort,
            BTreeMap::from([(
                "min".to_owned(),
                ErrorParam::Number(i64::try_from(min).unwrap_or(i64::MAX)),
            )]),
        ),
        FieldRule::InvalidCharacter => (ErrorCode::FieldInvalidCharacter, BTreeMap::new()),
        FieldRule::InvalidColor => (ErrorCode::FieldInvalidColor, BTreeMap::new()),
        FieldRule::InvalidDay { max_year } => (
            ErrorCode::FieldInvalidDay,
            BTreeMap::from([(
                "max_year".to_owned(),
                ErrorParam::Number(i64::from(max_year)),
            )]),
        ),
        FieldRule::InvalidTime => (ErrorCode::FieldInvalidTime, BTreeMap::new()),
        FieldRule::InvalidEmail => (ErrorCode::FieldInvalidEmail, BTreeMap::new()),
        FieldRule::UnknownImage => (ErrorCode::FieldUnknownImage, BTreeMap::new()),
        FieldRule::UnavailableRecord => (ErrorCode::FieldUnavailableRecord, BTreeMap::new()),
        FieldRule::OutOfRange { min, max } => (
            ErrorCode::FieldOutOfRange,
            BTreeMap::from([
                ("min".to_owned(), ErrorParam::Number(min)),
                ("max".to_owned(), ErrorParam::Number(max)),
            ]),
        ),
        FieldRule::InvalidLink => (ErrorCode::FieldInvalidLink, BTreeMap::new()),
        FieldRule::InvalidLibraryImage => (ErrorCode::FieldInvalidLibraryImage, BTreeMap::new()),
        FieldRule::InvalidLibraryPdf => (ErrorCode::FieldInvalidLibraryPdf, BTreeMap::new()),
        FieldRule::OutsideLibraryFolder { folder } => (
            ErrorCode::FieldOutsideLibraryFolder,
            BTreeMap::from([("folder".to_owned(), ErrorParam::Text(folder.to_owned()))]),
        ),
        FieldRule::MissingLibraryFile => (ErrorCode::FieldMissingLibraryFile, BTreeMap::new()),
        FieldRule::NotPdf => (ErrorCode::FieldNotPdf, BTreeMap::new()),
    };
    ErrorEnvelope {
        description: error.to_string(),
        field: Some(error.field.to_owned()),
        params,
        ..ErrorEnvelope::new(code)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A stand-in field struct, refusing unknown members like every request
    /// DTO's.
    #[derive(Debug, PartialEq, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Probe {
        name: String,
        color: String,
    }

    /// A stand-in request DTO read through [`deserialize_object`].
    #[derive(Debug, PartialEq)]
    struct ProbeRequest(Probe);

    impl<'de> Deserialize<'de> for ProbeRequest {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            deserialize_object(deserializer, "a probe object").map(Self)
        }
    }

    fn read(body: &str) -> Result<ProbeRequest, serde_json::Error> {
        serde_json::from_str(body)
    }

    #[test]
    fn an_object_with_exactly_the_declared_members_is_read() {
        assert_eq!(
            read(r##"{"color":"#123456","name":"Hírek"}"##).expect("valid"),
            ProbeRequest(Probe {
                name: "Hírek".to_owned(),
                color: "#123456".to_owned(),
            })
        );
    }

    #[test]
    fn anything_but_an_object_is_refused_with_the_expected_shape() {
        for body in [
            r##"["Hírek","#123456"]"##,
            r#""Hírek""#,
            "5",
            "null",
            "true",
        ] {
            let error = read(body).expect_err(body);
            assert_eq!(
                error.classify(),
                serde_json::error::Category::Data,
                "{body}"
            );
            assert!(
                error.to_string().contains("a probe object"),
                "{body}: {error}"
            );
        }
    }

    #[test]
    fn an_unknown_repeated_missing_or_mistyped_member_is_refused() {
        for (body, message) in [
            (
                r##"{"name":"a","color":"#123456","id":7}"##,
                "unknown field `id`",
            ),
            (
                r##"{"name":"a","color":"#123456","created_by":1}"##,
                "unknown field `created_by`",
            ),
            (
                r##"{"name":"a","name":"b","color":"#123456"}"##,
                "duplicate field `name`",
            ),
            (r#"{"name":"a"}"#, "missing field `color`"),
            (r##"{"name":5,"color":"#123456"}"##, "invalid type"),
            (r##"{"name":null,"color":"#123456"}"##, "invalid type"),
        ] {
            let error = read(body).expect_err(body);
            assert!(error.to_string().contains(message), "{body}: {error}");
        }
    }

    #[test]
    fn a_body_is_refused_at_its_first_unknown_member_without_reading_on() {
        // What follows the unknown member is not JSON at all: a data error
        // that names the member shows that nothing after it was parsed.
        let error = read(r#"{"id": this is not JSON"#).expect_err("refused");
        assert_eq!(error.classify(), serde_json::error::Category::Data);
        assert!(error.to_string().contains("unknown field `id`"), "{error}");
    }

    fn read_update(body: &str) -> Result<UpdateRequest<ProbeRequest>, serde_json::Error> {
        serde_json::from_str(body)
    }

    /// The version that the probe updates are based on.
    const VERSION: &str = "2026-12-09T08:15:30.123456Z";

    fn version() -> DateTime<Utc> {
        VERSION.parse().expect("an RFC 3339 instant")
    }

    #[test]
    fn an_update_is_the_dto_its_version_and_perhaps_a_revision_number_wherever_they_stand() {
        let v = VERSION;
        for (body, revert_of, overwrite) in [
            (
                format!(r##"{{"name":"a","color":"#123456","version":"{v}"}}"##),
                None,
                false,
            ),
            (
                format!(r##"{{"version":"{v}","revert_of":3,"name":"a","color":"#123456"}}"##),
                Some(3),
                false,
            ),
            (
                format!(
                    r##"{{"name":"a","revert_of":-1,"overwrite":false,"color":"#123456","version":"{v}"}}"##
                ),
                Some(-1),
                false,
            ),
            (
                format!(
                    r##"{{"overwrite":true,"name":"a","color":"#123456","revert_of":2147483647,"version":"{v}"}}"##
                ),
                Some(i32::MAX),
                true,
            ),
        ] {
            assert_eq!(
                read_update(&body).expect(&body),
                UpdateRequest {
                    fields: ProbeRequest(Probe {
                        name: "a".to_owned(),
                        color: "#123456".to_owned(),
                    }),
                    revert_of,
                    based_on: BasedOn::new(version(), overwrite),
                }
            );
        }
        // The DTO on its own, as a create reads it, does not know the members.
        for member in [
            r#""revert_of":3"#,
            r#""version":"2026-12-09T08:15:30Z""#,
            r#""overwrite":true"#,
        ] {
            let body = format!(r##"{{"name":"a","color":"#123456",{member}}}"##);
            let error = read(&body).expect_err("an unknown member");
            assert!(error.to_string().contains("unknown field"), "{error}");
        }
    }

    #[test]
    fn a_version_in_another_offset_or_without_fraction_is_the_same_instant() {
        for (sent, expected) in [
            ("2026-12-09T09:15:30.123456+01:00", VERSION),
            ("2026-12-09T08:15:30Z", "2026-12-09T08:15:30Z"),
        ] {
            let body = format!(r##"{{"name":"a","color":"#123456","version":"{sent}"}}"##);
            assert_eq!(
                read_update(&body).expect(&body).based_on.version(),
                expected.parse::<DateTime<Utc>>().expect("an instant"),
                "{sent}"
            );
        }
    }

    #[test]
    fn an_update_refuses_what_its_dto_refuses_and_any_other_member_of_its_own() {
        for (body, message) in [
            (r##"["a","#123456"]"##, "expected a JSON object"),
            ("null", "expected a JSON object"),
            (r#"{"revert_of":3}"#, "missing field `name`"),
            // Nothing after the unknown member is parsed.
            (
                r#"{"revert_of":3,"id": this is not JSON"#,
                "unknown field `id`",
            ),
            (
                r#"{"name":"a","revert_of":3,"name":"b"}"#,
                "duplicate field `name`",
            ),
            (
                r#"{"revert_of":3,"revert_of":3}"#,
                "duplicate field `revert_of`",
            ),
            (r#"{"revert_of":null}"#, "invalid type: null"),
            (r#"{"revert_of":"3"}"#, "invalid type: string"),
            (r#"{"revert_of":3.5}"#, "invalid type: floating point"),
            (r#"{"revert_of":2147483648}"#, "invalid value: integer"),
            (
                r##"{"name":"a","color":"#123456"}"##,
                "missing field `version`",
            ),
            (
                r##"{"name":"a","color":"#123456","revert_of":3,"overwrite":true}"##,
                "missing field `version`",
            ),
            (
                r#"{"version":"2026-12-09T08:15:30Z","version":"2026-12-09T08:15:30Z"}"#,
                "duplicate field `version`",
            ),
            (r#"{"version":null}"#, "invalid type: null"),
            (
                r#"{"version":5}"#,
                "an RFC 3339 formatted date and time string",
            ),
            (
                r#"{"version":"yesterday"}"#,
                "input contains invalid characters",
            ),
            (r#"{"version":"2026-12-09"}"#, "premature end of input"),
            (
                r#"{"overwrite":true,"overwrite":true}"#,
                "duplicate field `overwrite`",
            ),
            (r#"{"overwrite":null}"#, "invalid type: null"),
            (r#"{"overwrite":"true"}"#, "invalid type: string"),
            (r#"{"overwrite":1}"#, "invalid type: integer"),
        ] {
            let error = read_update(body).expect_err(body);
            assert_eq!(
                error.classify(),
                serde_json::error::Category::Data,
                "{body}"
            );
            assert!(error.to_string().contains(message), "{body}: {error}");
        }
    }

    #[test]
    fn a_version_request_is_its_version_and_perhaps_an_overwrite() {
        for (body, overwrite) in [
            (format!(r#"{{"version":"{VERSION}"}}"#), false),
            (
                format!(r#"{{"overwrite":false,"version":"{VERSION}"}}"#),
                false,
            ),
            (
                format!(r#"{{"version":"{VERSION}","overwrite":true}}"#),
                true,
            ),
        ] {
            let request: VersionRequest = serde_json::from_str(&body).expect(&body);
            assert_eq!(request.version, version());
            assert_eq!(request.based_on(), BasedOn::new(version(), overwrite));
        }
    }

    #[test]
    fn a_version_request_refuses_anything_else() {
        let unknown = format!(r#"{{"version":"{VERSION}","id":1}}"#);
        let repeated = format!(r#"{{"version":"{VERSION}","version":"{VERSION}"}}"#);
        let mistyped = format!(r#"{{"version":"{VERSION}","overwrite":"yes"}}"#);
        let array = format!(r#"["{VERSION}"]"#);
        for (body, message) in [
            ("{}", "missing field `version`"),
            (r#"{"overwrite":true}"#, "missing field `version`"),
            (unknown.as_str(), "unknown field `id`"),
            (repeated.as_str(), "duplicate field `version`"),
            (r#"{"version":null}"#, "invalid type: null"),
            (
                r#"{"version":"tomorrow"}"#,
                "input contains invalid characters",
            ),
            (mistyped.as_str(), "invalid type: string"),
            (array.as_str(), "a JSON object with the member version"),
            ("null", "a JSON object with the member version"),
        ] {
            let error = serde_json::from_str::<VersionRequest>(body).expect_err(body);
            assert_eq!(
                error.classify(),
                serde_json::error::Category::Data,
                "{body}"
            );
            assert!(error.to_string().contains(message), "{body}: {error}");
        }
    }

    #[test]
    fn a_changed_record_is_a_409_without_a_field() {
        let stored = "2026-12-09T08:20:00Z".parse().expect("an instant");
        let envelope = record_changed_envelope(RecordChanged {
            based_on: version(),
            stored,
        });
        assert_eq!(envelope.error.status(), 409);
        let value = serde_json::to_value(&envelope).expect("serializes");
        assert_eq!(value["error"], "record_changed");
        assert_eq!(value["field"], serde_json::Value::Null);
        assert_eq!(value["params"], json!({}));
        let description = value["description"].as_str().expect("a description");
        assert!(description.contains("overwrite"), "{description}");
    }

    #[test]
    fn an_unknown_revision_is_a_422_on_revert_of() {
        let envelope = revert_of_envelope(UnknownRevertOf { revert_of: 9 });
        assert_eq!(envelope.error.status(), 422);
        assert_eq!(
            serde_json::to_value(&envelope).expect("serializes"),
            json!({
                "error": "invalid_revert_of",
                "description": "the record has no revision 9 to revert to",
                "field": "revert_of",
                "params": {},
            })
        );
    }

    #[test]
    fn every_field_rule_is_a_422_on_its_field_with_its_params() {
        for (rule, code, params) in [
            (FieldRule::Required, "field_required", json!({})),
            (
                FieldRule::TooLong { max: 64 },
                "field_too_long",
                json!({"max": 64}),
            ),
            (
                FieldRule::TooShort { min: 2 },
                "field_too_short",
                json!({"min": 2}),
            ),
            (
                FieldRule::InvalidCharacter,
                "field_invalid_character",
                json!({}),
            ),
            (FieldRule::InvalidColor, "field_invalid_color", json!({})),
            (
                FieldRule::InvalidDay { max_year: 2099 },
                "field_invalid_day",
                json!({"max_year": 2099}),
            ),
            (FieldRule::InvalidTime, "field_invalid_time", json!({})),
            (FieldRule::InvalidEmail, "field_invalid_email", json!({})),
            (FieldRule::UnknownImage, "field_unknown_image", json!({})),
            (
                FieldRule::UnavailableRecord,
                "field_unavailable_record",
                json!({}),
            ),
            (
                FieldRule::OutOfRange { min: 1, max: 1000 },
                "field_out_of_range",
                json!({"min": 1, "max": 1000}),
            ),
            (FieldRule::InvalidLink, "field_invalid_link", json!({})),
            (
                FieldRule::InvalidLibraryImage,
                "field_invalid_library_image",
                json!({}),
            ),
            (
                FieldRule::InvalidLibraryPdf,
                "field_invalid_library_pdf",
                json!({}),
            ),
            (
                FieldRule::OutsideLibraryFolder {
                    folder: "uploads/diaktoll",
                },
                "field_outside_library_folder",
                json!({"folder": "uploads/diaktoll"}),
            ),
            (
                FieldRule::MissingLibraryFile,
                "field_missing_library_file",
                json!({}),
            ),
            (FieldRule::NotPdf, "field_not_pdf", json!({})),
        ] {
            let error = FieldError::new("name", rule);
            let envelope = field_error_envelope(&error);
            assert_eq!(envelope.error.status(), 422, "{rule:?}");
            assert_eq!(
                serde_json::to_value(&envelope).expect("serializes"),
                json!({
                    "error": code,
                    "description": error.to_string(),
                    "field": "name",
                    "params": params,
                })
            );
        }
    }
}
