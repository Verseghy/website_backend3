//! The media library, „Médiatár” (ADR 0015 §5; parity FILE-01): one folder of
//! `uploads/`, `GET /api/admin/media?path=`, and a new folder,
//! `POST /api/admin/media/folders`. (`super::media` is what the upload
//! endpoints share, and no part of the library.)
//!
//! The list takes one parameter, `path`, the folder's path below
//! `media.root`, `uploads` by default. A folder is answered whole, as a
//! `ListResponse` whose `total` is its length: its entries come from the file
//! system in one read, so there is nothing to page. Each file carries its
//! address on the public website, which the screen copies and never loads
//! (§3): `{public_site_url}/storage/uploads/…`, never `media.public_base_url`.
//!
//! The refusals, in order:
//!
//! 1. the list: an unknown or repeated parameter is the list contract's `422`
//!    (`crate::dtos::admin::list`); the new folder: a body that is not a
//!    [`MediaFolderRequest`] is `422 invalid_body`;
//! 2. a path that is not `uploads` or plainly below it is
//!    `422 media.invalid_path` (`crate::domain::media_paths`), before the
//!    file system is touched;
//! 3. a folder name that cannot be stored is a `422` on `name`;
//! 4. a folder that does not exist, is a file, or is or lies behind a
//!    symbolic link is `404 not_found`;
//! 5. a name that the folder already has is `409 media.name_taken`.
//!
//! A missing media root, or an `uploads` that is a file or a symbolic link,
//! is a `500` whose log line names `settings.media.root`.
//!
//! Both ask for `manage media` ([`MANAGE`]); the route table checks it before
//! a handler runs.
//!
//! A new folder writes no activity entry yet, because two ADRs disagree.
//! ADR 0015 §5 lists "Create folder" among the operations and asks for an
//! entry for every one ("Audit"). ADR 0011 limits the media library's entries
//! to "every upload, rename, move, delete, restore and purge" (§1, the media
//! library row), and its actions (§5), which the database checks, have none
//! for a new folder. Until that is decided, the handler logs the account and
//! the path.

use axum::{
    Json,
    extract::{RawQuery, rejection::JsonRejection},
    http::StatusCode,
};
use loco_rs::prelude::*;

use super::{envelope_response, error_response, json_rejection_response, session::AdminSession};
use crate::{
    domain::{
        authz::{Permission, Requirement},
        base_url::BaseUrl,
        list_query,
        media_paths::{FileKind, FolderName, UploadsPath},
        public_urls::media_url,
    },
    dtos::admin::{
        error::ErrorCode,
        list::{ListResponse, list_query_error_envelope},
        media::{
            MediaEntryResponse, MediaFolderRequest, MediaKind, PARENT_FIELD, PATH_PARAMETER,
            folder_name_envelope, invalid_path_envelope, name_taken_envelope,
        },
    },
    models::media_library::{self, Entry, LibraryError},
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
            public_url: is_file.then(|| media_url(&self.public_site_url, &entry.path)),
        }
    }
}

/// The media library handle of this app context.
///
/// - `ctx`: the request's app context.
fn library(ctx: &AppContext) -> Result<MediaLibrary> {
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
pub async fn list(State(ctx): State<AppContext>, RawQuery(raw): RawQuery) -> Result<Response> {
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
        Ok(entries) => format::json(ListResponse::whole(
            entries
                .iter()
                .map(|entry| library.response(entry))
                .collect(),
        )),
        Err(LibraryError::NotFound) => Ok(error_response(ErrorCode::NotFound)),
        Err(error) => Err(Error::Message(error.to_string())),
    }
}

/// `POST /api/admin/media/folders`: creates a folder and answers `201` with
/// it.
///
/// - `ctx`: the application context; the handler takes the
///   [`MediaLibrary`] from it.
/// - `session`: the checked admin session, for the log line.
/// - `body`: the JSON body, or why axum could not read it.
///
/// # Errors
///
/// An internal error (`500`), as for [`list`].
#[debug_handler]
pub async fn create_folder(
    State(ctx): State<AppContext>,
    session: AdminSession,
    body: std::result::Result<Json<MediaFolderRequest>, JsonRejection>,
) -> Result<Response> {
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
        Err(error) => return Ok(envelope_response(folder_name_envelope(error))),
    };
    let library = library(&ctx)?;
    match media_library::create_folder(&library.media, &parent, &name).await {
        Ok(entry) => {
            tracing::info!(user_id = session.user.id, path = %entry.path, "media folder created");
            format::render()
                .status(StatusCode::CREATED)
                .json(library.response(&entry))
        }
        Err(LibraryError::NotFound) => Ok(error_response(ErrorCode::NotFound)),
        Err(LibraryError::NameTaken) => Ok(envelope_response(name_taken_envelope(name.as_str()))),
        Err(error) => Err(Error::Message(error.to_string())),
    }
}
