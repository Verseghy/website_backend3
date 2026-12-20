//! The canteen's dishes, „ételek”, in the admin API (parity DSH-01 to
//! DSH-04; ADR 0018 §4): the list, `GET /api/admin/dishes`, one dish,
//! `GET /api/admin/dishes/{id}`, the two writes of a dish,
//! `POST /api/admin/dishes` (create) and `PUT /api/admin/dishes/{id}`
//! (edit), and the trash. A dish's history, its revisions and activity
//! entries, is served by the generic handlers of `super::history` under
//! `/api/admin/dishes/{id}/revisions` and `.../activity` ([`HISTORY`], recipe
//! 14 of the project skill), for the „Előzmények” panel of the edit page
//! (ADR 0011 §8).
//!
//! The reads follow the shared admin list contract (recipe 11 of the project
//! skill): the query is checked against [`crate::domain::dishes::LIST`], and
//! a refused one is a `422` envelope that names the parameter. By default the
//! dishes come by name in the Hungarian alphabet, then by id descending
//! (DSH-01, ADR 0020 §4); `q` searches the names. A dish in the trash is
//! neither listed nor read, but for `trashed=true`, the list of the trash.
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
//! A name that another dish has, in any course, is saved like any other by
//! these two writes: names are not unique (DSH-03). ADR 0018 §4.3's refusal
//! of a name and course that a dish has already, after case and accent
//! folding, belongs to the dish picker's inline create alone (below).
//!
//! **The dish picker** of a canteen day's slots (ADR 0018 §4.3; parity
//! CAN-03, DSH-03) has two routes of its own: `GET /api/admin/dishes/picker`
//! ([`picker`]), the type-ahead, which takes the term `q` and the slot's
//! `course` and answers at most 20 live dishes grouped by course, each with
//! its usage count, and `POST /api/admin/dishes/picker`
//! ([`create_in_picker`]), „Új étel: <név>”, which creates a dish in the
//! slot's course like the „Ételek” create, unless a live dish of the course
//! has its name after case and accent folding: `409 dish.name_taken`, with
//! that dish's id, which the picker offers instead. A route of its own, not
//! a flag of `POST /api/admin/dishes`: the two creates answer differently,
//! and the route table states what each one asks and serves. axum's router
//! matches the fixed `picker` before the `{id}` of a dish's record.
//!
//! **The trash** follows the shared convention (recipe 13) as the pages'
//! does (`super::pages`, also for the bulk routes and the global trash,
//! [`DishTrash`]), with the dish's own refusals (parity DSH-04; ADR 0011 §3,
//! §6, ADR 0018 §4.1): a delete is `409 dish.has_live_days` while a live
//! canteen day uses the dish, and a purge `409 dish.has_days` while any day
//! does, one in the trash included; both give the number of the days and
//! name the latest ones by their dates (`crate::models::dishes` says which
//! lock makes the check hold against a day save). None of the trash routes
//! reads a body. Each acts on a dish in one state, and answers `404
//! not_found` for a dish in the other one, as for a missing dish:
//!
//! - the delete moves a live dish to the trash and answers `200` with it;
//! - the restore brings a trashed dish back and answers `200` with it;
//!   nothing refuses it, as names are not unique (DSH-03);
//! - the purge, „Végleges törlés”, deletes a trashed dish and its
//!   revisions and answers `204`: there is no dish left to send.
//!
//! Who may call them: an account with `edit canteens`
//! („Menza szerkesztése”), every route but the purge ([`READ`], [`WRITE`],
//! [`HISTORY`]; ADR 0007 §4: the permission covers the dishes and the
//! canteen days, delete and restore included, ADR 0018 §4.8); the purge
//! ([`PURGE`]) the `admin` role only (ADR 0007 §2, ADR 0011 §6). The admin
//! route table checks that before any handler runs, so a refused account's
//! body is never read. The dish picker of the canteen day form's slots is
//! behind `edit canteens` too, its inline create included, so no route of
//! dishes widens the permission, and the list's trash asks for nothing more
//! than the list does.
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
use sea_orm::{DatabaseConnection, DatabaseTransaction, sea_query::SelectStatement};

use super::{
    envelope_response, error_response,
    history::deletion_response,
    json_rejection_response, refusal_envelope, request_id_of,
    session::AdminSession,
    trash::{StepCaller, StepOutcome, TrashedType},
};
use crate::{
    controllers::error::HandlerResult,
    domain::{
        activity::Actor,
        authz::{Permission, Requirement},
        dish_picker::PickerQuery,
        dishes::{DishInput, LIST},
        list_query, v1_params,
    },
    dtos::admin::{
        dishes::{
            DishCourse, DishPickerResponse, DishRequest, DishResponse, has_days_envelope,
            name_taken_envelope, picker_query_error_envelope,
        },
        error::{ErrorCode, ErrorEnvelope},
        list::{ListResponse, list_query_error_envelope},
        write::{UpdateRequest, field_error_envelope},
    },
    models::{
        dishes::{self, days_in_the_way, name_taken},
        global_trash::trashed_rows,
        stale_save,
    },
};

