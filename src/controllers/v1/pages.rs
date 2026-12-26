//! `GET /api/v1/pages/{slug}`: one published information page (public-api.md
//! §6.9, §7.12; ADR 0018 §2.2, §2.6; parity PUB-11, PAGE-02).
//!
//! The answer is one [`Page`]. The rules, and where each comes from:
//!
//! - **The slug** (§2.5, DEC-14): any text, compared with the stored slugs
//!   byte for byte, so another letter case, an accent or a space at the end
//!   finds nothing, where backend2's collation found the page. There is no
//!   `400`: a slug that no page can have (over 191 characters, with U+0000,
//!   or bytes that are not UTF-8) is `404 not_found` before any query
//!   (`domain::v1_params::slug`), as one that no page has is after it.
//! - **Visibility** (§3): a page is answered only while it is published and
//!   not in the trash, the rule of `domain::public_pages`, which the model's
//!   finder `pages::Model::find_live_visible_by_slug` reads with. A hidden
//!   page, a trashed page and a missing slug answer the same
//!   `404 not_found`, so the answer never tells a hidden page from a missing
//!   one. A page in the trash may have the slug of a live page, which is then
//!   the one that is answered.
//! - **The name** is the page's title (§13, row 21). The internal note, which
//!   backend2 answered there, is not even read ([`pages::VisiblePageRow`]).
//! - **The template and the extras** are the constants `"page"` and `{}` of
//!   the wire types (ADR 0018 §2.6).
//! - **The body** goes through the read path of stored rich text,
//!   `ContentServing::serve_content` (editor.md §8.2, ADR 0013 §6, ADR 0108),
//!   never the raw column, as a post's does (`super::posts`): verbatim when
//!   its integrity tag verifies under the current policy, otherwise the
//!   sanitiser's copy, counted and logged there, or `""` when the sanitiser
//!   refuses the body, without the reason, which is the admin's (D97, D325).
//!   When the copy is needed and no sanitiser permit is free within
//!   `settings.rich_text.wait_secs`, the answer is `503 server_busy` with
//!   `Retry-After` (§8, ADR 0108 §2), never the unverified bytes. The row is
//!   read first, so no connection of the pool is held while the body waits.
//! - **Caching** is that of every public `200` (§9): `no-cache` and the weak
//!   `ETag` of the body (`super::caching::cacheable_json`), so an edit is
//!   answered on the next request.
//! - **Hashing on the executor.** Each answer checks the body's tag and
//!   hashes its JSON for the `ETag` on the async executor's thread, as the
//!   public post does, whose module documentation has the measurement and the
//!   reason to keep both there (editor.md §8.2). A page costs no more: the
//!   legacy pages are under the 64 KiB of their old column, about half a
//!   millisecond a pass at the measured rate, and a longer one takes the
//!   same path as a post of its length.
//! - **Counted** (§15): a `GET` that answers `200` or `304` is a read of the
//!   page, under its id, because an editor can change its slug. The handler
//!   only notes the page that it found on the [`AnsweredRecord`] of
//!   `super::read_count`, whose layer sees the final answer.
//!
//! The operation's published names (docs/design/openapi-spike.md §3, rule
//! 2): the tag `pages`, the first segment of the path after `/api/v1`, and
//! the id `getPage`.

use axum::extract::rejection::PathRejection;
use loco_rs::prelude::*;

use super::{caching, read_count::AnsweredRecord};
use crate::{
    controllers::{admin::content_serving, error::HandlerResult},
    domain::v1_params::{self, Rejection},
    dtos::v1::{
        error::{Error as PublicError, ErrorCode, server_busy_response},
        pages::{Page, PageExtras, PageTemplate},
    },
    models::pages,
};

/// The route of one page (public-api.md §7.12), written in full, as every
/// `/api/v1` route is (docs/design/openapi-spike.md §3, rule 6).
pub const ROUTE: &str = "/api/v1/pages/{slug}";

/// The routes of the pages, without a prefix, for `super::routes`, which
/// adds the layers of every `/api/v1` route.
#[must_use]
pub fn routes() -> Routes {
    // `Routes::get` records the verb directly, so the route table and the
    // route-coverage test see `GET` (recipe 3 step 5 of the project skill).
    Routes::new().get(ROUTE, show)
}

/// The wire form of a visible page (public-api.md §6.9).
///
/// - `row`: the page's row, read with the visibility rule.
/// - `content`: the body that the read path answered; a page always has a
///   body, so `None`, which the read path answers for a NULL body alone,
///   never comes, and reads as `""` like a post's (DEC-5a).
fn page(row: pages::VisiblePageRow, content: Option<String>) -> Page {
    Page {
        id: row.id,
        template: PageTemplate::Page,
        // §6.9, ADR 0018 §2.6: the title, never the internal note.
        name: row.title.clone(),
        title: row.title,
        slug: row.slug,
        content: content.unwrap_or_default(),
        extras: PageExtras {},
        seo_description: row.seo_description,
    }
}

