//! Wire types of the media library, „Médiatár” (ADR 0015 §5; parity FILE-01).
//!
//! `GET /api/admin/media?path=` answers a `ListResponse<MediaEntryResponse>`
//! (`super::list`), `POST /api/admin/media/folders` reads a
//! [`MediaFolderRequest`] and answers the new folder, and
//! `POST /api/admin/media/files` reads a [`MediaUploadQuery`] beside its file
//! and answers the stored one. `GET /api/admin/media/references?path=` answers
//! a `ListResponse<MediaReferenceResponse>`, the records that name an entry,
//! and `POST /api/admin/media/references`, the same question about several
//! entries, reads a [`MediaReferencesRequest`] and answers a
//! [`MediaReferencesResponse`], one result per path.
//! `POST /api/admin/media/rename` reads a [`MediaRenameRequest`] and
//! `POST /api/admin/media/move` a [`MediaMoveRequest`], and both answer the
//! entry under its new path. The media trash (ADR 0111): `POST
//! /api/admin/media/delete` reads a [`MediaDeleteRequest`] and answers a
//! [`MediaDeleteResponse`], one result per path, and `GET
//! /api/admin/media/trash` answers a `ListResponse<MediaTrashEntryResponse>`;
//! a restore answers the entry back in its folder, and the bulk restore the
//! global trash's `TrashStepResponse`. An image that the editor uploads into
//! a body, `POST /api/admin/posts/{id}/editor-images` and the same for a
//! page, is answered as an [`EditorImageResponse`]. The envelope functions
//! are the refusals that the path and name rules of
//! `crate::domain::media_paths` and the volume decide.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use super::{
    error::{ErrorCode, ErrorEnvelope, ErrorParam},
    trash::{DeletionResponse, check_length},
    write::deserialize_object,
};
use crate::{
    domain::{
        library_types::LibraryTypeError,
        media_paths::{FileKind, FolderNameError, OnConflict, RelocationError, UploadsPathError},
        media_references::listed_records,
        media_rules::MAX_SEGMENT_BYTES,
        trash::Dependents,
    },
    dtos::shared::CalendarDate,
};

/// The query parameter that names the folder to list or to upload to.
pub const PATH_PARAMETER: &str = "path";

/// The request member that names the folder which gets the new one.
pub const PARENT_FIELD: &str = "parent";

/// The request member that names the new folder.
pub const NAME_FIELD: &str = "name";

/// The request member that names the entry to rename or to move.
pub const PATH_FIELD: &str = "path";

/// The request member that names the folder that a moved entry goes into.
pub const FOLDER_FIELD: &str = "folder";

/// The request member that names the entries to delete, or to look up before
/// that.
pub const PATHS_FIELD: &str = "paths";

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
    /// The file's root-relative address, `/storage/uploads/...`, which the
    /// admin loads and content links to; `null` for a folder.
    pub src: Option<String>,
    /// The file's address on the public website, to copy, never to load;
    /// `null` for a folder.
    pub public_url: Option<String>,
}

/// An image that the rich-text editor uploaded into the body of a post or a
/// page (editor.md §10.1): what the editor's image node needs of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct EditorImageResponse {
    /// The image's root-relative address, `/storage/uploads/...`,
    /// percent-encoded: the `src` that the body stores, which the sanitiser
    /// keeps as it is.
    pub src: String,
    /// The width of the stored image in pixels, before any EXIF orientation
    /// is applied; for an animation, of its canvas.
    pub width: u32,
    /// The height of the stored image, as for `width`.
    pub height: u32,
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

/// The body of `POST /api/admin/media/rename`: a file or a folder renamed in
/// its folder. A file keeps its extension.
///
/// Read only from a JSON object with exactly these two string members.
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct MediaRenameRequest {
    /// The entry's path, such as `uploads/posts/a.jpg`.
    pub path: String,
    /// Its new name; the server trims it.
    pub name: String,
}

/// The members of a [`MediaRenameRequest`], read by serde's derive, which
/// refuses any other member.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MediaRenameFields {
    path: String,
    name: String,
}

impl<'de> Deserialize<'de> for MediaRenameRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let MediaRenameFields { path, name } =
            deserialize_object(deserializer, "a JSON object with the members path and name")?;
        Ok(Self { path, name })
    }
}

