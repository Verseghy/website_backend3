//! The colleagues, „munkatársak”, of the admin API (parity COL-01 to COL-06):
//! the list, `GET /api/admin/colleagues`, one colleague,
//! `GET /api/admin/colleagues/{id}`, the writes, `POST
//! /api/admin/colleagues` (create), `PUT /api/admin/colleagues/{id}` (edit)
//! and `POST /api/admin/colleagues/{id}/image` (a new image), and the trash
//! (parity NEW-05, SHR-12): `DELETE /api/admin/colleagues/{id}`,
//! `POST .../{id}/restore` and `POST .../{id}/purge`.
//!
//! Both reads follow the shared admin list contract (recipe 11 of the project
//! skill), as the labels and the authors do: the query is checked against
//! [`crate::domain::colleagues::LIST`], and a refused one is a `422`
//! envelope that names the parameter. By default the colleagues come by
//! name in the Hungarian alphabet with a leading `Dr. ` left out, the public
//! page's order (ADR 0020 §4), then by id descending (SHR-03), 25 to a page
//! (SHR-02), and `q` searches their names and jobs (COL-01, SHR-04). A
//! colleague in the trash is neither listed nor read: the record route
//! answers `404 not_found` for it, as for an id that never existed. The one
//! way to see it is `trashed=true`, the list's „Lomtár” filter (ADR 0011
//! §8): the colleagues in the trash instead of the live ones, with the same
//! sorts and search, each with when and by whom it was deleted
//! ([`colleagues::Model::list_trashed_page`]).
//!
//! A colleague's image goes out as the root-relative address that the admin
//! loads it from, `/storage/colleagues_images/<file name>` (ADR 0015 §3),
//! and the category as its name (ADR 0005). A stored image value that names
//! no file below the media root goes out as no image, as an author's does,
//! with a warning that names the colleague, logged once per colleague and
//! server process through the once-log that the public API shares
//! (`crate::controllers::row_warnings`): a list loaded again and again does
//! not repeat it (research: DECISIONS R77 (D358)). The form then sends no
//! image, so the next save clears the column; the value stays in the
//! colleague's revisions. A restart forgets what was logged, so the warning
//! comes once more after one while the value is stored.
//!
//! The create and the edit follow the shared write contract (recipe 12 of the
//! project skill), as the authors' do, in this order: the body is a
//! [`ColleagueRequest`], or for an edit a [`ColleagueEditRequest`] beside its
//! `version` and perhaps its `revert_of`, or it is `422 invalid_body`; its
//! fields pass [`ColleagueInput::check`], or the first refused one is a `422`
//! on that field; and the model writes the row, its revision and its activity
//! entry in one transaction (ADR 0011 §7), with the signed-in account as the
//! actor. Every text keeps its inner line breaks, so the awards stay one per
//! line (parity COL-04).
//!
//! **The image** (COL-03) is uploaded on its own, as one multipart file part
//! (`super::media`), as an author's is: [`upload_image`] stores the optimised
//! file under a new random name and then saves it on the colleague, with a
//! revision of its own. An edit sends the image's address along: it keeps
//! the image, clears it, or brings an earlier one back from the colleague's
//! history, and can name no other file. No write here removes the file of an
//! image that it replaces or clears: the colleague's revisions still show it
//! (ADR 0011 §6). Only the permanent delete of the colleague lets those files
//! go (parity COL-05, SHR-15, MEDIA-01).
//!
//! **The trash** follows the shared trash convention (recipe 13 of the
//! project skill; `crate::models::trash`), with no refusal of its own: no
//! other row refers to a colleague and no unique index covers its columns
//! (ADR 0011 §3; `crate::models::colleagues`). None of its routes reads a
//! body. Each acts on a colleague in one state, and answers `404 not_found`
//! for a colleague in the other one, as for a missing colleague:
//!
//! - the delete moves a live colleague to the trash and answers `200` with
//!   it; the image's file stays, so the colleague comes back with it;
//! - the restore brings a trashed colleague back and answers `200` with it;
//! - the purge, „Végleges törlés”, deletes a trashed colleague and its
//!   revisions and answers `204`: there is no colleague left to send. After
//!   the commit it enqueues `DeleteOwnedFiles` for the files of every image
//!   that the row or a revision named, which removes each one that nothing
//!   refers to any more (COL-05; ADR 0011 §6, ADR 0016 §3; recipe 2 step 7).
//!
//! The list's bulk delete and its undo, `POST /api/admin/colleagues/delete`
//! and `POST /api/admin/colleagues/restore` (ADR 0056), and the global trash
//! take colleagues through the same functions ([`ColleagueTrash`],
//! `super::trash`). Every entry of the trash keeps only the colleague's id:
//! a colleague is a person (ADR 0011 §5).
//!
//! Who may call them: an account with `edit colleagues`, the secretary's
//! permission (ADR 0007 §3, §4), for the reads ([`READ`]), the writes, the
//! image upload, the delete and the restore among them ([`WRITE`]), and the
//! history ([`HISTORY`], served by `super::history`); the purge ([`PURGE`])
//! the `admin` role only (ADR 0007 §2, ADR 0011 §6). The admin route table
//! checks that before any handler runs. No picker reads the colleague list,
//! so its trash asks for nothing more than the list does.
//!
//! The record routes read their id as text and answer `404 not_found` for one
//! that cannot name a colleague (the public API's id rule,
//! `crate::domain::v1_params::id`), never axum's plain-text `400`.

