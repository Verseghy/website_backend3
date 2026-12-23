//! The images that the rich-text editor uploads into a body (editor.md §5.4
//! and §10.1; ADR 0015 §5 to §7; parity POS-C01, FILE-02):
//! `POST /api/admin/posts/{id}/editor-images` and
//! `POST /api/admin/pages/{id}/editor-images`.
//!
//! **A file of the media library, not of the record.** The image goes into
//! the folder of its record, `uploads/posts/<id>/` or `uploads/pages/<id>/`,
//! under its human name, with one `media_upload` entry, by the media
//! library's own upload (`crate::models::media_library::upload`): „Médiatár”
//! lists it, its reference check finds the bodies that name it, and it is
//! renamed, moved and deleted there. A name that the folder already has gets
//! a number, ` (1)`: the editor never asks and never replaces, so the files
//! that the import extracted from a legacy body
//! (`uploads/posts/<id>/inline-<n>.<ext>`, ADR 0017) and the images that
//! another body shows stay what they are.
//!
//! **No row changes.** The image is in no body until the editor saves the
//! form, so an upload writes no revision, and its request states no version
//! of the record (ADR 0064 is about writes that could overwrite one). It is
//! one multipart part named `file`. The answer is an [`EditorImageResponse`]:
//! the address that the body names, and the stored width and height.
//!
//! **Who.** The route table asks for `manage media` together with the
//! permission of the record's form ([`POST_IMAGES`], [`PAGE_IMAGES`]). The
//! handler asks for the record itself, as its save does: a published post
//! needs `publish posts` too (ADR 0018 §1.2).
//!
//! The refusals, in order:
//!
//! 1. `404 not_found` for an id that cannot name a record and for a record
//!    that is missing or in the trash, and `403 post.published_locked`, both
//!    before the body is read, and once more when the file has arrived, which
//!    can take minutes;
//! 2. `422 invalid_body` for a body that is not one part `file`;
//! 3. on `file`: `422 field_required`, `media.invalid_name` or
//!    `media.name_too_long` for a name that cannot be stored, and `422
//!    image_not_allowed` for one without the extension of an image that a
//!    body may show (`FileName::parse_image`). An SVG, an HTML page and a PDF
//!    are refused with that code too, whatever their names say;
//! 4. the refusals of every image upload
//!    (`super::media::upload_error_envelope`).
//!
//! A refused upload leaves no file and no folder.

use axum::{
    Extension,
    extract::{Multipart, multipart::MultipartRejection, rejection::PathRejection},
    http::StatusCode,
};
use loco_rs::{controller::middleware::request_id::LocoRequestId, prelude::*};

use super::{
    media::{self, FILE_PART, ImageFailure, MediaUploads, discard_rest, media_uploads, opened},
    pages, posts, request_id_of,
    session::AdminSession,
};
use crate::{
    controllers::error::HandlerResult,
    domain::{
        activity::Actor,
        authz::{AccountGrants, Permission, Requirement},
        media_paths::{FileName, ImageNameError, OnConflict, UploadsPath, form_file_name},
        rich_text::integrity::ContentEntity,
        storage_rules::library_file_url,
    },
    dtos::admin::{
        error::{ErrorCode, ErrorEnvelope},
        media::{EditorImageResponse, new_name_envelope},
    },
    models::{
        media::receive_image,
        media_library::{
            LibraryError,
            upload::{MissingFolder, StoreError, StoredFile, Target, Uploader, store_file},
        },
        pages::Model as Page,
    },
};

/// What an image for a post's body asks of the account: the post form's `edit
/// posts`, and `manage media`, since the file goes into the media library
/// (ADR 0007 §4, editor.md §10.1).
pub const POST_IMAGES: Requirement =
    Requirement::AllPermissions(&[Permission::EditPosts, Permission::ManageMedia]);

/// The same for a page's body: `edit pages` and `manage media`.
pub const PAGE_IMAGES: Requirement =
    Requirement::AllPermissions(&[Permission::EditPages, Permission::ManageMedia]);

