//! The canteen's dishes, „ételek”, in the admin API (parity DSH-01, DSH-02,
//! DSH-03; ADR 0018 §4): the list, `GET /api/admin/dishes`, one dish,
//! `GET /api/admin/dishes/{id}`, and the two writes of a dish,
//! `POST /api/admin/dishes` (create) and `PUT /api/admin/dishes/{id}`
//! (edit). A dish's history, its revisions and activity entries, is served by
//! the generic handlers of `super::history` under
//! `/api/admin/dishes/{id}/revisions` and `.../activity` ([`HISTORY`], recipe
//! 14 of the project skill), for the „Előzmények” panel of the edit page
//! (ADR 0011 §8).
//!
//! The reads follow the shared admin list contract (recipe 11 of the project
//! skill): the query is checked against [`crate::domain::dishes::LIST`], and
//! a refused one is a `422` envelope that names the parameter. By default the
//! dishes come by name in the Hungarian alphabet, then by id descending
//! (DSH-01, ADR 0020 §4); `q` searches the names. A dish in the trash is
//! neither listed nor read.
//!
//! The writes follow the shared write contract (recipe 12), in this order:
//!
//! 1. the body is a [`DishRequest`], or `422 invalid_body` (parity SHR-10,
//!    `crate::dtos::admin::write`): among others, a body without the
//!    `course` member, or with a course that is none of `soup`,
//!    `main_dish` and `dessert` and not `null`, is refused here; an edit's
//!    body also states the version that the form read and may have
//!    `revert_of`, the revision that the form was loaded from
//!    ([`UpdateRequest`], ADR 0064, ADR 0011 §4);
//! 2. the fields pass [`DishInput::check`]: the name trimmed (SHR-09) and
//!    within 1 to 64 characters, then a course that is not `null`, or the
//!    first refused field is a `422` on that field ([`field_error_envelope`]:
//!    `field_required` on `course` for a `null` course, which the admin's
//!    form never sends, since it starts a new dish as a soup);
//! 3. the model writes the row, its revision and its activity entry, labelled
//!    with the name, in one transaction (ADR 0011 §5, §7), with the
//!    signed-in account as the actor; an edit of a dish that is missing or in
//!    the trash is `404 not_found`, one based on a version that changed
//!    meanwhile `409 record_changed`, and a `revert_of` that names no
//!    revision of the dish `422 invalid_revert_of`;
//! 4. the answer is the saved dish, as the record route sends it: `201` for
//!    a create, `200` for an edit.
//!
//! A name that another dish has, in any course, is saved like any other:
//! names are not unique (DSH-03). ADR 0018 §4.3's refusal of a name and
//! course that a dish has already, after case and accent folding, belongs to
//! the dish picker's inline create, a later slice, not to these routes
//! (`crate::domain::dishes` says more).
//!
//! Who may call them: an account with `edit canteens`
//! („Menza szerkesztése”), every route ([`READ`], [`WRITE`], [`HISTORY`];
//! ADR 0007 §4: the permission covers the dishes and the canteen days). The
//! admin route table checks that before any handler runs, so a refused
//! account's body is never read.
//!
//! The record routes read their id as text and answer `404 not_found` for
//! one that cannot name a dish (the public API's id rule,
//! `crate::domain::v1_params::id`), never axum's plain-text `400`; an edit
//! reads its id before its body.

use axum::{
    Extension, Json,
    extract::{
        RawQuery,
        rejection::{JsonRejection, PathRejection},
    },
    http::StatusCode,
};
use chrono::Utc;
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
        dishes::{DishInput, LIST},
        list_query, v1_params,
    },
    dtos::admin::{
        dishes::{DishCourse, DishRequest, DishResponse},
        error::ErrorCode,
        list::{ListResponse, list_query_error_envelope},
        write::{UpdateRequest, field_error_envelope},
    },
    models::{dishes, stale_save},
};

/// What the dish reads ask of the account: `edit canteens` (ADR 0007 §4).
pub const READ: Requirement = Requirement::Permission(Permission::EditCanteens);

/// What the dish writes ask of the account: `edit canteens` (ADR 0007 §4).
pub const WRITE: Requirement = Requirement::Permission(Permission::EditCanteens);

/// What a dish's history asks of the account: `edit canteens`, the
/// requirement of the list that the access map offers (ADR 0007 §4,
/// „Előzmények”). Its routes are the generic ones of `super::history`.
pub const HISTORY: Requirement = Requirement::Permission(Permission::EditCanteens);

/// The wire form of a dish: the allow-listed columns only (ADR 0005).
///
/// - `dish`: the stored row.
///
/// # Errors
///
/// An internal error for a stored course that is none of the three, which
/// the table's CHECK (`dishes_course_known`) keeps out of the column
/// (`dishes::UnknownCourse`).
fn response(dish: dishes::Model) -> Result<DishResponse> {
    let course = dish.course()?;
    Ok(DishResponse {
        id: dish.id,
        name: dish.name,
        course: DishCourse::from(course),
        version: dish.updated_at.with_timezone(&Utc),
    })
}

/// The id of the dish that a record route names, or `None` when the path
/// cannot name one (the public API's id rule).
///
/// - `id`: the path's id, as text, or why axum could not read it.
fn dish_id(id: std::result::Result<Path<String>, PathRejection>) -> Option<i64> {
    id.ok().and_then(|Path(id)| v1_params::id(&id).ok())
}

