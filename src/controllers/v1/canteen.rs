//! `GET /api/v1/canteen/{isoYear}/{isoWeek}`: one ISO week of the canteen's
//! menus, the primitive behind the public canteen page (public-api.md §6.6,
//! §7.8; parity CAN-05, PUB-08; ADR 0018 §4).
//!
//! The answer is an array of [`CanteenDay`]s. The rules, and where each
//! comes from:
//!
//! - **The week** (§2.5, §7.8): `{isoYear}` is an ISO week-numbering year
//!   from 1 to 9999 and `{isoWeek}` a week that the year has, both ASCII
//!   digits, checked by `crate::domain::v1_params::iso_week`, which reuses
//!   the week view's arithmetic (`crate::domain::canteen::week`). A week
//!   that does not exist (2025-W53, week 0 or 54) is `400 invalid_week`
//!   before the database is asked, never a `500` and never `[]`: backend2
//!   answers a `500` there, and the Angular site's year-end requests hit it
//!   (§7.8's table); its fix #258 is not deployed (ADR 0026). A path
//!   segment that axum cannot decode is the same `400`: it is not digits
//!   either. Unlike the admin's week view, which answers `404` and refuses a
//!   week with a day after 2099-12-31 (ADR 0041 §2), the public API reads
//!   every week of the years 1 to 9999, as §2.5 says: ADR 0041 §2 bounds
//!   only the days that are stored, and keeps the public paths' years 1 to
//!   9999 (research: DECISIONS R25 (D122)). Such a week holds only the days
//!   up to 2099-12-31 (the `v1_params` module documentation).
//! - **Visibility** (§3, §7.8): the live days of the week's Monday to
//!   Sunday, by date, each with its live dishes, through the model's
//!   live-row finder
//!   (`canteen_days::Model::live_rows_with_live_dishes_between`). A day in
//!   the trash is absent; a dish in the trash is absent from its day, which
//!   stays listed. A Saturday or Sunday day is listed like any other.
//! - **No padding** (§7.8): a weekday without a day is missing from the
//!   array, and a week without days is `[]`, `200` like any other: unlike a
//!   week that does not exist, it is a week of the calendar.
//! - **A day's dishes** (§6.6): by course (`type ASC`), and two of one
//!   course in their slot order, never by id
//!   (`crate::domain::canteen::listed_dishes`). A day may hold any number of
//!   dishes: the importer keeps the legacy days with fewer than two (D7), a
//!   restore brings a day back with the dishes it had (research: DECISIONS
//!   R66 (D305)), and a day whose dishes are all in the trash has `[]`.
//! - **Size** (§10): at most 7 days, one per date (`canteen_days_live_date`).
//! - **Caching** is that of every public `200` (§9): `no-cache` and the weak
//!   `ETag` of the body, through `super::caching::cacheable_json`.
//! - **Errors** (§8): the `400` of a refused week as the public body,
//!   answered with `Ok(...)` so that Loco does not log a client's mistake as
//!   a failure; a database failure, a stored date that is no Budapest
//!   midnight and a stored course that is none of the three stay errors
//!   (`?`), `500`s that `crate::controllers::error` logs.
//!
//! The operation's published names (docs/design/openapi-spike.md §3 rule 2,
//! recipe 3 step 5 of the project skill): the tag `canteen`, the first
//! segment of the path after `/api/v1`, and the id `getCanteenWeek`, a verb
//! and the resource in camel case.

use axum::extract::rejection::PathRejection;
use loco_rs::prelude::*;

use super::caching;
use crate::{
    controllers::error::HandlerResult,
    domain::v1_params::{self, IsoWeek, Rejection},
    dtos::{
        shared::CalendarDate,
        v1::{
            canteen::{CanteenDay, CanteenWeekPath},
            error::Error as PublicError,
        },
    },
    models::canteen_days::{self, CanteenDayRow},
};

/// The route of one ISO week of menus (public-api.md §7.8), written in full,
/// as every `/api/v1` route is (docs/design/openapi-spike.md §3, rule 6).
pub const ROUTE: &str = "/api/v1/canteen/{isoYear}/{isoWeek}";

