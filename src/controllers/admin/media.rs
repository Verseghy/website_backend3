//! What every admin upload endpoint shares (ADR 0015 §6 and §7, ADR 0021
//! §4): the per-process upload handles, the reading of the one file part of
//! a multipart request, and the answer to every upload error.
//!
//! An upload endpoint is a route of the admin route table
//! (`controllers::admin::routes`) marked with `AdminRoute::upload`, so that
//! the 128 MiB request limit of `server.middlewares.limit_payload` applies to
//! it instead of the JSON routes' 4 MiB, and declared with the permission of
//! the entity it uploads for (ADR 0007 §4). It takes
//! `Result<Multipart, MultipartRejection>` last among its arguments, and
//! records every request in the upload metrics, [`MediaUploads::metrics`].
//! This module has no route of its own.
//!
//! **An entity's image**, such as an author's
//! (`super::authors::upload_image`), is two parts: first `fields`
//! ([`version_part`]), the version of the record that the upload is based on
//! (ADR 0064), then the file. The handler checks that the record exists and
//! still has that version, has [`store_image_part`] store the file, and then
//! compares the version again on the locked row and stores
//! `stored.stored_value` on its entity in its own transaction: the value in
//! the shape of the legacy rows (`<32 hex>.<ext>`, or `index/<32 hex>.<ext>`
//! for a post's index image), not the path below the root. [`ImageFailure`]
//! counts and answers what goes wrong on the way. The admin's URL of the image
//! is `/storage/` and `stored.path` (ADR 0015 §3).
//!
//! **A create that needs its image** (`super::posts::create`, parity POS-H13)
//! is one multipart request, so that no record is ever without it: first the
//! part `fields` ([`FIELDS_PART`]), the JSON object that another create has as
//! its body, under the same 4 MiB limit ([`fields_part`]), then the file part
//! ([`store_next_image`]). The handler refuses the fields before it reads the
//! file, and reads the rest with [`discard_rest`] then.
//!
//! **The media library's files** (`super::media_library::upload`) are no
//! entity's, so that endpoint takes the same steps through
//! `crate::models::media_library::upload`, and so does the editor's image
//! upload (`super::editor_images`), whose images are files of the library.
//!
//! Every other upload is one multipart part named `file` ([`FILE_PART`]). That
//! part has the client's file name, which gives the extension. A request that
//! is not multipart, has another part in its place, or has one after it is
//! refused as `invalid_body`, and the staged upload is removed. The client's
//! content type of a part is never read: the magic bytes decide.

use axum::{
    Json,
    body::Bytes,
    extract::{
        Multipart,
        multipart::{Field, MultipartError, MultipartRejection},
    },
    http::StatusCode,
};
use futures_util::{Stream, StreamExt as _};
use loco_rs::prelude::*;
use serde::de::DeserializeOwned;

use super::{JSON_BODY_LIMIT, envelope_response, error_response};
use crate::{
    controllers::{
        error::HandlerResult,
        metrics::uploads::{UploadMetrics, UploadOutcome},
    },
    domain::{
        image_optimise::{ImageError, MAX_ANIMATION_FRAMES, MAX_ANIMATION_PIXELS},
        media_rules::{EntityImageFolder, MediaRuleError},
        stale_save::BasedOn,
    },
    dtos::admin::{
        error::{ErrorCode, ErrorEnvelope, ErrorParam},
        write::VersionRequest,
    },
    models::media::{
        self, BodyError, ReceivedImage, StoredImage, UploadError, UploadGate, UploadRefusal,
    },
    settings::{ImageOptimisationSettings, MediaSettings, Settings},
};

/// The name of the multipart part that carries the uploaded file. The image
/// refusals name it as their `field`, so the admin shows the message at the
/// file input (ADR 0021 §4).
pub const FILE_PART: &str = "file";

/// The name of the multipart part with a new record's fields, a JSON object,
/// in a create that sends the record's image along.
pub const FIELDS_PART: &str = "fields";

/// The start of the English description of an upload's `invalid_body`;
/// the reason follows it, for example `: another part follows the file part`.
pub const INVALID_UPLOAD_BODY: &str =
    "The request body is not this upload's multipart/form-data body with its part `file`";