use axum::{
    Extension, Json,
    extract::{
        Multipart, RawQuery,
        multipart::MultipartRejection,
        rejection::{JsonRejection, PathRejection},
    },
    http::StatusCode,
};
use loco_rs::{controller::middleware::request_id::LocoRequestId, prelude::*};
use sea_orm::{DatabaseConnection, DatabaseTransaction, sea_query::SelectStatement};

use super::{
    envelope_response, error_response,
    history::deletion_response,
    json_rejection_response,
    media::{
        ImageFailure, MediaUploads, discard_rest, media_uploads, opened, store_image_part,
        version_part,
    },
    refusal_envelope, request_id_of,
    session::AdminSession,
    trash::{StepCaller, StepOutcome, TrashedType},
};
use crate::{
    controllers::{
        error::HandlerResult,
        row_warnings::{ADMIN_IMAGE, RowWarning, RowWarnings, row_warnings},
    },
    domain::{
        activity::Actor,
        authz::{Permission, Requirement},
        colleagues::{ColleagueCategory as StoredCategory, ColleagueInput, LIST},
        input::FieldError,
        list_query,
        media_rules::EntityImageFolder,
        storage_rules, v1_params,
    },
    dtos::admin::{
        colleagues::{
            ColleagueCategory, ColleagueEditRequest, ColleagueRequest, ColleagueResponse,
        },
        error::{ErrorCode, ErrorEnvelope},
        list::{ListResponse, list_query_error_envelope},
        write::{UpdateRequest, field_error_envelope},
    },
    models::{
        colleagues,
        global_trash::trashed_rows,
        media::StoredImage,
        stale_save::{self, BasedOn},
    },
    workers::delete_owned_files::{commit_then_enqueue, owned_files},
};

/// What the colleague reads ask of the account: `edit colleagues`
/// (ADR 0007 §4).
pub const READ: Requirement = Requirement::Permission(Permission::EditColleagues);

/// What the colleague writes ask of the account: `edit colleagues` (ADR 0007
/// §4, "create, update, delete, restore"), the image upload included. It is
/// [`READ`]: no picker reads the colleague list, so its trash filter asks
/// for nothing more than the list does (ADR 0011 §8), as the events' does.
pub const WRITE: Requirement = Requirement::Permission(Permission::EditColleagues);

/// What a colleague's history asks of the account: `edit colleagues`, which
/// the access map offers the colleague list to (ADR 0007 §4, „Előzmények”).
/// Its routes are the generic ones of `super::history`.
pub const HISTORY: Requirement = Requirement::Permission(Permission::EditColleagues);

/// What the permanent delete of a colleague asks of the account: the `admin`
/// role, which no permission stands in for (ADR 0007 §2, ADR 0011 §6).
pub const PURGE: Requirement = Requirement::AdminRole;

