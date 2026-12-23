//! The authors of the public read API (public-api.md §6.4, §7.4; parity
//! AUT-05, PUB-04): `GET /api/v1/authors/{id}`, one author, and
//! `GET /api/v1/authors/{id}/posts`, the author's published posts a page at a
//! time. The site's author page lists the second.
//!
//! What both share, and where it comes from:
//!
//! - **The id** (§2.5): ASCII digits from 1 to 2^53 − 1, checked before the
//!   database is asked; anything else is `400 invalid_id`.
//! - **Visibility** (§3): an author is answered only while it is not in the
//!   trash, through the live finder `authors::Model::find_live_by_id`. A
//!   trashed author and an id that no author has answer the same
//!   `404 not_found`, byte for byte, on both routes, so no answer tells that
//!   a trashed author exists. The author is asked for before its posts, so
//!   this also holds while posts still name a trashed author. The admin
//!   refuses such a delete (ADR 0011 §3); a row changed outside it can be so.
//! - **Caching** is that of every public `200` (§9): `no-cache` and the weak
//!   `ETag` of the body, through `super::caching::cacheable_json`.
//!
//! **One author** answers an [`Author`], made by the code that makes the
//! author of a post's detail (`super::posts::wire_author`): the id, the name,
//! the introduction and the absolute URL of the picture. Those four are all
//! that is public of the row; who wrote it and when, and its trash columns,
//! stay in the admin. A stored picture that names no file is `null`, with the
//! warning that the author's posts log for it too, once per process.
//!
//! **The author's posts** answer one [`PostList`], a page of the author's
//! visible posts by the code of `GET /api/v1/posts`: its paging parameters
//! `limit` and `before` with their refusals (§5, §7.1), its order, items and
//! page info (`super::posts::PostPages`), read as
//! [`VisibleList::Author`].
//!
//! - **The page info is the author's** (§5.4): `hasPreviousPage` says whether
//!   the author has an older published post, whatever other authors have.
//! - **An author without a published post**, drafts or not, is `200` with the
//!   empty page: the author exists.
//! - **A cursor is a position**, not a post of this author (§5.2): one that
//!   names another author's post, or a post that has since been unpublished,
//!   trashed or given to another author, gives the author's posts below it.
//! - **No `featured`** (DEC-8): it is ignored, like every parameter that the
//!   operation does not document (§2.1).
//! - **Four queries a page**, whatever its limit: the author, then the
//!   posts, their live authors and their live labels, as for every page of a
//!   post list. An empty page takes two, and a `404` one.
//!
//! **Errors** (§8): a refused parameter and a missing author are answered as
//! the public body with `Ok(...)`, so that Loco does not log a client's
//! mistake as a failure; a database failure, a missing handle and a stored
//! date that is no Budapest midnight stay errors (`?`), `500`s that
//! `crate::controllers::error` logs.
//!
//! The operations' published names (docs/design/openapi-spike.md §3, rule
//! 2): the tag `authors`, the first segment of the path after `/api/v1`, and
//! the ids `getAuthor` and `listAuthorPosts`.

use axum::extract::{RawQuery, rejection::PathRejection};
use loco_rs::prelude::*;

use super::{
    caching,
    media::public_media,
    posts::{PostPages, found, path_id, record_list_request, wire_author},
};
use crate::{
    controllers::{error::HandlerResult, row_warnings::row_warnings},
    dtos::v1::{
        authors::{Author, AuthorPath},
        error::{Error as PublicError, ErrorCode},
        posts::{PostList, PostPageQuery},
    },
    models::{authors, posts::VisibleList},
};

/// The route of one author (public-api.md §7.4), written in full, as every
/// `/api/v1` route is (docs/design/openapi-spike.md §3, rule 6).
pub const ROUTE: &str = "/api/v1/authors/{id}";

/// The route of an author's posts (public-api.md §7.4), written in full.
pub const POSTS_ROUTE: &str = "/api/v1/authors/{id}/posts";

/// The routes of the authors, without a prefix, for `super::routes`, which
/// adds the layers of every `/api/v1` route.
#[must_use]
pub fn routes() -> Routes {
    // `Routes::get` records the verb directly, so the route table and the
    // route-coverage test see `GET` (recipe 3 step 5 of the project skill).
    Routes::new()
        .get(ROUTE, show)
        .get(POSTS_ROUTE, author_posts)
}