/// The per-process handles of uploads: the typed settings that the upload
/// model takes and the one optimiser permit (ADR 0015 §7).
///
/// `App::after_context` builds it once and puts it into the shared store;
/// handlers read it with [`media_uploads`] and pass its parts to
/// `models::media` (ADR 0008 rules 2 and 3).
#[derive(Debug, Clone)]
pub struct MediaUploads {
    /// `settings.media`.
    pub media: MediaSettings,
    /// `settings.image_optimisation`.
    pub images: ImageOptimisationSettings,
    /// The process's optimiser permit.
    pub gate: UploadGate,
    /// The upload metrics.
    pub metrics: UploadMetrics,
}

impl MediaUploads {
    /// The handles for `settings`, with a new optimiser permit.
    ///
    /// - `settings`: the validated settings of the process.
    /// - `metrics`: the upload metrics, registered on the process's registry.
    #[must_use]
    pub fn new(settings: &Settings, metrics: UploadMetrics) -> Self {
        Self {
            media: settings.media.clone(),
            images: settings.image_optimisation,
            gate: UploadGate::new(),
            metrics,
        }
    }
}

/// The upload handles of this app context.
///
/// - `ctx`: the request's app context.
///
/// # Errors
///
/// [`Error::Message`] when the context carries none: every context Loco
/// builds has them (`App::after_context`), one built by hand does not.
pub fn media_uploads(ctx: &AppContext) -> Result<MediaUploads> {
    ctx.shared_store.get::<MediaUploads>().ok_or_else(|| {
        Error::string(
            "the upload handles are missing from the shared store; App::after_context \
             registers them, so this context was not built by App::boot",
        )
    })
}

/// Reads the file part that comes next in an upload request, its last one,
/// into the staging directory (`models::media::receive_image`), and refuses
/// anything after it.
///
/// - `multipart`: the request's reader.
/// - `media`: `settings.media`.
/// - `images`: `settings.image_optimisation`, whose pixel budget refuses an
///   image from its header while it arrives.
///
/// `None` when no part comes.
///
/// # Errors
///
/// The errors of `receive_image`, and [`UploadError::InvalidBody`] when the
/// next part is not named [`FILE_PART`], or another one follows it;
/// [`UploadError::BodyTooLarge`] when the body passes the request body limit
/// and [`UploadError::Disconnected`] when the connection closes, wherever that
/// happens. The staged upload is removed after every error.
async fn receive_next_image(
    mut multipart: Multipart,
    media: &MediaSettings,
    images: &ImageOptimisationSettings,
) -> Result<Option<ReceivedImage>, UploadError> {
    let Some(field) = next_file(&mut multipart).await? else {
        return Ok(None);
    };
    let file_name = field.file_name().map(str::to_owned);
    let received = media::receive_image(media, images, file_name.as_deref(), chunks(field)).await?;
    // Dropping `received` on an error removes its staging file.
    end_of_parts(multipart).await?;
    Ok(Some(received))
}

/// Reads the first part of an image upload for an existing record, `fields`
/// ([`FIELDS_PART`]): the version of the record that the upload is based on, a
/// `VersionRequest` (ADR 0064).
///
/// - `multipart`: the request's reader, at its start.
///
/// The handler compares the version with the stored one before it reads the
/// file, so that an upload over a record that changed meanwhile is refused
/// without optimising the file, and again on the locked row of its save
/// (`crate::models::stale_save`).
///
/// # Errors
///
/// Those of [`fields_part`].
pub async fn version_part(multipart: &mut Multipart) -> Result<BasedOn, ImageFailure> {
    fields_part::<VersionRequest>(multipart)
        .await
        .map(|request| request.based_on())
}

/// Receives the file part that follows the `fields` part of an existing
/// record's image upload ([`version_part`]), the request's last part,
/// optimises it and puts it into place under a new random name
/// ([`store_next_image`]).
///
/// - `multipart`: the request's reader ([`opened`]), after [`version_part`].
/// - `folder`: the entity's image folder.
/// - `uploads`: the upload handles.
///
/// # Errors
///
/// Those of [`store_next_image`], and [`UploadError::InvalidBody`] when no
/// file part comes.
pub async fn store_image_part(
    multipart: Multipart,
    folder: EntityImageFolder,
    uploads: &MediaUploads,
) -> Result<StoredImage, UploadError> {
    store_next_image(multipart, folder, uploads)
        .await?
        .ok_or_else(no_part)
}

