//! What bounds the answer of each `/api/v1` route (public-api.md §5.1, §10;
//! ADR 0023 §4; parity PLT-38).
//!
//! A public answer has no login in front of it, so none may grow without a
//! decision. Every entry of `super::public_samples::ROUTE_SAMPLES` therefore
//! has a [`ListSize`]: a route that a later slice adds does not compile into
//! the table without one, and `registry_gaps` fails for a route that is not in
//! the table. [`size_gaps`] holds the decision to the OpenAPI document as far
//! as the document shows it.
//!
//! `tests/requests/public_sizes.rs` checks what the table says: it sends the
//! limits of §10 to every [`ListSize::Paged`] route, and looks up the test
//! that each other bound of the code names ([`ListSize::shown_by`]).

use axum::http::{Method, StatusCode};
use backend3::domain::v1_params::LIMIT_PARAM;
use serde_json::Value;

use super::{
    openapi_schema::response_schema,
    public_samples::{documented_query_parameters, resolve},
};

/// A request test, which shows a bound with a row just outside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestTest {
    /// The test's file in `tests/requests/`.
    pub file: &'static str,
    /// The test function's name.
    pub name: &'static str,
}

/// How long the list of a public route can get.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListSize {
    /// No list: one record, with the lists that are its own (a post's labels
    /// and gallery), or the OpenAPI document.
    NoList,
    /// A page at a time (§5.1): the parameter `limit`, 1 to 100, and 20
    /// without it. Nothing more to say here: `tests/requests/public_sizes.rs`
    /// checks every such route.
    Paged,
    /// The newest rows, up to a hard cap.
    Newest {
        /// The cap, as the constant that the query uses.
        most: u64,
        /// The test in which the oldest row of one too many is missing.
        shown_by: RequestTest,
    },
    /// Returned whole, because its data bounds it.
    Whole(DataBound),
}

/// Why a list that is returned whole stays short: one entry for each reason
/// that ADR 0023 §4 accepts. A list with another reason needs that ADR
/// amended first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataBound {
    /// The days of one ISO week, at most seven: a date has one live day.
    CanteenWeek,
    /// The days of this ISO week and of the next, at most fourteen.
    CurrentCanteenWeeks,
    /// The events that touch the calendar grid of one month, 4 to 6 weeks.
    /// Only the editors bound how many there are in it.
    EventMonth,
    /// The posts of one calendar month. Only the editors bound how many there
    /// are in it.
    ArchiveMonth,
    /// The menu items of two levels. Only the editors bound how many there
    /// are on each.
    MenuTree,
    /// The notices whose end is still to come, or that have none. Only the
    /// editors bound how many there are.
    UnexpiredNotices,
    /// The staff of the school. Nothing in the code bounds the list: only
    /// editors enter colleagues.
    ColleagueList,
    /// One row for each month that has a post. Nothing in the code bounds the
    /// list: only editors date posts, and a year adds twelve rows at most.
    ArchiveIndex,
    /// The partner banners that the editors show. Nothing in the code bounds
    /// the list: only editors enter banners.
    PartnerBanners,
}

impl ListSize {
    /// The test that shows the bound, or `None` where there is none to look
    /// up: a paged list, which `tests/requests/public_sizes.rs` checks itself,
    /// no list, and a list that only the editors bound.
    #[must_use]
    pub const fn shown_by(self) -> Option<RequestTest> {
        let (file, name) = match self {
            Self::NoList | Self::Paged => return None,
            Self::Newest { shown_by, .. } => return Some(shown_by),
            Self::Whole(bound) => match bound {
                DataBound::CanteenWeek | DataBound::CurrentCanteenWeeks => (
                    "public_canteen.rs",
                    "the_days_beside_the_weeks_are_in_neither_answer",
                ),
                DataBound::EventMonth => (
                    "public_events.rs",
                    "a_month_lists_the_events_that_touch_its_grid_by_start_and_then_by_id",
                ),
                DataBound::ArchiveMonth => (
                    "public_archive.rs",
                    "a_month_holds_its_first_and_last_day_and_december_ends_with_the_year",
                ),
                DataBound::MenuTree => (
                    "public_menu.rs",
                    "a_row_that_no_save_would_store_is_left_out_and_logged_once_without_its_text",
                ),
                DataBound::UnexpiredNotices => (
                    "public_notices.rs",
                    "a_notice_is_listed_until_the_instant_of_its_end",
                ),
                DataBound::ColleagueList | DataBound::ArchiveIndex | DataBound::PartnerBanners => {
                    return None;
                }
            },
        };
        Some(RequestTest { file, name })
    }
}

/// Where the OpenAPI document contradicts `size`, one line per problem.
///
/// The document shows two things: a route with a `limit` is paged, and only
/// such a route; and a route whose `200` is an array serves a list. A list
/// inside an object, as the two weeks of `/canteen/current`, looks like a
/// record's own list there, so review checks that one.
///
/// - `size`: what the route's entry says.
/// - `document`: the served OpenAPI document.
/// - `route`: the route template, which is also the document's path key.
#[must_use]
pub fn size_gaps(size: ListSize, document: &Value, route: &str) -> Vec<String> {
    let mut gaps = Vec::new();
    let has_limit = documented_query_parameters(document, route)
        .is_some_and(|names| names.iter().any(|name| name == LIMIT_PARAM));
    if has_limit && size != ListSize::Paged {
        gaps.push(format!(
            "a route with the parameter `{LIMIT_PARAM}` is paged, so its size is `ListSize::Paged` \
             (public-api.md §5.1)"
        ));
    }
    if !has_limit && size == ListSize::Paged {
        gaps.push(format!(
            "`ListSize::Paged` needs the documented parameter `{LIMIT_PARAM}` (public-api.md §5.1)"
        ));
    }
    let schema = response_schema(document, &Method::GET, route, StatusCode::OK)
        .ok()
        .flatten();
    let is_array = schema
        .as_ref()
        .and_then(|schema| resolve(document, schema))
        .and_then(|schema| schema.get("type"))
        .is_some_and(|kind| kind == "array");
    if is_array && size == ListSize::NoList {
        gaps.push(
            "the `200` is an array, so the route serves a list: page it, or say with \
             `ListSize::Whole` or `ListSize::Newest` what bounds it (ADR 0023 §4)"
                .to_owned(),
        );
    }
    gaps
}
