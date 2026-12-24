//! `GET /api/v1/events/{year}/{month}`: the events on a month's calendar grid
//! (public-api.md §6.7, §7.10; parity EVT-05, PUB-09; ADR 0010). The public
//! site's calendar shows one month at a time as rows of whole weeks, Monday to
//! Sunday, so it asks for the events of those weeks, the days of the
//! neighbouring months included.
//!
//! The rules, and where each comes from:
//!
//! - **The path** (§2.5) is the archive month's: `{year}`, 1 to 9999, and
//!   `{month}`, 1 to 12, both ASCII digits, read by the same
//!   `super::archive::month_of_path` before the database is asked. Anything
//!   else is `400 invalid_date`, whose description says which of the two is
//!   wrong, the year first.
//! - **The grid** (§7.10) runs from the Budapest midnight of the Monday on or
//!   before the first of the month to that of the first Monday on or after
//!   the first of the next month, which is outside
//!   (`crate::domain::calendar_month::CalendarMonth::grid_bounds`). Every
//!   month of the years 1 to 9999 has one, so a month without events is
//!   `[]`, `200` like any other.
//! - **An event is on the grid** when it ends at or after the grid's start
//!   and starts before its end, compared as instants in the database (ADR
//!   0010 point 8): also one that starts before the grid, ends after it, or
//!   both. An event is on the grid of each month that it touches.
//! - **Visibility** (§3): the live events, through the model's live-row
//!   finder (`events::Model::find_live_touching`). One in the trash is
//!   absent.
//! - **Order**: by the start, the earliest first, and of two events that
//!   start at one instant the lower id first (§7.10). The start is the stored
//!   instant, so in the hour that the clocks repeat in autumn the texts of
//!   `dateFrom` can go back while the events do not.
//! - **Not paged and not capped** (§10): what bounds an answer is what the
//!   editors enter for at most six weeks. One query reads it, whatever the
//!   number of events.
//! - **Caching** is that of every public `200` (§9): `no-cache` and the weak
//!   `ETag` of the body, through `super::caching::cacheable_json`, so an edit
//!   is visible on the next request (ADR 0016: no server-side cache).
//!
//! **Errors** (§8): the `400` of a refused month as the public body, answered
//! with `Ok(...)` so that Loco does not log a client's mistake as a failure; a
//! database failure and a stored time that has no wall time of the wire's
//! form stay errors (`?`), `500`s that `crate::controllers::error` logs.
//!
//! The operation's published names (docs/design/openapi-spike.md §3 rule 2,
//! recipe 3 step 5 of the project skill): the tag `events`, the first segment
//! of the path after `/api/v1`, and the id `listMonthEvents`, a verb and the
//! resource in camel case.

use axum::extract::rejection::PathRejection;
use loco_rs::prelude::*;

use super::{archive::month_of_path, caching};
use crate::{
    controllers::error::HandlerResult,
    domain::public_posts::public_description,
    dtos::{
        shared::{EventWallTime, WireTimeError},
        v1::{archive::MonthPath, error::Error as PublicError, events::Event},
    },
    models::events,
};

/// The route of the events on one month's calendar grid (public-api.md
/// §7.10), written in full, as every `/api/v1` route is
/// (docs/design/openapi-spike.md §3, rule 6).
pub const ROUTE: &str = "/api/v1/events/{year}/{month}";

/// The route of the events, without a prefix, for `super::routes`, which adds
/// the layers of every `/api/v1` route.
#[must_use]
pub fn routes() -> Routes {
    // `Routes::get` records the verb directly, so the route table and the
    // route-coverage test see `GET` (recipe 3 step 5 of the project skill).
    Routes::new().get(ROUTE, month)
}

/// The wire form of a live event (public-api.md §6.7): the allow-listed
/// columns only, with the start and the end as Budapest wall times.
///
/// - `row`: the stored event.
///
/// A description that is empty is `null` (§2.1), by the rule that the posts
/// and the authors share.
///
/// # Errors
///
/// An internal error that names the event's id and the column, for a stored
/// start or end that has no wall time of the wire's form: one with a fraction
/// of a second, or outside the years 1 to 9999. No write path stores either
/// (`crate::domain::input::stored_wall_time`), so it is a defect in the stored
/// data, reported and never rounded.
fn event(row: events::Model) -> Result<Event> {
    let id = row.id;
    let wall = |instant: DateTimeWithTimeZone, column: &str| {
        EventWallTime::from_instant(instant.to_utc()).map_err(|error: WireTimeError| {
            Error::string(&format!(
                "event {id}: the stored {column} has no wall time to send: {error}"
            ))
        })
    };
    Ok(Event {
        id,
        date_from: wall(row.starts_at, "starts_at")?,
        date_to: wall(row.ends_at, "ends_at")?,
        title: row.title,
        description: public_description(row.description.as_deref()).map(str::to_owned),
        color: row.color,
    })
}

