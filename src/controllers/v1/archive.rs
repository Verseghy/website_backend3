//! The archive of the public read API (public-api.md §6.5, §7.6, §7.7;
//! parity POS-H03, PUB-06, PUB-07; ADR 0018 §1.3): `GET /api/v1/archive`,
//! the months that have published posts, and
//! `GET /api/v1/archive/{year}/{month}`, the posts of one of them. The
//! site's archive page lists the first and opens the second.
//!
//! What both share, and where it comes from:
//!
//! - **Visibility** (§3): only published posts outside the trash, the rule of
//!   `crate::domain::public_posts`, through the finder that every public read
//!   of posts starts from (`posts::Model::find_live_visible`). A draft and a
//!   trashed post are neither counted nor listed.
//! - **A month is a month of the school's calendar**, Europe/Budapest (§4).
//!   A post's date is stored as the Budapest midnight of its day, which is
//!   the evening before in UTC, so a month taken in UTC would lose the posts
//!   of its first day to the month before. The index groups by the month in
//!   the school's zone, in SQL that names it (ADR 0010 point 10), and one
//!   month reads the posts between the two Budapest midnights that
//!   `crate::domain::calendar_month` converts. The two agree on every post: a
//!   row's `count` is the number of posts that its month lists, as long as no
//!   save comes in between.
//! - **Caching** is that of every public `200` (§9): `no-cache` and the weak
//!   `ETag` of the body, through `super::caching::cacheable_json`.
//!
//! **The index** answers [`ArchiveMonth`]s, the newest first, one per month
//! that has a visible post; a month without any is absent, and an empty
//! database gives `[]` (§7.6). It takes no parameters. The counts are read
//! from the posts on every request, never kept beside them. There is no
//! bucket for the legacy placeholder date 1970-01-01, because the import
//! leaves no post with it (data-migration.md §8.1); the code has no rule for
//! that year.
//!
//! **One month** answers an array of [`PostSummary`]s, the item of every post
//! list, made by the same code (`super::posts::post_items`): the newest
//! first, and of two posts of one day the higher id (§7.7; parity POS-H03).
//! Not paged: the busiest year has 87 posts (§10).
//!
//! - **The path** (§2.5): `{year}`, 1 to 9999, and `{month}`, 1 to 12, both
//!   ASCII digits, checked by `crate::domain::v1_params::year_month` before
//!   the database is asked. Anything else is `400 invalid_date`, whose
//!   description says which of the two is wrong, the year first. A segment
//!   that axum cannot decode is the same `400`: it is not digits either.
//! - **Every month of those years is a month** (§7.7): one without posts is
//!   `[]`, `200` like any other, also one long before the first post or after
//!   the last day that backend3 can store (ADR 0041 §2; research: DECISIONS
//!   R25 (D122)).
//! - **Three queries** whatever the number of posts, as for a page of the
//!   list: the posts, then their live authors and their live labels. A month
//!   without posts takes one.
//!
//! **Errors** (§8): the `400` of a refused month as the public body, answered
//! with `Ok(...)` so that Loco does not log a client's mistake as a failure; a
//! database failure, a missing handle and a stored date that is no Budapest
//! midnight stay errors (`?`), `500`s that `crate::controllers::error` logs.
//!
//! The operations' published names (docs/design/openapi-spike.md §3 rule 2,
//! recipe 3 step 5 of the project skill): the tag `archive`, the first
//! segment of the path after `/api/v1`, and the ids `listArchiveMonths` and
//! `listArchiveMonthPosts`, a verb and the resource in camel case.

use axum::extract::{path::ErrorKind, rejection::PathRejection};
use loco_rs::prelude::*;

use super::{caching, media::public_media, posts::post_items};
use crate::{
    controllers::{error::HandlerResult, row_warnings::row_warnings},
    domain::{
        calendar_month::CalendarMonth,
        v1_params::{self, MONTH_PARAM, Rejection},
    },
    dtos::v1::{
        archive::{ArchiveMonth, MonthPath},
        error::Error as PublicError,
        posts::PostSummary,
    },
    models::posts::{self, VisibleMonthRow},
};

/// The route of the months that have published posts (public-api.md §7.6),
/// written in full, as every `/api/v1` route is
/// (docs/design/openapi-spike.md §3, rule 6).
pub const INDEX_ROUTE: &str = "/api/v1/archive";

/// The route of the posts of one month (public-api.md §7.7), written in full.
pub const MONTH_ROUTE: &str = "/api/v1/archive/{year}/{month}";

