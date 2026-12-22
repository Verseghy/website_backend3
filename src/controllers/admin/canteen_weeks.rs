//! The canteen's week view, „Heti étlap”, of the admin API (ADR 0018 §4.2,
//! §4.4; parity NEW-11, CAN-02): one ISO week of canteen days,
//! `GET /api/admin/canteen-weeks/{isoYear}/{isoWeek}`, the week that the
//! page opens on, `GET /api/admin/canteen-weeks/defaults`, and the save of a
//! whole week, `PUT` on the week's path (§4.4). The Saturday and Sunday days
//! are created and edited with the single-day form (`super::canteen_days`),
//! which the page links.
//!
//! **A week** answers its Monday to Friday, each with its live day or none,
//! and the Saturday and Sunday days that exist, which the page shows
//! read-only (§4.2), with the weeks before and after it for the picker's
//! buttons. Every day goes out as `GET /api/admin/canteen-days/{id}` sends
//! it, with its dishes by course, their ids in slot order and its version,
//! the `updated_at` that a save of the day states (ADR 0064): the week save
//! takes the version of each day that the page loaded (§4.4). The days are
//! read in one statement (`models::canteen_days::Model::live_rows_between`)
//! by their Budapest calendar day, as the one-live-day index reads it (ADR
//! 0010 point 10), and placed on the week by
//! [`CanteenWeek::place`](crate::domain::canteen::week::CanteenWeek::place);
//! a day in the trash is left out, as from every read of live days, so the
//! week shows it as no day, and a live day that took its date since in its
//! place. This module neither formats nor converts a date: the days come
//! from the ISO week arithmetic of `crate::domain::canteen::week` (§4.7) and
//! go out as `CalendarDate`s (ADR 0010, ADR 0005 §3).
//!
//! **The week save** ([`update`]) takes one row per weekday that the grid
//! holds: its date, the day that the page loaded on it with that day's
//! version, and the dishes of its three slots
//! (`crate::dtos::admin::canteen_weeks::CanteenWeekRequest`). Its checks run
//! in the write contract's order, the path first: the body, then the rows
//! (`crate::domain::canteen::week_save::CheckedWeek::check`: dates on the
//! week's Monday to Friday, each once, 2 or 3 dishes on each row that holds
//! any, each once, but for a loaded day's row with a single dish), then the
//! account's right to each day that the save writes, then the database's
//! checks and the writes in one transaction
//! (`models::canteen_days::week_save`): every loaded day still live, on its
//! date and at its version, or the whole save is `409 record_changed` (ADR
//! 0064 §6), a loaded day's row with a single dish only when that is the
//! day's stored dish, and every dish of a row that the save writes live. A
//! row that keeps its loaded day's stored dishes writes nothing and is held
//! to no rule of the dishes (research: DECISIONS R73 (D343)), so an
//! imported day with one dish, or one whose dish went to the trash, does
//! not stop a save of the other weekdays. An emptied row moves its day to
//! the trash through the canteen days' trash step, while the empty row of a
//! day that is stored without a dish, as one imported day is, was loaded
//! empty and leaves its day alone (R78 (D359)). A changed or new row writes
//! its day with the single-day form's own writes, each with its revision,
//! and every written day gets its activity entry, all with the request's
//! id. The answer is the saved week, as `GET` sends it, read in the save's
//! transaction.
//!
//! **The week's path** is checked before the database is asked anything
//! ([`CanteenWeek::parse`](crate::domain::canteen::week::CanteenWeek::parse)):
//! ASCII digits for both segments, an ISO year from 1 to 9999 and a week
//! that the year has, as the public API reads `{isoYear}` and `{isoWeek}`
//! (public-api.md §2.5), and no day after 31 December 2099, the last
//! calendar day that backend3 stores (ADR 0041 §2): 2027-W53, which does not
//! exist, and 2099-W53, whose Friday is 2100-01-01, are refused alike. Every
//! refusal is `404 not_found`, never axum's plain-text `400`: the week is the
//! address of what the route reads, as a record's id is, and recipe 11
//! step 4 of the project skill answers a path that cannot name a record
//! `404 not_found`. A `422` names a field of the request's body or query
//! (recipe 12), which a path has none of; the week save checks its path
//! first in the same way, as an edit reads its id before its body.
//!
//! **The opening week** is the ISO week after the one that holds today, by
//! the app clock in Europe/Budapest (ADR 0018 §4.2, ADR 0010 point 7), as
//! the post form's date comes from `GET /api/admin/posts/defaults`: an
//! editor's PC may have a wrong clock or another zone.
//!
//! Who may call them: an account with `edit canteens` („Menza
//! szerkesztése”, [`READ`] and [`WRITE`]; ADR 0007 §4, ADR 0018 §4.8: the
//! permission covers the dishes, the days and the week editor). The admin
//! route table checks that before any handler runs, and the week save also
//! checks each day that it writes against the `canteen_days` row of the
//! access table (ADR 0007 §4: "the week editor writes several days in one
//! request; each day is checked"), which asks for the same permission today.
//! The ra-core resource is `canteen_weeks`, a screen of its own rather than
//! a table, whose routes are under the hyphenated `/canteen-weeks` (recipe
//! 10 step 6). Only the week save writes.