/// Receives the file part that comes next in an upload request, its last one
/// ([`receive_next_image`]), optimises it and puts it into place under a new
/// random name (`models::media::store_entity_image`).
///
/// - `multipart`: the request's reader, after [`fields_part`] in a create.
/// - `folder`: the entity's image folder.
/// - `uploads`: the upload handles.
///
/// `None` when no part comes: the request brings no file.
///
/// # Errors
///
/// Those of the two steps and of `models::media::random_name_bytes`. No new
/// file is in the folder then, but for the one case that
/// `store_entity_image` names.
pub async fn store_next_image(
    multipart: Multipart,
    folder: EntityImageFolder,
    uploads: &MediaUploads,
) -> Result<Option<StoredImage>, UploadError> {
    let MediaUploads {
        media,
        images,
        gate,
        ..
    } = uploads;
    let Some(received) = receive_next_image(multipart, media, images).await? else {
        return Ok(None);
    };
    let name = media::random_name_bytes()?;
    media::store_entity_image(received, folder, name, media, images, gate)
        .await
        .map(Some)
}

/// Reads the first part of a create that sends its record's image along: the
/// record's fields, as the create's request DTO.
///
/// - `T`: the request DTO.
/// - `multipart`: the request's reader, at its start.
///
/// # Errors
///
/// [`ImageFailure::Upload`] with [`UploadError::InvalidBody`] when the first
/// part is not named [`FIELDS_PART`], with [`UploadError::BodyTooLarge`] when
/// it has more than [`JSON_BODY_LIMIT`] bytes, as a JSON body may not (ADR 0023
/// §5), and with [`UploadError::Disconnected`]; [`ImageFailure::Refused`] with
/// `invalid_body` when it is not the DTO, as `json_rejection_response` answers
/// such a body.
pub async fn fields_part<T: DeserializeOwned>(
    multipart: &mut Multipart,
) -> Result<T, ImageFailure> {
    let mut field = multipart
        .next_field()
        .await
        .map_err(|error| multipart_error(&error))?
        .filter(|field| field.name() == Some(FIELDS_PART))
        .ok_or_else(|| {
            UploadError::InvalidBody(format!("the first part must be named `{FIELDS_PART}`"))
        })?;
    let mut json = Vec::new();
    while let Some(chunk) = field
        .chunk()
        .await
        .map_err(|error| multipart_error(&error))?
    {
        if json.len() + chunk.len() > JSON_BODY_LIMIT {
            return Err(UploadError::BodyTooLarge.into());
        }
        json.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&json)
        .map_err(|_| ImageFailure::Refused(ErrorEnvelope::new(ErrorCode::InvalidBody)))
}

/// Reads what is left of a request that is refused before its file was read,
/// and keeps none of it.
///
/// - `multipart`: the request's reader.
///
/// A connection that is closed while the browser still sends is an error for
/// many browsers, which then drop the answer: the editor would see a network
/// error in place of the refused field. The request body limit ends this too.
pub async fn discard_rest(mut multipart: Multipart) {
    while let Ok(Some(_)) = multipart.next_field().await {}
}

