//! The school calendar's events, „események”, of the admin API (parity
//! EVT-01, EVT-03): the list, `GET /api/admin/events`, and one event,
//! `GET /api/admin/events/{id}`.
//!
//! Both follow the shared admin list contract (recipe 11 of the project
//! skill), as the labels and the authors do: the query is checked against
//! [`crate::domain::events::LIST`], and a refused one is a `422` envelope that
//! names the parameter. By default the events come by start, the latest
//! first (EVT-01), then by id descending (SHR-03), 25 to a page (SHR-02),
//! and `q` searches their titles and descriptions (EVT-01, SHR-04). An event
//! in the trash is neither listed nor read.
//!
//! An event's start and end go out as the Europe/Budapest wall times that
//! the school's clocks showed, `YYYY-MM-DD HH:MM:SS`, built from the stored
//! instants by `EventWallTime::from_instant` (ADR 0010, ADR 0005 §3); this
//! module neither formats nor converts a time itself. A stored instant that
//! has no wall time of that form is a defect in the stored data, answered as
//! a server error (recipe 1 step 6).
//!
//! Who may call them ([`READ`]): an account with `edit events`, the
//! secretary's permission (ADR 0007 §3, §4). The admin route table checks
//! that before any handler runs. The forms and the trash come with their own
//! slices.
//!
//! The record route reads its id as text and answers `404 not_found` for one
//! that cannot name an event (the public API's id rule,
//! `crate::domain::v1_params::id`), never axum's plain-text `400`.

use axum::extract::{RawQuery, rejection::PathRejection};
use loco_rs::prelude::*;

use super::{envelope_response, error_response};
use crate::{
    controllers::error::HandlerResult,
    domain::{
        authz::{Permission, Requirement},
        events::LIST,
        list_query, v1_params,
    },
    dtos::{
        admin::{
            error::ErrorCode,
            events::EventResponse,
            list::{ListResponse, list_query_error_envelope},
        },
        shared::{EventWallTime, WireTimeError},
    },
    models::events,
};

/// What the event reads ask of the account: `edit events` (ADR 0007 §4).
pub const READ: Requirement = Requirement::Permission(Permission::EditEvents);

/// The wire form of an event: the allow-listed columns only (ADR 0005), with
/// the start and the end as Budapest wall times.
///
/// - `event`: the stored row.
///
/// # Errors
///
/// An internal error that names the event's id and the [`WireTimeError`],
/// for a stored start or end that has no wall time of the wire's form (one
/// outside the years 0001 to 9999, or with a fraction of a second, which no
/// write path stores): a defect in the stored data, reported and never
/// rounded.
fn event_response(event: events::Model) -> Result<EventResponse> {
    let id = event.id;
    let wall = |instant: DateTimeWithTimeZone, column: &str| {
        EventWallTime::from_instant(instant.to_utc()).map_err(|error: WireTimeError| {
            Error::string(&format!(
                "event {id}: the stored {column} has no wall time to send: {error}"
            ))
        })
    };
    Ok(EventResponse {
        starts_at: wall(event.starts_at, "starts_at")?,
        ends_at: wall(event.ends_at, "ends_at")?,
        id,
        title: event.title,
        description: event.description,
        color: event.color,
    })
}

/// `GET /api/admin/events`: one page of the live events and their total.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `raw`: the query string, still encoded: `page`, `perPage`, `sort`,
///   `order`, the `id` filter and the search `q`
///   (`crate::domain::events::LIST`).
///
/// A query that the list contract refuses answers its `422` envelope before
/// the database is asked anything.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, or for a stored start
/// or end that has no wall time of the wire's form.
#[debug_handler]
pub async fn list(State(ctx): State<AppContext>, RawQuery(raw): RawQuery) -> HandlerResult {
    let query = match list_query::parse(&LIST, raw.as_deref()) {
        Ok(query) => query,
        Err(error) => return Ok(envelope_response(list_query_error_envelope(&error))),
    };
    let page = events::Model::list_live_page(&ctx.db, &query).await?;
    let data = page
        .rows
        .into_iter()
        .map(event_response)
        .collect::<Result<Vec<_>>>()?;
    Ok(format::json(ListResponse {
        data,
        total: page.total,
    })?)
}

/// `GET /api/admin/events/{id}`: one live event.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no live event, or that cannot name one (the public API's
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
    match events::Model::find_live_by_id(&ctx.db, id).await {
        Ok(event) => Ok(format::json(event_response(event)?)?),
        Err(ModelError::EntityNotFound) => Ok(error_response(ErrorCode::NotFound)),
        Err(error) => Err(error.into()),
    }
}