use axum::{
    Extension, Json,
    extract::rejection::{JsonRejection, PathRejection},
};
use chrono::Datelike;
use loco_rs::{controller::middleware::request_id::LocoRequestId, prelude::*};

use super::{
    canteen_days::canteen_day_response, envelope_response, error_response, json_rejection_response,
    request_id_of, session::AdminSession,
};
use crate::{
    app::clock,
    controllers::error::HandlerResult,
    domain::{
        activity::Actor,
        authz::{Permission, RESOURCE_ACCESS, Requirement, allows},
        budapest,
        canteen::{
            week::{CanteenWeek, WeekError},
            week_save::CheckedWeek,
        },
    },
    dtos::{
        admin::{
            canteen_weeks::{
                CanteenWeekDefaultsResponse, CanteenWeekRequest, CanteenWeekResponse,
                CanteenWeekdayResponse, unavailable_dish_envelope, week_changed_envelope,
                week_save_envelope,
            },
            error::ErrorCode,
        },
        shared::CalendarDate,
    },
    models::canteen_days::{self, CanteenDayRow, week_save::WeekRefusal},
};

/// What the week view's reads ask of the account: `edit canteens` (ADR 0007
/// §4, ADR 0018 §4.8).
pub const READ: Requirement = Requirement::Permission(Permission::EditCanteens);

/// What the week save asks of the account: `edit canteens` (ADR 0007 §4,
/// ADR 0018 §4.8), the `edit` of the `canteen_weeks` row. Each day that it
/// writes is also checked against the `canteen_days` row ([`update`]).
pub const WRITE: Requirement = Requirement::Permission(Permission::EditCanteens);

/// The access table's row of the canteen days, against which the week save
/// checks each day that it writes.
const DAYS_RESOURCE: &str = "canteen_days";

/// The week that a week route names.
///
/// - `path`: the path's ISO year and week, as text, or why axum could not
///   read them (a segment that is not UTF-8 once decoded).
///
/// # Errors
///
/// [`WeekError::NotDigits`] for a path that axum could not read, and the
/// errors of [`CanteenWeek::parse`] otherwise.
fn week_of_path(
    path: std::result::Result<Path<(String, String)>, PathRejection>,
) -> std::result::Result<CanteenWeek, WeekError> {
    let Path((iso_year, iso_week)) = path.map_err(|_| WeekError::NotDigits)?;
    CanteenWeek::parse(&iso_year, &iso_week)
}

/// A calendar day of a week of the view for the wire.
///
/// - `date`: a day of the week.
///
/// # Errors
///
/// An internal error for a day outside the years 0001 to 9999, which no week
/// of the view has (`CanteenWeek` holds every day to 2099).
fn calendar_date(date: chrono::NaiveDate) -> Result<CalendarDate> {
    CalendarDate::new(date).map_err(Error::wrap)
}

/// `GET /api/admin/canteen-weeks/defaults`: the week that the week view
/// opens on, the ISO week after the one that holds today in Europe/Budapest
/// by the app clock (ADR 0018 §4.2).
///
/// - `ctx`: the application context; the handler takes the app clock from
///   it.
///
/// It writes nothing. The path is no week of [`show`], which has two
/// segments.
///
/// # Errors
///
/// An internal error (`500`) when the app clock is missing or gives an
/// instant without a Budapest day of the years 0001 to 9999.
#[debug_handler]
pub async fn defaults(State(ctx): State<AppContext>) -> HandlerResult {
    let today = budapest::today(clock(&ctx)?.now()).map_err(Error::wrap)?;
    Ok(format::json(CanteenWeekDefaultsResponse {
        week: CanteenWeek::opening(today).into(),
    })?)
}

