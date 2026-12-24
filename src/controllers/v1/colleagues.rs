//! `GET /api/v1/colleagues`: the school's staff, „munkatársak” (public-api.md
//! §6.10, §7.13; ADR 0020 §4; parity COL-06, PUB-12).
//!
//! The answer is an array of [`Colleague`]s, every colleague that is not in
//! the trash, in one flat list. The rules, and where each comes from:
//!
//! - **One query** (`colleagues::Model::live_in_public_order`), which leaves
//!   the trash out (§3) and sorts: by name in the Hungarian alphabet without
//!   one leading `Dr. `, and equal names by id, ascending. PostgreSQL sorts
//!   by the expression that the admin's list sorts by
//!   (`domain::colleagues::NAME_SORT`), so no second rule of the order is
//!   written here or in the domain. The name is answered as stored, its
//!   `Dr. ` included.
//! - **No grouping and no paging.** The page puts each colleague under the
//!   heading of its `category` (§6.10); the whole list is a few dozen rows.
//! - **The free texts** are answered as stored, their line breaks included:
//!   the page splits the awards on them. An absent text and an empty one are
//!   `null` (§2.1).
//! - **The photo** is an absolute media URL (§2.3). A stored value that names
//!   no file is `null`, with one warning per row and process
//!   (`crate::controllers::row_warnings`, DEC-5d), as an author's picture is.
//!   Whether the file is on the volume is not asked.
//! - **The category** is one of the five codes, 0 to 4, because the site
//!   throws on another. The table's CHECK (`colleagues_category_known`)
//!   refuses any other, so a row that holds one is a broken database: a `500`
//!   whose log line names the row, as the menu answers a row that its CHECKs
//!   refuse (`super::menu`).
//! - **Personal data.** The eight members of [`Colleague`] are what the
//!   school's staff page shows. No audit column, version or trash state is
//!   answered (ADR 0005).
//! - **No parameters.** Unknown query parameters are ignored (§2.1).
//! - **Caching** is that of every public `200` (§9): `no-cache` and the weak
//!   `ETag` of the body (`super::caching::cacheable_json`), so an edit is
//!   visible on the next request (ADR 0016: no server-side cache).
//!
//! No colleague at all answers `[]`, never a `404`.
//!
//! The operation's published names (docs/design/openapi-spike.md §3, rule
//! 2): the tag `colleagues`, the first segment of the path after `/api/v1`,
//! and the id `listColleagues`.

use loco_rs::prelude::*;

use super::{caching, media::public_media, posts::image_url};
use crate::{
    controllers::{
        error::HandlerResult,
        row_warnings::{RowWarning, RowWarnings, row_warnings},
    },
    domain::{base_url::BaseUrl, media_rules::EntityImageFolder, public_posts::public_description},
    dtos::v1::colleagues::Colleague,
    models::colleagues,
};

/// The route of the colleagues (public-api.md §7.13), written in full, as
/// every `/api/v1` route is (docs/design/openapi-spike.md §3, rule 6).
pub const ROUTE: &str = "/api/v1/colleagues";

/// The table of the colleagues' warnings ([`RowWarning::table`]).
const COLLEAGUES: &str = "colleagues";

/// The kind of the warning about a photo that names no file
/// ([`RowWarning::kind`]), apart from the admin's
/// (`crate::controllers::row_warnings::ADMIN_IMAGE`).
const IMAGE: &str = "image";

/// The route of the colleagues, without a prefix, for `super::routes`, which
/// adds the layers of every `/api/v1` route.
#[must_use]
pub fn routes() -> Routes {
    // `Routes::get` records the verb directly, so the route table and the
    // route-coverage test see `GET` (recipe 3 step 5 of the project skill).
    Routes::new().get(ROUTE, list)
}

/// The wire form of one free text: `None` (`null`) for none or an empty one,
/// the stored text, line breaks included, otherwise (public-api.md §2.1).
///
/// - `stored`: the column's value, `None` when it is NULL.
fn free_text(stored: Option<&str>) -> Option<String> {
    public_description(stored).map(str::to_owned)
}