/// `GET /api/admin/dishes`: one page of the live dishes and their total.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `raw`: the query string, still encoded: `page`, `perPage`, `sort`,
///   `order`, the `id` filter and the search `q`
///   (`crate::domain::dishes::LIST`).
///
/// A query that the list contract refuses answers its `422` envelope before
/// the database is asked anything.
///
/// # Errors
///
/// An internal error (`500`) when the database fails.
#[debug_handler]
pub async fn list(State(ctx): State<AppContext>, RawQuery(raw): RawQuery) -> HandlerResult {
    let query = match list_query::parse(&LIST, raw.as_deref()) {
        Ok(query) => query,
        Err(error) => return Ok(envelope_response(list_query_error_envelope(&error))),
    };
    let page = dishes::Model::list_live_page(&ctx.db, &query).await?;
    Ok(format::json(ListResponse {
        data: page
            .rows
            .into_iter()
            .map(response)
            .collect::<Result<Vec<_>>>()?,
        total: page.total,
    })?)
}

/// `GET /api/admin/dishes/{id}`: one live dish.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no live dish, or that cannot name one, answers
/// `404 not_found`.
///
/// # Errors
///
/// An internal error (`500`) when the database fails.
#[debug_handler]
pub async fn show(
    State(ctx): State<AppContext>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = dish_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    match dishes::Model::find_live_by_id(&ctx.db, id).await {
        Ok(dish) => Ok(format::json(response(dish)?)?),
        Err(ModelError::EntityNotFound) => Ok(error_response(ErrorCode::NotFound)),
        Err(error) => Err(error.into()),
    }
}

/// `POST /api/admin/dishes`: creates a dish with its revision 1 and its
/// `create` entry, and answers `201 Created` with the saved dish.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session; its account is the actor, the
///   dish's `created_by` and `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record (a content entry holds no client address, ADR 0011 §5).
/// - `body`: the JSON body, or why axum could not read it.
///
/// The refusals, in the module documentation's order: `422 invalid_body`
/// (or `413 body_too_large`), then a `422` on the first refused field. A
/// refused save writes nothing.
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
    body: std::result::Result<Json<DishRequest>, JsonRejection>,
) -> HandlerResult {
    // The write contract's first two refusals, before any query: a body
    // that is not the DTO, then the first field that cannot be stored.
    let request = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let input = match DishInput::check(&request.name, request.course.map(Into::into)) {
        Ok(input) => input,
        Err(error) => return Ok(envelope_response(field_error_envelope(&error))),
    };
    let actor = Actor::User(session.user.id);
    // A failed write drops `txn`, which rolls the row, the revision and the
    // entry back together (ADR 0011 §7).
    let txn = ctx.db.begin().await?;
    match dishes::Model::create(&txn, actor, &input, request_id_of(request_id)).await {
        Ok(dish) => {
            txn.commit().await?;
            Ok(format::render()
                .status(StatusCode::CREATED)
                .json(response(dish)?)?)
        }
        Err(error) => match refusal_envelope(&error) {
            Some(refusal) => {
                txn.rollback().await?;
                Ok(envelope_response(refusal))
            }
            None => Err(error.into()),
        },
    }
}

/// `PUT /api/admin/dishes/{id}`: saves the name and the course of a live
/// dish, with its next revision and an `update` entry that lists the changed
/// fields, and answers `200` with the saved dish. With `revert_of` in the
/// body, the revision and the entry are a `revert` (ADR 0011 §4). The body
/// states the version of the dish that the form read (`version`, and
/// `overwrite` to save over a newer one on purpose; ADR 0064).
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session; its account is the actor, the
///   dish's `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record.
/// - `id`: the path's id, as text, or why axum could not read it.
/// - `body`: the JSON body, or why axum could not read it.
///
/// The refusals, in order: `404 not_found` for an id that cannot name a
/// dish, `422 invalid_body` (or `413 body_too_large`), a `422` on the first
/// refused field,
/// `404 not_found` for a dish that is missing or in the trash, `409
/// record_changed` when the dish was saved again after the version that the
/// body states, and `422 invalid_revert_of` for a revision that the dish
/// does not have. A refused save writes nothing.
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
    body: std::result::Result<Json<UpdateRequest<DishRequest>>, JsonRejection>,
) -> HandlerResult {
    let Some(id) = dish_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    // The write contract's first two refusals, before any query: a body
    // that is not the DTO, then the first field that cannot be stored.
    let UpdateRequest {
        fields: request,
        revert_of,
        based_on,
    } = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let input = match DishInput::check(&request.name, request.course.map(Into::into)) {
        Ok(input) => input,
        Err(error) => return Ok(envelope_response(field_error_envelope(&error))),
    };
    let actor = Actor::User(session.user.id);
    let txn = ctx.db.begin().await?;
    // The row stays locked from the version check to the commit, so no other
    // save comes in between (ADR 0064). The edit's `UPDATE` matches only a
    // live row, so a dish trashed between the read and the write is a `404`
    // too.
    let saved = async {
        stale_save::lock_and_check::<dishes::Entity>(&txn, id, based_on).await?;
        dishes::Model::find_live_by_id(&txn, id)
            .await?
            .into_active_model()
            .edit(&txn, actor, &input, revert_of, request_id_of(request_id))
            .await
    }
    .await;
    match saved {
        Ok(dish) => {
            txn.commit().await?;
            Ok(format::json(response(dish)?)?)
        }
        Err(ModelError::EntityNotFound) => {
            txn.rollback().await?;
            Ok(error_response(ErrorCode::NotFound))
        }
        Err(error) => match refusal_envelope(&error) {
            Some(refusal) => {
                txn.rollback().await?;
                Ok(envelope_response(refusal))
            }
            None => Err(error.into()),
        },
    }
}
