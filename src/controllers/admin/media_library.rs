//! The media library, „Médiatár” (ADR 0015 §5; parity FILE-01): one folder of
//! `uploads/`, `GET /api/admin/media?path=`, a new folder,
//! `POST /api/admin/media/folders`, and an uploaded file,
//! `POST /api/admin/media/files?path=&conflict=`. (`super::media` is what every
//! upload endpoint shares, the entity images' too.)
//!
//! The list takes one parameter, `path`, the folder's path below
//! `media.root`, `uploads` by default. A folder is answered whole, as a
//! `ListResponse` whose `total` is its length: its entries come from the file
//! system in one read, so there is nothing to page. Each file carries two
//! addresses (§3): `src`, the root-relative `/storage/uploads/…` that the
//! admin loads and content links to, and `public_url`, the same on the public
//! website, which the screen copies and never loads:
//! `{public_site_url}/storage/uploads/…`, never `media.public_base_url`.
//!
//! An upload is one multipart part named `file`, under its human name, with
//! the folder and the choice of a name conflict in the query
//! ([`MediaUploadQuery`]). It answers `201` with the stored file, or `200`
//! when it replaced one. A name that the folder already has is decided after
//! the body has arrived: a browser that is still sending may lose an answer
//! that comes earlier, and this one has to reach the editor, who picks
//! „Csere” or „Mindkettő megtartása” and sends the file again.
//!
//! The refusals, in order:
//!
//! 1. the list: an unknown or repeated parameter is the list contract's `422`
//!    (`crate::dtos::admin::list`); the new folder: a body that is not a
//!    [`MediaFolderRequest`] is `422 invalid_body`; the upload: so is a query
//!    that is not a [`MediaUploadQuery`] or a body that is not one file part;
//! 2. a path that is not `uploads` or plainly below it is
//!    `422 media.invalid_path` (`crate::domain::media_paths`), before the
//!    file system is touched;
//! 3. a name that cannot be stored is a `422` on `name`, or on `file` for an
//!    upload, whose type, content, image and size are refused next
//!    (`media.type_not_allowed` and the answers of `super::media`);
//! 4. a folder that does not exist, is a file, or is or lies behind a
//!    symbolic link is `404 not_found`;
//! 5. a name that the folder already has is `409 media.name_taken`, and for
//!    an upload without a choice `409 media.file_exists` when the entry is a
//!    file, which it may replace.
//!
//! A missing media root, or an `uploads` that is a file or a symbolic link,
//! is a `500` whose log line names `settings.media.root`.
//!
//! All three ask for `manage media` ([`MANAGE`]); the route table checks it
//! before a handler runs.
//!
//! Every change writes an activity entry (ADR 0015 §5, "Audit"): a new folder
//! `media_folder_create` (ADR 0053), an upload `media_upload`. A change whose
//! entry cannot be written is undone and answered with a `500`.

use axum::{
    Extension, Json,
    extract::{
        Multipart, Query, RawQuery,
        multipart::MultipartRejection,
        rejection::{JsonRejection, QueryRejection},
    },
    http::StatusCode,
};
use loco_rs::{controller::middleware::request_id::LocoRequestId, prelude::*};

use super::{
    envelope_response, error_response, json_rejection_response,
    media::{self, FILE_PART, MediaUploads, media_uploads, upload_error_response},
    request_id_of,
    session::AdminSession,
};
use crate::{
    controllers::{error::HandlerResult, metrics::uploads::UploadOutcome},
    domain::{
        activity::Actor,
        authz::{Permission, Requirement},
        base_url::BaseUrl,
        list_query,
        media_paths::{FileKind, FileName, FileNameError, FolderName, UploadsPath, form_file_name},
        public_urls::media_url,
        storage_rules::library_file_url,
    },
    dtos::admin::{
        error::{ErrorCode, ErrorEnvelope},
        list::{ListResponse, list_query_error_envelope},
        media::{
            MediaEntryResponse, MediaFolderRequest, MediaKind, MediaUploadQuery, NAME_FIELD,
            PARENT_FIELD, PATH_PARAMETER, invalid_path_envelope, name_conflict_envelope,
            new_name_envelope, type_not_allowed_envelope,
        },
    },
    models::{
        media::UploadError,
        media_library::{
            self, Entry, LibraryError,
            upload::{StoreError, StoredFile, Target, Uploader, receive_file, store_file},
        },
    },
    settings::{MediaSettings, Settings},
};