/// What the dish reads ask of the account: `edit canteens` (ADR 0007 §4).
pub const READ: Requirement = Requirement::Permission(Permission::EditCanteens);

/// What the dish writes ask of the account: `edit canteens` (ADR 0007 §4,
/// "create, update, delete, restore"; ADR 0018 §4.8). It is [`READ`]: the
/// dish picker of the canteen day form's slots, which has routes of its own,
/// is behind `edit canteens` too and widens nothing, so the list's trash
/// filter asks for nothing more than the list does (ADR 0011 §8), as the
/// events' does.
pub const WRITE: Requirement = Requirement::Permission(Permission::EditCanteens);

/// What a dish's history asks of the account: `edit canteens`, the
/// requirement of the list that the access map offers (ADR 0007 §4,
/// „Előzmények”). Its routes are the generic ones of `super::history`.
pub const HISTORY: Requirement = Requirement::Permission(Permission::EditCanteens);

/// What the permanent delete of a dish asks of the account: the `admin`
/// role, which no permission stands in for (ADR 0007 §2, ADR 0011 §6).
pub const PURGE: Requirement = Requirement::AdminRole;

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
        deleted: None,
    })
}

/// The id of the dish that a record route names, or `None` when the path
/// cannot name one (the public API's id rule).
///
/// - `id`: the path's id, as text, or why axum could not read it.
fn dish_id(id: std::result::Result<Path<String>, PathRejection>) -> Option<i64> {
    id.ok().and_then(|Path(id)| v1_params::id(&id).ok())
}

/// `GET /api/admin/dishes`: one page of the live dishes, or of those in the
/// trash, and their total.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `raw`: the query string, still encoded: `page`, `perPage`, `sort`,
///   `order`, the `id` filter, the search `q` and the trash filter `trashed`
///   (`crate::domain::dishes::LIST`).
///
/// A query that the list contract refuses answers its `422` envelope before
/// the database is asked anything. The trash needs no check of its own: the
/// route asks for [`READ`], which is [`WRITE`] (ADR 0011 §8).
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
    if query.in_trash() {
        let page = dishes::Model::list_trashed_page(&ctx.db, &query).await?;
        let data = page
            .rows
            .into_iter()
            .map(|(dish, deletion)| {
                Ok(DishResponse {
                    deleted: Some(deletion_response(deletion)),
                    ..response(dish)?
                })
            })
            .collect::<Result<Vec<_>>>()?;
        return Ok(format::json(ListResponse {
            data,
            total: page.total,
        })?);
    }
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

/// `GET /api/admin/dishes/picker`: what the dish picker of a canteen day's
/// slot offers (ADR 0018 §4.3; parity CAN-03, DSH-03): at most 20 live dishes
/// whose name contains the term, grouped by course, the slot's course
/// first, each with its usage count and, where its name is repeated in its
/// course, the last day it was used ([`DishPickerResponse`]).
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `raw`: the query string, still encoded: the term `q`, which may be
///   empty, and the slot's `course` (`soup`, `main_dish` or `dessert`),
///   which is required (`crate::domain::dish_picker::PickerQuery`).
///
/// A query that the picker refuses answers its `422` envelope, which names
/// the parameter, before the database is asked anything
/// ([`picker_query_error_envelope`]).
///
/// # Errors
///
/// An internal error (`500`) when the database fails, and one that names
/// the dish for a stored course that is none of the three or a last day that
/// is no stored calendar day: defects in the stored data, reported and never
/// guessed at.
#[debug_handler]
pub async fn picker(State(ctx): State<AppContext>, RawQuery(raw): RawQuery) -> HandlerResult {
    let query = match PickerQuery::parse(raw.as_deref()) {
        Ok(query) => query,
        Err(error) => return Ok(envelope_response(picker_query_error_envelope(&error))),
    };
    let groups = dishes::Model::picker(&ctx.db, &query).await?;
    let response = DishPickerResponse::from_groups(groups).map_err(|(id, error)| {
        Error::string(&format!(
            "dish {id}: the stored date of its last canteen day has no calendar day to send: \
             {error}"
        ))
    })?;
    Ok(format::json(response)?)
}

