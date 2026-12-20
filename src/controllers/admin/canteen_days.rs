//! The canteen's days, „menzanapok”, of the admin API (parity CAN-01, CAN-02,
//! CAN-04; ADR 0018 §4.5, §4.6): the list, `GET /api/admin/canteen-days`, one
//! day, `GET /api/admin/canteen-days/{id}`, the two writes of the single-day
//! form, `POST /api/admin/canteen-days` (create) and
//! `PUT /api/admin/canteen-days/{id}` (edit), and the trash. A day's history,
//! its revisions and activity entries, is served by the generic handlers of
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
//! the trash is neither listed nor read, but for `trashed=true`, the list of
//! the trash, in the same order and with the same columns.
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
//! **The trash** follows the shared convention (recipe 13) as the dishes'
//! does (`super::dishes`, also for the bulk routes and the global trash,
//! [`CanteenDayTrash`]; parity CAN-01, CAN-04, NEW-05; ADR 0011 §3, §6, ADR
//! 0018 §4.1). None of the trash routes reads a body. Each acts on a day in
//! one state, and answers `404 not_found` for a day in the other one, as
//! for a missing day:
//!
//! - the delete moves a live day to the trash and answers `200` with it,
//!   with its dishes; nothing refuses it, as no other record depends on a
//!   day, and its date is free for a new day from then on;
//! - the restore brings a trashed day back with its dishes, as it was
//!   deleted, and answers `200` with it, unless another live day has its
//!   date, `409 canteen.restore_date_taken`, which names the date, or one of
//!   its dishes is in the trash, `409 canteen.restore_dish_trashed`, which
//!   names them (`crate::models::canteen_days` says which lock makes the
//!   last hold against a dish's delete); the number of its dishes refuses
//!   no restore, so a legacy day without 2 or 3 comes back too and meets
//!   the rule at its next save (research: DECISIONS R66 (D305));
//! - the purge, „Végleges törlés”, deletes a trashed day, its links to its
//!   dishes and its revisions, and answers `204`: there is no day left to
//!   send. The dishes stay.
//!
//! Who may call them: an account with `edit canteens`
//! („Menza szerkesztése”), every route but the purge ([`READ`], [`WRITE`],
//! [`HISTORY`]; ADR 0007 §4, ADR 0018 §4.8: the permission covers the
//! dishes, the days and the week editor, delete and restore included); the
//! purge ([`PURGE`]) the `admin` role only (ADR 0007 §2, ADR 0011 §6). The
//! admin route table checks that before any handler runs, so a refused
//! account's body is never read. No picker reads the list of the days, so
//! the list's trash asks for nothing more than the list does. The ra-core
//! resource is the table's name, `canteen_days`, while the routes keep the
//! hyphen (recipe 10 step 6). The week editor comes with its own slice.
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
        canteen::{CanteenDayInput, LIST},
        list_query, v1_params,
    },
    dtos::{
        admin::{
            canteen_days::{
                CanteenDayRequest, CanteenDayResponse, canteen_day_input_envelope,
                date_taken_envelope, restore_refusal_envelope,
            },
            error::{ErrorCode, ErrorEnvelope},
            list::{ListResponse, list_query_error_envelope},
            write::UpdateRequest,
        },
        shared::CalendarDate,
    },
    models::{
        canteen_days::{self, CanteenDayRow, restore_refusal},
        global_trash::trashed_rows,
        stale_save,
    },
};

/// What the canteen day reads ask of the account: `edit canteens` (ADR 0007
/// §4).
pub const READ: Requirement = Requirement::Permission(Permission::EditCanteens);

/// What the canteen day writes ask of the account: `edit canteens` (ADR 0007
/// §4, "create, update, delete, restore"; ADR 0018 §4.8). It is [`READ`]: no
/// picker reads the list of the days, so the list's trash filter asks for
/// nothing more than the list does (ADR 0011 §8), as the dishes' does.
pub const WRITE: Requirement = Requirement::Permission(Permission::EditCanteens);

/// What a canteen day's history asks of the account: `edit canteens`, the
/// requirement of the list that the access map offers (ADR 0007 §4,
/// „Előzmények”). Its routes are the generic ones of `super::history`.
pub const HISTORY: Requirement = Requirement::Permission(Permission::EditCanteens);

