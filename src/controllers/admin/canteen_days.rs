//! The canteen's days, „menzanapok”, of the admin API (parity CAN-01; ADR
//! 0018 §4.6): the list, `GET /api/admin/canteen-days`, and one day,
//! `GET /api/admin/canteen-days/{id}`.
//!
//! Both follow the shared admin list contract (recipe 11 of the project
//! skill), as the events and the dishes do: the query is checked against
//! [`crate::domain::canteen::LIST`], and a refused one is a `422` envelope
//! that names the parameter. By default the days come by date, the latest
//! first (CAN-01), then by id descending (SHR-03), 25 to a page (SHR-02). The
//! list has no search: a day has no text column (recipe 11 step 1). A day in
//! the trash is neither listed nor read.
//!
//! A day goes out with its date as the calendar day `YYYY-MM-DD`, built from
//! the stored midnight by `CalendarDate::from_midnight` (ADR 0010, ADR 0005
//! §3), the day of the week of that date, and its dishes by course
//! (`crate::domain::canteen::listed_dishes`, ADR 0018 §4.6); this module
//! neither formats nor converts a date itself. A stored date that is not a
//! Budapest midnight, and a dish whose stored course is none of the three,
//! are defects in the stored data, answered as a server error (recipe 1
//! step 6).
//!
//! Who may call them ([`READ`]): an account with `edit canteens`, which
//! covers the dishes and the canteen days (ADR 0007 §4, ADR 0018 §4.8). The
//! admin route table checks that before any handler runs. The ra-core
//! resource is the table's name, `canteen_days`, while the routes keep the
//! hyphen (recipe 10 step 6). The single-day form, the week editor, the trash
//! and the history come with their own slices.
//!
//! The record route reads its id as text and answers `404 not_found` for one
//! that cannot name a day (the public API's id rule,
//! `crate::domain::v1_params::id`), never axum's plain-text `400`.

use axum::extract::{RawQuery, rejection::PathRejection};
use chrono::Datelike;
use loco_rs::prelude::*;

use super::{envelope_response, error_response};
use crate::{
    controllers::error::HandlerResult,
    domain::{
        authz::{Permission, Requirement},
        canteen::LIST,
        list_query, v1_params,
    },
    dtos::{
        admin::{
            canteen_days::CanteenDayResponse,
            error::ErrorCode,
            list::{ListResponse, list_query_error_envelope},
        },
        shared::CalendarDate,
    },
    models::canteen_days::{self, CanteenDayRow},
};

/// What the canteen day reads ask of the account: `edit canteens` (ADR 0007
/// §4).
pub const READ: Requirement = Requirement::Permission(Permission::EditCanteens);

/// The wire form of a canteen day: its id, its calendar day with the day of
/// the week, and its dishes by course.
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
    })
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
    let Some(id) = id.ok().and_then(|Path(id)| v1_params::id(&id).ok()) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    match canteen_days::Model::find_live_row_by_id(&ctx.db, id).await {
        Ok(day) => Ok(format::json(canteen_day_response(&day)?)?),
        Err(ModelError::EntityNotFound) => Ok(error_response(ErrorCode::NotFound)),
        Err(error) => Err(error.into()),
    }
}