/// The answer of a week: its rows placed on its Monday to Friday and its
/// weekend, with the weeks before and after it.
///
/// - `week`: the week.
/// - `rows`: its live days, as `canteen_days::Model::live_rows_between`
///   read them.
///
/// # Errors
///
/// An internal error for a day that `canteen_day_response` cannot send (a
/// stored date that is no Budapest midnight, a dish of no known course),
/// and for a day outside the week or twice: each a defect in the stored
/// data or in the query, reported and never guessed at.
fn week_response(week: CanteenWeek, rows: &[CanteenDayRow]) -> Result<CanteenWeekResponse> {
    let days = rows
        .iter()
        .map(|row| canteen_day_response(row).map(|day| (day.date.date(), day)))
        .collect::<Result<Vec<_>>>()?;
    let placed = week
        .place(days)
        .map_err(|error| Error::string(&format!("canteen week {week}: {error}")))?;
    let weekdays = week
        .weekdays()
        .into_iter()
        .zip(placed.weekdays)
        .map(|(date, day)| {
            Ok(CanteenWeekdayResponse {
                date: calendar_date(date)?,
                weekday: date.weekday().into(),
                day,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(CanteenWeekResponse {
        iso_year: week.iso_year(),
        iso_week: week.iso_week(),
        weekdays,
        weekend: placed.weekend,
        previous: week.previous().map(Into::into),
        next: week.next().map(Into::into),
    })
}

/// `GET /api/admin/canteen-weeks/{isoYear}/{isoWeek}`: one ISO week of the
/// canteen's live days, Monday to Friday each with its day or none, the
/// weekend's days that exist, and the weeks before and after it.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `path`: the path's ISO year and week, as text, or why axum could not
///   read them.
///
/// A path that names no week of the view (the module documentation lists
/// the rules) answers `404 not_found` before the database is asked anything.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, and the errors of
/// [`week_response`].
#[debug_handler]
pub async fn show(
    State(ctx): State<AppContext>,
    path: std::result::Result<Path<(String, String)>, PathRejection>,
) -> HandlerResult {
    let Ok(week) = week_of_path(path) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let rows =
        canteen_days::Model::live_rows_between(&ctx.db, week.monday(), week.sunday()).await?;
    Ok(format::json(week_response(week, &rows)?)?)
}

/// `PUT /api/admin/canteen-weeks/{isoYear}/{isoWeek}`: saves the week's
/// Monday to Friday rows in one transaction (ADR 0018 §4.4) and answers
/// `200` with the saved week, as [`show`] sends it.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `session`: the checked admin session; its account is the actor of
///   every write, and its grants are checked against each day.
/// - `request_id`: Loco's request id, which every revision and entry of the
///   save records.
/// - `path`: the path's ISO year and week, as text, or why axum could not
///   read them.
/// - `body`: the rows, or why axum could not read them.
///
/// The refusals, in order, each of which leaves the database as it was:
///
/// 1. a path that names no week of the view: `404 not_found`;
/// 2. a body that is not the request DTO: `422 invalid_body`, or `413
///    body_too_large`;
/// 3. the first row that breaks a rule of its date or its dishes, by its
///    path in the request (`days.2.dish_ids.1`): `422
///    canteen.date_outside_week`, `canteen.date_repeated`,
///    `canteen.dish_count` or `canteen.dish_repeated`, but for a loaded
///    day's row with a single dish, which step 6 decides on;
/// 4. a day that the account may not write by the `canteen_days` row of the
///    access table (`create`, `edit` or `delete`): `403 forbidden`. A row
///    with a loaded day that holds dishes asks for `edit` whether or not
///    they change (research: DECISIONS R73 (D343)), and an empty one for
///    `delete` whether or not its day stores a dish. The route asks for the
///    same permission today, so an account that the route lets in passes,
///    and a test of the access table holds the two together;
/// 5. a week that changed since it was loaded, a loaded day saved, moved
///    to the trash or deleted meanwhile: `409 record_changed`, without a
///    field (ADR 0064 §6), which the admin answers by reading the week
///    again;
/// 6. the first loaded day's row, in the request's order, whose single dish
///    is not the one dish that the day stores: `422 canteen.dish_count` at
///    `days.<row>.dish_ids`. A row that keeps its stored dishes, in the
///    same order, is held to no rule of the dishes (research: DECISIONS
///    R73 (D343));
/// 7. a dish of a row that the save writes that is not live: `422
///    field_unavailable_record` at its slot;
/// 8. a day that another editor entered meanwhile on a row that was empty
///    at load: the same `409 record_changed`. Only the create of that row
///    meets it (the one-live-day index), after every check above, and its
///    refusal rolls back the writes before it, so nothing is written.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, a refused activity
/// entry included, which rolls the whole save back, and the errors of
/// [`week_response`].
#[debug_handler]
pub async fn update(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    path: std::result::Result<Path<(String, String)>, PathRejection>,
    body: std::result::Result<Json<CanteenWeekRequest>, JsonRejection>,
) -> HandlerResult {
    let Ok(week) = week_of_path(path) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let request = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let checked = match CheckedWeek::check(week, &request.rows()) {
        Ok(checked) => checked,
        Err(error) => return Ok(envelope_response(week_save_envelope(&error))),
    };
    // ADR 0007 §4: each day of the save is checked, as its own route would
    // check it.
    let refused = checked
        .day_actions()
        .into_iter()
        .any(|action| !allows(RESOURCE_ACCESS, DAYS_RESOURCE, action, &session.grants));
    if refused {
        return Ok(error_response(ErrorCode::Forbidden));
    }
    let actor = Actor::User(session.user.id);
    match canteen_days::Model::save_week(&ctx.db, actor, &checked, request_id_of(request_id))
        .await?
    {
        Ok(rows) => Ok(format::json(week_response(week, &rows)?)?),
        Err(WeekRefusal::Changed(changed)) => Ok(envelope_response(week_changed_envelope(changed))),
        Err(WeekRefusal::Row(error)) => Ok(envelope_response(week_save_envelope(&error))),
        Err(WeekRefusal::UnavailableDish(dish)) => {
            Ok(envelope_response(unavailable_dish_envelope(dish)))
        }
    }
}