/// The colleague id of a record route's path, or `None` when it cannot name a
/// colleague (the public API's id rule, `crate::domain::v1_params::id`).
///
/// - `id`: the path's id, as text, or why axum could not read it.
fn colleague_id(id: std::result::Result<Path<String>, PathRejection>) -> Option<i64> {
    id.ok().and_then(|Path(id)| v1_params::id(&id).ok())
}

/// The table of a colleague's warnings ([`RowWarning::table`]).
const COLLEAGUES: &str = "colleagues";

/// The wire form of a colleague: the allow-listed columns only (ADR 0005),
/// and its version, the stored `updated_at` (ADR 0064).
///
/// - `warnings`: the once-log of the row warnings, which the process shares
///   (`crate::controllers::row_warnings`).
/// - `colleague`: the stored row.
///
/// A stored image value that cannot name a file below the media root is
/// answered as no image: one bad row must not fail the whole list. A
/// warning that names the colleague's id says so the first time that the
/// process answers the row, and never again until it restarts, however
/// often a list or a record shows it (research: DECISIONS R77 (D358)).
///
/// # Errors
///
/// An internal error for a stored category that is none of the five, which
/// the table's CHECK (`colleagues_category_known`) keeps out of the column
/// (`colleagues::UnknownCategory`).
fn colleague_response(
    warnings: &RowWarnings,
    colleague: colleagues::Model,
) -> Result<ColleagueResponse> {
    let category = colleague.stored_category()?;
    let image = colleague.image.and_then(|stored| {
        storage_rules::entity_image_url(EntityImageFolder::ColleagueImages, &stored)
            .inspect_err(|error| {
                if warnings.first(RowWarning {
                    table: COLLEAGUES,
                    id: colleague.id,
                    kind: ADMIN_IMAGE,
                }) {
                    tracing::warn!(
                        colleague_id = colleague.id,
                        %error,
                        "the colleague's stored image names no file; answering no image"
                    );
                }
            })
            .ok()
    });
    Ok(ColleagueResponse {
        id: colleague.id,
        name: colleague.name,
        jobs: colleague.jobs,
        subjects: colleague.subjects,
        roles: colleague.roles,
        awards: colleague.awards,
        image,
        category: ColleagueCategory::from(category),
        version: colleague.updated_at.to_utc(),
        deleted: None,
    })
}

/// `GET /api/admin/colleagues`: one page of the live colleagues, or of those
/// in the trash, and their total.
///
/// - `ctx`: the application context; the handler takes the database and the
///   once-log of the row warnings from it.
/// - `raw`: the query string, still encoded: `page`, `perPage`, `sort`,
///   `order`, the `id` filter, the search `q` and the trash filter `trashed`
///   (`crate::domain::colleagues::LIST`).
///
/// A query that the list contract refuses answers its `422` envelope before
/// the database is asked anything. The trash needs no check of its own: the
/// route asks for [`READ`], which is [`WRITE`] (ADR 0011 §8).
///
/// # Errors
///
/// An internal error (`500`) when the database fails, or for a stored
/// category that the table's CHECK refuses, or for a context without the
/// once-log.
#[debug_handler]
pub async fn list(State(ctx): State<AppContext>, RawQuery(raw): RawQuery) -> HandlerResult {
    let query = match list_query::parse(&LIST, raw.as_deref()) {
        Ok(query) => query,
        Err(error) => return Ok(envelope_response(list_query_error_envelope(&error))),
    };
    let warnings = row_warnings(&ctx)?;
    if query.in_trash() {
        let page = colleagues::Model::list_trashed_page(&ctx.db, &query).await?;
        let data = page
            .rows
            .into_iter()
            .map(|(colleague, deletion)| {
                Ok(ColleagueResponse {
                    deleted: Some(deletion_response(deletion)),
                    ..colleague_response(&warnings, colleague)?
                })
            })
            .collect::<Result<Vec<_>>>()?;
        return Ok(format::json(ListResponse {
            data,
            total: page.total,
        })?);
    }
    let page = colleagues::Model::list_live_page(&ctx.db, &query).await?;
    Ok(format::json(ListResponse {
        data: page
            .rows
            .into_iter()
            .map(|colleague| colleague_response(&warnings, colleague))
            .collect::<Result<Vec<_>>>()?,
        total: page.total,
    })?)
}