/// The routes of the canteen, without a prefix, for `super::routes`, which
/// adds the layers of every `/api/v1` route.
#[must_use]
pub fn routes() -> Routes {
    // `Routes::get` records the verb directly, so the route table and the
    // route-coverage test see `GET` (recipe 3 step 5 of the project skill).
    Routes::new().get(ROUTE, week)
}

/// The week that the path names, or the rejection of its two segments.
///
/// - `path`: the two segments as text, or why axum could not decode them
///   (invalid percent-encoding or UTF-8), which is not digits either.
fn week_of_path(
    path: std::result::Result<Path<(String, String)>, PathRejection>,
) -> std::result::Result<IsoWeek, Rejection> {
    let Path((iso_year, iso_week)) = path.map_err(|_| Rejection::Week)?;
    v1_params::iso_week(&iso_year, &iso_week)
}

/// The wire form of a live day with its live dishes.
///
/// - `row`: the stored day, as the week's read gives it.
///
/// # Errors
///
/// An internal error that names the day's id, for a stored date that is not
/// a Budapest midnight or whose year is outside 0001 to 9999, and for a dish
/// whose stored course is none of the three, or arrays of different
/// lengths: a defect in the stored data or the query, which no write path
/// stores, reported and never guessed at.
fn canteen_day(row: &CanteenDayRow) -> Result<CanteenDay> {
    let id = row.id;
    let date = CalendarDate::from_midnight(row.date.to_utc()).map_err(|error| {
        Error::string(&format!(
            "canteen day {id}: the stored date has no calendar day to send: {error}"
        ))
    })?;
    let dishes = row.listed_dishes().map_err(|error| {
        Error::string(&format!(
            "canteen day {id}: its dishes cannot be listed: {error}"
        ))
    })?;
    Ok(CanteenDay::new(id, date, dishes))
}

