//! The colleagues, „munkatársak”, of the admin API (parity COL-01 to COL-04,
//! COL-06): the list, `GET /api/admin/colleagues`, one colleague,
//! `GET /api/admin/colleagues/{id}`, and the writes, `POST
//! /api/admin/colleagues` (create), `PUT /api/admin/colleagues/{id}` (edit)
//! and `POST /api/admin/colleagues/{id}/image` (a new image).
//!
//! Both reads follow the shared admin list contract (recipe 11 of the project
//! skill), as the labels and the authors do: the query is checked against
//! [`crate::domain::colleagues::LIST`], and a refused one is a `422`
//! envelope that names the parameter. By default the colleagues come by
//! name in the Hungarian alphabet with a leading `Dr. ` left out, the public
//! page's order (ADR 0020 §4), then by id descending (SHR-03), 25 to a page
//! (SHR-02), and `q` searches their names and jobs (COL-01, SHR-04). A
//! colleague in the trash is neither listed nor read.
//!
//! A colleague's image goes out as the root-relative address that the admin
//! loads it from, `/storage/colleagues_images/<file name>` (ADR 0015 §3),
//! and the category as its name (ADR 0005). A stored image value that names
//! no file below the media root goes out as no image, with a warning on each
//! answer that shows it, as an author's does. The form then sends no image,
//! so the next save clears the column, and the warning stops; the value stays
//! in the colleague's revisions.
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
//! (ADR 0011 §6). Only the permanent delete of the colleague, which comes
//! with the colleagues' trash, will remove those files (parity SHR-15); until
//! then they stay on the volume.
//!
//! Who may call them: an account with `edit colleagues`, the secretary's
//! permission (ADR 0007 §3, §4), for the reads ([`READ`]), the writes, the
//! image upload among them ([`WRITE`]), and the history ([`HISTORY`], served
//! by `super::history`). The admin route table checks that before any handler
//! runs. The trash comes with its own slice.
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

use super::{
    envelope_response, error_response, json_rejection_response,
    media::{
        ImageFailure, MediaUploads, discard_rest, media_uploads, opened, store_image_part,
        version_part,
    },
    refusal_envelope, request_id_of,
    session::AdminSession,
};
use crate::{
    controllers::error::HandlerResult,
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
        error::ErrorCode,
        list::{ListResponse, list_query_error_envelope},
        write::{UpdateRequest, field_error_envelope},
    },
    models::{
        colleagues,
        media::StoredImage,
        stale_save::{self, BasedOn},
    },
};

/// What the colleague reads ask of the account: `edit colleagues`
/// (ADR 0007 §4).
pub const READ: Requirement = Requirement::Permission(Permission::EditColleagues);

/// What the colleague writes, the image upload among them, ask of the
/// account: `edit colleagues` (ADR 0007 §4).
pub const WRITE: Requirement = Requirement::Permission(Permission::EditColleagues);

/// What a colleague's history asks of the account: `edit colleagues`, which
/// the access map offers the colleague list to (ADR 0007 §4, „Előzmények”).
/// Its routes are the generic ones of `super::history`.
pub const HISTORY: Requirement = Requirement::Permission(Permission::EditColleagues);

/// The colleague id of a record route's path, or `None` when it cannot name a
/// colleague (the public API's id rule, `crate::domain::v1_params::id`).
///
/// - `id`: the path's id, as text, or why axum could not read it.
fn colleague_id(id: std::result::Result<Path<String>, PathRejection>) -> Option<i64> {
    id.ok().and_then(|Path(id)| v1_params::id(&id).ok())
}

/// The wire form of a colleague: the allow-listed columns only (ADR 0005),
/// and its version, the stored `updated_at` (ADR 0064).
///
/// - `colleague`: the stored row.
///
/// A stored image value that cannot name a file below the media root is
/// answered as no image, with a warning that names the colleague's id: one
/// bad row must not fail the whole list.
///
/// # Errors
///
/// An internal error for a stored category that is none of the five, which
/// the table's CHECK (`colleagues_category_known`) keeps out of the column
/// (`colleagues::UnknownCategory`).
fn colleague_response(colleague: colleagues::Model) -> Result<ColleagueResponse> {
    let category = colleague.stored_category()?;
    let image = colleague.image.and_then(|stored| {
        storage_rules::entity_image_url(EntityImageFolder::ColleagueImages, &stored)
            .inspect_err(|error| {
                tracing::warn!(
                    colleague_id = colleague.id,
                    %error,
                    "the colleague's stored image names no file; answering no image"
                );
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
    })
}

/// `GET /api/admin/colleagues`: one page of the live colleagues and their
/// total.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `raw`: the query string, still encoded: `page`, `perPage`, `sort`,
///   `order`, the `id` filter and the search `q`
///   (`crate::domain::colleagues::LIST`).
///
/// A query that the list contract refuses answers its `422` envelope before
/// the database is asked anything.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, or for a stored
/// category that the table's CHECK refuses.
#[debug_handler]
pub async fn list(State(ctx): State<AppContext>, RawQuery(raw): RawQuery) -> HandlerResult {
    let query = match list_query::parse(&LIST, raw.as_deref()) {
        Ok(query) => query,
        Err(error) => return Ok(envelope_response(list_query_error_envelope(&error))),
    };
    let page = colleagues::Model::list_live_page(&ctx.db, &query).await?;
    Ok(format::json(ListResponse {
        data: page
            .rows
            .into_iter()
            .map(colleague_response)
            .collect::<Result<Vec<_>>>()?,
        total: page.total,
    })?)
}

/// `GET /api/admin/colleagues/{id}`: one live colleague.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no live colleague, or that cannot name one (the public
/// API's id rule, `crate::domain::v1_params::id`), answers `404 not_found`,
/// never axum's plain-text `400`.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, or for a stored
/// category that the table's CHECK refuses.
#[debug_handler]
pub async fn show(
    State(ctx): State<AppContext>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = colleague_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    match colleagues::Model::find_live_by_id(&ctx.db, id).await {
        Ok(colleague) => Ok(format::json(colleague_response(colleague)?)?),
        Err(ModelError::EntityNotFound) => Ok(error_response(ErrorCode::NotFound)),
        Err(error) => Err(error.into()),
    }
}

/// `POST /api/admin/colleagues`: creates a colleague, with its revision 1
/// and its `create` entry, and answers `201 Created` with the saved
/// colleague.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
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
/// revision or activity entry, which rolls the whole save back.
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
    let actor = Actor::User(session.user.id);
    // A failed write drops `txn`, which rolls the row, the revision and the
    // entry back together (ADR 0011 §7).
    let txn = ctx.db.begin().await?;
    let colleague =
        colleagues::Model::create(&txn, actor, &input, request_id_of(request_id)).await?;
    txn.commit().await?;
    Ok(format::render()
        .status(StatusCode::CREATED)
        .json(colleague_response(colleague)?)?)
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
/// - `ctx`: the application context; the handler takes the database from
///   it.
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
/// revision or activity entry, which rolls the whole save back.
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
            Ok(format::json(colleague_response(colleague)?)?)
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
/// - `ctx`: the application context; the handler takes the database and the
///   [`MediaUploads`] from it.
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
/// An internal error (`500`) when the database or the volume fails.
#[debug_handler]
pub async fn upload_image(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
    multipart: std::result::Result<Multipart, MultipartRejection>,
) -> HandlerResult {
    let uploads = media_uploads(&ctx)?;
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
            Ok(format::json(colleague_response(colleague)?)?)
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