/// `GET /api/admin/colleagues/{id}`: one live colleague.
///
/// - `ctx`: the application context; the handler takes the database and the
///   once-log of the row warnings from it.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no live colleague, or that cannot name one (the public
/// API's id rule, `crate::domain::v1_params::id`), answers `404 not_found`,
/// never axum's plain-text `400`.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, or for a stored
/// category that the table's CHECK refuses, or for a context without the
/// once-log.
#[debug_handler]
pub async fn show(
    State(ctx): State<AppContext>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = colleague_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let warnings = row_warnings(&ctx)?;
    match colleagues::Model::find_live_by_id(&ctx.db, id).await {
        Ok(colleague) => Ok(format::json(colleague_response(&warnings, colleague)?)?),
        Err(ModelError::EntityNotFound) => Ok(error_response(ErrorCode::NotFound)),
        Err(error) => Err(error.into()),
    }
}

/// `POST /api/admin/colleagues`: creates a colleague, with its revision 1
/// and its `create` entry, and answers `201 Created` with the saved
/// colleague.
///
/// - `ctx`: the application context; the handler takes the database and
///   the once-log of the row warnings from it.
/// - `session`: the checked admin session; its account is the actor, the
///   colleague's `created_by` and `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record.
/// - `body`: the JSON body, or why axum could not read it.
///
/// The refusals, in order: `422 invalid_body` (or `413 body_too_large`), and
/// a `422` on the first refused field. A refused save writes nothing.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// revision or activity entry, which rolls the whole save back, or for a
/// context without the once-log, which is refused before the save starts.
#[debug_handler]
pub async fn create(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    body: std::result::Result<Json<ColleagueRequest>, JsonRejection>,
) -> HandlerResult {
    let request = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let input = match checked(&request) {
        Ok(input) => input,
        Err(error) => return Ok(envelope_response(field_error_envelope(&error))),
    };
    let warnings = row_warnings(&ctx)?;
    let actor = Actor::User(session.user.id);
    // A failed write drops `txn`, which rolls the row, the revision and the
    // entry back together (ADR 0011 §7).
    let txn = ctx.db.begin().await?;
    let colleague =
        colleagues::Model::create(&txn, actor, &input, request_id_of(request_id)).await?;
    txn.commit().await?;
    Ok(format::render()
        .status(StatusCode::CREATED)
        .json(colleague_response(&warnings, colleague)?)?)
}