/// The events on one month's calendar grid, the earliest first.
///
/// The grid is the whole weeks, Monday to Sunday, that hold a day of the
/// month, as a calendar page shows them: from the Monday on or before the
/// first of the month to the Sunday on or after its last day, in the school's
/// time zone (Europe/Budapest). So the answer can hold events on up to six
/// days before the month and after it. Every event that touches the grid is
/// listed, also one that starts before it or ends after it, by its start, and
/// of two that start at the same moment the one with the lower id first. A
/// plain array, not paged; a grid without events is `[]`. A year outside 1 to
/// 9999 or a month outside 1 to 12 is `400 invalid_date`.
// The doc comment above is published as the operation's summary (its first
// paragraph) and description (docs/design/openapi-spike.md §3, rule 5), so
// the Rust-only notes are here. `pub(crate)`: `PublicApi` in
// `super::openapi` lists it, and `routes` mounts it.
//
// The segments are taken as text (recipe 3 step 3 of the project skill) and
// checked before the database is asked (§8: path parameters first).
#[utoipa::path(
    get,
    path = ROUTE,
    tag = "events",
    operation_id = "listMonthEvents",
    params(MonthPath),
    responses(
        (
            status = 200,
            description = "The events on the month's calendar grid, the earliest first; `[]` for a grid without any.",
            body = Vec<Event>
        ),
        (
            status = 400,
            description = "`invalid_date`: `year` is not 1 to 9999, or `month` is not 1 to 12.",
            body = PublicError
        ),
        (
            status = 500,
            description = "A database failure or a bug; the body has no internal details.",
            body = PublicError
        ),
    )
)]
#[debug_handler]
pub(crate) async fn month(
    State(ctx): State<AppContext>,
    path: std::result::Result<Path<(String, String)>, PathRejection>,
) -> HandlerResult {
    let month = match month_of_path(path) {
        Ok(month) => month,
        Err(rejection) => return Ok(PublicError::from(rejection).into_response()),
    };
    let grid = month.grid_bounds().map_err(|error| {
        Error::string(&format!(
            "the calendar grid of the month of {} has no bounds to read its events between: \
             {error}",
            month.first_day()
        ))
    })?;
    let rows = events::Model::find_live_touching(&ctx.db, grid).await?;
    let events = rows.into_iter().map(event).collect::<Result<Vec<_>>>()?;
    caching::cacheable_json(&events)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::domain::api_path::{ApiFamily, api_family};

    // The handler's answers are pinned by tests/requests/public_events.rs and
    // the global suite, the document by the OpenAPI snapshot, and the reading
    // of the path by `super::super::archive`'s tests.

    #[test]
    fn the_route_is_the_published_path_under_the_public_api() {
        assert_eq!(ROUTE, "/api/v1/events/{year}/{month}");
        assert_eq!(api_family(ROUTE), Some(ApiFamily::V1));
        let routes = routes();
        assert_eq!(routes.prefix, None);
        let mounted: Vec<_> = routes
            .handlers
            .iter()
            .map(|handler| (handler.uri.as_str(), handler.actions.clone()))
            .collect();
        assert_eq!(mounted, [(ROUTE, vec![axum::http::Method::GET])]);
    }

    /// The instant `text`, RFC 3339, as the column holds it.
    fn instant(text: &str) -> DateTimeWithTimeZone {
        text.parse().expect("an instant")
    }

    /// A stored event with audit columns, a description and an upper-case
    /// colour.
    fn row(starts_at: &str, ends_at: &str) -> events::Model {
        events::Model {
            created_at: instant("2026-08-01T10:00:00Z"),
            updated_at: instant("2026-08-02T10:00:00Z"),
            id: 7,
            title: "Szalagavató".to_owned(),
            description: Some("Első sor\nMásodik sor".to_owned()),
            color: "#1E88E5".to_owned(),
            starts_at: instant(starts_at),
            ends_at: instant(ends_at),
            created_by: Some(3),
            updated_by: Some(4),
            deleted_at: None,
            deleted_by: None,
        }
    }

    #[test]
    fn a_stored_event_goes_out_with_its_public_fields_and_budapest_wall_times() {
        // Winter time at the start and summer time at the end.
        let stored = row("2026-03-28T17:30:52Z", "2026-03-29T17:30:00Z");
        assert_eq!(
            serde_json::to_value(event(stored).expect("an event")).expect("serializes"),
            json!({
                "id": 7,
                "dateFrom": "2026-03-28 18:30:52",
                "dateTo": "2026-03-29 19:30:00",
                "title": "Szalagavató",
                "description": "Első sor\nMásodik sor",
                "color": "#1E88E5",
            })
        );
    }

    #[test]
    fn a_missing_or_empty_description_is_null() {
        for description in [None, Some(String::new())] {
            let stored = events::Model {
                description,
                ..row("2026-09-01T06:00:00Z", "2026-09-01T07:00:00Z")
            };
            assert_eq!(event(stored).expect("an event").description, None);
        }
    }

    #[test]
    fn a_stored_time_without_a_wall_time_is_an_error_that_names_the_event_and_the_column() {
        let whole = "2026-09-01T06:00:00Z";
        for (starts_at, ends_at, column) in [
            ("2026-09-01T05:59:59.5Z", whole, "starts_at"),
            (whole, "2026-09-01T06:00:00.000001Z", "ends_at"),
            (whole, "+10000-01-01T00:00:00Z", "ends_at"),
        ] {
            let error = event(row(starts_at, ends_at))
                .expect_err("no wall time")
                .to_string();
            assert!(
                error.contains(&format!("event 7: the stored {column} ")),
                "{error}"
            );
        }
    }
}
