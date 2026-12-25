//! `GET /api/v1/banners`: the partner banners of the home page
//! (public-api.md §6.12, §7.15; ADR 0019 §5, ADR 0082; parity NEW-02).
//!
//! The answer is an array of [`Banner`]s. The rules, and where each comes
//! from:
//!
//! - **Visibility** (§3): the live banners whose `visible` flag is set,
//!   through the one read that says so
//!   (`banners::Model::live_public_banners`).
//! - **Order** (§7.15): the editors', by position and then by id
//!   (`crate::domain::public_banners`). „Fel” and „Le” in the admin change
//!   it, and so the next answer.
//! - **The image** is an absolute URL (§2.3) on the base that
//!   `super::media::public_media` hands over.
//! - **A wrong row.** A banner whose link has neither of the two forms that a
//!   save accepts, such as a `javascript:` address, whose alternative text is
//!   empty, or whose image names no file of the media library, can only come
//!   from outside the admin. It is left out, so that one row does not take
//!   the others away, and logged once per row and process
//!   (`crate::controllers::row_warnings`), without the stored text, as the
//!   menu does with its items (`super::menu`). A row that the table's CHECKs
//!   refuse (`crate::domain::public_banners::BrokenBanner`) is a `500`
//!   instead, whose log line names the row.
//! - **No parameters.** Unknown query parameters are ignored (§2.1).
//! - **Not paged and not capped** (§10): only editors enter banners, and one
//!   query reads the visible ones, however many there are.
//! - **Caching** is that of every public `200` (§9): `no-cache` and the weak
//!   `ETag` of the body (`super::caching::cacheable_json`), so a save, a
//!   move or a delete of a banner is visible on the next request (ADR 0016:
//!   no server-side cache).
//!
//! Without a visible banner the answer is `[]`, never a `404`.
//!
//! The operation's published names (docs/design/openapi-spike.md §3, rule
//! 2): the tag `banners`, the first segment of the path after `/api/v1`, and
//! the id `listBanners`.

use loco_rs::prelude::*;

use super::{caching, media::public_media};
use crate::{
    controllers::{
        error::HandlerResult,
        row_warnings::{RowWarning, RowWarnings, row_warnings},
    },
    domain::public_banners::{LeftOut, public_banners},
    dtos::v1::banners::Banner,
    models::banners,
};

/// The route of the banners (public-api.md §7.15), written in full, as every
/// `/api/v1` route is (docs/design/openapi-spike.md §3, rule 6).
pub const ROUTE: &str = "/api/v1/banners";

/// The table of the banners' warnings ([`RowWarning::table`]), whose kinds
/// are the names of `domain::public_banners::LeftOutReason`.
const BANNERS: &str = "banners";

/// The route of the banners, without a prefix, for `super::routes`, which
/// adds the layers of every `/api/v1` route.
#[must_use]
pub fn routes() -> Routes {
    // `Routes::get` records the verb directly, so the route table and the
    // route-coverage test see `GET` (recipe 3 step 5 of the project skill).
    Routes::new().get(ROUTE, list)
}

/// Logs the banners that the answer leaves out because their rows are wrong,
/// each the first time that the process sees it.
///
/// - `warnings`: the once-log of the row warnings.
/// - `left_out`: the banners, with what is wrong with each.
fn warn_left_out(warnings: &RowWarnings, left_out: &[LeftOut]) {
    for &LeftOut { id, reason } in left_out {
        let warning = RowWarning {
            table: BANNERS,
            id,
            kind: reason.as_str(),
        };
        if warnings.first(warning) {
            tracing::warn!(
                table = warning.table,
                id,
                reason = warning.kind,
                "a stored banner cannot be answered; leaving it out of the public banners"
            );
        }
    }
}

/// The partner banners of the home page.
///
/// The banners to show, in the order to show them, which the school's editors
/// choose. A plain array, not paged; `[]` when there is none to show. The
/// endpoint takes no parameters.
// The doc comment above is published as the operation's summary (its first
// paragraph) and description (docs/design/openapi-spike.md §3, rule 5), so
// the Rust-only notes are here. `pub(crate)`: `PublicApi` in
// `super::openapi` lists it, and `routes` mounts it.
//
// Errors: a database failure, a row that the table's CHECKs refuse and a
// missing media handle or once-log are `500`s through `?`, logged by
// `crate::controllers::error`. `ctx` gives the database, the media base and
// the once-log; both handles are read first, so a context without one fails
// whatever the table holds.
#[utoipa::path(
    get,
    path = ROUTE,
    tag = "banners",
    operation_id = "listBanners",
    responses(
        (
            status = 200,
            description = "The banners to show, in the editors' order; `[]` for none.",
            body = Vec<Banner>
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
    let media = public_media(&ctx)?;
    let warnings = row_warnings(&ctx)?;
    let visible = banners::Model::live_public_banners(&ctx.db).await?;
    // The message names the row and the CHECK, never the banner's texts.
    let public = public_banners(&media.base, visible)
        .map_err(|broken| Error::string(&broken.to_string()))?;
    warn_left_out(&warnings, &public.left_out);
    let answer: Vec<Banner> = public.banners.into_iter().map(Banner::from).collect();
    caching::cacheable_json(&answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::api_path::{ApiFamily, api_family};

    // The handler's answers are pinned by tests/requests/public_banners.rs
    // and the global suite; the document by the OpenAPI snapshot.

    #[test]
    fn the_route_is_the_published_path_under_the_public_api() {
        assert_eq!(ROUTE, "/api/v1/banners");
        assert_eq!(api_family(ROUTE), Some(ApiFamily::V1));
        let routes = routes();
        assert_eq!(routes.prefix, None);
        assert_eq!(routes.handlers.len(), 1);
        assert_eq!(routes.handlers[0].uri, ROUTE);
        assert_eq!(routes.handlers[0].actions, [axum::http::Method::GET]);
    }
}