/// The body of `POST /api/admin/media/move`: a file or a folder moved into
/// another folder under its own name.
///
/// Read only from a JSON object with exactly these two string members.
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct MediaMoveRequest {
    /// The entry's path, such as `uploads/posts/a.jpg`.
    pub path: String,
    /// The path of the folder it goes into, such as `uploads`.
    pub folder: String,
}

/// The members of a [`MediaMoveRequest`], read by serde's derive, which
/// refuses any other member.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MediaMoveFields {
    path: String,
    folder: String,
}

impl<'de> Deserialize<'de> for MediaMoveRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let MediaMoveFields { path, folder } = deserialize_object(
            deserializer,
            "a JSON object with the members path and folder",
        )?;
        Ok(Self { path, folder })
    }
}

/// The resource of a record that names an entry of the library: the ra-core
/// resource whose edit page opens it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../admin/src/bindings/")]
pub enum MediaReferenceResource {
    /// A Diáktoll issue, whose PDF or cover is the file.
    DiaktollIssues,
    /// A partner banner, whose image is the file or whose link points at it.
    Banners,
    /// A post, whose body names the file.
    Posts,
    /// An information page, whose body names the file.
    Pages,
    /// A menu item, whose link points at the file.
    MenuItems,
    /// A notice of the home page, whose link points at the file.
    Notices,
    /// An event, whose description names the file.
    Events,
}

/// A record that names an entry of the library, or for a folder a file in it
/// (ADR 0015 §5, "References"). One that `blocks` holds the file's path in a
/// field, and a rename, a move or a delete is refused while it does; the
/// others only link to the file, and are left pointing at the old address,
/// since release 1 rewrites no link. A partner banner whose image and link
/// both name the entry comes twice, once with `blocks` and once without.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct MediaReferenceResponse {
    /// Where the record is.
    pub resource: MediaReferenceResource,
    /// The record's id.
    #[ts(type = "number")]
    pub id: i64,
    /// What the admin calls it: a post's, a page's, an event's or an issue's
    /// title, a banner's alternative text, a menu item's name, a notice's
    /// message.
    pub title: String,
    /// An issue's calendar day; `null` for every other record.
    pub date: Option<CalendarDate>,
    /// A live banner's place in the banners' list, from 1; `null` for one in
    /// the trash and for every other record.
    #[ts(type = "number | null")]
    pub place: Option<i64>,
    /// Whether it is in the trash.
    pub trashed: bool,
    /// Whether the entry can be neither renamed nor moved nor deleted while
    /// this record names it. `false` for a banner that names it by the link
    /// behind it, as for every other link.
    pub blocks: bool,
}

/// The body of `POST /api/admin/media/references`: the files and folders
/// that the delete of several entries asks about at once, before it sends
/// them as a [`MediaDeleteRequest`] (ADR 0110 §3). A body and not a query,
/// because a hundred paths with every accent encoded can be longer than what
/// the servers on the way take as an address.
///
/// Read only from a JSON object with exactly this member, which holds 1 to
/// `MAX_STEP_RECORDS` paths, as many as the delete takes.
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct MediaReferencesRequest {
    /// The entries' paths, such as `uploads/posts/a.jpg`.
    pub paths: Vec<String>,
}

impl<'de> Deserialize<'de> for MediaReferencesRequest {
    /// Reads the request as [`deserialize_paths`] says.
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserialize_paths(deserializer).map(|paths| Self { paths })
    }
}

/// The records that name one path of a [`MediaReferencesRequest`], or why
/// there is no list for it: exactly one of `references` and `refusal` is
/// `null`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct MediaReferencesResult {
    /// The path, as the request named it.
    pub path: String,
    /// What `GET /api/admin/media/references` lists for the path, in its
    /// order; `null` with a `refusal`.
    pub references: Option<Vec<MediaReferenceResponse>>,
    /// Why the path has no list, `not_found` for example when somebody
    /// deleted the entry meanwhile. It keeps no list from the other paths.
    pub refusal: Option<ErrorEnvelope>,
}