/// `POST /api/admin/dishes/picker`: the dish picker's inline create, „Új
/// étel: <név>” (ADR 0018 §4.3): creates a dish with its revision 1 and its
/// `create` entry, as `POST /api/admin/dishes` does, unless a live dish of
/// its course has its name, compared without regard to case and accents,
/// and answers `201 Created` with the saved dish. The picker sends the
/// slot's course.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session; its account is the actor.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record.
/// - `body`: the JSON body, a [`DishRequest`], or why axum could not read it.
///
/// The refusals, in order: `422 invalid_body` (or `413 body_too_large`), a
/// `422` on the first refused field, as for the „Ételek” create, then `409
/// dish.name_taken` on `name`, whose `params` give the `id` and the `name`
/// of the live dish that has the name, the one that the picker lists first
/// ([`name_taken_envelope`]); the picker offers that dish instead. A refused
/// create writes nothing. The check holds against another inline create
/// that runs at the same time (`crate::models::dishes::Model::create_in_picker`
/// says how); the „Ételek” create keeps duplicates (DSH-03) and is no
/// such create.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// revision or activity entry, which rolls the whole create back.
#[debug_handler]
pub async fn create_in_picker(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    body: std::result::Result<Json<DishRequest>, JsonRejection>,
) -> HandlerResult {
    let request = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let input = match DishInput::check(&request.name, request.course.map(Into::into)) {
        Ok(input) => input,
        Err(error) => return Ok(envelope_response(field_error_envelope(&error))),
    };
    let actor = Actor::User(session.user.id);
    let txn = dishes::begin_inline_create(&ctx.db).await?;
    match dishes::Model::create_in_picker(&txn, actor, &input, request_id_of(request_id)).await {
        Ok(dish) => {
            txn.commit().await?;
            Ok(format::render()
                .status(StatusCode::CREATED)
                .json(response(dish)?)?)
        }
        Err(error) => {
            let refusal = name_taken(&error)
                .map(|taken| name_taken_envelope(taken.id, &taken.name))
                .or_else(|| refusal_envelope(&error));
            match refusal {
                Some(refusal) => {
                    txn.rollback().await?;
                    Ok(envelope_response(refusal))
                }
                None => Err(error.into()),
            }
        }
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

/// `DELETE /api/admin/dishes/{id}`: moves a live dish to the trash, with a
/// `delete` entry and no revision, and answers `200` with the dish.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session; its account is the actor, the
///   dish's `deleted_by`.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// The refusals: `404 not_found` for an id that names no live dish, or that
/// cannot name one, and `409 dish.has_live_days` while a live canteen day
/// uses the dish (parity DSH-04); it gives the number of the days and names
/// the latest by their dates. A refused delete writes nothing.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// activity entry, which rolls the delete back.
#[debug_handler]
pub async fn delete(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = dish_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match delete_dish(&ctx.db, actor, request_id_of(request_id), id).await? {
        Ok(dish) => Ok(format::json(response(dish)?)?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// `POST /api/admin/dishes/{id}/restore`: brings a dish back from the trash,
/// with a `restore` entry and no revision, and answers `200` with the dish.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session; its account is the actor, the
///   dish's `updated_by`.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no dish in the trash, a live dish's included, or that
/// cannot name one, answers `404 not_found`. Nothing else refuses it: names
/// are not unique (DSH-03).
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
    let Some(id) = dish_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match restore_dish(&ctx.db, actor, request_id_of(request_id), id).await? {
        Ok(dish) => Ok(format::json(response(dish)?)?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// `POST /api/admin/dishes/{id}/purge`, „Végleges törlés”: deletes a dish in
/// the trash for good, with its revisions, writes a `purge` entry that keeps
/// its name, and answers `204 No Content` (ADR 0011 §6). A dish owns no
/// file, so no job follows.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session, of an account with the `admin`
///   role ([`PURGE`]); its account is the actor.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// The refusals: `404 not_found` for an id that names no dish in the trash,
/// a live dish's included, or that cannot name one, and `409 dish.has_days`
/// while a canteen day, live or in the trash, uses the dish; it gives the
/// number of the days and names the latest by their dates. A refused purge
/// writes nothing.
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
    let Some(id) = dish_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match purge_dish(&ctx.db, actor, request_id_of(request_id), id).await? {
        Ok(()) => Ok(format::render().status(StatusCode::NO_CONTENT).empty()?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// The envelope of a trash step that the model refused: `404 not_found` for
/// a dish on the other side of the trash or missing, and a `409` for
/// canteen days in the way.
///
/// - `error`: the model's error.
/// - `has_days`: the step's code for days in the way:
///   [`ErrorCode::DishHasLiveDays`] for a delete, [`ErrorCode::DishHasDays`]
///   for a purge. A restore meets no days, so its code is never used.
///
/// # Errors
///
/// `error` itself, as an internal error, when it is no refusal.
fn step_refusal(error: ModelError, has_days: ErrorCode) -> Result<ErrorEnvelope> {
    if matches!(error, ModelError::EntityNotFound) {
        return Ok(ErrorEnvelope::new(ErrorCode::NotFound));
    }
    match days_in_the_way(&error) {
        Some(days) => Ok(has_days_envelope(has_days, days)),
        None => Err(error.into()),
    }
}

/// Ends the transaction of one trash step and says what became of the
/// dish: `txn` is committed when the step went through, and rolled back,
/// with the refusal of [`step_refusal`], when it did not.
///
/// - `txn`: the step's transaction.
/// - `done`: the step's outcome.
/// - `has_days`: the step's code for canteen days in the way.
///
/// # Errors
///
/// The step's own error when it is no refusal, or the commit's or the
/// rollback's.
async fn end_step<T>(
    txn: DatabaseTransaction,
    done: ModelResult<T>,
    has_days: ErrorCode,
) -> Result<StepOutcome<T>> {
    match done {
        Ok(value) => {
            txn.commit().await?;
            Ok(Ok(value))
        }
        Err(error) => {
            let refusal = step_refusal(error, has_days)?;
            txn.rollback().await?;
            Ok(Err(refusal))
        }
    }
}

/// Moves one dish to the trash in a transaction of its own, for [`delete`]
/// and for the bulk delete ([`DishTrash`]): the deleted dish, or the refusal
/// that [`delete`] documents.
///
/// - `db`: the pool.
/// - `actor`: who deletes it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the dish's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn delete_dish(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<dishes::Model>> {
    let txn = dishes::begin_trash_step(db).await?;
    let deleted = match dishes::Model::find_live_by_id(&txn, id).await {
        Ok(dish) => {
            dish.into_active_model()
                .move_to_trash(&txn, actor, request_id)
                .await
        }
        Err(error) => Err(error),
    };
    end_step(txn, deleted, ErrorCode::DishHasLiveDays).await
}

/// Restores one dish in a transaction of its own, for [`restore`], the bulk
/// restore and the global trash ([`DishTrash`]): the restored dish, or the
/// refusal that [`restore`] documents.
///
/// - `db`: the pool.
/// - `actor`: who restores it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the dish's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn restore_dish(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<dishes::Model>> {
    let txn = dishes::begin_trash_step(db).await?;
    let restored = match dishes::Model::find_trashed_by_id(&txn, id).await {
        Ok(dish) => {
            dish.into_active_model()
                .restore(&txn, actor, request_id)
                .await
        }
        Err(error) => Err(error),
    };
    // A restore is refused only as `404`, so the code of days in the way is
    // never reached here.
    end_step(txn, restored, ErrorCode::DishHasLiveDays).await
}

/// Deletes one dish for good in a transaction of its own, for [`purge`] and
/// for the global trash ([`DishTrash`]), or says why not, as [`purge`]
/// documents.
///
/// - `db`: the pool.
/// - `actor`: who deletes it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the dish's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn purge_dish(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<()>> {
    // The purge marks this transaction as a permanent delete, so it is the
    // outermost one (`activity_log::with_permanent_delete_flag`).
    let txn = dishes::begin_trash_step(db).await?;
    let purged = match dishes::Model::find_trashed_by_id(&txn, id).await {
        Ok(dish) => {
            dish.into_active_model()
                .purge(&txn, actor, request_id)
                .await
        }
        Err(error) => Err(error),
    };
    end_step(txn, purged.map(|_| ()), ErrorCode::DishHasDays).await
}

/// The dishes as a type with a trash (`super::trash::REGISTRY`).
#[derive(Debug, Clone, Copy, Default)]
pub struct DishTrash;

#[async_trait::async_trait]
impl TrashedType for DishTrash {
    fn resource(&self) -> &'static str {
        "dishes"
    }

    fn restore_requires(&self) -> Requirement {
        WRITE
    }

    fn rows(&self) -> ModelResult<SelectStatement> {
        trashed_rows::<dishes::Entity>(self.resource())
    }

    async fn move_to_trash(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        let deleted = delete_dish(&caller.ctx.db, caller.actor(), request_id, id).await?;
        Ok(deleted.map(|_| ()))
    }

    async fn restore(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        let restored = restore_dish(&caller.ctx.db, caller.actor(), request_id, id).await?;
        Ok(restored.map(|_| ()))
    }

    async fn purge(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        purge_dish(&caller.ctx.db, caller.actor(), request_id, id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_of_the_trash_asks_for_what_its_steps_ask() {
        // ADR 0011 §8: the trash of a resource needs its write permission.
        // The list route asks for `READ` and checks nothing more in the
        // trash, which holds only while the two are one requirement: the
        // dish picker, if it widened `READ`, would need the labels' `403`
        // first.
        assert_eq!(READ, WRITE);
        assert_eq!(DishTrash.restore_requires(), WRITE);
        assert_eq!(PURGE, Requirement::AdminRole);
    }
}
