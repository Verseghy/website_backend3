//! `GET /api/v1/menu`: the menu of the information pages (public-api.md §6.8,
//! §7.11; ADR 0018 §3.5; parity PUB-10).
//!
//! The answer is an array of [`MenuItem`]s, the whole menu: the top-level
//! items, each with the items under it. The rules, and where each comes from:
//!
//! - **One query** (`menu_items::Model::live_public_menu`): every live item,
//!   with the slug of its page while the public API shows that page. So the
//!   tree and the slugs are of one moment, also while an editor moves items,
//!   and the menu's size never changes the number of queries.
//! - **Visibility** (§3, DEC-4b), the two levels and the order (§7.11) are
//!   the rules of `domain::public_menu`: an item in the trash, and a
//!   `page_link` whose page is hidden or in the trash, is left out with
//!   everything under it; siblings go by their position, then by their id.
//! - **A wrong row.** A live item that hangs below the second level, and one
//!   whose link does not have the form that a save asks of its kind, such as a
//!   `javascript:` address, can only come from outside the admin. Each is left
//!   out, so that one row does not take the menu away, and logged once per row
//!   and process (`crate::controllers::row_warnings`), without the stored
//!   text. A row that the table's CHECKs refuse
//!   (`domain::public_menu::BrokenItem`) is a `500` instead, whose log line
//!   names the row.
//! - **No parameters.** Unknown query parameters are ignored (§2.1).
//! - **Caching** is that of every public `200` (§9): `no-cache` and the weak
//!   `ETag` of the body (`super::caching::cacheable_json`), so an edit of the
//!   menu, or of a linked page's slug or state, is visible on the next
//!   request (ADR 0016: no server-side cache).
//!
//! An empty menu answers `[]`, never a `404`.
//!
//! The operation's published names (docs/design/openapi-spike.md §3, rule
//! 2): the tag `menu`, the first segment of the path after `/api/v1`, and the
//! id `getMenu`.

use loco_rs::prelude::*;

use super::caching;
use crate::{
    controllers::{
        error::HandlerResult,
        row_warnings::{RowWarning, RowWarnings, row_warnings},
    },
    domain::public_menu::{LeftOut, public_menu},
    dtos::v1::menu::MenuItem,
    models::menu_items,
};

/// The route of the menu (public-api.md §7.11), written in full, as every
/// `/api/v1` route is (docs/design/openapi-spike.md §3, rule 6).
pub const ROUTE: &str = "/api/v1/menu";

/// The table of the menu's warnings ([`RowWarning::table`]), whose kinds are
/// the names of `domain::public_menu::LeftOutReason`.
const MENU_ITEMS: &str = "menu_items";

/// The route of the menu, without a prefix, for `super::routes`, which adds
/// the layers of every `/api/v1` route.
#[must_use]
pub fn routes() -> Routes {
    // `Routes::get` records the verb directly, so the route table and the
    // route-coverage test see `GET` (recipe 3 step 5 of the project skill).
    Routes::new().get(ROUTE, show)
}

/// Logs the menu items that the answer leaves out because their rows are
/// wrong, each the first time that the process sees it.
///
/// - `warnings`: the once-log of the row warnings.
/// - `left_out`: the items, with what is wrong with each.
fn warn_left_out(warnings: &RowWarnings, left_out: &[LeftOut]) {
    for &LeftOut { id, reason } in left_out {
        let warning = RowWarning {
            table: MENU_ITEMS,
            id,
            kind: reason.as_str(),
        };
        if warnings.first(warning) {
            tracing::warn!(
                table = warning.table,
                id,
                reason = warning.kind,
                "a stored menu item cannot be answered; leaving it out of the public menu"
            );
        }
    }
}

/// The menu of the information pages.
///
/// The whole menu in one array: the top-level items in the order to show
/// them, each with the items under it in `children`. The menu has two levels.
/// An item that links an information page is listed only while the site shows
/// that page, and an item that is not listed takes the items under it with
/// it. An empty menu is `[]`. The endpoint takes no parameters.
// The doc comment above is published as the operation's summary (its first
// paragraph) and description (docs/design/openapi-spike.md §3, rule 5), so
// the Rust-only notes are here. `pub(crate)`: `PublicApi` in
// `super::openapi` lists it, and `routes` mounts it.
//
// Errors: a database failure, a row that the table's CHECKs refuse and a
// missing once-log are `500`s through `?`, logged by
// `crate::controllers::error`. `ctx` gives the database and the once-log.
#[utoipa::path(
    get,
    path = ROUTE,
    tag = "menu",
    operation_id = "getMenu",
    responses(
        (status = 200, description = "The menu.", body = Vec<MenuItem>),
        (
            status = 500,
            description = "A database failure or a bug; the body has no internal details.",
            body = crate::dtos::v1::error::Error
        ),
    )
)]
#[debug_handler]
pub(crate) async fn show(State(ctx): State<AppContext>) -> HandlerResult {
    let warnings = row_warnings(&ctx)?;
    let items = menu_items::Model::live_public_menu(&ctx.db).await?;
    // The message names the row and the CHECK, never the item's texts.
    let menu = public_menu(items).map_err(|broken| Error::string(&broken.to_string()))?;
    warn_left_out(&warnings, &menu.left_out);
    let answer: Vec<MenuItem> = menu.branches.into_iter().map(MenuItem::from).collect();
    caching::cacheable_json(&answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::api_path::{ApiFamily, api_family};

    // The handler's answers are pinned by tests/requests/public_menu.rs and
    // the global suite; the document by the OpenAPI snapshot.

    #[test]
    fn the_route_is_the_published_path_under_the_public_api() {
        assert_eq!(ROUTE, "/api/v1/menu");
        assert_eq!(api_family(ROUTE), Some(ApiFamily::V1));
        let routes = routes();
        assert_eq!(routes.prefix, None);
        assert_eq!(routes.handlers.len(), 1);
        assert_eq!(routes.handlers[0].uri, ROUTE);
        assert_eq!(routes.handlers[0].actions, [axum::http::Method::GET]);
    }
}