/// The answer to `POST /api/admin/media/references`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct MediaReferencesResponse {
    /// One result per path of the request, in its order.
    pub results: Vec<MediaReferencesResult>,
}

/// What an upload does with a file that already has its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../admin/src/bindings/")]
pub enum MediaConflict {
    /// „Csere”: the upload takes its place, and the URL stays.
    Replace,
    /// „Mindkettő megtartása”: the upload gets a name with ` (1)`.
    KeepBoth,
}

/// The query of `POST /api/admin/media/files`. Any other parameter, and a
/// repeated one, is refused.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MediaUploadQuery {
    /// The path of the folder that gets the file.
    pub path: String,
    /// What to do when the folder already has the name; without it the
    /// answer is then `409 media.file_exists`.
    pub conflict: Option<MediaConflict>,
}

impl MediaUploadQuery {
    /// The domain's form of `conflict`.
    #[must_use]
    pub const fn on_conflict(&self) -> OnConflict {
        match self.conflict {
            None => OnConflict::Refuse,
            Some(MediaConflict::Replace) => OnConflict::Replace,
            Some(MediaConflict::KeepBoth) => OnConflict::KeepBoth,
        }
    }
}

/// The body of `POST /api/admin/media/delete`: the files and folders to move
/// to the media trash, one after the other in this order (ADR 0111 §1,
/// ADR 0110). A row's delete sends one path, the bulk delete the ticked
/// entries of one folder.
///
/// Read only from a JSON object with exactly this member, which holds 1 to
/// `MAX_STEP_RECORDS` paths, as every bulk step takes.
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct MediaDeleteRequest {
    /// The entries' paths, such as `uploads/posts/a.jpg`.
    pub paths: Vec<String>,
}

/// The members of a [`MediaDeleteRequest`] and a [`MediaReferencesRequest`],
/// read by serde's derive, which refuses any other member.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PathsFields {
    paths: Vec<String>,
}

/// The `paths` of a request about several entries: from a JSON object only
/// ([`deserialize_object`] says why), with 1 to `MAX_STEP_RECORDS` paths.
///
/// - `deserializer`: the JSON body.
fn deserialize_paths<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    let PathsFields { paths } =
        deserialize_object(deserializer, "a JSON object with the member paths")?;
    check_length(paths.len())?;
    Ok(paths)
}

impl<'de> Deserialize<'de> for MediaDeleteRequest {
    /// Reads the request as [`deserialize_paths`] says.
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserialize_paths(deserializer).map(|paths| Self { paths })
    }
}

/// What a delete did with one path of its request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct MediaDeleteResult {
    /// The path, as the request named it.
    pub path: String,
    /// The trash id under which the entry waits in the media trash, which
    /// „Visszavonás” restores; `null` when it was left as it was.
    #[ts(type = "number | null")]
    pub id: Option<i64>,
    /// Why the entry was left as it was; `null` when it went to the trash.
    pub refusal: Option<ErrorEnvelope>,
}

/// The answer to `POST /api/admin/media/delete`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct MediaDeleteResponse {
    /// One result per path of the request, in its order.
    pub results: Vec<MediaDeleteResult>,
}

/// An item of the media trash, as the media library's „Lomtár” view lists
/// it (`GET /api/admin/media/trash`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct MediaTrashEntryResponse {
    /// Its trash id, which its restore and its permanent delete name.
    #[ts(type = "number")]
    pub id: i64,
    /// Its former path, where a restore puts it back.
    pub path: String,
    /// Its own name, the last segment of `path`.
    pub name: String,
    /// What it is.
    pub kind: MediaKind,
    /// The size of a file in bytes; `null` for a folder.
    #[ts(type = "number | null")]
    pub size: Option<u64>,
    /// When it was deleted, and by whom.
    pub deleted: DeletionResponse,
}

/// The `422 media.invalid_path` of a path that is not one of the media
/// library.
///
/// - `field`: where the path came from, [`PATH_PARAMETER`] or [`PATHS_FIELD`]
///   for example.
/// - `error`: the rule it breaks, for the English description.
#[must_use]
pub fn invalid_path_envelope(field: &str, error: UploadsPathError) -> ErrorEnvelope {
    ErrorEnvelope {
        description: format!("{field} is not a path of the media library: {error}"),
        field: Some(field.to_owned()),
        ..ErrorEnvelope::new(ErrorCode::MediaInvalidPath)
    }
}

