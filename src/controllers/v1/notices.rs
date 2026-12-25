//! `GET /api/v1/notices`: the home page's notices that are visible now
//! (public-api.md §6.11, §7.14; ADR 0019 §5; parity NEW-01).
//!
//! The answer is an array of [`Notice`]s. The rules, and where each comes
//! from:
//!
//! - **Visibility** (§3): the live notices whose end of the visibility is
//!   NULL or later than now, through the one read that says so
//!   (`notices::Model::live_public_notices`). The end is exclusive: a notice
//!   whose end is exactly now is gone. "Now" is the app clock's, read once
//!   for the request (ADR 0010 point 7).
//! - **Order** (§7.14): `high`, `medium`, `low`, and within one priority the
//!   newest first, by id (`crate::domain::public_notices`).
//! - **A wrong row.** A notice whose link has neither of the two forms that a
//!   save accepts, such as a `javascript:` address, or whose end is after the
//!   year 9999, can only come from outside the admin. It is left out, so that
//!   one row does not take the others away, and logged once per row and process
//!   (`crate::controllers::row_warnings`), without the stored text, as the
//!   menu does with its items (`super::menu`). A row with a priority that the
//!   table's CHECK refuses (`crate::domain::public_notices::BrokenNotice`) is
//!   a `500` instead, whose log line names the row. So is an end that chrono
//!   cannot hold, such as PostgreSQL's `infinity`: the query itself fails on
//!   it, so its log line names no row.
//! - **No parameters.** Unknown query parameters are ignored (§2.1).
//! - **Not paged and not capped** (§10): only editors write notices, and one
//!   query reads the visible ones, however many there are.
//! - **Caching** is that of every public `200` (§9): `no-cache` and the weak
//!   `ETag` of the body, through `super::caching::cacheable_json`. That covers
//!   the end of a notice too, when no row changes: a client revalidates before
//!   every use, and the body without the notice has another tag, so the old
//!   one gets no `304` any more. An age or a `Last-Modified` would be wrong
//!   here, since the answer changes with the time alone.
//!
//! Without a visible notice the answer is `[]`, never a `404`.
//!
//! The operation's published names (docs/design/openapi-spike.md §3, rule
//! 2): the tag `notices`, the first segment of the path after `/api/v1`, and
//! the id `listNotices`.

use loco_rs::prelude::*;

use super::caching;
use crate::{
    app::clock,
    controllers::{
        error::HandlerResult,
        row_warnings::{RowWarning, RowWarnings, row_warnings},
    },
    domain::public_notices::{LeftOut, public_notices},
    dtos::v1::notices::Notice,
    models::notices,
};

/// The route of the notices (public-api.md §7.14), written in full, as every
/// `/api/v1` route is (docs/design/openapi-spike.md §3, rule 6).
pub const ROUTE: &str = "/api/v1/notices";

/// The table of the notices' warnings ([`RowWarning::table`]), whose kinds
/// are the names of `domain::public_notices::LeftOutReason`.
const NOTICES: &str = "notices";

/// The route of the notices, without a prefix, for `super::routes`, which
/// adds the layers of every `/api/v1` route.
#[must_use]
pub fn routes() -> Routes {
    // `Routes::get` records the verb directly, so the route table and the
    // route-coverage test see `GET` (recipe 3 step 5 of the project skill).
    Routes::new().get(ROUTE, list)
}

/// Logs the notices that the answer leaves out because their rows are wrong,
/// each the first time that the process sees it.
///
/// - `warnings`: the once-log of the row warnings.
/// - `left_out`: the notices, with what is wrong with each.
fn warn_left_out(warnings: &RowWarnings, left_out: &[LeftOut]) {
    for &LeftOut { id, reason } in left_out {
        let warning = RowWarning {
            table: NOTICES,
            id,
            kind: reason.as_str(),
        };
        if warnings.first(warning) {
            tracing::warn!(
                table = warning.table,
                id,
                reason = warning.kind,
                "a stored notice cannot be answered; leaving it out of the public notices"
            );
        }
    }
}

/// The notices of the home page.
///
/// The notices to show now, in the order to show them: by `priority`, `high`
/// before `medium` before `low`, and within one priority the newest first. A
/// notice is listed until its `visibleUntil`, and from that moment on it is
/// not; the answer changes then, and its `ETag` with it, although nobody
/// edited anything. A plain array, not paged; `[]` when there is nothing to
/// show. The endpoint takes no parameters.
// The doc comment above is published as the operation's summary (its first
// paragraph) and description (docs/design/openapi-spike.md §3, rule 5), so
// the Rust-only notes are here. `pub(crate)`: `PublicApi` in
// `super::openapi` lists it, and `routes` mounts it.
//
// Errors: a database failure, an end that chrono cannot hold, a row that the
// table's CHECK refuses and a missing clock or once-log are `500`s through
// `?`, logged by `crate::controllers::error`. `ctx` gives the database, the
// clock and the once-log.
#[utoipa::path(
    get,
    path = ROUTE,
    tag = "notices",
    operation_id = "listNotices",
    responses(
        (
            status = 200,
            description = "The notices to show now, the most urgent first; `[]` for none.",
            body = Vec<Notice>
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
    let warnings = row_warnings(&ctx)?;
    let now = clock(&ctx)?.now();
    let visible = notices::Model::live_public_notices(&ctx.db, now).await?;
    // The message names the row and the CHECK, never the notice's text.
    let public = public_notices(visible).map_err(|broken| Error::string(&broken.to_string()))?;
    warn_left_out(&warnings, &public.left_out);
    let answer: Vec<Notice> = public.notices.into_iter().map(Notice::from).collect();
    caching::cacheable_json(&answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::api_path::{ApiFamily, api_family};

    // The handler's answers are pinned by tests/requests/public_notices.rs
    // and the global suite; the document by the OpenAPI snapshot.

    #[test]
    fn the_route_is_the_published_path_under_the_public_api() {
        assert_eq!(ROUTE, "/api/v1/notices");
        assert_eq!(api_family(ROUTE), Some(ApiFamily::V1));
        let routes = routes();
        assert_eq!(routes.prefix, None);
        assert_eq!(routes.handlers.len(), 1);
        assert_eq!(routes.handlers[0].uri, ROUTE);
        assert_eq!(routes.handlers[0].actions, [axum::http::Method::GET]);
    }
}