/// The routes of the archive, without a prefix, for `super::routes`, which
/// adds the layers of every `/api/v1` route.
#[must_use]
pub fn routes() -> Routes {
    // `Routes::get` records the verb directly, so the route table and the
    // route-coverage test see `GET` (recipe 3 step 5 of the project skill).
    Routes::new()
        .get(INDEX_ROUTE, index)
        .get(MONTH_ROUTE, month)
}

/// The month that the path names, or the rejection of the first of its two
/// segments that is wrong. The path of a month's events (`super::events`)
/// has the same two segments and is read here too.
///
/// - `path`: the two segments as text, or why axum could not decode them
///   (percent-encoded bytes that are not UTF-8), which is not digits either.
pub(super) fn month_of_path(
    path: std::result::Result<Path<(String, String)>, PathRejection>,
) -> std::result::Result<CalendarMonth, Rejection> {
    let Path((year, month)) = path.map_err(|rejection| undecodable(&rejection))?;
    v1_params::year_month(&year, &month)
}

/// Which segment of the month's path axum could not decode, as the rejection
/// of that parameter.
///
/// - `rejection`: axum's refusal. It names the first segment that is not
///   UTF-8; any other refusal would be about the path as a whole, and is
///   answered as the year's, the first check.
fn undecodable(rejection: &PathRejection) -> Rejection {
    match rejection {
        PathRejection::FailedToDeserializePathParams(error)
            if matches!(
                error.kind(),
                ErrorKind::InvalidUtf8InPathParam { key } if key == MONTH_PARAM
            ) =>
        {
            Rejection::Month
        }
        _ => Rejection::Year,
    }
}

/// The wire form of a month that the archive's query counted.
///
/// - `row`: the month's first day and the number of its visible posts.
///
/// # Errors
///
/// An internal error that names the day, for a month outside the years 1 to
/// 9999, which no stored date reaches: reported and never left out, because
/// the page would silently lose its posts.
fn archive_month(row: &VisibleMonthRow) -> Result<ArchiveMonth> {
    CalendarMonth::containing(row.first_day)
        .map(|month| ArchiveMonth::new(month, row.posts))
        .ok_or_else(|| {
            Error::string(&format!(
                "the archive counted posts in the month of {}, which has no year from 1 to 9999",
                row.first_day
            ))
        })
}

/// The months that have published posts, the newest first.
///
/// One row for each calendar month (Europe/Budapest) in which at least one
/// published post has its date, with the number of those posts. A month
/// without posts is not listed. The posts of a listed month are at
/// `/api/v1/archive/{year}/{month}`, with the row's `year` and `month`.
// The doc comment above is published as the operation's summary (its first
// paragraph) and description (docs/design/openapi-spike.md §3, rule 5), so
// the Rust-only notes are here. `pub(crate)`: `PublicApi` in
// `super::openapi` lists it, and `routes` mounts it.
#[utoipa::path(
    get,
    path = INDEX_ROUTE,
    tag = "archive",
    operation_id = "listArchiveMonths",
    responses(
        (
            status = 200,
            description = "The months that have published posts, the newest first; `[]` while no post is published.",
            body = Vec<ArchiveMonth>
        ),
        (
            status = 500,
            description = "A database failure or a bug; the body has no internal details.",
            body = PublicError
        ),
    )
)]
#[debug_handler]
pub(crate) async fn index(State(ctx): State<AppContext>) -> HandlerResult {
    let rows = posts::Model::count_live_visible_by_month(&ctx.db).await?;
    let months = rows.iter().map(archive_month).collect::<Result<Vec<_>>>()?;
    caching::cacheable_json(&months)
}