/// The `422` of a name that no new folder or file can have:
/// `field_required`, `media.invalid_name`, or `media.name_too_long` with `max`
/// in `params`.
///
/// - `field`: where the name came from: [`NAME_FIELD`], or the file part of
///   an upload.
/// - `error`: the rule the name breaks.
#[must_use]
pub fn new_name_envelope(field: &str, error: FolderNameError) -> ErrorEnvelope {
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
        field: Some(field.to_owned()),
        params,
        ..ErrorEnvelope::new(code)
    }
}

/// The `409` of a name that the folder already has.
///
/// - `code`: [`ErrorCode::MediaNameTaken`], or [`ErrorCode::MediaFileExists`]
///   when the upload may replace the file.
/// - `field`: as for [`new_name_envelope`].
/// - `name`: the name, which the Hungarian message shows.
#[must_use]
pub fn name_conflict_envelope(code: ErrorCode, field: &str, name: &str) -> ErrorEnvelope {
    ErrorEnvelope {
        field: Some(field.to_owned()),
        params: BTreeMap::from([("name".to_owned(), ErrorParam::Text(name.to_owned()))]),
        ..ErrorEnvelope::new(code)
    }
}

/// The `422 media.type_not_allowed` of an upload.
///
/// - `field`: the file part of the upload.
/// - `error`: the rule the file breaks, for the English description.
#[must_use]
pub fn type_not_allowed_envelope(field: &str, error: LibraryTypeError) -> ErrorEnvelope {
    ErrorEnvelope {
        description: error.to_string(),
        field: Some(field.to_owned()),
        ..ErrorEnvelope::new(ErrorCode::MediaTypeNotAllowed)
    }
}

/// The `422` of a rename or a move that its paths alone refuse:
/// `media.top_folder` or `media.fixed_folder` on [`PATH_FIELD`], or
/// `media.move_into_itself` on [`FOLDER_FIELD`].
///
/// - `error`: the refusal.
#[must_use]
pub fn relocation_envelope(error: RelocationError) -> ErrorEnvelope {
    let (code, field) = match error {
        RelocationError::TopFolder => (ErrorCode::MediaTopFolder, PATH_FIELD),
        RelocationError::FixedFolder => (ErrorCode::MediaFixedFolder, PATH_FIELD),
        RelocationError::IntoItself => (ErrorCode::MediaMoveIntoItself, FOLDER_FIELD),
    };
    ErrorEnvelope {
        description: error.to_string(),
        field: Some(field.to_owned()),
        ..ErrorEnvelope::new(code)
    }
}

/// The `422` of a delete that its path alone refuses: `media.top_folder` or
/// `media.fixed_folder`, without a field, since a delete's result names its
/// path itself.
///
/// - `error`: the refusal.
#[must_use]
pub fn delete_refusal_envelope(error: RelocationError) -> ErrorEnvelope {
    ErrorEnvelope {
        field: None,
        ..relocation_envelope(error)
    }
}

/// The `409 media.restore_taken` of a restore whose former path another
/// entry has now.
///
/// - `path`: the former path, which the Hungarian message shows.
#[must_use]
pub fn restore_taken_envelope(path: &str) -> ErrorEnvelope {
    ErrorEnvelope {
        params: BTreeMap::from([("path".to_owned(), ErrorParam::Text(path.to_owned()))]),
        ..ErrorEnvelope::new(ErrorCode::MediaRestoreTaken)
    }
}

/// The `409 media.restore_folder_missing` of a restore whose former folder
/// is gone.
///
/// - `folder`: the folder's path, which the Hungarian message shows.
#[must_use]
pub fn restore_folder_missing_envelope(folder: &str) -> ErrorEnvelope {
    ErrorEnvelope {
        params: BTreeMap::from([("folder".to_owned(), ErrorParam::Text(folder.to_owned()))]),
        ..ErrorEnvelope::new(ErrorCode::MediaRestoreFolderMissing)
    }
}

