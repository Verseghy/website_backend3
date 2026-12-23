//! The media trash (ADR 0015 §5, "Delete", as ADR 0111 amends it; ADR 0011
//! §6, §8; parity FILE-01, NEW-05): the delete of files and folders of the
//! media library, `POST /api/admin/media/delete`, the media library's
//! „Lomtár” view, `GET /api/admin/media/trash`, the restore of one item,
//! `POST /api/admin/media/{id}/restore`, and of several, the „Visszavonás” of
//! a delete, `POST /api/admin/media/restore`, and the permanent delete of
//! one, `POST /api/admin/media/{id}/purge`. The global trash lists, restores
//! and purges the items too, through [`MediaTrash`] in its registry
//! (`super::trash::REGISTRY`), as the type „Fájl” with the former path as
//! the label (ADR 0011 §8).
//!
//! **A delete names paths, not ids** (ADR 0110). A live entry of the library
//! has a path and no id, so the one delete route takes the paths of a row's
//! delete or of the ticked rows of one folder, one after the other, and
//! answers one result per path, with the trash id that a „Visszavonás”
//! restores, or the refusal: `422 media.invalid_path` for a path that is not
//! one of the library, `422 media.top_folder` and `media.fixed_folder` for
//! `uploads` and a folder that backend3 names by its path,
//! `404 not_found` for an entry that is not there, and
//! `409 media.named_by_issues` or `media.named_by_banners` for a file that a
//! Diáktoll issue or a partner banner names, or a folder that holds one. A
//! body that is not a [`MediaDeleteRequest`] is `422 invalid_body`.
//!
//! **An item of the trash has an id**, its trash id
//! (`crate::domain::media_trash`), which its restore and its purge name, as
//! every other record's do. An id that names no item in the trash, one
//! restored or purged already included, is `404 not_found`. A restore is
//! refused with `409 media.restore_taken` while another entry has the former
//! path, and with `409 media.restore_folder_missing` while the former folder
//! is gone (ADR 0111 §3). A purge is refused with the two codes above while
//! an issue or a banner names a file that the item holds and the library has
//! no file at that path (`models::media_library::references`, "A permanent
//! delete"; ADR 0111 §4; research: DECISIONS R70 (D332)).
//!
//! **Who may do what** (ADR 0011 §6, ADR 0015 §5). The delete, the view and
//! the restore ask for `manage media` (`super::media_library::MANAGE`), the
//! purge for the `admin` role ([`PURGE`]); the route table checks them. The
//! global trash shows the items to every account with `view logs`, and its
//! restore asks for `manage media` too ([`MediaTrash`]).
//!
//! **Each step is one rename and one entry** (`models::media_library::trash`):
//! `media_delete`, `media_restore` or `media_purge`, with the paths and the
//! size and nothing of a person (ADR 0011 §5). A step whose entry cannot be
//! written is undone and answered with a `500`; so is a failure of the
//! volume, whose log line names the setting. In a request of several paths
//! or ids, the ones before such a failure keep their step.

use axum::{
    Extension, Json,
    extract::{
        RawQuery,
        rejection::{JsonRejection, PathRejection},
    },
    http::StatusCode,
};
use loco_rs::{controller::middleware::request_id::LocoRequestId, prelude::*};
use sea_orm::sea_query::SelectStatement;

use super::{
    envelope_response, error_response,
    history::deletion_response,
    json_rejection_response,
    media_library::{MANAGE, MediaLibrary, in_use_envelope, library},
    request_id_of,
    session::AdminSession,
    trash::{StepCaller, StepOutcome, TrashedType},
};
use crate::{
    controllers::error::HandlerResult,
    domain::{
        activity::Actor,
        authz::Requirement,
        list_query,
        media_paths::{FileKind, UploadsPath},
        media_trash::TRASH_ENTITY_TYPE,
        v1_params,
    },
    dtos::admin::{
        error::{ErrorCode, ErrorEnvelope},
        list::{ListResponse, list_query_error_envelope},
        media::{
            MediaDeleteRequest, MediaDeleteResponse, MediaDeleteResult, MediaKind,
            MediaTrashEntryResponse, delete_refusal_envelope, invalid_path_envelope,
            restore_folder_missing_envelope, restore_taken_envelope,
        },
    },
    models::media_library::{
        Entry, LibraryError,
        trash::{self, TrashError, TrashedItem},
    },
};