/// What the permanent delete of a canteen day asks of the account: the
/// `admin` role, which no permission stands in for (ADR 0007 §2, ADR 0011
/// §6).
pub const PURGE: Requirement = Requirement::AdminRole;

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
///
/// The week view (`super::canteen_weeks`) sends each of its days in this
/// form too, so the week save states the version that this answer gives.
pub(super) fn canteen_day_response(day: &CanteenDayRow) -> Result<CanteenDayResponse> {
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
        deleted: None,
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

/// `GET /api/admin/canteen-days`: one page of the live canteen days, or of
/// those in the trash, with their dishes, and their total.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `raw`: the query string, still encoded: `page`, `perPage`, `sort`,
///   `order`, the `id` filter and the trash filter `trashed`
///   (`crate::domain::canteen::LIST`).
///
/// A query that the list contract refuses answers its `422` envelope before
/// the database is asked anything. The trash needs no check of its own: the
/// route asks for [`READ`], which is [`WRITE`] (ADR 0011 §8).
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
    if query.in_trash() {
        let page = canteen_days::Model::list_trashed_page(&ctx.db, &query).await?;
        let data = page
            .rows
            .into_iter()
            .map(|(day, deletion)| {
                Ok(CanteenDayResponse {
                    deleted: Some(deletion_response(deletion)),
                    ..canteen_day_response(&day)?
                })
            })
            .collect::<Result<Vec<_>>>()?;
        return Ok(format::json(ListResponse {
            data,
            total: page.total,
        })?);
    }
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

/// `DELETE /api/admin/canteen-days/{id}`: moves a live canteen day to the
/// trash, with a `delete` entry and no revision, and answers `200` with the
/// day and its dishes. Its date is free for a new day from then on (ADR 0018
/// §4.1).
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session; its account is the actor, the
///   day's `deleted_by`.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no live day, or that cannot name one, answers `404
/// not_found`. Nothing else refuses it: no other record depends on a day.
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
    let Some(id) = canteen_day_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match delete_day(&ctx.db, actor, request_id_of(request_id), id).await? {
        Ok(day) => Ok(format::json(canteen_day_response(&day)?)?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// `POST /api/admin/canteen-days/{id}/restore`: brings a canteen day back
/// from the trash with its dishes, with a `restore` entry and no revision,
/// and answers `200` with the day.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session; its account is the actor, the
///   day's `updated_by`.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// The refusals (ADR 0011 §3, ADR 0018 §4.1): `404 not_found` for an id
/// that names no day in the trash, a live day's included, or that cannot
/// name one; `409 canteen.restore_dish_trashed` while one of its dishes is
/// in the trash, which names them; and `409 canteen.restore_date_taken`
/// while another live day has its date, which names the date. A refused
/// restore writes nothing. A legacy day without 2 or 3 dishes comes back as
/// it was (research: DECISIONS R66 (D305)).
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
    let Some(id) = canteen_day_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match restore_day(&ctx.db, actor, request_id_of(request_id), id).await? {
        Ok(day) => Ok(format::json(canteen_day_response(&day)?)?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// `POST /api/admin/canteen-days/{id}/purge`, „Végleges törlés”: deletes a
/// canteen day in the trash for good, with its links to its dishes and its
/// revisions, writes a `purge` entry that keeps its calendar day, and
/// answers `204 No Content` (ADR 0011 §6). The dishes stay, and a day owns
/// no file, so no job follows.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session, of an account with the `admin`
///   role ([`PURGE`]); its account is the actor.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no day in the trash, a live day's included, or that
/// cannot name one, answers `404 not_found`. Nothing else refuses it.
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
    let Some(id) = canteen_day_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match purge_day(&ctx.db, actor, request_id_of(request_id), id).await? {
        Ok(()) => Ok(format::render().status(StatusCode::NO_CONTENT).empty()?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// The envelope of a trash step that the model refused, or `None` for an
/// error that is no refusal.
///
/// - `error`: the model's error.
///
/// `404 not_found` for a day on the other side of the trash or missing, and
/// for a restore the `409` of [`restore_refusal_envelope`]: the date that
/// another live day has, which the model read under the day's lock, or the
/// day's dishes. A bare `ModelError::EntityAlreadyExists` is no refusal of
/// these steps: the model's restore turns the index's refusal into one that
/// names the date, and a delete and a purge never meet it.
fn step_refusal(error: &ModelError) -> Option<ErrorEnvelope> {
    match error {
        ModelError::EntityNotFound => Some(ErrorEnvelope::new(ErrorCode::NotFound)),
        error => restore_refusal(error).map(restore_refusal_envelope),
    }
}

/// Ends the transaction of one trash step and says what became of the day:
/// `txn` is committed when the step went through, and rolled back, with the
/// refusal of [`step_refusal`], when it did not.
///
/// - `txn`: the step's transaction; the index's refusal aborted it, so only
///   a rollback is left to do then.
/// - `done`: the step's outcome.
///
/// # Errors
///
/// The step's own error when it is no refusal (dropping `txn` rolls it
/// back), or the commit's or the rollback's.
async fn end_step<T>(txn: DatabaseTransaction, done: ModelResult<T>) -> Result<StepOutcome<T>> {
    match done {
        Ok(value) => {
            txn.commit().await?;
            Ok(Ok(value))
        }
        Err(error) => match step_refusal(&error) {
            Some(refusal) => {
                txn.rollback().await?;
                Ok(Err(refusal))
            }
            None => Err(error.into()),
        },
    }
}

/// Moves one canteen day to the trash in a transaction of its own, for
/// [`delete`] and for the bulk delete ([`CanteenDayTrash`]): the deleted day
/// with its dishes, as the list of the trash shows it, read in the delete's
/// transaction, or the refusal that [`delete`] documents.
///
/// - `db`: the pool.
/// - `actor`: who deletes it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the day's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn delete_day(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<CanteenDayRow>> {
    let txn = canteen_days::begin_trash_step(db).await?;
    let deleted = async {
        canteen_days::Model::find_live_by_id(&txn, id)
            .await?
            .into_active_model()
            .move_to_trash(&txn, actor, request_id)
            .await?;
        canteen_days::Model::find_trashed_row_by_id(&txn, id).await
    }
    .await;
    end_step(txn, deleted).await
}

/// Restores one canteen day in a transaction of its own, for [`restore`],
/// the bulk restore and the global trash ([`CanteenDayTrash`]): the restored
/// day with its dishes, read in the restore's transaction, or the refusal
/// that [`restore`] documents.
///
/// - `db`: the pool.
/// - `actor`: who restores it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the day's id, unchecked.
///
/// The date that a refusal names is the model's, read under the day's lock
/// (`canteen_days::ActiveModel::restore`), not the one of the read here,
/// which another restore, edit and delete of the day may all follow before
/// the lock.
///
/// # Errors
///
/// An internal error when the database fails, or for a stored date that is
/// no Budapest midnight.
async fn restore_day(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<CanteenDayRow>> {
    let txn = canteen_days::begin_trash_step(db).await?;
    let restored = async {
        canteen_days::Model::find_trashed_by_id(&txn, id)
            .await?
            .into_active_model()
            .restore(&txn, actor, request_id)
            .await?;
        canteen_days::Model::find_live_row_by_id(&txn, id).await
    }
    .await;
    end_step(txn, restored).await
}

/// Deletes one canteen day for good in a transaction of its own, for
/// [`purge`] and for the global trash ([`CanteenDayTrash`]), or says why
/// not, as [`purge`] documents.
///
/// - `db`: the pool.
/// - `actor`: who deletes it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the day's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn purge_day(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<()>> {
    // The purge marks this transaction as a permanent delete, so it is the
    // outermost one (`activity_log::with_permanent_delete_flag`).
    let txn = canteen_days::begin_trash_step(db).await?;
    let purged = async {
        canteen_days::Model::find_trashed_by_id(&txn, id)
            .await?
            .into_active_model()
            .purge(&txn, actor, request_id)
            .await
    }
    .await;
    end_step(txn, purged.map(|_| ())).await
}

/// The canteen days as a type with a trash (`super::trash::REGISTRY`),
/// listed under their calendar day.
#[derive(Debug, Clone, Copy, Default)]
pub struct CanteenDayTrash;

#[async_trait::async_trait]
impl TrashedType for CanteenDayTrash {
    fn resource(&self) -> &'static str {
        "canteen_days"
    }

    fn restore_requires(&self) -> Requirement {
        WRITE
    }

    fn rows(&self) -> ModelResult<SelectStatement> {
        trashed_rows::<canteen_days::Entity>(self.resource())
    }

    async fn move_to_trash(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        let deleted = delete_day(&caller.ctx.db, caller.actor(), request_id, id).await?;
        Ok(deleted.map(|_| ()))
    }

    async fn restore(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        let restored = restore_day(&caller.ctx.db, caller.actor(), request_id, id).await?;
        Ok(restored.map(|_| ()))
    }

    async fn purge(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        purge_day(&caller.ctx.db, caller.actor(), request_id, id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{canteen::RestoreRefusal, trash::Dependents};

    #[test]
    fn the_list_of_the_trash_asks_for_what_its_steps_ask() {
        // ADR 0011 §8: the trash of a resource needs its write permission.
        // The list route asks for `READ` and checks nothing more in the
        // trash, which holds only while the two are one requirement.
        assert_eq!(READ, WRITE);
        assert_eq!(CanteenDayTrash.restore_requires(), WRITE);
        assert_eq!(PURGE, Requirement::AdminRole);
    }

    #[test]
    fn a_step_is_refused_only_for_what_it_can_meet() {
        assert_eq!(
            step_refusal(&ModelError::EntityNotFound),
            Some(ErrorEnvelope::new(ErrorCode::NotFound))
        );
        // The restore's refusal of a taken date carries the date that the
        // model read under the lock.
        let taken = RestoreRefusal::DateTaken {
            date: chrono::NaiveDate::from_ymd_opt(2027, 1, 4).expect("a day"),
        };
        assert_eq!(
            step_refusal(&ModelError::wrap(taken.clone())),
            Some(restore_refusal_envelope(&taken))
        );
        // A bare refusal of the index, without the date, is none of these
        // steps' refusals: the restore never returns one, and a delete and a
        // purge never meet the index.
        assert_eq!(step_refusal(&ModelError::EntityAlreadyExists), None);
        let trashed = RestoreRefusal::DishesTrashed {
            dishes: Dependents {
                total: 1,
                names: vec!["Gulyásleves".to_owned()],
            },
        };
        assert_eq!(
            step_refusal(&ModelError::wrap(trashed.clone())),
            Some(restore_refusal_envelope(&trashed))
        );
        assert_eq!(
            step_refusal(&ModelError::Message("broken".to_owned())),
            None
        );
    }
}