/// The `409` of a rename, a move, a delete or a permanent delete of a file
/// that records name by its path (ADR 0015 §5, ADR 0111 §1, §4).
///
/// - `error`: [`ErrorCode::MediaNamedByIssues`] or
///   [`ErrorCode::MediaNamedByBanners`].
/// - `ids`: the ids of the first records, in the order of their labels.
/// - `records`: those records' labels, which the Hungarian message shows
///   (`crate::domain::media_references::listed_records`), and how many
///   records there are, those in the trash included.
///
/// `field` is `null`: the entry is refused, not what was typed.
#[must_use]
pub fn named_by_records_envelope(
    error: ErrorCode,
    ids: &[i64],
    records: &Dependents,
) -> ErrorEnvelope {
    // An envelope's `params` are strings and numbers, never a list (ADR 0021
    // §4).
    let ids: Vec<String> = ids.iter().map(i64::to_string).collect();
    ErrorEnvelope {
        params: BTreeMap::from([
            ("count".to_owned(), ErrorParam::Number(records.total)),
            ("ids".to_owned(), ErrorParam::Text(ids.join(", "))),
            (
                "records".to_owned(),
                ErrorParam::Text(listed_records(records)),
            ),
        ]),
        ..ErrorEnvelope::new(error)
    }
}