/// Why an entity's image upload did not end with a saved record.
///
/// Log it with `%`, never with `?`: its `Display` names what failed, and no
/// values of the record (ADR 0023 §9, "Logs").
#[derive(Debug, thiserror::Error)]
pub enum ImageFailure {
    /// The file was not stored.
    #[error(transparent)]
    Upload(#[from] UploadError),
    /// The record could not be read or saved: [`ModelError::EntityNotFound`]
    /// when no live one has the id, otherwise a failure inside backend3. A
    /// file that was stored before it stays, named by nothing, which ADR 0011
    /// §6 counts as harmless.
    #[error(transparent)]
    Record(#[from] ModelError),
    /// A rule of the record refused the save, with this answer. A file that
    /// was stored before it stays, as for `Record`.
    #[error("the save was refused: {:?}", .0.error)]
    Refused(ErrorEnvelope),
}

impl From<DbErr> for ImageFailure {
    fn from(error: DbErr) -> Self {
        Self::Record(error.into())
    }
}

impl ImageFailure {
    /// How the upload metrics count it.
    #[must_use]
    pub fn outcome(&self) -> UploadOutcome {
        match self {
            Self::Upload(error) => error.into(),
            Self::Record(ModelError::EntityNotFound) | Self::Refused(_) => UploadOutcome::Refused,
            Self::Record(_) => UploadOutcome::Failed,
        }
    }

    /// The answer: [`upload_error_response`], `404 not_found` for a record
    /// that is missing or in the trash, or the record's own refusal.
    ///
    /// # Errors
    ///
    /// An internal error (`500`) for a failure inside backend3 or on the
    /// volume.
    pub fn response(self) -> HandlerResult {
        match self {
            Self::Upload(error) => upload_error_response(&error),
            Self::Record(ModelError::EntityNotFound) => Ok(error_response(ErrorCode::NotFound)),
            Self::Record(error) => Err(error.into()),
            Self::Refused(envelope) => Ok(envelope_response(envelope)),
        }
    }
}

/// The multipart reader of an upload request.
///
/// - `multipart`: the request's multipart extractor, or why axum refused it.
///
/// # Errors
///
/// [`UploadError::InvalidBody`] when the request is not multipart.
pub fn opened(multipart: Result<Multipart, MultipartRejection>) -> Result<Multipart, UploadError> {
    multipart.map_err(|rejection| UploadError::InvalidBody(rejection.body_text()))
}

/// The file part of an upload request, its first part.
///
/// - `multipart`: the request's reader.
///
/// # Errors
///
/// [`UploadError::InvalidBody`] when there is no part, or the first one is
/// not named [`FILE_PART`]; [`UploadError::BodyTooLarge`] and
/// [`UploadError::Disconnected`].
pub(super) async fn file_field(multipart: &mut Multipart) -> Result<Field<'_>, UploadError> {
    next_file(multipart).await?.ok_or_else(no_part)
}

/// The refusal of an upload request without a part.
fn no_part() -> UploadError {
    UploadError::InvalidBody("the request has no part".to_owned())
}

/// The part that comes next in an upload request, which must be its file, or
/// `None` when no part comes.
///
/// - `multipart`: the request's reader.
///
/// # Errors
///
/// [`UploadError::InvalidBody`] when the part is not named [`FILE_PART`];
/// [`UploadError::BodyTooLarge`] and [`UploadError::Disconnected`].
async fn next_file(multipart: &mut Multipart) -> Result<Option<Field<'_>>, UploadError> {
    let field = multipart
        .next_field()
        .await
        .map_err(|error| multipart_error(&error))?;
    match field {
        Some(field) if field.name() != Some(FILE_PART) => Err(UploadError::InvalidBody(format!(
            "the file part must be named `{FILE_PART}`"
        ))),
        field => Ok(field),
    }
}

/// The bytes of a file part, as the upload models take them.
///
/// - `field`: the part.
pub(super) fn chunks(field: Field<'_>) -> impl Stream<Item = Result<Bytes, BodyError>> {
    field.map(|chunk| chunk.map_err(|error| body_error(&error)))
}

/// Checks that nothing follows the file part: one file per request, and a
/// second part refuses all of it.
///
/// - `multipart`: the request's reader, after the file part was read.
///
/// # Errors
///
/// [`UploadError::InvalidBody`] when another part follows, and
/// [`UploadError::BodyTooLarge`] and [`UploadError::Disconnected`].
pub(super) async fn end_of_parts(mut multipart: Multipart) -> Result<(), UploadError> {
    match multipart.next_field().await {
        Ok(None) => Ok(()),
        Ok(Some(_)) => Err(UploadError::InvalidBody(
            "another part follows the file part".to_owned(),
        )),
        Err(error) => Err(multipart_error(&error)),
    }
}

/// The [`BodyError`] of a multipart error. The status that axum gives it is
/// the test, as in `json_rejection_response` (axum 0.8
/// `status_code_from_multer_error`): 413 is the body-limit refusal and
/// nothing else, 500 a body stream that failed, which is how a handler sees
/// a connection that closes while the body arrives, and every malformed body
/// is 400.
///
/// - `error`: what the multipart reader reported.
fn body_error(error: &MultipartError) -> BodyError {
    match error.status() {
        StatusCode::PAYLOAD_TOO_LARGE => BodyError::TooLarge,
        StatusCode::INTERNAL_SERVER_ERROR => BodyError::Disconnected(error.body_text()),
        _ => BodyError::Unreadable(error.body_text()),
    }
}

/// The [`UploadError`] of a multipart error between parts.
///
/// - `error`: what the multipart reader reported.
fn multipart_error(error: &MultipartError) -> UploadError {
    body_error(error).into()
}