/// What every media library route asks of the account: `manage media`
/// (ADR 0015 §5, "Permission"; ADR 0007 §4).
pub const MANAGE: Requirement = Requirement::Permission(Permission::ManageMedia);

/// What the media library takes from the settings. `App::after_context` puts
/// it into the shared store.
#[derive(Debug, Clone)]
pub struct MediaLibrary {
    /// `settings.media`.
    pub media: MediaSettings,
    /// `settings.public_site_url`, the start of every copied URL.
    pub public_site_url: BaseUrl,
}

impl MediaLibrary {
    /// The handle for `settings`.
    ///
    /// - `settings`: the validated settings of the process.
    #[must_use]
    pub fn new(settings: &Settings) -> Self {
        Self {
            media: settings.media.clone(),
            public_site_url: settings.public_site_url.clone(),
        }
    }

    /// The wire form of `entry`.
    ///
    /// - `entry`: a folder or file of the library.
    fn response(&self, entry: &Entry) -> MediaEntryResponse {
        let is_file = entry.size.is_some();
        MediaEntryResponse {
            id: entry.path.to_string(),
            name: entry.path.name().to_owned(),
            kind: if is_file {
                FileKind::from_name(entry.path.name()).into()
            } else {
                MediaKind::Folder
            },
            size: entry.size,
            modified_at: entry.modified_at,
            src: is_file.then(|| library_file_url(&entry.path)),
            public_url: is_file.then(|| media_url(&self.public_site_url, &entry.path)),
        }
    }
}

/// The media library handle of this app context, which the library's own
/// routes use and so does a save that reads a library file it names (a
/// Diáktoll issue's PDF, `super::diaktoll`).
///
/// - `ctx`: the request's app context.
///
/// # Errors
///
/// An internal error when the context was not built by `App::boot`.
pub(super) fn library(ctx: &AppContext) -> Result<MediaLibrary> {
    ctx.shared_store.get::<MediaLibrary>().ok_or_else(|| {
        Error::string(
            "the media library handle is missing from the shared store; App::after_context \
             registers it, so this context was not built by App::boot",
        )
    })
}

/// `GET /api/admin/media?path=`: the folders and files of one folder.
///
/// - `ctx`: the application context; the handler takes the
///   [`MediaLibrary`] from it.
/// - `raw`: the query string, still encoded.
///
/// # Errors
///
/// An internal error (`500`) when the media root is missing (the volume is
/// not mounted), `uploads` is a file or a link, or the file system fails; the
/// log names the setting.
#[debug_handler]
pub async fn list(State(ctx): State<AppContext>, RawQuery(raw): RawQuery) -> HandlerResult {
    let path = match list_query::only_parameter(raw.as_deref(), PATH_PARAMETER) {
        Ok(path) => path,
        Err(error) => return Ok(envelope_response(list_query_error_envelope(&error))),
    };
    let folder =
        match path.map_or_else(|| Ok(UploadsPath::root()), |path| UploadsPath::parse(&path)) {
            Ok(folder) => folder,
            Err(error) => {
                return Ok(envelope_response(invalid_path_envelope(
                    PATH_PARAMETER,
                    error,
                )));
            }
        };
    let library = library(&ctx)?;
    match media_library::list(&library.media, &folder).await {
        Ok(entries) => Ok(format::json(ListResponse::whole(
            entries
                .iter()
                .map(|entry| library.response(entry))
                .collect(),
        ))?),
        Err(LibraryError::NotFound) => Ok(error_response(ErrorCode::NotFound)),
        Err(error) => Err(Error::Message(error.to_string()).into()),
    }
}