/// The `422 media.extension_changed` of a renamed file, on [`NAME_FIELD`].
///
/// - `extension`: the old name's extension without its dot, or `None` when
///   it has none; only the English `description` names it. A message with
///   it would read wrong for a name without one, and the admin's dialog
///   names it before the rename.
#[must_use]
pub fn extension_changed_envelope(extension: Option<&str>) -> ErrorEnvelope {
    let description = extension.map_or_else(
        || "a renamed file without an extension gets none".to_owned(),
        |extension| format!("a renamed file keeps its extension, \"{extension}\""),
    );
    ErrorEnvelope {
        description,
        field: Some(NAME_FIELD.to_owned()),
        ..ErrorEnvelope::new(ErrorCode::MediaExtensionChanged)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{
        domain::{media_rules::PathRuleError, trash::MAX_STEP_RECORDS},
        dtos::admin::history::ActorResponse,
    };

    #[test]
    fn an_entry_serializes_as_the_screen_reads_it() {
        let entry = MediaEntryResponse {
            id: "uploads/a.pdf".to_owned(),
            name: "a.pdf".to_owned(),
            kind: FileKind::Pdf.into(),
            size: Some(12),
            modified_at: DateTime::from_timestamp(1_796_630_400, 0).expect("in range"),
            src: Some("/storage/uploads/a.pdf".to_owned()),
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
                "src": "/storage/uploads/a.pdf",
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
    fn an_upload_query_names_its_folder_and_maybe_a_choice() {
        for (value, on_conflict) in [
            (json!({"path": "uploads"}), OnConflict::Refuse),
            (
                json!({"path": "uploads", "conflict": "replace"}),
                OnConflict::Replace,
            ),
            (
                json!({"path": "uploads", "conflict": "keep_both"}),
                OnConflict::KeepBoth,
            ),
        ] {
            let query: MediaUploadQuery = serde_json::from_value(value).expect("valid");
            assert_eq!(query.path, "uploads");
            assert_eq!(query.on_conflict(), on_conflict);
        }
        for value in [
            json!({}),
            json!({"path": "uploads", "conflict": "overwrite"}),
            json!({"path": "uploads", "name": "a.pdf"}),
        ] {
            assert!(
                serde_json::from_value::<MediaUploadQuery>(value.clone()).is_err(),
                "{value}"
            );
        }
    }

    #[test]
    fn a_rename_and_a_move_are_objects_with_exactly_their_members() {
        assert_eq!(
            serde_json::from_value::<MediaRenameRequest>(
                json!({"path": "uploads/a.pdf", "name": "b.pdf"})
            )
            .expect("valid"),
            MediaRenameRequest {
                path: "uploads/a.pdf".to_owned(),
                name: "b.pdf".to_owned(),
            }
        );
        assert_eq!(
            serde_json::from_value::<MediaMoveRequest>(
                json!({"path": "uploads/a.pdf", "folder": "uploads/docs"})
            )
            .expect("valid"),
            MediaMoveRequest {
                path: "uploads/a.pdf".to_owned(),
                folder: "uploads/docs".to_owned(),
            }
        );
        for body in [
            json!(["uploads/a.pdf", "b.pdf"]),
            json!({"path": "uploads/a.pdf"}),
            json!({"path": "uploads/a.pdf", "name": null}),
            json!({"path": "uploads/a.pdf", "name": "b.pdf", "folder": "uploads"}),
        ] {
            assert!(
                serde_json::from_value::<MediaRenameRequest>(body.clone()).is_err(),
                "{body}"
            );
        }
        for body in [
            json!("uploads/a.pdf"),
            json!({"folder": "uploads"}),
            json!({"path": "uploads/a.pdf", "folder": 1}),
            json!({"path": "uploads/a.pdf", "folder": "uploads", "name": "b.pdf"}),
        ] {
            assert!(
                serde_json::from_value::<MediaMoveRequest>(body.clone()).is_err(),
                "{body}"
            );
        }
    }

    #[test]
    fn a_reference_names_the_resource_whose_page_opens_it() {
        for (resource, name) in [
            (MediaReferenceResource::DiaktollIssues, "diaktoll_issues"),
            (MediaReferenceResource::Banners, "banners"),
            (MediaReferenceResource::Posts, "posts"),
            (MediaReferenceResource::Pages, "pages"),
            (MediaReferenceResource::MenuItems, "menu_items"),
            (MediaReferenceResource::Notices, "notices"),
            (MediaReferenceResource::Events, "events"),
        ] {
            assert_eq!(
                serde_json::to_value(MediaReferenceResponse {
                    resource,
                    id: 7,
                    title: "Ünnepség".to_owned(),
                    date: Some("2026-12-14".parse().expect("a day")),
                    place: Some(2),
                    trashed: true,
                    blocks: false,
                })
                .expect("serializes"),
                json!({
                    "resource": name, "id": 7, "title": "Ünnepség", "date": "2026-12-14",
                    "place": 2, "trashed": true, "blocks": false
                })
            );
        }
    }

    #[test]
    fn a_refusal_names_the_records_that_keep_the_file() {
        for error in [
            ErrorCode::MediaNamedByIssues,
            ErrorCode::MediaNamedByBanners,
        ] {
            let records = Dependents {
                total: 3,
                names: vec!["2. „Példa Kft.”".to_owned(), "„Minta Bt.”".to_owned()],
            };
            let envelope = named_by_records_envelope(error, &[4, 9], &records);
            assert_eq!((envelope.error, envelope.error.status()), (error, 409));
            assert_eq!(envelope.field, None);
            assert_eq!(
                serde_json::to_value(&envelope).expect("serializes")["params"],
                json!({"count": 3, "ids": "4, 9", "records": "2. „Példa Kft.”; „Minta Bt.”; …"})
            );
        }
    }

    /// Checks that each envelope has its status, code, field and params.
    ///
    /// - `cases`: the envelope, then what it must hold.
    fn assert_refusals<const N: usize>(
        cases: [(ErrorEnvelope, u16, &str, &str, serde_json::Value); N],
    ) {
        for (envelope, status, code, field, params) in cases {
            assert_eq!(envelope.error.status(), status, "{code}");
            let value = serde_json::to_value(&envelope).expect("serializes");
            assert_eq!(value["error"], code);
            assert_eq!(value["field"], field, "{code}");
            assert_eq!(value["params"], params, "{code}");
        }
    }

    #[test]
    fn each_refusal_names_its_field_and_params() {
        let path = UploadsPathError::Rule(PathRuleError::DotSegment);
        assert_refusals([
            (
                invalid_path_envelope(PARENT_FIELD, path),
                422,
                "media.invalid_path",
                "parent",
                json!({}),
            ),
            (
                new_name_envelope(NAME_FIELD, FolderNameError::Empty),
                422,
                "field_required",
                "name",
                json!({}),
            ),
            (
                new_name_envelope(NAME_FIELD, FolderNameError::Invalid),
                422,
                "media.invalid_name",
                "name",
                json!({}),
            ),
            (
                new_name_envelope(NAME_FIELD, FolderNameError::TooLong),
                422,
                "media.name_too_long",
                "name",
                json!({"max": 255}),
            ),
            (
                name_conflict_envelope(ErrorCode::MediaNameTaken, NAME_FIELD, "képek"),
                409,
                "media.name_taken",
                "name",
                json!({"name": "képek"}),
            ),
            (
                name_conflict_envelope(ErrorCode::MediaFileExists, "file", "a.pdf"),
                409,
                "media.file_exists",
                "file",
                json!({"name": "a.pdf"}),
            ),
            (
                type_not_allowed_envelope("file", LibraryTypeError::ExtensionNotAllowed),
                422,
                "media.type_not_allowed",
                "file",
                json!({}),
            ),
        ]);
        assert_eq!(
            invalid_path_envelope(PATH_PARAMETER, path).description,
            "path is not a path of the media library: a path segment is or starts with a dot"
        );
    }

    #[test]
    fn each_refusal_of_a_rename_or_a_move_names_its_field_and_params() {
        assert_refusals([
            (
                relocation_envelope(RelocationError::TopFolder),
                422,
                "media.top_folder",
                "path",
                json!({}),
            ),
            (
                relocation_envelope(RelocationError::FixedFolder),
                422,
                "media.fixed_folder",
                "path",
                json!({}),
            ),
            (
                relocation_envelope(RelocationError::IntoItself),
                422,
                "media.move_into_itself",
                "folder",
                json!({}),
            ),
            (
                extension_changed_envelope(Some("PDF")),
                422,
                "media.extension_changed",
                "name",
                json!({}),
            ),
            (
                extension_changed_envelope(None),
                422,
                "media.extension_changed",
                "name",
                json!({}),
            ),
            (
                name_conflict_envelope(ErrorCode::MediaNameTaken, FOLDER_FIELD, "a.pdf"),
                409,
                "media.name_taken",
                "folder",
                json!({"name": "a.pdf"}),
            ),
        ]);
    }

    #[test]
    fn a_delete_names_one_to_a_page_of_paths() {
        assert_eq!(
            serde_json::from_value::<MediaDeleteRequest>(
                json!({"paths": ["uploads/a.pdf", "uploads/docs"]})
            )
            .expect("valid"),
            MediaDeleteRequest {
                paths: vec!["uploads/a.pdf".to_owned(), "uploads/docs".to_owned()],
            }
        );
        let page: Vec<String> = (0..MAX_STEP_RECORDS)
            .map(|n| format!("uploads/{n}"))
            .collect();
        assert!(serde_json::from_value::<MediaDeleteRequest>(json!({ "paths": page })).is_ok());
        let longer: Vec<String> = (0..=MAX_STEP_RECORDS)
            .map(|n| format!("uploads/{n}"))
            .collect();
        for body in [
            json!({"paths": []}),
            json!({ "paths": longer }),
            json!(["uploads/a.pdf"]),
            json!({"path": "uploads/a.pdf"}),
            json!({"paths": "uploads/a.pdf"}),
            json!({"paths": [1]}),
            json!({"paths": ["uploads/a.pdf"], "ids": [1]}),
        ] {
            assert!(
                serde_json::from_value::<MediaDeleteRequest>(body.clone()).is_err(),
                "{body}"
            );
        }
    }

    #[test]
    fn a_delete_answers_one_result_per_path() {
        let response = MediaDeleteResponse {
            results: vec![
                MediaDeleteResult {
                    path: "uploads/a.pdf".to_owned(),
                    id: Some(42),
                    refusal: None,
                },
                MediaDeleteResult {
                    path: "uploads/diaktoll".to_owned(),
                    id: None,
                    refusal: Some(delete_refusal_envelope(RelocationError::FixedFolder)),
                },
            ],
        };
        let value = serde_json::to_value(response).expect("serializes");
        assert_eq!(
            value["results"][0],
            json!({"path": "uploads/a.pdf", "id": 42, "refusal": null})
        );
        assert_eq!(value["results"][1]["id"], json!(null));
        assert_eq!(
            value["results"][1]["refusal"]["error"],
            json!("media.fixed_folder")
        );
        assert_eq!(value["results"][1]["refusal"]["field"], json!(null));
    }

    #[test]
    fn a_question_about_several_entries_takes_what_their_delete_takes() {
        for body in [
            json!({"paths": ["uploads/a.pdf", "uploads/docs"]}),
            json!({"paths": vec!["uploads/a.pdf"; MAX_STEP_RECORDS]}),
            json!({"paths": vec!["uploads/a.pdf"; MAX_STEP_RECORDS + 1]}),
            json!({"paths": []}),
            json!(["uploads/a.pdf"]),
            json!({"path": "uploads/a.pdf"}),
            json!({"paths": ["uploads/a.pdf"], "ids": [1]}),
        ] {
            let asked = serde_json::from_value::<MediaReferencesRequest>(body.clone());
            let deleted = serde_json::from_value::<MediaDeleteRequest>(body.clone());
            match (asked, deleted) {
                (Ok(asked), Ok(deleted)) => assert_eq!(asked.paths, deleted.paths),
                (Err(asked), Err(deleted)) => assert_eq!(asked.to_string(), deleted.to_string()),
                (asked, deleted) => panic!("{body}: {asked:?}, {deleted:?}"),
            }
        }
        let error = serde_json::from_value::<MediaReferencesRequest>(json!({"paths": []}))
            .expect_err("refused");
        assert!(error.to_string().contains("1 to 100 records"), "{error}");
    }

    #[test]
    fn the_references_of_several_entries_are_a_list_or_a_refusal_for_each() {
        let response = MediaReferencesResponse {
            results: vec![
                MediaReferencesResult {
                    path: "uploads/a.pdf".to_owned(),
                    references: Some(vec![]),
                    refusal: None,
                },
                MediaReferencesResult {
                    path: "uploads/nincs.pdf".to_owned(),
                    references: None,
                    refusal: Some(ErrorEnvelope::new(ErrorCode::NotFound)),
                },
            ],
        };
        let value = serde_json::to_value(response).expect("serializes");
        assert_eq!(
            value["results"][0],
            json!({"path": "uploads/a.pdf", "references": [], "refusal": null})
        );
        assert_eq!(value["results"][1]["references"], json!(null));
        assert_eq!(value["results"][1]["refusal"]["error"], json!("not_found"));
    }

    #[test]
    fn a_trashed_item_serializes_as_the_trash_view_reads_it() {
        let item = MediaTrashEntryResponse {
            id: 9_007_199_254_740_991,
            path: "uploads/docs".to_owned(),
            name: "docs".to_owned(),
            kind: MediaKind::Folder,
            size: None,
            deleted: DeletionResponse {
                at: DateTime::from_timestamp(1_796_630_400, 0).expect("in range"),
                by: ActorResponse::System,
            },
        };
        let value = serde_json::to_value(item).expect("serializes");
        assert_eq!(value["id"], json!(9_007_199_254_740_991_i64));
        assert_eq!(value["path"], json!("uploads/docs"));
        assert_eq!(value["kind"], json!("folder"));
        assert_eq!(value["size"], json!(null));
        assert_eq!(value["deleted"]["at"], json!("2026-12-07T08:00:00Z"));
    }

    #[test]
    fn a_refused_delete_or_restore_names_what_is_in_the_way() {
        for (error, code) in [
            (RelocationError::TopFolder, ErrorCode::MediaTopFolder),
            (RelocationError::FixedFolder, ErrorCode::MediaFixedFolder),
        ] {
            let envelope = delete_refusal_envelope(error);
            assert_eq!(envelope.error, code);
            assert_eq!(envelope.field, None);
            assert_eq!(envelope.description, error.to_string());
        }
        let taken = restore_taken_envelope("uploads/a.pdf");
        assert_eq!(taken.error, ErrorCode::MediaRestoreTaken);
        assert_eq!(
            taken.params,
            BTreeMap::from([(
                "path".to_owned(),
                ErrorParam::Text("uploads/a.pdf".to_owned())
            )])
        );
        let missing = restore_folder_missing_envelope("uploads/docs");
        assert_eq!(missing.error, ErrorCode::MediaRestoreFolderMissing);
        assert_eq!(
            missing.params,
            BTreeMap::from([(
                "folder".to_owned(),
                ErrorParam::Text("uploads/docs".to_owned())
            )])
        );
    }
}
