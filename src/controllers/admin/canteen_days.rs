//! The canteen's days, „menzanapok”, of the admin API (parity CAN-01, CAN-02;
//! ADR 0018 §4.5, §4.6): the list, `GET /api/admin/canteen-days`, one day,
//! `GET /api/admin/canteen-days/{id}`, and the two writes of the single-day
//! form, `POST /api/admin/canteen-days` (create) and
//! `PUT /api/admin/canteen-days/{id}` (edit). A day's history, its revisions
//! and activity entries, is served by the generic handlers of
//! `super::history` under `/api/admin/canteen-days/{id}/revisions` and
//! `.../activity` ([`HISTORY`], recipe 14 of the project skill), for the
//! „Előzmények” panel of the edit page (ADR 0011 §8).
//!
//! The reads follow the shared admin list contract (recipe 11 of the project
//! skill), as the events and the dishes do: the query is checked against
//! [`crate::domain::canteen::LIST`], and a refused one is a `422` envelope
//! that names the parameter. By default the days come by date, the latest
//! first (CAN-01), then by id descending (SHR-03), 25 to a page (SHR-02). The
//! list has no search: a day has no text column (recipe 11 step 1). A day in
//! the trash is neither listed nor read.
//!
//! A day goes out with its date as the calendar day `YYYY-MM-DD`, built from
//! the stored midnight by `CalendarDate::from_midnight` (ADR 0010, ADR 0005
//! §3), the day of the week of that date, its dishes by course
//! (`crate::domain::canteen::listed_dishes`, ADR 0018 §4.6), their ids in
//! slot order, which the form's slots show, and its version (ADR 0064); this
//! module neither formats nor converts a date itself. A stored date that is
//! not a Budapest midnight, and a dish whose stored course is none of the
//! three, are defects in the stored data, answered as a server error (recipe
//! 1 step 6).
//!
//! The writes follow the shared write contract (recipe 12), in this order:
//!
//! 1. the body is a [`CanteenDayRequest`], or `422 invalid_body` (parity
//!    SHR-10, `crate::dtos::admin::write`): among others, a body without the
//!    `date` or the `dish_ids` member, a date that is not `YYYY-MM-DD` or an
//!    id that is no whole number is refused here; an edit's body also states
//!    the version that the form read and may have `revert_of`, the revision
//!    that the form was loaded from ([`UpdateRequest`], ADR 0064, ADR 0011
//!    §4);
//! 2. the fields pass [`CanteenDayInput::check`], or the first refusal is a
//!    `422` ([`canteen_day_input_envelope`]): `field_required` or
//!    `field_invalid_day` on `date`, then `canteen.dish_count` on `dish_ids`
//!    for a save without 2 or 3 dishes in at most three slots (CAN-02, ADR
//!    0018 §4.1), then `canteen.dish_repeated` on the later of two slots
//!    that hold one dish;
//! 3. the model writes the row, its dishes, its revision and its activity
//!    entry, labelled with the day, in one transaction (ADR 0011 §5, §7),
//!    with the signed-in account as the actor: a dish of the save that is
//!    missing or in the trash, one that the day had already included, is
//!    `422 field_unavailable_record` on its slot, `dish_ids.<slot>` (ADR
//!    0018 §4.4, §4.5: a live day holds 2 or 3 live dishes); a date that
//!    another live day has is `409 canteen.date_taken` on `date` (the index
//!    `canteen_days_live_date`);
//!    an edit of a day that is missing or in the trash is `404 not_found`, one
//!    based on a version that changed meanwhile `409 record_changed`, and a
//!    `revert_of` that names no revision of the day `422 invalid_revert_of`;
//! 4. the answer is the saved day, as the record route sends it: `201` for a
//!    create, `200` for an edit.
//!
//! Who may call them: an account with `edit canteens`
//! („Menza szerkesztése”), every route ([`READ`], [`WRITE`], [`HISTORY`];
//! ADR 0007 §4, ADR 0018 §4.8: the permission covers the dishes, the days
//! and the week editor). The admin route table checks that before any
//! handler runs, so a refused account's body is never read. The ra-core
//! resource is the table's name, `canteen_days`, while the routes keep the
//! hyphen (recipe 10 step 6). The week editor and the trash come with their
//! own slices.
//!
//! The record routes read their id as text and answer `404 not_found` for
//! one that cannot name a day (the public API's id rule,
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
use chrono::Datelike;
use loco_rs::{controller::middleware::request_id::LocoRequestId, prelude::*};
use sea_orm::DatabaseTransaction;

use super::{
    envelope_response, error_response, json_rejection_response, refusal_envelope, request_id_of,
    session::AdminSession,
};
use crate::{
    controllers::error::HandlerResult,
    domain::{
        activity::Actor,
        authz::{Permission, Requirement},
        canteen::{CanteenDayInput, LIST},
        list_query, v1_params,
    },
    dtos::{
        admin::{
            canteen_days::{
                CanteenDayRequest, CanteenDayResponse, canteen_day_input_envelope,
                date_taken_envelope,
            },
            error::{ErrorCode, ErrorEnvelope},
            list::{ListResponse, list_query_error_envelope},
            write::UpdateRequest,
        },
        shared::CalendarDate,
    },
    models::{
        canteen_days::{self, CanteenDayRow},
        stale_save,
    },
};