/// What the permanent delete of an item asks of the account: the `admin`
/// role (ADR 0011 §6: "Restoring a file needs `manage media`; deleting it
/// permanently before the purge needs the `admin` role (section 8).").
pub const PURGE: Requirement = Requirement::AdminRole;

/// The request member that names the entries to delete.
pub const PATHS_FIELD: &str = "paths";

/// `GET /api/admin/media/trash`: the items in the media trash, the latest
/// deletion first, each with its former path and when and by whom it was
/// deleted: the media library's „Lomtár” view. The list is answered whole,
/// as a folder is; it takes no parameter.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `raw`: the query string, which must be empty.
///
/// # Errors
///
/// An internal error (`500`) when the database fails.
#[debug_handler]
pub async fn list(State(ctx): State<AppContext>, RawQuery(raw): RawQuery) -> HandlerResult {
    if let Err(error) = list_query::refuse_parameters(raw.as_deref()) {
        return Ok(envelope_response(list_query_error_envelope(&error)));
    }
    let items = trash::list(&ctx.db).await?;
    Ok(format::json(ListResponse::whole(
        items.into_iter().map(item_response).collect(),
    ))?)
}

/// `POST /api/admin/media/delete`: moves files and folders of the library to
/// the media trash, one after the other, each with its `media_delete` entry,
/// and answers `200` with one result per path.
///
/// - `ctx`: the application context; the handler takes the database and the
///   [`MediaLibrary`] from it.
/// - `session`: the checked admin session; its account is the actor.
/// - `request_id`: Loco's request id, which every entry records.
/// - `body`: the paths, a [`MediaDeleteRequest`]; anything else is
///   `422 invalid_body`.
///
/// # Errors
///
/// An internal error (`500`) when the volume or the database fails, or an
/// activity entry cannot be written; the paths before it keep their delete.
#[debug_handler]
pub async fn delete(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    body: std::result::Result<Json<MediaDeleteRequest>, JsonRejection>,
) -> HandlerResult {
    let request = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let library = library(&ctx)?;
    let request_id = request_id_of(request_id);
    let mut results = Vec::with_capacity(request.paths.len());
    for path in request.paths {
        let outcome = match UploadsPath::parse(&path) {
            Ok(checked) => {
                let deleted = trash::delete(
                    &ctx.db,
                    Actor::User(session.user.id),
                    request_id.clone(),
                    &library.media,
                    &checked,
                )
                .await;
                step_outcome(deleted)?
            }
            Err(error) => Err(invalid_path_envelope(PATHS_FIELD, error)),
        };
        let (id, refusal) = match outcome {
            Ok(id) => (Some(id), None),
            Err(refusal) => (None, Some(refusal)),
        };
        results.push(MediaDeleteResult { path, id, refusal });
    }
    Ok(format::json(MediaDeleteResponse { results })?)
}

