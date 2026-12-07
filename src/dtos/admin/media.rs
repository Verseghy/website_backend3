//! Wire types of the media library, „Médiatár” (ADR 0015 §5; parity FILE-01).
//!
//! `GET /api/admin/media?path=` answers a `ListResponse<MediaEntryResponse>`
//! (`super::list`) and `POST /api/admin/media/folders` reads a
//! [`MediaFolderRequest`] and answers the new folder. The two envelope
//! functions are the refusals that the path and name rules of
//! `crate::domain::media_paths` and the volume decide.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use super::{
    error::{ErrorCode, ErrorEnvelope, ErrorParam},
    write::deserialize_object,
};
use crate::domain::{
    media_paths::{FileKind, FolderNameError, UploadsPathError},
    media_rules::MAX_SEGMENT_BYTES,
};

/// The query parameter that names the folder to list.
pub const PATH_PARAMETER: &str = "path";

/// The request member that names the folder which gets the new one.
pub const PARENT_FIELD: &str = "parent";

/// The request member that names the new folder.
pub const NAME_FIELD: &str = "name";

/// What an entry of the media library is. A file's kind comes from its
/// extension alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../admin/src/bindings/")]
pub enum MediaKind {
    /// A folder.
    Folder,
    /// A JPEG, PNG, GIF or WebP image.
    Image,
    /// A PDF document.
    Pdf,
    /// A Word document.
    Document,
    /// An Excel workbook.
    Spreadsheet,
    /// A slide presentation (`.ppt`, `.pptx`).
    Presentation,
    /// Any other file.
    Other,
}

impl From<FileKind> for MediaKind {
    fn from(kind: FileKind) -> Self {
        match kind {
            FileKind::Image => Self::Image,
            FileKind::Pdf => Self::Pdf,
            FileKind::Document => Self::Document,
            FileKind::Spreadsheet => Self::Spreadsheet,
            FileKind::Presentation => Self::Presentation,
            FileKind::Other => Self::Other,
        }
    }
}

/// A folder or a file of the media library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct MediaEntryResponse {
    /// The entry's path, such as `uploads/posts`: the `path` that lists a
    /// folder.
    pub id: String,
    /// The entry's own name, the last segment of `id`.
    pub name: String,
    /// What the entry is.
    pub kind: MediaKind,
    /// The size of a file in bytes; `null` for a folder.
    #[ts(type = "number | null")]
    pub size: Option<u64>,
    /// When it was last modified.
    pub modified_at: DateTime<Utc>,
    /// The file's address on the public website, to copy, never to load;
    /// `null` for a folder.
    pub public_url: Option<String>,
}

/// The body of `POST /api/admin/media/folders`: a new folder.
///
/// Read only from a JSON object with exactly these two string members.
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct MediaFolderRequest {
    /// The path of the folder that gets the new one, such as `uploads`.
    pub parent: String,
    /// The new folder's name; the server trims it.
    pub name: String,
}

/// The members of a [`MediaFolderRequest`], read by serde's derive, which
/// refuses any other member (parity SHR-10).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MediaFolderFields {
    parent: String,
    name: String,
}

impl<'de> Deserialize<'de> for MediaFolderRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let MediaFolderFields { parent, name } = deserialize_object(
            deserializer,
            "a JSON object with the members parent and name",
        )?;
        Ok(Self { parent, name })
    }
}

/// The `422 media.invalid_path` of a path that is not one of the media
/// library.
///
/// - `field`: [`PATH_PARAMETER`] or [`PARENT_FIELD`], where the path came
///   from.
/// - `error`: the rule it breaks, for the English description.
#[must_use]
pub fn invalid_path_envelope(field: &str, error: UploadsPathError) -> ErrorEnvelope {
    ErrorEnvelope {
        description: format!("{field} is not a path of the media library: {error}"),
        field: Some(field.to_owned()),
        ..ErrorEnvelope::new(ErrorCode::MediaInvalidPath)
    }
}

/// The `422` of a name that no new folder can have: `field_required`,
/// `media.invalid_name`, or `media.name_too_long` with `max` in `params`.
///
/// - `error`: the rule the name breaks.
#[must_use]
pub fn folder_name_envelope(error: FolderNameError) -> ErrorEnvelope {
    let mut params = BTreeMap::new();
    let code = match error {
        FolderNameError::Empty => ErrorCode::FieldRequired,
        FolderNameError::Invalid => ErrorCode::MediaInvalidName,
        FolderNameError::TooLong => {
            params.insert(
                "max".to_owned(),
                // A small constant; the fallback only keeps the conversion
                // total.
                ErrorParam::Number(i64::try_from(MAX_SEGMENT_BYTES).unwrap_or(i64::MAX)),
            );
            ErrorCode::MediaNameTooLong
        }
    };
    ErrorEnvelope {
        description: error.to_string(),
        field: Some(NAME_FIELD.to_owned()),
        params,
        ..ErrorEnvelope::new(code)
    }
}

