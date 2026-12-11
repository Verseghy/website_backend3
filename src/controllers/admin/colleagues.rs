//! The colleagues, „munkatársak”, of the admin API (parity COL-01, COL-02,
//! COL-04, COL-06): the list, `GET /api/admin/colleagues`, one colleague,
//! `GET /api/admin/colleagues/{id}`, and the writes, `POST
//! /api/admin/colleagues` (create) and `PUT /api/admin/colleagues/{id}`
//! (edit).
//!
//! Both follow the shared admin list contract (recipe 11 of the project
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
//! and the category as its name (ADR 0005).
//!
//! The create and the edit follow the shared write contract (recipe 12 of the
//! project skill), as the authors' do, in this order: the body is a
//! [`ColleagueRequest`], for an edit beside its `version` and perhaps its
//! `revert_of`, or it is `422 invalid_body`; its fields pass
//! [`ColleagueInput::check`], or the first refused one is a `422` on that
//! field; and the model writes the row, its revision and its activity entry
//! in one transaction (ADR 0011 §7), with the signed-in account as the actor.
//! Every text keeps its inner line breaks, so the awards stay one per line
//! (parity COL-04). A save leaves the image as it is: the upload comes with
//! its own slice.
//!
//! Who may call them: an account with `edit colleagues`, the secretary's
//! permission (ADR 0007 §3, §4), for the reads ([`READ`]), the writes
//! ([`WRITE`]) and the history ([`HISTORY`], served by `super::history`).
//! The admin route table checks that before any handler runs. The image
//! upload and the trash come with their own slices.
//!
//! The record route reads its id as text and answers `404 not_found` for one
//! that cannot name a colleague (the public API's id rule,
//! `crate::domain::v1_params::id`), never axum's plain-text `400`.

use axum::{
    Extension, Json,
    extract::{
        RawQuery,
        rejection::{JsonRejection, PathRejection},
    },
    http::StatusCode,
};
use loco_rs::{controller::middleware::request_id::LocoRequestId, prelude::*};

use super::{
    envelope_response, error_response, json_rejection_response, refusal_envelope, request_id_of,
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
        colleagues::{ColleagueCategory, ColleagueRequest, ColleagueResponse},
        error::ErrorCode,
        list::{ListResponse, list_query_error_envelope},
        write::{UpdateRequest, field_error_envelope},
    },
    models::{colleagues, stale_save},
};

/// What the colleague reads ask of the account: `edit colleagues`
/// (ADR 0007 §4).
pub const READ: Requirement = Requirement::Permission(Permission::EditColleagues);

/// What the colleague writes ask of the account: `edit colleagues`
/// (ADR 0007 §4).
pub const WRITE: Requirement = Requirement::Permission(Permission::EditColleagues);

/// What a colleague's history asks of the account: `edit colleagues`, which
/// the access map offers the colleague list to (ADR 0007 §4, „Előzmények”).
/// Its routes are the generic ones of `super::history`.
pub const HISTORY: Requirement = Requirement::Permission(Permission::EditColleagues);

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
    let Some(id) = id.ok().and_then(|Path(id)| v1_params::id(&id).ok()) else {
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

/// `PUT /api/admin/colleagues/{id}`: saves the fields of a live colleague,
/// with its next revision and an `update` entry that lists the changed
/// fields, and answers `200` with the saved colleague. With `revert_of` in
/// the body, the revision and the entry are a `revert` (ADR 0011 §4). The
/// body states the version of the colleague that the form read (`version`,
/// and `overwrite` to save over a newer one on purpose; ADR 0064). The image
/// stays as it is.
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
/// the version that the body states, and `422 invalid_revert_of` for a
/// revision that the colleague does not have. A refused save writes nothing.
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
    body: std::result::Result<Json<UpdateRequest<ColleagueRequest>>, JsonRejection>,
) -> HandlerResult {
    let Some(id) = id.ok().and_then(|Path(id)| v1_params::id(&id).ok()) else {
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
    let input = match checked(&request) {
        Ok(input) => input,
        Err(error) => return Ok(envelope_response(field_error_envelope(&error))),
    };
    let actor = Actor::User(session.user.id);
    let txn = ctx.db.begin().await?;
    // The row stays locked from the version check to the commit, so no other
    // save comes in between (ADR 0064). The edit reads and writes only a live
    // row, so a colleague trashed meanwhile is a `404` too.
    let saved = async {
        stale_save::lock_and_check::<colleagues::Entity>(&txn, id, based_on).await?;
        colleagues::Model::find_live_by_id(&txn, id)
            .await?
            .into_active_model()
            .edit(&txn, actor, &input, revert_of, request_id_of(request_id))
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