/// What the canteen day reads ask of the account: `edit canteens` (ADR 0007
/// §4).
pub const READ: Requirement = Requirement::Permission(Permission::EditCanteens);

/// What the canteen day writes ask of the account: `edit canteens` (ADR 0007
/// §4, ADR 0018 §4.8).
pub const WRITE: Requirement = Requirement::Permission(Permission::EditCanteens);

/// What a canteen day's history asks of the account: `edit canteens`, the
/// requirement of the list that the access map offers (ADR 0007 §4,
/// „Előzmények”). Its routes are the generic ones of `super::history`.
pub const HISTORY: Requirement = Requirement::Permission(Permission::EditCanteens);

/// The wire form of a canteen day: its id, its calendar day with the day of
/// the week, its dishes by course and in slot order, and its version.
///
/// - `day`: the stored row with its dishes.
///
/// # Errors
///
/// An internal error that names the day's id, for a stored date that is not
/// a Budapest midnight or whose year is outside 0001 to 9999 (which no write
/// path stores), and for a dish whose stored course is none of the three: a
/// defect in the stored data, reported and never guessed at.
fn canteen_day_response(day: &CanteenDayRow) -> Result<CanteenDayResponse> {
    let id = day.id;
    let date = CalendarDate::from_midnight(day.date.to_utc()).map_err(|error| {
        Error::string(&format!(
            "canteen day {id}: the stored date has no calendar day to send: {error}"
        ))
    })?;
    let dishes = day.listed_dishes().map_err(|error| {
        Error::string(&format!(
            "canteen day {id}: its dishes cannot be listed: {error}"
        ))
    })?;
    Ok(CanteenDayResponse {
        id,
        date,
        weekday: date.date().weekday().into(),
        dishes: dishes.into_iter().map(Into::into).collect(),
        dish_ids: day.dish_ids.clone(),
        version: day.updated_at.to_utc(),
    })
}

/// The id of the day that a record route names, or `None` when the path
/// cannot name one (the public API's id rule).
///
/// - `id`: the path's id, as text, or why axum could not read it.
fn canteen_day_id(id: std::result::Result<Path<String>, PathRejection>) -> Option<i64> {
    id.ok().and_then(|Path(id)| v1_params::id(&id).ok())
}

/// The checked fields of a canteen day save, or the `422` answer of the
/// first refusal (recipe 12's second refusal).
///
/// - `request`: the body, read as sent.
///
/// The refusal is boxed: an answer is too large to return by value in a
/// `Result` (clippy's `result_large_err`).
fn checked_input(
    request: &CanteenDayRequest,
) -> std::result::Result<CanteenDayInput, Box<Response>> {
    CanteenDayInput::check(request.date.map(CalendarDate::date), &request.dish_ids)
        .map_err(|error| Box::new(envelope_response(canteen_day_input_envelope(&error))))
}

/// The answer to a save that the model refused for what the request asked,
/// or `None` for any other error: `409 canteen.date_taken` for a date that
/// another live day has, and the shared refusals of the write contract
/// ([`refusal_envelope`]): a dish that is missing or in the trash at its
/// slot, a version that changed meanwhile and an unknown `revert_of`.
///
/// - `error`: the error of the model's write method.
fn save_refusal(error: &ModelError) -> Option<ErrorEnvelope> {
    match error {
        ModelError::EntityAlreadyExists => Some(date_taken_envelope()),
        error => refusal_envelope(error),
    }
}

/// Commits a save and answers the day as stored, read in the save's
/// transaction with its dishes; or rolls the save back and answers its
/// refusal.
///
/// - `txn`: the save's transaction.
/// - `saved`: what the model's write returned.
/// - `status`: the status of a stored save, `201` or `200`.
///
/// # Errors
///
/// An internal error (`500`) for an error that is no refusal, and when the
/// database fails; the dropped `txn` rolls the save back then.
async fn answer(
    txn: DatabaseTransaction,
    saved: ModelResult<canteen_days::Model>,
    status: StatusCode,
) -> HandlerResult {
    match saved {
        Ok(day) => {
            let row = canteen_days::Model::find_live_row_by_id(&txn, day.id).await?;
            let response = canteen_day_response(&row)?;
            txn.commit().await?;
            Ok(format::render().status(status).json(response)?)
        }
        Err(ModelError::EntityNotFound) => {
            txn.rollback().await?;
            Ok(error_response(ErrorCode::NotFound))
        }
        Err(error) => match save_refusal(&error) {
            Some(refusal) => {
                // The index's refusal aborted `txn`; nothing was written.
                txn.rollback().await?;
                Ok(envelope_response(refusal))
            }
            None => Err(error.into()),
        },
    }
}