/// `POST /api/admin/posts/{id}/editor-images`: stores the uploaded image in
/// the folder of a live post and answers `201` with its address and size. The
/// post does not change (the module documentation has the refusals).
///
/// - `ctx`: the application context; the handler takes the database and the
///   [`MediaUploads`] from it.
/// - `session`: the checked admin session: its account uploads, and its
///   grants decide about a published post.
/// - `request_id`: Loco's request id, for the activity entry.
/// - `id`: the path's id, as text, or why axum could not read it.
/// - `multipart`: the request's multipart reader, or why axum refused it.
///
/// # Errors
///
/// An internal error (`500`) when the database or the volume fails, a file or
/// a link in the way of the post's folder included; no file is left then.
#[debug_handler]
pub async fn upload_for_post(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
    multipart: std::result::Result<Multipart, MultipartRejection>,
) -> HandlerResult {
    let record = Record {
        entity: ContentEntity::Posts,
        id: posts::post_id(id),
    };
    upload(&ctx, &session, request_id_of(request_id), record, multipart).await
}

/// `POST /api/admin/pages/{id}/editor-images`: as [`upload_for_post`], for a
/// live page. A page has no lock: `edit pages` changes a published one too
/// (ADR 0018 §2.5).
///
/// - `ctx`, `session`, `request_id`, `id`, `multipart`: as for
///   [`upload_for_post`].
///
/// # Errors
///
/// As for [`upload_for_post`].
#[debug_handler]
pub async fn upload_for_page(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
    multipart: std::result::Result<Multipart, MultipartRejection>,
) -> HandlerResult {
    let record = Record {
        entity: ContentEntity::Pages,
        id: pages::page_id(id),
    };
    upload(&ctx, &session, request_id_of(request_id), record, multipart).await
}

/// The record whose body gets the image.
#[derive(Debug, Clone, Copy)]
struct Record {
    /// Its table.
    entity: ContentEntity,
    /// Its id, or `None` when the path cannot name one.
    id: Option<i64>,
}

impl Record {
    /// The record's id, if the account may change its body now.
    ///
    /// - `db`: the pool.
    /// - `grants`: the account's roles and extra grants.
    ///
    /// # Errors
    ///
    /// The `404` and the `403` of the module documentation, and
    /// [`ImageFailure::Record`] when the database fails.
    async fn changeable(
        self,
        db: &DatabaseConnection,
        grants: &AccountGrants,
    ) -> std::result::Result<i64, ImageFailure> {
        match self.entity {
            ContentEntity::Posts => Ok(posts::unlocked_post(db, grants, self.id).await?.id),
            ContentEntity::Pages => {
                let id = self.id.ok_or(ModelError::EntityNotFound)?;
                Ok(Page::find_live_by_id(db, id).await?.id)
            }
        }
    }
}

/// The whole of [`upload_for_post`] and [`upload_for_page`].
///
/// - `ctx`, `session`, `multipart`: as the handlers got them.
/// - `request_id`: Loco's request id, if any.
/// - `record`: the record whose body gets the image.
async fn upload(
    ctx: &AppContext,
    session: &AdminSession,
    request_id: Option<String>,
    record: Record,
    multipart: std::result::Result<Multipart, MultipartRejection>,
) -> HandlerResult {
    let uploads = media_uploads(ctx)?;
    let counted = uploads.metrics.start();
    match store(ctx, &uploads, session, request_id, record, multipart).await {
        Ok((response, stored)) => {
            counted.stored(
                stored.received_bytes,
                stored.stored_bytes,
                stored.image.map(|image| image.optimise_time),
            );
            Ok(format::render()
                .status(StatusCode::CREATED)
                .json(response)?)
        }
        Err(failure) => {
            counted.end(failure.outcome());
            failure.response()
        }
    }
}

/// The work of [`upload`]: checks the record, receives the image and stores
/// it. The answer, and the stored file for the metrics.
///
/// - `ctx`, `session`, `request_id`, `record`, `multipart`: as for
///   [`upload`].
/// - `uploads`: the upload handles.
async fn store(
    ctx: &AppContext,
    uploads: &MediaUploads,
    session: &AdminSession,
    request_id: Option<String>,
    record: Record,
    multipart: std::result::Result<Multipart, MultipartRejection>,
) -> std::result::Result<(EditorImageResponse, StoredFile), ImageFailure> {
    let db = &ctx.db;
    if let Err(failure) = record.changeable(db, &session.grants).await {
        // Read to its end, so that the browser sees the answer.
        if let Ok(multipart) = multipart {
            discard_rest(multipart).await;
        }
        return Err(failure);
    }
    let MediaUploads {
        media,
        images,
        gate,
        ..
    } = uploads;
    let mut multipart = opened(multipart)?;
    let field = media::file_field(&mut multipart).await?;
    let sent_name = form_file_name(field.file_name().unwrap_or_default());
    let name = FileName::parse_image(&sent_name).map_err(refused_name)?;
    let received = receive_image(media, images, Some(name.as_str()), media::chunks(field)).await?;
    media::end_of_parts(multipart).await?;

    // Again, before the optimiser's one place is taken: the post may have been
    // published or deleted while its image arrived.
    let id = record.changeable(db, &session.grants).await?;
    let uploader = Uploader {
        actor: Actor::User(session.user.id),
        request_id,
    };
    let target = Target {
        folder: UploadsPath::of_body(record.entity, id),
        missing_folder: MissingFolder::Create,
        name,
        on_conflict: OnConflict::KeepBoth,
    };
    let stored = store_file(db, uploader, received.into(), target, media, images, gate)
        .await
        .map_err(store_failure)?;
    let dimensions = stored
        .image
        .map(|image| image.header.dimensions)
        // An image was received, so the store always says what it found.
        .ok_or_else(|| ModelError::msg("a stored editor image has no dimensions"))?;
    let response = EditorImageResponse {
        src: library_file_url(&stored.entry.path),
        width: dimensions.width(),
        height: dimensions.height(),
    };
    Ok((response, stored))
}