/// `PUT /api/admin/colleagues/{id}`: saves the fields and the image of a live
/// colleague, with its next revision and an `update` entry that lists the
/// changed fields, and answers `200` with the saved colleague. With
/// `revert_of` in the body, the revision and the entry are a `revert` (ADR
/// 0011 §4). The image is kept, cleared or brought back from the colleague's
/// history, never a new file ([`upload_image`]). The body states the version
/// of the colleague that the form read (`version`, and `overwrite` to save
/// over a newer one on purpose; ADR 0064).
///
/// - `ctx`: the application context; the handler takes the database and
///   the once-log of the row warnings from it.
/// - `session`: the checked admin session; its account is the actor, the
///   colleague's `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record.
/// - `id`: the path's id, as text, or why axum could not read it.
/// - `body`: the JSON body, or why axum could not read it.
///
/// The refusals, in order: `404 not_found` for an id that cannot name a
/// colleague, `422 invalid_body` (or `413 body_too_large`), a `422` on the
/// first refused field, `404 not_found` for a colleague that is missing or in
/// the trash, `409 record_changed` when the colleague was saved again after
/// the version that the body states, `422 field_unknown_image` for an image
/// that the colleague never had, and `422 invalid_revert_of` for a revision
/// that the colleague does not have. A refused save writes nothing.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// revision or activity entry, which rolls the whole save back, or for a
/// context without the once-log, which is refused before the save starts.
#[debug_handler]
pub async fn update(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
    body: std::result::Result<Json<UpdateRequest<ColleagueEditRequest>>, JsonRejection>,
) -> HandlerResult {
    let Some(id) = colleague_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let UpdateRequest {
        fields: request,
        revert_of,
        based_on,
    } = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let (fields, image) = request.into_parts();
    let input = match checked(&fields) {
        Ok(input) => input,
        Err(error) => return Ok(envelope_response(field_error_envelope(&error))),
    };
    let warnings = row_warnings(&ctx)?;
    let actor = Actor::User(session.user.id);
    let request_id = request_id_of(request_id);
    let txn = ctx.db.begin().await?;
    // The row stays locked from the version check to the commit, so no other
    // save comes in between (ADR 0064). The edit reads and writes only a live
    // row, so a colleague trashed meanwhile is a `404` too.
    let saved = async {
        stale_save::lock_and_check::<colleagues::Entity>(&txn, id, based_on).await?;
        colleagues::Model::find_live_by_id(&txn, id)
            .await?
            .into_active_model()
            .edit(&txn, actor, &input, image.as_deref(), revert_of, request_id)
            .await
    }
    .await;
    match saved {
        Ok(colleague) => {
            txn.commit().await?;
            Ok(format::json(colleague_response(&warnings, colleague)?)?)
        }
        Err(ModelError::EntityNotFound) => {
            txn.rollback().await?;
            Ok(error_response(ErrorCode::NotFound))
        }
        Err(error) => match refusal_envelope(&error) {
            Some(envelope) => {
                txn.rollback().await?;
                Ok(envelope_response(envelope))
            }
            None => Err(error.into()),
        },
    }
}

/// `POST /api/admin/colleagues/{id}/image`: stores the uploaded image, makes
/// it the image of a live colleague, with the colleague's next revision and
/// an `update` entry, and answers `200` with the saved colleague. The file of
/// the image that it replaces stays (ADR 0011 §6).
///
/// - `ctx`: the application context; the handler takes the database, the
///   [`MediaUploads`] and the once-log of the row warnings from it.
/// - `session`: the checked admin session; its account is the actor, the
///   colleague's `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record.
/// - `id`: the path's id, as text, or why axum could not read it.
/// - `multipart`: the request's multipart reader, or why axum refused it. Its
///   parts are `fields`, the version of the colleague that the editor saw (a
///   `VersionRequest`, ADR 0064), and then `file`, the image
///   (`super::media`): a JPEG, PNG, GIF or WebP file within the global upload
///   limit, which is optimised before it is stored (parity COL-03, NEW-14).
///
/// The refusals, in order: `404 not_found` for an id that cannot name a
/// colleague and for a colleague that is missing or in the trash, both before
/// the body is read, then `422 invalid_body` for a request whose first part
/// is not the version, and `409 record_changed` when the colleague was saved
/// again after the version, both before the file is read, and the upload's
/// own (`super::media::upload_error_envelope`). A refused upload changes
/// nothing. A colleague that goes to the trash, or is saved again, while its
/// image arrives is refused so too.
///
/// # Errors
///
/// An internal error (`500`) when the database or the volume fails, or for a
/// context without the once-log, which is refused before the body is read.
#[debug_handler]
pub async fn upload_image(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
    multipart: std::result::Result<Multipart, MultipartRejection>,
) -> HandlerResult {
    let uploads = media_uploads(&ctx)?;
    let warnings = row_warnings(&ctx)?;
    let actor = Actor::User(session.user.id);
    let request_id = request_id_of(request_id);
    let record = uploads.metrics.start();
    let id = colleague_id(id);
    match save_image(&ctx.db, &uploads, actor, request_id, id, multipart).await {
        Ok((colleague, stored)) => {
            record.stored(
                stored.received_bytes,
                stored.stored_bytes,
                Some(stored.optimise_time),
            );
            Ok(format::json(colleague_response(&warnings, colleague)?)?)
        }
        Err(failure) => {
            record.end(failure.outcome());
            failure.response()
        }
    }
}