/// One author: the name, the introduction and the picture.
///
/// Only an author that the site shows is answered; any other id answers
/// `404`. The author's posts are at `/api/v1/authors/{id}/posts`. The
/// picture's URL is absolute and percent-encoded.
// The doc comment above is published as the operation's summary (its first
// paragraph) and description (docs/design/openapi-spike.md §3, rule 5), so
// the Rust-only notes are here. `pub(crate)`: `PublicApi` in
// `super::openapi` lists it, and `routes` mounts it.
#[utoipa::path(
    get,
    path = ROUTE,
    tag = "authors",
    operation_id = "getAuthor",
    params(AuthorPath),
    responses(
        (status = 200, description = "The author.", body = Author),
        (
            status = 400,
            description = "The id is not a positive integer up to 2^53 − 1 (`invalid_id`).",
            body = PublicError
        ),
        (
            status = 404,
            description = "No author has the id (`not_found`).",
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
pub(crate) async fn show(
    State(ctx): State<AppContext>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let id = match path_id(id) {
        Ok(id) => id,
        Err(rejection) => return Ok(PublicError::from(rejection).into_response()),
    };
    // The handles first, so that a missing one is a 500 before any query.
    let media = public_media(&ctx)?;
    let warnings = row_warnings(&ctx)?;
    let Some(author) = found(authors::Model::find_live_by_id(&ctx.db, id).await)? else {
        return Ok(PublicError::new(ErrorCode::NotFound).into_response());
    };
    caching::cacheable_json(&wire_author(&media.base, &warnings, None, author))
}

/// The published posts of one author, a page at a time.
///
/// The posts that are published under the author, the newest first: by
/// date, and on one date the post with the higher id first, each with the
/// fields of its card, as `/api/v1/posts` lists them. A page holds at most
/// `limit` posts. For the next, older page, send the page's
/// `pageInfo.endCursor` back as `before`, percent-encoded (`#` is `%23`),
/// with the same `limit`: `pageInfo.hasPreviousPage` is `true` while older
/// posts of the author follow and `false` on the author's last page. An author
/// without a published post, and a page with no post left, answer
/// `{"items": [], "pageInfo": {"endCursor": null, "hasPreviousPage": false}}`;
/// an id for which `/api/v1/authors/{id}` answers `404` answers `404` here
/// too. Media URLs are absolute and percent-encoded.
// The doc comment above is published as the operation's summary and
// description (docs/design/openapi-spike.md §3, rule 5), so the Rust-only
// notes are here. `pub(crate)`: `PublicApi` lists it, `routes` mounts it.
#[utoipa::path(
    get,
    path = POSTS_ROUTE,
    tag = "authors",
    operation_id = "listAuthorPosts",
    params(AuthorPath, PostPageQuery),
    responses(
        (status = 200, description = "One page of the author's posts.", body = PostList),
        (
            status = 400,
            description = "The id is not a positive integer up to 2^53 − 1 (`invalid_id`), \
                           `limit` is not an integer from 1 to 100 (`invalid_limit`), or \
                           `before` cannot be read as a cursor (`invalid_cursor`). The first \
                           of them, in this order, is reported.",
            body = PublicError
        ),
        (
            status = 404,
            description = "No author has the id (`not_found`).",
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
pub(crate) async fn author_posts(
    State(ctx): State<AppContext>,
    id: std::result::Result<Path<String>, PathRejection>,
    RawQuery(raw): RawQuery,
) -> HandlerResult {
    let (id, paging) = match record_list_request(id, raw.as_deref()) {
        Ok(request) => request,
        Err(rejection) => return Ok(PublicError::from(rejection).into_response()),
    };
    // The handles first, so that a missing one is a 500 before any query.
    let pages = PostPages::of(&ctx)?;
    // Before the posts: an author in the trash is a `404` even while posts
    // still name it (§3, §7.4).
    if found(authors::Model::find_live_by_id(&ctx.db, id).await)?.is_none() {
        return Ok(PublicError::new(ErrorCode::NotFound).into_response());
    }
    pages.answer(&ctx.db, VisibleList::Author(id), paging).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::api_path::{ApiFamily, api_family};

    // The handlers' answers are pinned by tests/requests/public_authors.rs
    // and the global suite, what they share with the post list by the tests
    // of `super::super::posts`, and the document by the OpenAPI snapshot.

    #[test]
    fn the_routes_are_the_published_paths_under_the_public_api() {
        assert_eq!(ROUTE, "/api/v1/authors/{id}");
        assert_eq!(POSTS_ROUTE, "/api/v1/authors/{id}/posts");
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
                (ROUTE, vec![axum::http::Method::GET]),
                (POSTS_ROUTE, vec![axum::http::Method::GET]),
            ]
        );
        for route in [ROUTE, POSTS_ROUTE] {
            assert_eq!(api_family(route), Some(ApiFamily::V1), "{route}");
        }
    }
}