/// `POST /api/admin/media/{id}/restore`, „Visszaállítás”: brings the item
/// with the trash id `id` back to its former path, with its
/// `media_restore` entry, and answers `200` with it as the library lists
/// it.
///
/// - `ctx`: the application context; the handler takes the database and the
///   [`MediaLibrary`] from it.
/// - `session`: the checked admin session; its account is the actor.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// The refusals: `404 not_found` for an id that names no item in the trash,
/// or that cannot name one, `409 media.restore_taken` while another entry
/// has the former path, and `409 media.restore_folder_missing` while the
/// former folder is gone. A refused restore writes nothing.
///
/// # Errors
///
/// An internal error (`500`) when the volume or the database fails, or the
/// entry cannot be written; the item is in the trash again then.
#[debug_handler]
pub async fn restore(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = trash_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let library = library(&ctx)?;
    let actor = Actor::User(session.user.id);
    match restore_item(&ctx.db, actor, request_id_of(request_id), &library, id).await? {
        Ok(entry) => Ok(format::json(library.response(&entry))?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// `POST /api/admin/media/{id}/purge`, „Végleges törlés”: deletes the item
/// with the trash id `id` for good, with its `media_purge` entry, and answers
/// `204 No Content`. No record that only links to the file is checked, a
/// post, a page or a menu item for example: it keeps a broken link (ADR 0111
/// §4; research: DECISIONS R70 (D331), R81 (D366)). A file that a Diáktoll
/// issue or a partner banner still uses is kept, as the delete, the rename
/// and the move keep it (R70 (D332), "Refuse both, as for a rename"; R68
/// (D314)): the answer is then `409 media.named_by_issues` or
/// `media.named_by_banners`.
///
/// - `ctx`: the application context; the handler takes the database and the
///   [`MediaLibrary`] from it.
/// - `session`: the checked admin session, of an account with the `admin`
///   role ([`PURGE`]); its account is the actor.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no item in the trash, or that cannot name one, answers
/// `404 not_found`.
///
/// # Errors
///
/// An internal error (`500`) when the volume or the database fails, or the
/// entry cannot be written; the item is in the trash again then.
#[debug_handler]
pub async fn purge(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = trash_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let library = library(&ctx)?;
    let actor = Actor::User(session.user.id);
    match purge_item(&ctx.db, actor, request_id_of(request_id), &library, id).await? {
        Ok(()) => Ok(format::render().status(StatusCode::NO_CONTENT).empty()?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// The id of a path, read by the public API's id rule, as every admin
/// record's id is; `None` for one that cannot name an item.
///
/// - `id`: the path's id, as text, or why axum could not read it.
fn trash_id(id: std::result::Result<Path<String>, PathRejection>) -> Option<i64> {
    id.ok().and_then(|Path(id)| v1_params::id(&id).ok())
}

/// Restores one item, for [`restore`] and for the bulk restores
/// ([`MediaTrash`]): the entry back in its folder, or the refusal that
/// [`restore`] documents.
///
/// - `db`: the pool.
/// - `actor`: who restores it.
/// - `request_id`: Loco's request id, for the entry.
/// - `library`: the media library's handle.
/// - `id`: the trash id, unchecked.
///
/// # Errors
///
/// An internal error when the volume or the database fails.
async fn restore_item(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    library: &MediaLibrary,
    id: i64,
) -> Result<StepOutcome<Entry>> {
    step_outcome(trash::restore(db, actor, request_id, &library.media, id).await)
}

/// Deletes one item for good, for [`purge`] and for the global trash's bulk
/// purge ([`MediaTrash`]).
///
/// - `db`, `actor`, `request_id`, `library`, `id`: as for [`restore_item`].
///
/// # Errors
///
/// As for [`restore_item`].
async fn purge_item(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    library: &MediaLibrary,
    id: i64,
) -> Result<StepOutcome<()>> {
    step_outcome(trash::purge(db, actor, request_id, &library.media, id).await)
}

/// What a step of the media trash did: its value, the envelope of a refusal,
/// or the internal error of a failure inside backend3 or on the volume.
///
/// - `done`: the step's result.
///
/// # Errors
///
/// An internal error for a failure; the database's own error for a failed
/// entry or query, so that its log line names it by its kind
/// (`crate::controllers::error`).
fn step_outcome<T>(done: std::result::Result<T, TrashError>) -> Result<StepOutcome<T>> {
    let refusal = match done {
        Ok(value) => return Ok(Ok(value)),
        Err(TrashError::Path(error)) => delete_refusal_envelope(error),
        Err(TrashError::InUse(records)) => in_use_envelope(&records),
        Err(TrashError::Library(LibraryError::NotFound)) => ErrorEnvelope::new(ErrorCode::NotFound),
        Err(TrashError::PathTaken { path }) => restore_taken_envelope(path.as_str()),
        Err(TrashError::FolderMissing { folder }) => {
            restore_folder_missing_envelope(folder.as_str())
        }
        Err(TrashError::Library(LibraryError::Entry(error)) | TrashError::Query(error)) => {
            return Err(error.into());
        }
        Err(error) => return Err(Error::Message(error.to_string())),
    };
    Ok(Err(refusal))
}

/// The wire form of an item of the trash.
///
/// - `item`: the item as read.
fn item_response(item: TrashedItem) -> MediaTrashEntryResponse {
    let path = item.trashed.path;
    MediaTrashEntryResponse {
        id: item.id,
        name: path.name().to_owned(),
        kind: if item.trashed.size.is_some() {
            FileKind::from_name(path.name()).into()
        } else {
            MediaKind::Folder
        },
        path: path.to_string(),
        size: item.trashed.size,
        deleted: deletion_response(item.deletion),
    }
}

/// The media trash as a type with a trash (`super::trash::REGISTRY`): its
/// items are the global trash's „Fájl” rows, the former path their label.
#[derive(Debug, Clone, Copy, Default)]
pub struct MediaTrash;

#[async_trait::async_trait]
impl TrashedType for MediaTrash {
    fn resource(&self) -> &'static str {
        TRASH_ENTITY_TYPE
    }

    fn restore_requires(&self) -> Requirement {
        MANAGE
    }

    fn deletes_by_id(&self) -> bool {
        false
    }

    fn rows(&self) -> ModelResult<SelectStatement> {
        Ok(trash::trashed_rows(self.resource()))
    }

    /// A live entry of the library has a path, not an id, and its delete is
    /// [`delete`]: no id names one, so this answers `not_found`. No route
    /// calls it (`TrashedType::deletes_by_id`).
    async fn move_to_trash(&self, _caller: &StepCaller<'_>, _id: i64) -> Result<StepOutcome<()>> {
        Ok(Err(ErrorEnvelope::new(ErrorCode::NotFound)))
    }

    async fn restore(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let library = library(caller.ctx)?;
        let request_id = caller.request_id.clone();
        let restored =
            restore_item(&caller.ctx.db, caller.actor(), request_id, &library, id).await?;
        Ok(restored.map(|_| ()))
    }

    async fn purge(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let library = library(caller.ctx)?;
        let request_id = caller.request_id.clone();
        purge_item(&caller.ctx.db, caller.actor(), request_id, &library, id).await
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;
    use crate::{
        domain::{media_paths::RelocationError, trash::Dependents},
        models::media_library::references::{InUse, Keeper},
    };

    /// A checked path.
    fn path(raw: &str) -> UploadsPath {
        UploadsPath::parse(raw).expect("a path of the library")
    }

    #[test]
    fn a_refusal_is_answered_and_a_failure_is_an_error() {
        let refused = |error: TrashError| {
            step_outcome::<()>(Err(error))
                .expect("a refusal")
                .expect_err("refused")
        };
        let envelope = refused(RelocationError::FixedFolder.into());
        assert_eq!(envelope.error, ErrorCode::MediaFixedFolder);
        assert_eq!(envelope.field, None);
        assert_eq!(
            refused(LibraryError::NotFound.into()).error,
            ErrorCode::NotFound
        );
        let taken = refused(TrashError::PathTaken {
            path: path("uploads/a.pdf"),
        });
        assert_eq!(taken.error, ErrorCode::MediaRestoreTaken);
        let missing = refused(TrashError::FolderMissing {
            folder: path("uploads/docs"),
        });
        assert_eq!(missing.error, ErrorCode::MediaRestoreFolderMissing);
        for (keeper, code) in [
            (Keeper::DiaktollIssue, ErrorCode::MediaNamedByIssues),
            (Keeper::Banner, ErrorCode::MediaNamedByBanners),
        ] {
            let kept = refused(TrashError::InUse(InUse {
                keeper,
                ids: vec![4],
                records: Dependents {
                    total: 1,
                    names: vec!["„Próba”".to_owned()],
                },
            }));
            assert_eq!((kept.error, kept.field), (code, None));
            assert_eq!(kept.params.len(), 3);
        }
        assert!(
            step_outcome::<()>(Err(TrashError::Storage {
                action: "cannot open",
                path: "trash".into(),
                source: io::Error::other("down"),
            }))
            .is_err()
        );
        assert!(step_outcome::<()>(Err(TrashError::Random("down".to_owned()))).is_err());
        assert_eq!(step_outcome(Ok(7)).expect("done"), Ok(7));
    }

    #[test]
    fn a_trashed_folder_is_listed_as_a_folder_and_a_file_by_its_kind() {
        use crate::{
            domain::{history::ShownActor, media_trash::TrashedPath},
            models::trash::Deletion,
        };
        let at = chrono::DateTime::from_timestamp(1_796_630_400, 0)
            .expect("in range")
            .fixed_offset();
        let item = |raw: &str, size| TrashedItem {
            id: 42,
            trashed: TrashedPath {
                path: path(raw),
                size,
            },
            deletion: Deletion {
                at,
                by: ShownActor::System,
            },
        };
        let folder = item_response(item("uploads/docs", None));
        assert_eq!(folder.kind, MediaKind::Folder);
        assert_eq!(folder.name, "docs");
        assert_eq!(folder.path, "uploads/docs");
        let file = item_response(item("uploads/docs/a.pdf", Some(3)));
        assert_eq!(file.kind, MediaKind::Pdf);
        assert_eq!(file.size, Some(3));
        assert_eq!(file.id, 42);
    }
}