/// `GET /api/admin/canteen-days`: one page of the live canteen days, with
/// their dishes, and their total.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `raw`: the query string, still encoded: `page`, `perPage`, `sort`,
///   `order` and the `id` filter (`crate::domain::canteen::LIST`).
///
/// A query that the list contract refuses answers its `422` envelope before
/// the database is asked anything.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, or for a day that
/// [`canteen_day_response`] cannot send.
#[debug_handler]
pub async fn list(State(ctx): State<AppContext>, RawQuery(raw): RawQuery) -> HandlerResult {
    let query = match list_query::parse(&LIST, raw.as_deref()) {
        Ok(query) => query,
        Err(error) => return Ok(envelope_response(list_query_error_envelope(&error))),
    };
    let page = canteen_days::Model::list_live_page(&ctx.db, &query).await?;
    let data = page
        .rows
        .iter()
        .map(canteen_day_response)
        .collect::<Result<Vec<_>>>()?;
    Ok(format::json(ListResponse {
        data,
        total: page.total,
    })?)
}

/// `GET /api/admin/canteen-days/{id}`: one live canteen day, with its
/// dishes.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no live day, or that cannot name one (the public API's
/// id rule, `crate::domain::v1_params::id`), answers `404 not_found`, never
/// axum's plain-text `400`.
///
/// # Errors
///
/// As for [`list`].
#[debug_handler]
pub async fn show(
    State(ctx): State<AppContext>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = canteen_day_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    match canteen_days::Model::find_live_row_by_id(&ctx.db, id).await {
        Ok(day) => Ok(format::json(canteen_day_response(&day)?)?),
        Err(ModelError::EntityNotFound) => Ok(error_response(ErrorCode::NotFound)),
        Err(error) => Err(error.into()),
    }
}

/// `POST /api/admin/canteen-days`: creates a canteen day with its dishes,
/// its revision 1 and its `create` entry, and answers `201 Created` with the
/// saved day.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session; its account is the actor, the
///   day's `created_by` and `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record (a content entry holds no client address, ADR 0011 §5).
/// - `body`: the JSON body, or why axum could not read it.
///
/// The refusals, in the module documentation's order: `422 invalid_body`
/// (or `413 body_too_large`), a `422` on the first refused field, `422
/// field_unavailable_record` on the slot of a dish that is missing or in the
/// trash, and `409 canteen.date_taken`. A refused save writes nothing.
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
    body: std::result::Result<Json<CanteenDayRequest>, JsonRejection>,
) -> HandlerResult {
    // The write contract's first two refusals, before any query: a body
    // that is not the DTO, then the first field that cannot be stored.
    let request = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let input = match checked_input(&request) {
        Ok(input) => input,
        Err(refusal) => return Ok(*refusal),
    };
    let actor = Actor::User(session.user.id);
    // A failed write drops `txn`, which rolls the row, the links, the
    // revision and the entry back together (ADR 0011 §7).
    let txn = ctx.db.begin().await?;
    let saved = canteen_days::Model::create(&txn, actor, &input, request_id_of(request_id)).await;
    answer(txn, saved, StatusCode::CREATED).await
}

/// `PUT /api/admin/canteen-days/{id}`: saves the date and the dishes of a
/// live canteen day, with its next revision and an `update` entry that lists
/// the changed fields, and answers `200` with the saved day. With
/// `revert_of` in the body, the revision and the entry are a `revert` (ADR
/// 0011 §4). The body states the version of the day that the form read
/// (`version`, and `overwrite` to save over a newer one on purpose; ADR
/// 0064).
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session; its account is the actor, the
///   day's `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record.
/// - `id`: the path's id, as text, or why axum could not read it.
/// - `body`: the JSON body, or why axum could not read it.
///
/// The refusals, in order: `404 not_found` for an id that cannot name a
/// day, `422 invalid_body` (or `413 body_too_large`), a `422` on the first
/// refused field, `404 not_found` for a day that is missing or in the trash,
/// `409 record_changed` when the day was saved again after the version that
/// the body states, `422 field_unavailable_record` on the slot of a dish
/// of the save that is missing or in the trash, `409
/// canteen.date_taken`, and `422 invalid_revert_of` for a revision that the
/// day does not have. A refused save writes nothing.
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
    body: std::result::Result<Json<UpdateRequest<CanteenDayRequest>>, JsonRejection>,
) -> HandlerResult {
    let Some(id) = canteen_day_id(id) else {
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
    let input = match checked_input(&request) {
        Ok(input) => input,
        Err(refusal) => return Ok(*refusal),
    };
    let actor = Actor::User(session.user.id);
    let txn = ctx.db.begin().await?;
    // The row stays locked from the version check to the commit, so no other
    // save comes in between (ADR 0064). The edit's `UPDATE` matches only a
    // live row, so a day trashed between the read and the write is a `404`
    // too.
    let saved = async {
        stale_save::lock_and_check::<canteen_days::Entity>(&txn, id, based_on).await?;
        canteen_days::Model::find_live_by_id(&txn, id)
            .await?
            .into_active_model()
            .edit(&txn, actor, &input, revert_of, request_id_of(request_id))
            .await
    }
    .await;
    answer(txn, saved, StatusCode::OK).await
}