/// One published information page: everything that the page shows.
///
/// The page is found by exactly its slug, the last part of its address on
/// the site: the letter case counts, and nothing is trimmed. Only a
/// published page is answered; any other slug, a hidden page's included,
/// answers `404`. The body is HTML that the server has sanitised, to be
/// shown as it is.
// The doc comment above is published as the operation's summary and
// description (docs/design/openapi-spike.md §3, rule 5), so the Rust-only
// notes are here. `pub(crate)`: `PublicApi` lists it, `routes` mounts it.
//
// Errors: a slug that no visible page has is `404`, answered here as the
// public `Error`, never as a `loco_rs::Error` (which Loco would log as a
// server failure). A database failure, a missing handle and a panicked
// sanitiser run are `500`s through `?`, logged by
// `crate::controllers::error`. The slug's documented form is no limit of the
// parameter: a text of any other form is a `404` too, never a `400` (§2.5).
#[utoipa::path(
    get,
    path = ROUTE,
    tag = "pages",
    operation_id = "getPage",
    params(
        (
            "slug" = String,
            Path,
            description = "The page's slug, compared exactly: lower-case ASCII letters, digits \
                           and hyphens. Any other text finds no page (`404`).",
            example = "beiskolazas"
        ),
    ),
    responses(
        (status = 200, description = "The page.", body = Page),
        (
            status = 404,
            description = "No published page has exactly this slug (`not_found`).",
            body = PublicError
        ),
        (
            status = 500,
            description = "A database failure or a bug; the body has no internal details.",
            body = PublicError
        ),
        (
            status = 503,
            description = "The server could not prepare the page's body in time \
                           (`server_busy`). Repeat the request after the seconds of \
                           `Retry-After`.",
            body = PublicError,
            headers(
                (
                    "Retry-After" = u64,
                    description = "The seconds to wait before the request is repeated."
                )
            )
        ),
    )
)]
#[debug_handler]
pub(crate) async fn show(
    State(ctx): State<AppContext>,
    slug: std::result::Result<Path<String>, PathRejection>,
    answered: AnsweredRecord,
) -> HandlerResult {
    // A path value that axum cannot decode into UTF-8 is no stored slug
    // either (`domain::v1_params`).
    let Ok(Path(raw)) = slug else {
        return Ok(PublicError::from(Rejection::Slug).into_response());
    };
    let slug = match v1_params::slug(&raw) {
        Ok(slug) => slug,
        Err(rejection) => return Ok(PublicError::from(rejection).into_response()),
    };
    // The handle first, so that a missing one is a 500 before any query.
    let serving = content_serving(&ctx)?;
    let row = match pages::Model::find_live_visible_by_slug(&ctx.db, slug).await {
        Ok(row) => row,
        Err(ModelError::EntityNotFound) => {
            return Ok(PublicError::new(ErrorCode::NotFound).into_response());
        }
        Err(error) => return Err(error.into()),
    };
    // For the read counter (§15), which waits for the final answer. A page
    // has no preview.
    answered.note(row.id, false);
    // The row is read: no connection is held while the body waits for the
    // sanitiser (ADR 0108 §2).
    let content = match serving
        .serve_content(&ctx.cache, &row.stored_body())
        .await?
    {
        // Only the body: a refusal's reason is the admin's (D325), and the
        // public site shows `""` for a refused body as for an empty one
        // (D97), so `refusal` stays here.
        Ok(served) => served.content,
        Err(busy) => return Ok(server_busy_response(busy.retry_after_secs)),
    };
    caching::cacheable_json(&page(row, content))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::domain::api_path::{ApiFamily, api_family};

    // The handler's answers are pinned by tests/requests/public_pages.rs and
    // the global suite; the document by the OpenAPI snapshot.

    fn row() -> pages::VisiblePageRow {
        pages::VisiblePageRow {
            id: 12,
            title: "Beiskolázás".to_owned(),
            slug: "beiskolazas".to_owned(),
            seo_description: Some("Rövid leírás.".to_owned()),
            content: "<p>Tárolt</p>".to_owned(),
            content_policy: None,
            content_mac: None,
        }
    }

    #[test]
    fn a_page_answers_its_row_with_the_served_body_and_the_constants() {
        // The body is the one that the read path served, never the row's.
        assert_eq!(
            page(row(), Some("<p>Kiszolgált</p>".to_owned())),
            Page {
                id: 12,
                template: PageTemplate::Page,
                name: "Beiskolázás".to_owned(),
                title: "Beiskolázás".to_owned(),
                slug: "beiskolazas".to_owned(),
                content: "<p>Kiszolgált</p>".to_owned(),
                extras: PageExtras {},
                seo_description: Some("Rövid leírás.".to_owned()),
            }
        );
        let bare = page(
            pages::VisiblePageRow {
                seo_description: None,
                ..row()
            },
            None,
        );
        assert_eq!((bare.content.as_str(), bare.seo_description), ("", None));
    }

    #[test]
    fn the_route_is_the_published_path_under_the_public_api() {
        assert_eq!(ROUTE, "/api/v1/pages/{slug}");
        assert_eq!(api_family(ROUTE), Some(ApiFamily::V1));
        let routes = routes();
        assert_eq!(routes.prefix, None);
        assert_eq!(routes.handlers.len(), 1);
        assert_eq!(routes.handlers[0].uri, ROUTE);
        assert_eq!(routes.handlers[0].actions, [axum::http::Method::GET]);
    }

    proptest! {
        #[test]
        fn the_name_is_always_the_title(title in any::<String>(), content in any::<String>()) {
            let answer = page(
                pages::VisiblePageRow { title: title.clone(), ..row() },
                Some(content.clone()),
            );
            prop_assert_eq!(&answer.name, &title);
            prop_assert_eq!(answer.title, title);
            prop_assert_eq!(answer.content, content);
        }
    }
}
