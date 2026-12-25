//! `GET /api/v1/diaktoll`: the published issues of the student paper Diáktoll
//! (public-api.md §6.14, §7.17; ADR 0019 §5; parity NEW-04).
//!
//! The answer is an array of [`DiaktollIssue`]s. The rules, and where each
//! comes from:
//!
//! - **One query** (`diaktoll_issues::Model::live_public_issues`), which holds
//!   the visibility (§3: published and not in the trash), the order (§7.17:
//!   the latest date first, and of one date the higher id) and the cap of the
//!   100 newest (§10, ADR 0023 §4;
//!   `crate::domain::public_diaktoll::MAX_ISSUES`).
//! - **The date** is the issue's calendar day, `YYYY-MM-DD`
//!   (`CalendarDate`), read from the stored Budapest midnight.
//! - **The PDF and the cover** are absolute media URLs (§2.3), which the
//!   media server answers for any origin (ADR 0015 §1): the site's viewer
//!   loads the PDF from another one. Whether the files are on the volume is
//!   not asked.
//! - **A wrong row.** A path that no save would have stored can only come from
//!   outside the admin. An issue with such a PDF is left out, so that one row
//!   does not take the others away, as the menu does with its items
//!   (`super::menu`), and one with such a cover has none (DEC-5d). Each is
//!   logged once per row and process (`crate::controllers::row_warnings`),
//!   without the stored path. A file outside its folder, which the table's
//!   CHECKs refuse (`crate::domain::public_diaktoll::BrokenIssue`), is a `500`
//!   instead, whose log line names the row. So is a date without a calendar
//!   day to send, as on the public posts and canteen days (`wire_issue`
//!   lists such dates; the CHECK refuses only some of them), and a date that
//!   chrono cannot hold, such as PostgreSQL's `infinity`: the query itself
//!   fails on that one, so its log line names no row.
//! - **No parameters.** Unknown query parameters are ignored (§2.1).
//! - **Caching** is that of every public `200` (§9): `no-cache` and the weak
//!   `ETag` of the body (`super::caching::cacheable_json`), so an edit is
//!   visible on the next request (ADR 0016: no server-side cache).
//!
//! Without a published issue the answer is `[]`, never a `404`.
//!
//! The operation's published names (docs/design/openapi-spike.md §3, rule
//! 2): the tag `diaktoll`, the first segment of the path after `/api/v1`, and
//! the id `listDiaktollIssues`.

use loco_rs::prelude::*;

use super::{caching, media::public_media};
use crate::{
    controllers::{
        error::HandlerResult,
        row_warnings::{RowWarning, RowWarnings, row_warnings},
    },
    domain::public_diaktoll::{Fault, FaultReason, PublicIssue, public_issues},
    dtos::{shared::CalendarDate, v1::diaktoll::DiaktollIssue},
    models::diaktoll_issues,
};

/// The route of the Diáktoll issues (public-api.md §7.17), written in full,
/// as every `/api/v1` route is (docs/design/openapi-spike.md §3, rule 6).
pub const ROUTE: &str = "/api/v1/diaktoll";

/// The table of the issues' warnings ([`RowWarning::table`]), whose kinds are
/// the names of `domain::public_diaktoll::FaultReason`.
const DIAKTOLL_ISSUES: &str = "diaktoll_issues";

/// The route of the Diáktoll issues, without a prefix, for `super::routes`,
/// which adds the layers of every `/api/v1` route.
#[must_use]
pub fn routes() -> Routes {
    // `Routes::get` records the verb directly, so the route table and the
    // route-coverage test see `GET` (recipe 3 step 5 of the project skill).
    Routes::new().get(ROUTE, list)
}

/// Logs the stored paths that the answer cannot send, each the first time
/// that the process sees it.
///
/// - `warnings`: the once-log of the row warnings.
/// - `faults`: the issues, with what is wrong with each.
fn warn_faults(warnings: &RowWarnings, faults: &[Fault]) {
    for &Fault { id, reason } in faults {
        let warning = RowWarning {
            table: DIAKTOLL_ISSUES,
            id,
            kind: reason.as_str(),
        };
        if warnings.first(warning) {
            let answered = match reason {
                FaultReason::UnusablePdf => "leaving the issue out of the public issues",
                FaultReason::UnusableCover => "answering the issue without a cover",
            };
            tracing::warn!(
                table = warning.table,
                id,
                reason = warning.kind,
                "a stored file of a Diáktoll issue cannot be answered; {answered}"
            );
        }
    }
}