/// The work of [`upload_image`]: the saved colleague and its stored file.
///
/// - `db`: the pool. No connection is held while the body arrives and the
///   image is optimised, which can take minutes.
/// - `uploads`: the upload handles.
/// - `actor`: who uploads.
/// - `request_id`: Loco's request id, if any.
/// - `id`: the colleague's id, or `None` when the path cannot name one.
/// - `multipart`: as [`upload_image`] got it.
async fn save_image(
    db: &DatabaseConnection,
    uploads: &MediaUploads,
    actor: Actor,
    request_id: Option<String>,
    id: Option<i64>,
    multipart: std::result::Result<Multipart, MultipartRejection>,
) -> std::result::Result<(colleagues::Model, StoredImage), ImageFailure> {
    let id = id.ok_or(ModelError::EntityNotFound)?;
    // Before the body: a missing colleague is refused without reading it.
    let colleague = colleagues::Model::find_live_by_id(db, id).await?;
    let mut multipart = opened(multipart)?;
    let based_on = match unchanged_colleague(&colleague, &mut multipart).await {
        Ok(based_on) => based_on,
        Err(failure) => {
            discard_rest(multipart).await;
            return Err(failure);
        }
    };
    let stored = store_image_part(multipart, EntityImageFolder::ColleagueImages, uploads).await?;
    let value = stored.stored_value.clone();
    // The whole transaction: without a free connection, or when the commit
    // fails, the file stays behind just as it does when the colleague is gone.
    let saved = async {
        let txn = db.begin().await?;
        // Compared again on the locked row: the colleague may have been saved
        // while the file arrived.
        stale_save::lock_and_check::<colleagues::Entity>(&txn, id, based_on).await?;
        let saved = colleagues::Model::find_live_by_id(&txn, id)
            .await?
            .into_active_model()
            .set_image(&txn, actor, value, request_id)
            .await?;
        txn.commit().await?;
        Ok::<_, ModelError>(saved)
    }
    .await
    .map_err(refused_or_failed)
    .inspect_err(|failure| {
        // `%`: the failure's `Display` names what failed, never a value of
        // the row (ADR 0023 §9, "Logs").
        tracing::warn!(
            colleague_id = id,
            path = %stored.path,
            error = %failure,
            "the colleague's new image was stored but not saved; its file may be left as an orphan"
        );
    })?;
    Ok((saved, stored))
}

/// The version that an image upload of a live colleague is based on, read
/// from the request's first part and compared with the colleague's before the
/// file is read, so that a refused upload neither optimises the file nor
/// leaves it behind. The colleague was read without a lock: only the
/// comparison on the locked row, after the file, lets the upload save.
///
/// - `colleague`: the live colleague, as read before the body.
/// - `multipart`: the request's reader, at its start.
///
/// # Errors
///
/// The refusals of [`upload_image`] that come after the colleague's lookup
/// and before the file.
async fn unchanged_colleague(
    colleague: &colleagues::Model,
    multipart: &mut Multipart,
) -> std::result::Result<BasedOn, ImageFailure> {
    let based_on = version_part(multipart).await?;
    stale_save::check_stored(colleague.updated_at, based_on).map_err(refused_or_failed)?;
    Ok(based_on)
}

/// The failure of an image save that the model refused for what the request
/// asked, such as `409 record_changed` ([`refusal_envelope`]), or that failed.
///
/// - `error`: the model's error.
fn refused_or_failed(error: ModelError) -> ImageFailure {
    match refusal_envelope(&error) {
        Some(envelope) => ImageFailure::Refused(envelope),
        None => ImageFailure::Record(error),
    }
}

/// The fields of `request`, checked by the domain's rules.
///
/// - `request`: the body of a create, or the fields of an update.
///
/// # Errors
///
/// The [`FieldError`] of the first refused field, in the form's order
/// ([`ColleagueInput::check`]).
fn checked(request: &ColleagueRequest) -> std::result::Result<ColleagueInput, FieldError> {
    ColleagueInput::check(
        &request.name,
        request.jobs.as_deref(),
        request.subjects.as_deref(),
        request.roles.as_deref(),
        request.category.map(StoredCategory::from),
        request.awards.as_deref(),
    )
}