/// The `409 media.name_taken` of a new folder whose parent already has an
/// entry of that name.
///
/// - `name`: the name, trimmed and normalised, which the Hungarian message
///   shows.
#[must_use]
pub fn name_taken_envelope(name: &str) -> ErrorEnvelope {
    ErrorEnvelope {
        field: Some(NAME_FIELD.to_owned()),
        params: BTreeMap::from([("name".to_owned(), ErrorParam::Text(name.to_owned()))]),
        ..ErrorEnvelope::new(ErrorCode::MediaNameTaken)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::domain::media_rules::PathRuleError;

    #[test]
    fn an_entry_serializes_as_the_screen_reads_it() {
        let entry = MediaEntryResponse {
            id: "uploads/a.pdf".to_owned(),
            name: "a.pdf".to_owned(),
            kind: FileKind::Pdf.into(),
            size: Some(12),
            modified_at: DateTime::from_timestamp(1_796_630_400, 0).expect("in range"),
            public_url: Some("https://example.org/storage/uploads/a.pdf".to_owned()),
        };
        assert_eq!(
            serde_json::to_value(entry).expect("serializes"),
            json!({
                "id": "uploads/a.pdf",
                "name": "a.pdf",
                "kind": "pdf",
                "size": 12,
                "modified_at": "2026-12-07T08:00:00Z",
                "public_url": "https://example.org/storage/uploads/a.pdf"
            })
        );
    }

    #[test]
    fn every_file_kind_has_its_wire_name() {
        for (kind, name) in [
            (FileKind::Image, "image"),
            (FileKind::Pdf, "pdf"),
            (FileKind::Document, "document"),
            (FileKind::Spreadsheet, "spreadsheet"),
            (FileKind::Presentation, "presentation"),
            (FileKind::Other, "other"),
        ] {
            assert_eq!(
                serde_json::to_value(MediaKind::from(kind)).expect("serializes"),
                json!(name)
            );
        }
    }

    #[test]
    fn a_folder_request_is_an_object_with_exactly_its_members() {
        assert_eq!(
            serde_json::from_value::<MediaFolderRequest>(json!({"parent": "uploads", "name": "a"}))
                .expect("valid"),
            MediaFolderRequest {
                parent: "uploads".to_owned(),
                name: "a".to_owned(),
            }
        );
        for body in [
            json!(["uploads", "a"]),
            json!({"parent": "uploads"}),
            json!({"parent": "uploads", "name": 5}),
            json!({"parent": "uploads", "name": "a", "mode": "0777"}),
        ] {
            assert!(
                serde_json::from_value::<MediaFolderRequest>(body.clone()).is_err(),
                "{body}"
            );
        }
    }

    #[test]
    fn each_refusal_names_its_field_and_params() {
        let path = UploadsPathError::Rule(PathRuleError::DotSegment);
        for (envelope, status, code, field, params) in [
            (
                invalid_path_envelope(PARENT_FIELD, path),
                422,
                "media.invalid_path",
                "parent",
                json!({}),
            ),
            (
                folder_name_envelope(FolderNameError::Empty),
                422,
                "field_required",
                "name",
                json!({}),
            ),
            (
                folder_name_envelope(FolderNameError::Invalid),
                422,
                "media.invalid_name",
                "name",
                json!({}),
            ),
            (
                folder_name_envelope(FolderNameError::TooLong),
                422,
                "media.name_too_long",
                "name",
                json!({"max": 255}),
            ),
            (
                name_taken_envelope("képek"),
                409,
                "media.name_taken",
                "name",
                json!({"name": "képek"}),
            ),
        ] {
            assert_eq!(envelope.error.status(), status, "{code}");
            let value = serde_json::to_value(&envelope).expect("serializes");
            assert_eq!(value["error"], code);
            assert_eq!(value["field"], field, "{code}");
            assert_eq!(value["params"], params, "{code}");
        }
        assert_eq!(
            invalid_path_envelope(PATH_PARAMETER, path).description,
            "path is not a path of the media library: a path segment is or starts with a dot"
        );
    }
}