/// The wire form of a listed issue.
///
/// - `issue`: the issue, with its two addresses.
///
/// # Errors
///
/// An internal error that names the issue's id, for a stored date without a
/// calendar day to send: a defect in the stored data, reported and never
/// guessed at. No save stores one. The table's CHECK
/// (`diaktoll_issues_date_budapest_midnight`) refuses an instant that is no
/// Budapest midnight, but it lets two kinds by that SQL by hand could write:
///
/// - a summer day after 2099, whose midnight PostgreSQL's tz data puts an
///   hour before chrono-tz's
///   (`crate::domain::budapest::CHRONO_TZ_LAST_CHANGE_YEAR`, ADR 0041 §2);
/// - a day of a year outside 0001 to 9999.
fn wire_issue(issue: PublicIssue) -> Result<DiaktollIssue> {
    let PublicIssue {
        id,
        title,
        date,
        cover_image,
        pdf,
    } = issue;
    let issue_date = CalendarDate::from_midnight(date).map_err(|error| {
        Error::string(&format!(
            "Diáktoll issue {id}: the stored date has no calendar day to send: {error}"
        ))
    })?;
    Ok(DiaktollIssue {
        id,
        title,
        issue_date,
        cover_image,
        pdf,
    })
}

/// The issues of the student paper Diáktoll.
///
/// The published issues, the latest `issueDate` first, and two issues of one
/// date by `id`, the higher first. A plain array, not paged: at most the 100
/// newest issues, and `[]` when none is published. The URLs of the PDF and of
/// the cover image are absolute and percent-encoded. The endpoint takes no
/// parameters.
// The doc comment above is published as the operation's summary (its first
// paragraph) and description (docs/design/openapi-spike.md §3, rule 5), so
// the Rust-only notes are here. `pub(crate)`: `PublicApi` in
// `super::openapi` lists it, and `routes` mounts it.
//
// Errors: a database failure, a date that has no calendar day, a row that the
// table's CHECKs refuse and a missing handle are `500`s through `?`, logged by
// `crate::controllers::error`. `ctx` gives the database, the media base and
// the once-log.
#[utoipa::path(
    get,
    path = ROUTE,
    tag = "diaktoll",
    operation_id = "listDiaktollIssues",
    responses(
        (
            status = 200,
            description = "The published issues, the newest first, at most 100; `[]` for none.",
            body = Vec<DiaktollIssue>
        ),
        (
            status = 500,
            description = "A database failure or a bug; the body has no internal details.",
            body = crate::dtos::v1::error::Error
        ),
    )
)]
#[debug_handler]
pub(crate) async fn list(State(ctx): State<AppContext>) -> HandlerResult {
    // The handles first, so that a missing one is a 500 before any query,
    // whether or not there is an issue.
    let media = public_media(&ctx)?;
    let warnings = row_warnings(&ctx)?;
    let stored = diaktoll_issues::Model::live_public_issues(&ctx.db).await?;
    // The message names the row and the CHECK, never the issue's texts.
    let public =
        public_issues(&media.base, stored).map_err(|broken| Error::string(&broken.to_string()))?;
    warn_faults(&warnings, &public.faults);
    let answer = public
        .issues
        .into_iter()
        .map(wire_issue)
        .collect::<Result<Vec<DiaktollIssue>>>()?;
    caching::cacheable_json(&answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::api_path::{ApiFamily, api_family};

    // The handler's answers are pinned by tests/requests/public_diaktoll.rs
    // and the global suite; the document by the OpenAPI snapshot.

    #[test]
    fn the_route_is_the_published_path_under_the_public_api() {
        assert_eq!(ROUTE, "/api/v1/diaktoll");
        assert_eq!(api_family(ROUTE), Some(ApiFamily::V1));
        let routes = routes();
        assert_eq!(routes.prefix, None);
        assert_eq!(routes.handlers.len(), 1);
        assert_eq!(routes.handlers[0].uri, ROUTE);
        assert_eq!(routes.handlers[0].actions, [axum::http::Method::GET]);
    }
}