/// One ISO week of the canteen's menus.
///
/// The canteen days of the week's Monday to Sunday, by date, each with its
/// dishes by course (soup, main dish, dessert). Only the days that have a
/// menu are listed: a weekday without one is missing, and a week without any
/// is `[]`. The week is an ISO week: ISO week 1 of 2026 runs from 2025-12-29
/// to 2026-01-04, so its answer can hold days of two calendar years, and
/// `isoYear` is the ISO week-numbering year, which in the last days of
/// December or the first days of January can differ from the calendar year.
/// A week that the year does not have, such as 2025-W53 or any week 0 or 54,
/// is `400 invalid_week`. To show this week and the next, compute both with
/// the ISO week-numbering year; never the calendar year with the ISO week.
// The doc comment above is published as the operation's summary (its first
// paragraph) and description (docs/design/openapi-spike.md §3, rule 5), so
// the Rust-only notes are here. `pub(crate)`: `PublicApi` in
// `super::openapi` lists it, and `routes` mounts it.
//
// The segments are taken as text (recipe 3 step 3 of the project skill) and
// checked before the database is asked (§8: path parameters first). The
// read's bounds are the week's Monday and Sunday as calendar days, which the
// model compares with each day's Budapest calendar day.
#[utoipa::path(
    get,
    path = ROUTE,
    tag = "canteen",
    operation_id = "getCanteenWeek",
    params(CanteenWeekPath),
    responses(
        (
            status = 200,
            description = "The week's canteen days that have a menu, by date; `[]` for a week without any.",
            body = Vec<CanteenDay>
        ),
        (
            status = 400,
            description = "`invalid_week`: `isoYear` is not 1 to 9999, or `isoWeek` is not a week of that ISO year.",
            body = crate::dtos::v1::error::Error
        ),
        (
            status = 500,
            description = "A database failure or a bug; the body has no internal details.",
            body = crate::dtos::v1::error::Error
        ),
    )
)]
#[debug_handler]
pub(crate) async fn week(
    State(ctx): State<AppContext>,
    path: std::result::Result<Path<(String, String)>, PathRejection>,
) -> HandlerResult {
    let week = match week_of_path(path) {
        Ok(week) => week,
        Err(rejection) => return Ok(PublicError::from(rejection).into_response()),
    };
    let rows = canteen_days::Model::live_rows_with_live_dishes_between(
        &ctx.db,
        week.monday(),
        week.sunday(),
    )
    .await?;
    let days = rows.iter().map(canteen_day).collect::<Result<Vec<_>>>()?;
    caching::cacheable_json(&days)
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, FixedOffset};

    use super::*;
    use crate::domain::{
        api_path::{ApiFamily, api_family},
        budapest,
    };

    // The handler's answers are pinned by tests/requests/public_canteen.rs
    // and the global suite; the document by the OpenAPI snapshot.

    #[test]
    fn the_route_is_the_published_path_under_the_public_api() {
        assert_eq!(ROUTE, "/api/v1/canteen/{isoYear}/{isoWeek}");
        assert_eq!(api_family(ROUTE), Some(ApiFamily::V1));
        let routes = routes();
        assert_eq!(routes.prefix, None);
        assert_eq!(routes.handlers.len(), 1);
        assert_eq!(routes.handlers[0].uri, ROUTE);
        assert_eq!(routes.handlers[0].actions, [axum::http::Method::GET]);
    }

    /// The stored instant of the Budapest midnight of `day`, as the database
    /// gives it.
    fn midnight(day: &str) -> DateTime<FixedOffset> {
        let date = day.parse().expect("a calendar day");
        budapest::date_to_stored_midnight(date)
            .expect("a Budapest midnight")
            .fixed_offset()
    }

    /// A stored day with the arrays of its dishes.
    fn row(date: DateTime<FixedOffset>, ids: &[i64], courses: &[i16]) -> CanteenDayRow {
        CanteenDayRow {
            id: 12,
            date,
            updated_at: date,
            dish_ids: ids.to_vec(),
            dish_names: ids.iter().map(|id| format!("Étel {id}")).collect(),
            dish_courses: courses.to_vec(),
        }
    }

    #[test]
    fn a_stored_day_goes_out_with_its_calendar_day_and_its_dishes_by_course() {
        // The slots hold a main dish, the soup and a second main dish: by
        // course, the soup comes first and the main dishes keep their slots.
        let day =
            canteen_day(&row(midnight("2026-07-04"), &[31, 9, 30], &[1, 0, 1])).expect("a day");
        assert_eq!(
            serde_json::to_value(&day).expect("serializes"),
            serde_json::json!({
                "id": 12,
                "date": "2026-07-04",
                "menus": [
                    { "id": 9, "menu": "Étel 9", "type": 0 },
                    { "id": 31, "menu": "Étel 31", "type": 1 },
                    { "id": 30, "menu": "Étel 30", "type": 1 },
                ],
            })
        );
        // A winter day, whose midnight is at 23:00 UTC the day before.
        let winter = canteen_day(&row(midnight("2026-01-05"), &[], &[])).expect("a day");
        assert_eq!(winter.date.to_string(), "2026-01-05");
        assert_eq!(winter.menus, Vec::new());
    }

    #[test]
    fn a_stored_day_that_cannot_be_sent_is_an_error_naming_it() {
        // Noon is no Budapest midnight.
        let noon = DateTime::parse_from_rfc3339("2026-07-04T10:00:00Z").expect("an instant");
        let error = canteen_day(&row(noon, &[], &[])).expect_err("no midnight");
        assert!(error.to_string().contains("canteen day 12"), "{error}");
        // A course that is none of the three.
        let unknown = canteen_day(&row(midnight("2026-07-04"), &[1], &[7])).expect_err("course");
        assert!(unknown.to_string().contains("canteen day 12"), "{unknown}");
        // Arrays of different lengths.
        let mut uneven = row(midnight("2026-07-04"), &[1, 2], &[0, 1]);
        uneven.dish_names.pop();
        assert!(canteen_day(&uneven).is_err());
    }
}