/// `DELETE /api/admin/colleagues/{id}`: moves a live colleague to the trash,
/// with a `delete` entry that keeps only its id and no revision, and answers
/// `200` with the colleague. The image's file stays (ADR 0011 §3).
///
/// - `ctx`: the application context; the handler takes the database and
///   the once-log of the row warnings from it.
/// - `session`: the checked admin session; its account is the actor, the
///   colleague's `deleted_by`.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no live colleague, or that cannot name one, answers
/// `404 not_found`.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// activity entry, which rolls the delete back, or for a stored category
/// that the table's CHECK refuses, or for a context without the once-log,
/// which is refused before the step starts.
#[debug_handler]
pub async fn delete(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = colleague_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let warnings = row_warnings(&ctx)?;
    let actor = Actor::User(session.user.id);
    match delete_colleague(&ctx.db, actor, request_id_of(request_id), id).await? {
        Ok(colleague) => Ok(format::json(colleague_response(&warnings, colleague)?)?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// `POST /api/admin/colleagues/{id}/restore`: brings a colleague back from
/// the trash, its image included, with a `restore` entry and no revision,
/// and answers `200` with the colleague.
///
/// - `ctx`: the application context; the handler takes the database and
///   the once-log of the row warnings from it.
/// - `session`: the checked admin session; its account is the actor, the
///   colleague's `updated_by`.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no colleague in the trash, a live colleague's included,
/// or that cannot name one, answers `404 not_found`.
///
/// # Errors
///
/// As for [`delete`].
#[debug_handler]
pub async fn restore(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = colleague_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let warnings = row_warnings(&ctx)?;
    let actor = Actor::User(session.user.id);
    match restore_colleague(&ctx.db, actor, request_id_of(request_id), id).await? {
        Ok(colleague) => Ok(format::json(colleague_response(&warnings, colleague)?)?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// `POST /api/admin/colleagues/{id}/purge`, „Végleges törlés”: deletes a
/// colleague in the trash for good, with its revisions, writes a `purge`
/// entry that keeps only its id, enqueues the removal of its images' files
/// once that is committed, and answers `204 No Content` (ADR 0011 §5, §6;
/// parity COL-05).
///
/// - `ctx`: the application context; the handler takes the database, the
///   file-owner registry and the job queue from it.
/// - `session`: the checked admin session, of an account with the `admin`
///   role ([`PURGE`]); its account is the actor.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no colleague in the trash, a live colleague's included,
/// or that cannot name one, answers `404 not_found`: a colleague is always
/// moved to the trash first.
///
/// The `DeleteOwnedFiles` job removes each file of the colleague's images,
/// those that only an old revision named included, that no other row or
/// revision names (ADR 0011 §6). A job that cannot be enqueued, or that
/// fails, leaves the files as orphans and the answer stays `204`: the purge
/// has committed (`commit_then_enqueue`).
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// activity entry, which rolls the purge back.
#[debug_handler]
pub async fn purge(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = colleague_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match purge_colleague(&ctx, actor, request_id_of(request_id), id).await? {
        Ok(()) => Ok(format::render().status(StatusCode::NO_CONTENT).empty()?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// Ends the transaction of a delete or a restore and says what became of
/// the colleague: `txn` is committed when the step went through, and rolled
/// back when it did not.
///
/// - `txn`: the step's transaction.
/// - `done`: the step's outcome.
///
/// A missing colleague, or one in the other state, is the refusal
/// `404 not_found`, which every step of the trash answers for it; no other
/// refusal exists for a colleague.
///
/// # Errors
///
/// The step's own error, other than [`ModelError::EntityNotFound`], or the
/// commit's or the rollback's.
async fn end_step<T>(txn: DatabaseTransaction, done: ModelResult<T>) -> Result<StepOutcome<T>> {
    match done {
        Ok(value) => {
            txn.commit().await?;
            Ok(Ok(value))
        }
        Err(ModelError::EntityNotFound) => {
            txn.rollback().await?;
            Ok(Err(ErrorEnvelope::new(ErrorCode::NotFound)))
        }
        Err(error) => Err(error.into()),
    }
}

/// Moves one colleague to the trash in a transaction of its own, for
/// [`delete`] and for the bulk delete ([`ColleagueTrash`]): the deleted
/// colleague, or the refusal that [`delete`] documents.
///
/// - `db`: the pool.
/// - `actor`: who deletes it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the colleague's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn delete_colleague(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<colleagues::Model>> {
    let txn = db.begin().await?;
    let deleted = match colleagues::Model::find_live_by_id(&txn, id).await {
        Ok(colleague) => {
            colleague
                .into_active_model()
                .move_to_trash(&txn, actor, request_id)
                .await
        }
        Err(error) => Err(error),
    };
    end_step(txn, deleted).await
}

/// Restores one colleague in a transaction of its own, for [`restore`], the
/// bulk restore and the global trash ([`ColleagueTrash`]): the restored
/// colleague, or the refusal that [`restore`] documents.
///
/// - `db`: the pool.
/// - `actor`: who restores it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the colleague's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn restore_colleague(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<colleagues::Model>> {
    let txn = db.begin().await?;
    let restored = match colleagues::Model::find_trashed_by_id(&txn, id).await {
        Ok(colleague) => {
            colleague
                .into_active_model()
                .restore(&txn, actor, request_id)
                .await
        }
        Err(error) => Err(error),
    };
    end_step(txn, restored).await
}

/// Deletes one colleague for good in a transaction of its own and enqueues
/// the removal of its images' files after the commit, for [`purge`] and for
/// the global trash ([`ColleagueTrash`]), or says why not, as [`purge`]
/// documents.
///
/// - `ctx`: the application context, whose file-owner registry the purge
///   reads and whose queue takes the job.
/// - `actor`: who deletes it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the colleague's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails, or when the context has no
/// owned-files handles (`owned_files`).
async fn purge_colleague(
    ctx: &AppContext,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<()>> {
    let owners = owned_files(ctx)?.owners;
    // The purge marks this transaction as a permanent delete, so it is the
    // outermost one (`activity_log::with_permanent_delete_flag`).
    let txn = ctx.db.begin().await?;
    let purged = match colleagues::Model::find_trashed_by_id(&txn, id).await {
        Ok(colleague) => {
            colleague
                .into_active_model()
                .purge(&txn, actor, owners, request_id)
                .await
        }
        Err(error) => Err(error),
    };
    match purged {
        // The files go only once the purge is committed: a job that ran
        // before the commit could remove a file that a rollback brings back
        // into use (recipe 2 step 7 of the project skill).
        Ok((_, files)) => {
            commit_then_enqueue(ctx, txn, &files).await?;
            Ok(Ok(()))
        }
        Err(error) => end_step(txn, Err(error)).await,
    }
}

/// The colleagues as a type with a trash (`super::trash::REGISTRY`).
#[derive(Debug, Clone, Copy, Default)]
pub struct ColleagueTrash;

#[async_trait::async_trait]
impl TrashedType for ColleagueTrash {
    fn resource(&self) -> &'static str {
        "colleagues"
    }

    fn restore_requires(&self) -> Requirement {
        WRITE
    }

    fn rows(&self) -> ModelResult<SelectStatement> {
        trashed_rows::<colleagues::Entity>(self.resource())
    }

    async fn move_to_trash(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        let deleted = delete_colleague(&caller.ctx.db, caller.actor(), request_id, id).await?;
        Ok(deleted.map(|_| ()))
    }

    async fn restore(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        let restored = restore_colleague(&caller.ctx.db, caller.actor(), request_id, id).await?;
        Ok(restored.map(|_| ()))
    }

    async fn purge(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        purge_colleague(caller.ctx, caller.actor(), request_id, id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_of_the_trash_asks_for_what_its_steps_ask() {
        // ADR 0011 §8: the trash of a resource needs its write permission.
        // The list route asks for `READ` and checks nothing more in the
        // trash, which holds only while the two are one requirement: a
        // picker that widened `READ` would need the labels' `403` first.
        assert_eq!(READ, WRITE);
        assert_eq!(ColleagueTrash.restore_requires(), WRITE);
        assert_eq!(ColleagueTrash.resource(), "colleagues");
    }
}