/// The wire form of a colleague: the eight members of public-api.md §6.10,
/// which are all that is public of the stored row.
///
/// - `base`: `media.public_base_url`.
/// - `warnings`: the once-log of the row warnings, for a photo that names no
///   file.
/// - `colleague`: the live colleague.
///
/// # Errors
///
/// An internal error for a stored category that is none of the five
/// (`colleagues::UnknownCategory`), which the table's CHECK keeps out of the
/// column.
fn wire_colleague(
    base: &BaseUrl,
    warnings: &RowWarnings,
    colleague: colleagues::Model,
) -> Result<Colleague> {
    let category = colleague.stored_category()?.code();
    let image = image_url(
        base,
        warnings,
        None,
        RowWarning {
            table: COLLEAGUES,
            id: colleague.id,
            kind: IMAGE,
        },
        EntityImageFolder::ColleagueImages,
        colleague.image.as_deref(),
    );
    Ok(Colleague {
        id: colleague.id,
        jobs: free_text(colleague.jobs.as_deref()),
        subjects: free_text(colleague.subjects.as_deref()),
        roles: free_text(colleague.roles.as_deref()),
        awards: free_text(colleague.awards.as_deref()),
        name: colleague.name,
        image,
        category,
    })
}

/// The school's staff.
///
/// Every colleague in one array, not grouped: `category` says under which
/// heading of the staff page each one belongs. The order is that of the names
/// in the Hungarian alphabet, where a leading `Dr. ` does not count (the
/// answered name keeps it), and colleagues of the same name go by id. Without
/// a colleague the answer is `[]`. Photo URLs are absolute and
/// percent-encoded. The endpoint takes no parameters.
// The doc comment above is published as the operation's summary (its first
// paragraph) and description (docs/design/openapi-spike.md §3, rule 5), so
// the Rust-only notes are here. `pub(crate)`: `PublicApi` in
// `super::openapi` lists it, and `routes` mounts it.
//
// Errors: a database failure, a category that the table's CHECK refuses and a
// missing handle are `500`s through `?`, logged by
// `crate::controllers::error`. `ctx` gives the database, the media base and
// the once-log.
#[utoipa::path(
    get,
    path = ROUTE,
    tag = "colleagues",
    operation_id = "listColleagues",
    responses(
        (
            status = 200,
            description = "The colleagues, in the order of their names.",
            body = Vec<Colleague>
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
    // whether or not a colleague has a photo.
    let media = public_media(&ctx)?;
    let warnings = row_warnings(&ctx)?;
    let answer = colleagues::Model::live_in_public_order(&ctx.db)
        .await?
        .into_iter()
        .map(|colleague| wire_colleague(&media.base, &warnings, colleague))
        .collect::<Result<Vec<Colleague>>>()?;
    caching::cacheable_json(&answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::api_path::{ApiFamily, api_family};

    // The handler's answers are pinned by tests/requests/public_colleagues.rs
    // and the global suite; the document by the OpenAPI snapshot.

    #[test]
    fn the_route_is_the_published_path_under_the_public_api() {
        assert_eq!(ROUTE, "/api/v1/colleagues");
        assert_eq!(api_family(ROUTE), Some(ApiFamily::V1));
        let routes = routes();
        assert_eq!(routes.prefix, None);
        assert_eq!(routes.handlers.len(), 1);
        assert_eq!(routes.handlers[0].uri, ROUTE);
        assert_eq!(routes.handlers[0].actions, [axum::http::Method::GET]);
    }

    #[test]
    fn an_absent_and_an_empty_free_text_are_null_and_line_breaks_stay() {
        assert_eq!(free_text(None), None);
        assert_eq!(free_text(Some("")), None);
        // As stored, whatever ends its lines (§7.13).
        for text in ["Első díj\nMásodik díj", "Első díj\r\nMásodik díj", " "] {
            assert_eq!(free_text(Some(text)).as_deref(), Some(text));
        }
    }
}