/// `POST /api/admin/media/folders`: creates a folder and answers `201` with
/// it.
///
/// - `ctx`: the application context; the handler takes the database and the
///   [`MediaLibrary`] from it.
/// - `session`: the checked admin session, for the activity entry.
/// - `request_id`: Loco's request id, for the activity entry.
/// - `body`: the JSON body, or why axum could not read it.
///
/// # Errors
///
/// An internal error (`500`), as for [`list`], or when the activity entry
/// cannot be written.
#[debug_handler]
pub async fn create_folder(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    body: std::result::Result<Json<MediaFolderRequest>, JsonRejection>,
) -> HandlerResult {
    let request = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let parent = match UploadsPath::parse(&request.parent) {
        Ok(parent) => parent,
        Err(error) => {
            return Ok(envelope_response(invalid_path_envelope(
                PARENT_FIELD,
                error,
            )));
        }
    };
    let name = match FolderName::parse(&request.name) {
        Ok(name) => name,
        Err(error) => return Ok(envelope_response(new_name_envelope(NAME_FIELD, error))),
    };
    let library = library(&ctx)?;
    let created = media_library::create_folder(
        &ctx.db,
        Actor::User(session.user.id),
        request_id_of(request_id),
        &library.media,
        &parent,
        &name,
    )
    .await;
    match created {
        Ok(entry) => Ok(format::render()
            .status(StatusCode::CREATED)
            .json(library.response(&entry))?),
        Err(LibraryError::NotFound) => Ok(error_response(ErrorCode::NotFound)),
        Err(LibraryError::NameTaken) => Ok(envelope_response(name_conflict_envelope(
            ErrorCode::MediaNameTaken,
            NAME_FIELD,
            name.as_str(),
        ))),
        // The entry's own error, so that a database failure is logged by its
        // kind and constraint (`crate::controllers::error`).
        Err(LibraryError::Entry(error)) => Err(error.into()),
        Err(error) => Err(Error::Message(error.to_string()).into()),
    }
}

/// Why an upload was not stored, as the handler answers it.
enum UploadFailure {
    /// The request or the file name is refused with this envelope.
    Envelope(ErrorEnvelope),
    /// The body could not be received.
    Upload(UploadError),
    /// The received file could not be stored under its name.
    Store(StoreError, FileName),
}

impl From<UploadError> for UploadFailure {
    fn from(error: UploadError) -> Self {
        Self::Upload(error)
    }
}

impl UploadFailure {
    /// How the upload metrics count it.
    fn outcome(&self) -> UploadOutcome {
        match self {
            Self::Envelope(_) | Self::Store(StoreError::Library(LibraryError::NotFound), _) => {
                UploadOutcome::Refused
            }
            Self::Upload(error) | Self::Store(StoreError::Upload(error), _) => error.into(),
            Self::Store(
                StoreError::FileExists(_) | StoreError::Library(LibraryError::NameTaken),
                _,
            ) => UploadOutcome::Conflict,
            Self::Store(StoreError::Library(_), _) => UploadOutcome::Failed,
        }
    }

    /// The answer.
    ///
    /// # Errors
    ///
    /// An internal error (`500`) for a failure inside backend3 or on the
    /// volume.
    fn response(self) -> HandlerResult {
        let conflict = |code, name: &str| {
            Ok(envelope_response(name_conflict_envelope(
                code, FILE_PART, name,
            )))
        };
        match self {
            Self::Envelope(envelope) => Ok(envelope_response(envelope)),
            Self::Upload(error) | Self::Store(StoreError::Upload(error), _) => {
                upload_error_response(&error)
            }
            Self::Store(StoreError::FileExists(name), _) => {
                conflict(ErrorCode::MediaFileExists, &name)
            }
            Self::Store(StoreError::Library(LibraryError::NameTaken), name) => {
                conflict(ErrorCode::MediaNameTaken, name.as_str())
            }
            Self::Store(StoreError::Library(LibraryError::NotFound), _) => {
                Ok(error_response(ErrorCode::NotFound))
            }
            // As in `create_folder`: the entry's own error, for its log line.
            Self::Store(StoreError::Library(LibraryError::Entry(error)), _) => Err(error.into()),
            Self::Store(error, _) => Err(Error::Message(error.to_string()).into()),
        }
    }
}