/// The answer to an upload error: the admin error envelope with its status
/// for everything the editor or the operator can act on, and Loco's `500`
/// for a failure inside backend3.
///
/// - `error`: why the upload did not end with a stored file.
///
/// Every refusal is logged with its English reason, so a refused file can be
/// traced in the log (`the GIF has no image`, `a WebP animation sets reserved
/// VP8X flags`, ...); the editor sees the Hungarian message of the code.
///
/// # Errors
///
/// An [`Error::Message`] for [`UploadError::Storage`],
/// [`UploadError::Optimiser`] and [`UploadError::Random`]: its answer, Loco's
/// (`crate::controllers::error`), logs it at `ERROR` level with the message,
/// which names the setting and the path, and answers `500` without it.
pub fn upload_error_response(error: &UploadError) -> HandlerResult {
    let Some(envelope) = upload_error_envelope(error) else {
        return Err(Error::Message(error.to_string()).into());
    };
    match error {
        UploadError::Refused(refusal) => {
            tracing::info!(code = ?envelope.error, reason = %refusal, "upload refused");
        }
        UploadError::InsufficientSpace { .. } => {
            tracing::warn!(reason = %error, "upload refused: the media volume is nearly full");
        }
        _ => tracing::debug!(reason = %error, "upload request refused"),
    }
    // Every status `ErrorCode::status` returns is a valid status code; the
    // fallback only guards against a mistake in that table.
    let status =
        StatusCode::from_u16(envelope.error.status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    Ok((status, Json(envelope)).into_response())
}

/// The admin error envelope of an upload error, or `None` for a failure
/// inside backend3 (ADR 0021 §4). The mapping of [`upload_error_response`].
///
/// - `error`: why the upload did not end with a stored file.
///
/// | Error | Code | `params` |
/// |---|---|---|
/// | extension not allowed, content no image | `image_not_allowed` | |
/// | a file that the media library does not accept | `media.type_not_allowed` | |
/// | content of another format | `image_type_mismatch` | `extension`, `format` |
/// | header or data that does not decode, cut short | `image_corrupt` | `format` |
/// | above the pixel budget | `image_too_many_pixels` | `width`, `height`, `max_megapixels` |
/// | animation above the totals of ADR 0033 §4 | `image_animation_too_large` | `max_frames`, `max_megapixels` |
/// | JPEG above the scan cap of ADR 0033 §4 | `image_too_many_scans` | `max_scans` |
/// | free space below the reserve | `insufficient_storage` | |
/// | body above the request body limit | `body_too_large` | |
/// | parts that the upload does not take, or that cannot be read | `invalid_body` | |
/// | connection closed while the body arrived | `invalid_body`, which nobody receives | |
///
/// The image refusals carry [`FILE_PART`] as their `field` and the English
/// reason as their `description`. An `invalid_body` carries
/// [`INVALID_UPLOAD_BODY`] and the reason as its description, because the
/// code's default description speaks of JSON, and script clients and logs
/// read it (ADR 0021 §4). The others carry their code's default
/// description. None of these three has a field, like the JSON body
/// refusals: they are errors of the whole request.
#[must_use]
pub fn upload_error_envelope(error: &UploadError) -> Option<ErrorEnvelope> {
    match error {
        UploadError::Refused(refusal) => {
            let (code, params) = refusal_code(*refusal);
            let mut envelope = ErrorEnvelope::new(code);
            envelope.description = refusal.to_string();
            envelope.field = Some(FILE_PART.to_owned());
            envelope.params = params
                .into_iter()
                .map(|(name, value)| (name.to_owned(), value))
                .collect();
            Some(envelope)
        }
        UploadError::InsufficientSpace { .. } => {
            Some(ErrorEnvelope::new(ErrorCode::InsufficientStorage))
        }
        UploadError::BodyTooLarge => Some(ErrorEnvelope::new(ErrorCode::BodyTooLarge)),
        UploadError::InvalidBody(reason) | UploadError::Disconnected(reason) => {
            let mut envelope = ErrorEnvelope::new(ErrorCode::InvalidBody);
            envelope.description = format!("{INVALID_UPLOAD_BODY}: {reason}");
            Some(envelope)
        }
        UploadError::Storage { .. } | UploadError::Optimiser(_) | UploadError::Random(_) => None,
    }
}

/// The code and the message parameters of a refusal.
///
/// - `refusal`: why the file is refused.
fn refusal_code(refusal: UploadRefusal) -> (ErrorCode, Vec<(&'static str, ErrorParam)>) {
    let text = |value: &str| ErrorParam::Text(value.to_owned());
    match refusal {
        UploadRefusal::Rule(
            MediaRuleError::ExtensionNotAllowed | MediaRuleError::UnrecognisedContent,
        )
        | UploadRefusal::Image {
            error: ImageError::UnrecognisedFormat,
            ..
        } => (ErrorCode::ImageNotAllowed, Vec::new()),
        UploadRefusal::Type(_) => (ErrorCode::MediaTypeNotAllowed, Vec::new()),
        UploadRefusal::Rule(MediaRuleError::TypeMismatch { extension, found })
        | UploadRefusal::Image {
            extension,
            error: ImageError::WrongFormat { found, .. },
        } => (
            ErrorCode::ImageTypeMismatch,
            vec![
                ("extension", text(extension.as_str())),
                ("format", text(found.name())),
            ],
        ),
        UploadRefusal::Image {
            error:
                ImageError::Truncated { format }
                | ImageError::Corrupt { format, .. }
                | ImageError::Undecodable { format, .. },
            ..
        } => (
            ErrorCode::ImageCorrupt,
            vec![("format", text(format.name()))],
        ),
        UploadRefusal::Image {
            error:
                ImageError::OverPixelBudget {
                    dimensions, budget, ..
                },
            ..
        } => (
            ErrorCode::ImageTooManyPixels,
            vec![
                ("width", ErrorParam::Number(i64::from(dimensions.width()))),
                ("height", ErrorParam::Number(i64::from(dimensions.height()))),
                ("max_megapixels", megapixels(budget.max_pixels())),
            ],
        ),
        UploadRefusal::Image {
            error: ImageError::AnimationTooLarge { .. },
            ..
        } => (
            ErrorCode::ImageAnimationTooLarge,
            vec![
                ("max_frames", count(MAX_ANIMATION_FRAMES)),
                ("max_megapixels", megapixels(MAX_ANIMATION_PIXELS)),
            ],
        ),
        UploadRefusal::Image {
            error: ImageError::TooManyScans { limit },
            ..
        } => (
            ErrorCode::ImageTooManyScans,
            vec![("max_scans", count(u64::try_from(limit).unwrap_or(u64::MAX)))],
        ),
    }
}

/// A pixel count as whole megapixels, rounded down, so the message never
/// promises more than the limit allows: 50,000,000 is 50, and the
/// 268,435,456 pixels of an animation are 268.
///
/// - `pixels`: the limit in pixels.
fn megapixels(pixels: u64) -> ErrorParam {
    count(pixels / 1_000_000)
}

/// A count as a message parameter. Every count here is far below 2^53
/// (ADR 0005 §3); a larger one would show as the largest `i64`.
///
/// - `value`: the count.
fn count(value: u64) -> ErrorParam {
    ErrorParam::Number(i64::try_from(value).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests {
    use std::{io, path::PathBuf};

    use axum::body::to_bytes;
    use serde_json::{Value, json};

    use super::*;
    use crate::domain::{
        image_optimise::{
            DecodeDefect, Dimensions, HeaderDefect, ImageFormat, MAX_JPEG_SCANS, PixelBudget,
        },
        library_types::LibraryTypeError,
        media_rules::ImageExtension,
    };

    /// The envelope of `error` as JSON.
    fn envelope_json(error: &UploadError) -> Option<Value> {
        upload_error_envelope(error).map(|envelope| serde_json::to_value(envelope).expect("JSON"))
    }

    #[test]
    fn an_image_failure_is_counted_and_answered_by_what_failed() {
        let failed = || ModelError::Message("no connection".to_owned());
        for (failure, outcome, status) in [
            (
                ImageFailure::from(ModelError::EntityNotFound),
                UploadOutcome::Refused,
                Some(404),
            ),
            (failed().into(), UploadOutcome::Failed, None),
            (
                DbErr::Custom("no connection".to_owned()).into(),
                UploadOutcome::Failed,
                None,
            ),
            (
                UploadError::BodyTooLarge.into(),
                UploadOutcome::Refused,
                Some(413),
            ),
            (
                ImageFailure::Refused(ErrorEnvelope::new(ErrorCode::PostPublishedLocked)),
                UploadOutcome::Refused,
                Some(403),
            ),
        ] {
            let case = format!("{failure:?}");
            assert_eq!(failure.outcome(), outcome, "{case}");
            let answered = failure
                .response()
                .map(|response| response.status().as_u16());
            assert_eq!(answered.ok(), status, "{case}");
        }
    }

    #[test]
    fn a_refused_save_is_logged_by_its_code_alone() {
        let mut envelope = ErrorEnvelope::new(ErrorCode::FieldUnavailableRecord);
        envelope.field = Some("label_ids".to_owned());
        assert_eq!(
            ImageFailure::Refused(envelope).to_string(),
            "the save was refused: FieldUnavailableRecord"
        );
    }

    fn refused(refusal: UploadRefusal) -> UploadError {
        UploadError::Refused(refusal)
    }

    fn image(extension: ImageExtension, error: ImageError) -> UploadError {
        refused(UploadRefusal::Image { extension, error })
    }

    #[test]
    fn content_that_is_no_image_is_not_allowed() {
        for error in [
            refused(UploadRefusal::Rule(MediaRuleError::ExtensionNotAllowed)),
            refused(UploadRefusal::Rule(MediaRuleError::UnrecognisedContent)),
            image(ImageExtension::Png, ImageError::UnrecognisedFormat),
        ] {
            let envelope = upload_error_envelope(&error).expect("an envelope");
            assert_eq!(envelope.error, ErrorCode::ImageNotAllowed, "{error}");
            assert_eq!(envelope.field.as_deref(), Some(FILE_PART));
            assert!(envelope.params.is_empty());
        }
        assert_eq!(
            envelope_json(&refused(UploadRefusal::Rule(
                MediaRuleError::UnrecognisedContent
            ))),
            Some(json!({
                "error": "image_not_allowed",
                "description": "the file content is not a JPEG, PNG, GIF or WebP image",
                "field": "file",
                "params": {}
            }))
        );
    }

    #[test]
    fn a_type_the_library_refuses_has_its_code() {
        let error = LibraryTypeError::ExtensionNotAllowed;
        let json = envelope_json(&refused(UploadRefusal::Type(error))).expect("an envelope");
        assert_eq!(json["error"], "media.type_not_allowed");
        assert_eq!(json["field"], "file");
        assert_eq!(json["description"], error.to_string());
    }

    #[test]
    fn a_type_mismatch_names_the_extension_and_the_format() {
        let expected = json!({ "extension": "png", "format": "JPEG" });
        for error in [
            refused(UploadRefusal::Rule(MediaRuleError::TypeMismatch {
                extension: ImageExtension::Png,
                found: ImageFormat::Jpeg,
            })),
            image(
                ImageExtension::Png,
                ImageError::WrongFormat {
                    expected: ImageFormat::Png,
                    found: ImageFormat::Jpeg,
                },
            ),
        ] {
            let json = envelope_json(&error).expect("an envelope");
            assert_eq!(json["error"], "image_type_mismatch", "{error}");
            assert_eq!(json["params"], expected, "{error}");
        }
    }

    #[test]
    fn every_decode_refusal_is_corrupt_with_its_reason() {
        for (error, format) in [
            (
                ImageError::Truncated {
                    format: ImageFormat::Gif,
                },
                "GIF",
            ),
            (
                ImageError::Corrupt {
                    format: ImageFormat::Jpeg,
                    defect: HeaderDefect::ZeroDimension,
                },
                "JPEG",
            ),
            (
                ImageError::Undecodable {
                    format: ImageFormat::Gif,
                    defect: DecodeDefect::GifNoImage,
                },
                "GIF",
            ),
            (
                ImageError::Undecodable {
                    format: ImageFormat::WebP,
                    defect: DecodeDefect::WebpReservedFlags,
                },
                "WebP",
            ),
            // An APNG cut short inside its animation (D111: refused as corrupt).
            (
                ImageError::Undecodable {
                    format: ImageFormat::Png,
                    defect: DecodeDefect::PngTruncated,
                },
                "PNG",
            ),
        ] {
            let json = envelope_json(&image(ImageExtension::Gif, error)).expect("an envelope");
            assert_eq!(json["error"], "image_corrupt", "{error}");
            assert_eq!(json["params"], json!({ "format": format }), "{error}");
            // The English reason reaches the description and the log.
            assert_eq!(json["description"], error.to_string());
        }
    }

    #[test]
    fn the_size_and_cpu_limits_have_codes_of_their_own() {
        let over_budget = image(
            ImageExtension::Jpg,
            ImageError::OverPixelBudget {
                format: ImageFormat::Jpeg,
                dimensions: Dimensions::new(8_688, 5_792).expect("non-zero"),
                budget: PixelBudget::DEFAULT,
            },
        );
        let json = envelope_json(&over_budget).expect("an envelope");
        assert_eq!(json["error"], "image_too_many_pixels");
        assert_eq!(
            json["params"],
            json!({ "width": 8_688, "height": 5_792, "max_megapixels": 50 })
        );

        for format in [ImageFormat::WebP, ImageFormat::Gif, ImageFormat::Png] {
            let animation = image(
                ImageExtension::Webp,
                ImageError::AnimationTooLarge {
                    format,
                    frames: 4_097,
                    pixels: 1,
                },
            );
            let json = envelope_json(&animation).expect("an envelope");
            assert_eq!(json["error"], "image_animation_too_large", "{format}");
            assert_eq!(
                json["params"],
                json!({ "max_frames": 4_096, "max_megapixels": 268 })
            );
        }

        let scans = image(
            ImageExtension::Jpeg,
            ImageError::TooManyScans {
                limit: MAX_JPEG_SCANS,
            },
        );
        let json = envelope_json(&scans).expect("an envelope");
        assert_eq!(json["error"], "image_too_many_scans");
        assert_eq!(json["params"], json!({ "max_scans": 100 }));
    }

    #[test]
    fn the_request_errors_carry_no_field() {
        for (error, code) in [
            (
                UploadError::InsufficientSpace {
                    available: 1,
                    needed: 2,
                    min_free: 3,
                },
                ErrorCode::InsufficientStorage,
            ),
            (UploadError::BodyTooLarge, ErrorCode::BodyTooLarge),
        ] {
            assert_eq!(
                upload_error_envelope(&error),
                Some(ErrorEnvelope::new(code))
            );
        }
    }

    #[test]
    fn an_invalid_upload_body_says_why_without_speaking_of_json() {
        let json = envelope_json(&UploadError::InvalidBody(
            "another part follows the file part".to_owned(),
        ));
        assert_eq!(
            json,
            Some(json!({
                "error": "invalid_body",
                "description": "The request body is not this upload's multipart/form-data body \
                                with its part `file`: another part follows the file part",
                "field": null,
                "params": {}
            }))
        );
        assert!(INVALID_UPLOAD_BODY.contains(&format!("`{FILE_PART}`")));
        assert!(!INVALID_UPLOAD_BODY.contains("JSON"));
    }

    #[test]
    fn a_failure_inside_backend3_is_no_envelope() {
        for error in [
            UploadError::Storage {
                action: "cannot open the media root",
                key: "settings.media.root",
                path: PathBuf::from("/data/app/public"),
                source: io::Error::from(io::ErrorKind::NotFound),
            },
            UploadError::Optimiser("panicked".to_owned()),
            UploadError::Random("no entropy".to_owned()),
        ] {
            assert_eq!(upload_error_envelope(&error), None, "{error}");
            let response = upload_error_response(&error).expect_err("an internal error");
            assert_eq!(
                format!("{response:?}"),
                format!("HandlerError({:?})", Error::Message(error.to_string()))
            );
        }
    }

    #[tokio::test]
    async fn a_response_has_the_code_s_status_and_the_envelope() {
        for (error, status) in [
            (
                refused(UploadRefusal::Rule(MediaRuleError::ExtensionNotAllowed)),
                422,
            ),
            (
                UploadError::InsufficientSpace {
                    available: 0,
                    needed: 1,
                    min_free: 1,
                },
                507,
            ),
            (UploadError::BodyTooLarge, 413),
            (UploadError::InvalidBody("x".to_owned()), 422),
            (UploadError::Disconnected("x".to_owned()), 422),
        ] {
            let expected = serde_json::to_vec(&upload_error_envelope(&error).expect("an envelope"))
                .expect("JSON");
            let response = upload_error_response(&error).expect("a response");
            assert_eq!(response.status().as_u16(), status, "{error}");
            let body = to_bytes(response.into_body(), 4096).await.expect("body");
            assert_eq!(body, expected);
        }
    }

    #[test]
    fn megapixels_round_down() {
        assert_eq!(megapixels(50_000_000), ErrorParam::Number(50));
        assert_eq!(megapixels(49_999_999), ErrorParam::Number(49));
        assert_eq!(megapixels(999_999), ErrorParam::Number(0));
        assert_eq!(count(u64::MAX), ErrorParam::Number(i64::MAX));
    }
}
