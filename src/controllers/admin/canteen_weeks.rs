//! The canteen's week view, „Heti étlap”, of the admin API (ADR 0018 §4.2,
//! §4.4; parity NEW-11): one ISO week of canteen days,
//! `GET /api/admin/canteen-weeks/{isoYear}/{isoWeek}`, and the week that the
//! page opens on, `GET /api/admin/canteen-weeks/defaults`. The save of a
//! whole week, `PUT` on the week's path (§4.4), comes with its own slice;
//! until then a day is created and edited with the single-day form
//! (`super::canteen_days`), which the page links.
//!
//! **A week** answers its Monday to Friday, each with its live day or none,
//! and the Saturday and Sunday days that exist, which the page shows
//! read-only (§4.2), with the weeks before and after it for the picker's
//! buttons. Every day goes out as `GET /api/admin/canteen-days/{id}` sends
//! it, with its dishes by course, their ids in slot order and its version,
//! the `updated_at` that a save of the day states (ADR 0064): the week save
//! will take the version of each day that the page loaded (§4.4). The days
//! are read in one statement (`models::canteen_days::Model::live_rows_between`)
//! by their Budapest calendar day, as the one-live-day index reads it (ADR
//! 0010 point 10), and placed on the week by
//! [`CanteenWeek::place`](crate::domain::canteen::week::CanteenWeek::place);
//! a day in the trash is left out, as from every read of live days, so the
//! week shows it as no day, and a live day that took its date since in its
//! place. This module neither formats nor converts a date: the days come
//! from the ISO week arithmetic of `crate::domain::canteen::week` (§4.7) and
//! go out as `CalendarDate`s (ADR 0010, ADR 0005 §3).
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
//! (recipe 12), which a path has none of, and the week save will check its
//! path first in the same way, as an edit reads its id before its body.
//!
//! **The opening week** is the ISO week after the one that holds today, by
//! the app clock in Europe/Budapest (ADR 0018 §4.2, ADR 0010 point 7), as
//! the post form's date comes from `GET /api/admin/posts/defaults`: an
//! editor's PC may have a wrong clock or another zone.
//!
//! Who may call them: an account with `edit canteens` („Menza
//! szerkesztése”, [`READ`]; ADR 0007 §4, ADR 0018 §4.8: the permission
//! covers the dishes, the days and the week editor). The admin route table
//! checks that before any handler runs. The ra-core resource is
//! `canteen_weeks`, a screen of its own rather than a table, whose routes
//! are under the hyphenated `/canteen-weeks` (recipe 10 step 6). Neither
//! route writes anything.

use axum::extract::rejection::PathRejection;
use chrono::Datelike;
use loco_rs::prelude::*;

use super::{canteen_days::canteen_day_response, error_response};
use crate::{
    app::clock,
    controllers::error::HandlerResult,
    domain::{
        authz::{Permission, Requirement},
        budapest,
        canteen::week::{CanteenWeek, WeekError},
    },
    dtos::{
        admin::{
            canteen_weeks::{
                CanteenWeekDefaultsResponse, CanteenWeekResponse, CanteenWeekdayResponse,
            },
            error::ErrorCode,
        },
        shared::CalendarDate,
    },
    models::canteen_days,
};

/// What the week view's reads ask of the account: `edit canteens` (ADR 0007
/// §4, ADR 0018 §4.8).
pub const READ: Requirement = Requirement::Permission(Permission::EditCanteens);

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
/// An internal error (`500`) when the database fails, for a day that
/// `canteen_day_response` cannot send (a stored date that is no Budapest
/// midnight, a dish of no known course), and for a day that the read
/// returned outside the week or twice: each a defect in the stored data or
/// in the query, reported and never guessed at.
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
    Ok(format::json(CanteenWeekResponse {
        iso_year: week.iso_year(),
        iso_week: week.iso_week(),
        weekdays,
        weekend: placed.weekend,
        previous: week.previous().map(Into::into),
        next: week.next().map(Into::into),
    })?)
}