/// `POST /api/admin/media/files?path=&conflict=`: stores the uploaded file in
/// the folder `path` and answers `201` with it, or `200` when it replaced a
/// file (the module documentation has the refusals).
///
/// - `ctx`: the application context; the handler takes the database, the
///   [`MediaLibrary`] and the [`MediaUploads`] from it.
/// - `session`: the checked admin session, for the activity entry.
/// - `request_id`: Loco's request id, for the activity entry.
/// - `query`: the [`MediaUploadQuery`], or why axum could not read it.
/// - `multipart`: the request's multipart reader, or why axum refused it.
///
/// # Errors
///
/// An internal error (`500`), as for [`list`], or when the activity entry
/// cannot be written.
#[debug_handler]
pub async fn upload(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    query: std::result::Result<Query<MediaUploadQuery>, QueryRejection>,
    multipart: std::result::Result<Multipart, MultipartRejection>,
) -> HandlerResult {
    let library = library(&ctx)?;
    let uploads = media_uploads(&ctx)?;
    let uploader = Uploader {
        actor: Actor::User(session.user.id),
        request_id: request_id_of(request_id),
    };
    let record = uploads.metrics.start();
    match store_upload(&ctx.db, &uploads, uploader, query, multipart).await {
        Ok(stored) => {
            record.stored(
                stored.received_bytes,
                stored.stored_bytes,
                stored.image.map(|image| image.optimise_time),
            );
            let status = if stored.replaced {
                StatusCode::OK
            } else {
                StatusCode::CREATED
            };
            Ok(format::render()
                .status(status)
                .json(library.response(&stored.entry))?)
        }
        Err(failure) => {
            record.end(failure.outcome());
            failure.response()
        }
    }
}

/// The work of [`upload`]: checks the request, receives its file and stores
/// it.
///
/// - `db`: the database, for the activity entry.
/// - `uploads`: the upload handles.
/// - `uploader`: who uploads.
/// - `query`, `multipart`: as [`upload`] got them.
async fn store_upload(
    db: &DatabaseConnection,
    uploads: &MediaUploads,
    uploader: Uploader,
    query: std::result::Result<Query<MediaUploadQuery>, QueryRejection>,
    multipart: std::result::Result<Multipart, MultipartRejection>,
) -> std::result::Result<StoredFile, UploadFailure> {
    let Query(query) = query.map_err(|rejection| {
        UploadFailure::Envelope(ErrorEnvelope {
            description: format!(
                "The query of an upload is path and an optional conflict: {}",
                rejection.body_text()
            ),
            ..ErrorEnvelope::new(ErrorCode::InvalidBody)
        })
    })?;
    let folder = UploadsPath::parse(&query.path)
        .map_err(|error| UploadFailure::Envelope(invalid_path_envelope(PATH_PARAMETER, error)))?;

    let mut multipart = media::opened(multipart)?;
    let field = media::file_field(&mut multipart).await?;
    let sent_name = form_file_name(field.file_name().unwrap_or_default());
    let name = FileName::parse(&sent_name).map_err(|error| {
        UploadFailure::Envelope(match error {
            FileNameError::Name(error) => new_name_envelope(FILE_PART, error),
            FileNameError::Type(error) => type_not_allowed_envelope(FILE_PART, error),
        })
    })?;
    let MediaUploads {
        media,
        images,
        gate,
        ..
    } = uploads;
    let received = receive_file(media, images, &name, media::chunks(field)).await?;
    media::end_of_parts(multipart).await?;

    let target = Target {
        folder,
        name: name.clone(),
        on_conflict: query.on_conflict(),
    };
    store_file(db, uploader, received, target, media, images, gate)
        .await
        .map_err(|error| UploadFailure::Store(error, name))
}