/// The published posts of one month, the newest first.
///
/// Every published post whose date lies in the calendar month, from its first
/// day to its last, by date, and of two posts of one day the one with the
/// higher id first. A plain array, not paged; a month without posts is `[]`.
/// Each item is the card of a post list; the post's body and gallery are in
/// `/api/v1/posts/{id}`. A year outside 1 to 9999 or a month outside 1 to 12
/// is `400 invalid_date`.
// The doc comment above is published as the operation's summary and
// description (docs/design/openapi-spike.md §3, rule 5), so the Rust-only
// notes are here. `pub(crate)`: `PublicApi` lists it, `routes` mounts it.
//
// The segments are taken as text (recipe 3 step 3 of the project skill) and
// checked before the database is asked (§8: path parameters first).
#[utoipa::path(
    get,
    path = MONTH_ROUTE,
    tag = "archive",
    operation_id = "listArchiveMonthPosts",
    params(MonthPath),
    responses(
        (
            status = 200,
            description = "The month's published posts, the newest first; `[]` for a month without any.",
            body = Vec<PostSummary>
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
    // The handles first, so that a missing one is a 500 before any query.
    let media = public_media(&ctx)?;
    let warnings = row_warnings(&ctx)?;
    let dates = month.bounds().map_err(|error| {
        Error::string(&format!(
            "the month of {} has no bounds to read its posts between: {error}",
            month.first_day()
        ))
    })?;
    let posts = posts::Model::find_live_visible_between(&ctx.db, dates).await?;
    caching::cacheable_json(&post_items(&media.base, &warnings, posts)?)
}

#[cfg(test)]
mod tests {
    use axum::{Router, body::Body, http::Request, routing::get};
    use chrono::NaiveDate;
    use tower::ServiceExt as _;

    use super::*;
    use crate::domain::api_path::{ApiFamily, api_family};

    // The handlers' answers are pinned by tests/requests/public_archive.rs
    // and the global suite; the document by the OpenAPI snapshot.

    #[test]
    fn the_routes_are_the_published_paths_under_the_public_api() {
        assert_eq!(INDEX_ROUTE, "/api/v1/archive");
        assert_eq!(MONTH_ROUTE, "/api/v1/archive/{year}/{month}");
        let routes = routes();
        assert_eq!(routes.prefix, None);
        let mounted: Vec<_> = routes
            .handlers
            .iter()
            .map(|handler| (handler.uri.as_str(), handler.actions.clone()))
            .collect();
        assert_eq!(
            mounted,
            [
                (INDEX_ROUTE, vec![axum::http::Method::GET]),
                (MONTH_ROUTE, vec![axum::http::Method::GET]),
            ]
        );
        for route in [INDEX_ROUTE, MONTH_ROUTE] {
            assert_eq!(api_family(route), Some(ApiFamily::V1), "{route}");
        }
    }

    /// What [`month_of_path`] makes of the path that axum matched, as text.
    ///
    /// - `path`: a path under `/archive`, percent-encoded.
    async fn read(path: &str) -> String {
        let router = Router::new().route(
            "/archive/{year}/{month}",
            get(
                |path: std::result::Result<Path<(String, String)>, PathRejection>| async move {
                    format!("{:?}", month_of_path(path).map(CalendarMonth::first_day))
                },
            ),
        );
        let request = Request::get(path).body(Body::empty()).expect("a request");
        let response = router.oneshot(request).await.expect("infallible");
        let body = axum::body::to_bytes(response.into_body(), 1024)
            .await
            .expect("a body");
        String::from_utf8(body.to_vec()).expect("UTF-8")
    }

    #[tokio::test]
    async fn the_path_is_a_month_or_the_rejection_of_its_first_wrong_segment() {
        for (path, expected) in [
            ("/archive/2026/10", "Ok(2026-10-01)"),
            ("/archive/2026/01", "Ok(2026-01-01)"),
            // `%31` is a percent-encoded `1`, which axum decodes.
            ("/archive/2026/%31", "Ok(2026-01-01)"),
            ("/archive/0/1", "Err(Year)"),
            ("/archive/0/13", "Err(Year)"),
            ("/archive/2026/13", "Err(Month)"),
            // Bytes that are not UTF-8 never reach the check: axum names the
            // segment, and the rejection is that segment's.
            ("/archive/%FF/1", "Err(Year)"),
            ("/archive/2026/%FF", "Err(Month)"),
            ("/archive/%FF/%FF", "Err(Year)"),
        ] {
            assert_eq!(read(path).await, expected, "{path}");
        }
    }

    /// A counted month: `posts` posts in the month that starts on the day.
    fn row(year: i32, month: u32, posts: i64) -> VisibleMonthRow {
        VisibleMonthRow {
            first_day: NaiveDate::from_ymd_opt(year, month, 1).expect("a day"),
            posts,
        }
    }

    #[test]
    fn a_counted_month_goes_out_with_its_year_month_and_count() {
        let month = archive_month(&row(2026, 10, 12)).expect("a month");
        assert_eq!((month.year, month.month, month.count), (2026, 10, 12));
        let first = archive_month(&row(1, 1, 1)).expect("a month");
        assert_eq!((first.year, first.month, first.count), (1, 1, 1));
    }

    #[test]
    fn a_counted_month_outside_the_public_years_is_an_error_naming_it() {
        let error = archive_month(&row(10_000, 1, 3)).expect_err("no public year");
        assert!(error.to_string().contains("10000-01-01"), "{error}");
    }
}