/// The refusal of a file name.
///
/// - `error`: the rule the name breaks.
fn refused_name(error: ImageNameError) -> ImageFailure {
    ImageFailure::Refused(match error {
        ImageNameError::Name(error) => new_name_envelope(FILE_PART, error),
        // The code of a file whose content is no image: the editor reads the
        // same message for both.
        ImageNameError::Extension => ErrorEnvelope {
            description: error.to_string(),
            field: Some(FILE_PART.to_owned()),
            ..ErrorEnvelope::new(ErrorCode::ImageNotAllowed)
        },
    })
}

/// The failure of an image that arrived and was not stored.
///
/// - `error`: why. An image that the optimiser refuses and a nearly full
///   volume are answered as for every upload. Everything else is a failure
///   inside backend3 or on the volume: the endpoint names the folder and
///   keeps both files of a conflict, so nothing is left that the editor could
///   have chosen otherwise.
fn store_failure(error: StoreError) -> ImageFailure {
    match error {
        StoreError::Upload(error) => ImageFailure::Upload(error),
        // The database's own error, for its log line.
        StoreError::Library(LibraryError::Entry(error)) => ImageFailure::Record(error),
        error => ImageFailure::Record(ModelError::Message(error.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use std::{io, path::PathBuf};

    use super::*;
    use crate::{controllers::metrics::uploads::UploadOutcome, models::media::UploadError};

    #[test]
    fn a_name_is_refused_on_the_file_with_the_code_of_its_rule() {
        for (name, code) in [
            ("", ErrorCode::FieldRequired),
            ("..", ErrorCode::MediaInvalidName),
            ("a/b.png", ErrorCode::MediaInvalidName),
            ("rajz.svg", ErrorCode::ImageNotAllowed),
            ("kép.jfif", ErrorCode::ImageNotAllowed),
        ] {
            let error = FileName::parse_image(name).expect_err(name);
            let ImageFailure::Refused(envelope) = refused_name(error) else {
                panic!("{name:?} must be refused");
            };
            assert_eq!(envelope.error, code, "{name:?}");
            assert_eq!(envelope.field.as_deref(), Some(FILE_PART));
            assert_eq!(envelope.description, error.to_string());
        }
    }

    #[test]
    fn what_the_editor_cannot_change_is_no_refusal() {
        let in_the_way = || LibraryError::Storage {
            action: "a file is in the way",
            path: PathBuf::from("/data/app/public/uploads/posts"),
            source: io::Error::from(io::ErrorKind::NotADirectory),
        };
        for (error, outcome, status) in [
            (
                StoreError::Upload(UploadError::InsufficientSpace {
                    available: 1,
                    needed: 2,
                    min_free: 3,
                }),
                UploadOutcome::NoSpace,
                Some(507),
            ),
            (in_the_way().into(), UploadOutcome::Failed, None),
            // The folder vanished while the image went into it: no `404`,
            // which would say that the post is gone.
            (LibraryError::NotFound.into(), UploadOutcome::Failed, None),
            (
                LibraryError::Entry(ModelError::msg("no connection")).into(),
                UploadOutcome::Failed,
                None,
            ),
        ] {
            let case = error.to_string();
            let failure = store_failure(error);
            assert_eq!(failure.outcome(), outcome, "{case}");
            assert_eq!(
                failure
                    .response()
                    .ok()
                    .map(|response| response.status().as_u16()),
                status,
                "{case}"
            );
        }
    }
}
