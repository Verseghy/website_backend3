//! The labels of the public read API (public-api.md §6.4, §7.5; parity
//! LBL-05, PUB-05): `GET /api/v1/labels/{id}`, one label, and
//! `GET /api/v1/labels/{id}/posts`, the published posts that carry it a page
//! at a time. The site's label page lists the second.
//!
//! Both follow the rules of the author routes, "posts carrying the label" in
//! place of "posts of the author" (§7.5), and share their code
//! (`super::posts`); `super::authors` says where each rule comes from. What a
//! label adds:
//!
//! - **Visibility** (§3): a label is answered only while it is not in the
//!   trash, through the live finder `labels::Model::find_live_by_id`. Unlike
//!   an author, a label goes to the trash while posts carry it, and they keep
//!   their links (ADR 0011 §3, parity LBL-04), so the label is asked for
//!   before its posts, and only that makes both routes `404`. The answer is
//!   that of an id that no label has, byte for byte.
//! - **Merged labels.** The legacy import merges labels with equal names into
//!   one (data-migration.md §8.1, D8). The ids that it merged away are no
//!   labels of backend3, so they are `404` on both routes, and no answer
//!   leads to the label that was kept (research: DECISIONS R9 (D13)).
//! - **One label** answers a [`Label`], made by the code that makes the
//!   labels of a post (`super::posts::wire_label`): the id, the name and the
//!   colour, and nothing else of the row. It needs no handle, because a label
//!   has no picture and no value that could be unusable.
//! - **The label's posts** are read as [`VisibleList::Label`]: each visible
//!   post that carries the label, once, whatever other labels it carries. The
//!   page info is the label's (§5.4), so a label with one post has no older
//!   one, and a cursor is a position (§5.2) also when its post does not carry
//!   the label, or no longer does.
//!
//! The operations' published names (docs/design/openapi-spike.md §3, rule
//! 2): the tag `labels`, the first segment of the path after `/api/v1`, and
//! the ids `getLabel` and `listLabelPosts`.

use axum::extract::{RawQuery, rejection::PathRejection};
use loco_rs::prelude::*;

use super::{
    caching,
    posts::{PostPages, found, path_id, record_list_request, wire_label},
};
use crate::{
    controllers::error::HandlerResult,
    dtos::v1::{
        error::{Error as PublicError, ErrorCode},
        labels::{Label, LabelPath},
        posts::{PostList, PostPageQuery},
    },
    models::{labels, posts::VisibleList},
};

/// The route of one label (public-api.md §7.5), written in full, as every
/// `/api/v1` route is (docs/design/openapi-spike.md §3, rule 6).
pub const ROUTE: &str = "/api/v1/labels/{id}";

/// The route of a label's posts (public-api.md §7.5), written in full.
pub const POSTS_ROUTE: &str = "/api/v1/labels/{id}/posts";

/// The routes of the labels, without a prefix, for `super::routes`, which
/// adds the layers of every `/api/v1` route.
#[must_use]
pub fn routes() -> Routes {
    // `Routes::get` records the verb directly, so the route table and the
    // route-coverage test see `GET` (recipe 3 step 5 of the project skill).
    Routes::new().get(ROUTE, show).get(POSTS_ROUTE, label_posts)
}

/// One label: its name and the colour of its chip.
///
/// Only a label that the site shows is answered; any other id answers `404`.
/// The posts that carry the label are at `/api/v1/labels/{id}/posts`.
// The doc comment above is published as the operation's summary (its first
// paragraph) and description (docs/design/openapi-spike.md §3, rule 5), so
// the Rust-only notes are here. `pub(crate)`: `PublicApi` in
// `super::openapi` lists it, and `routes` mounts it.
//
// Errors, here and in `label_posts` (§8): a refused parameter and a missing
// label are answered as the public body with `Ok(...)`, so that Loco does not
// log a client's mistake as a failure; a database failure stays an error
// (`?`), a `500` that `crate::controllers::error` logs.
#[utoipa::path(
    get,
    path = ROUTE,
    tag = "labels",
    operation_id = "getLabel",
    params(LabelPath),
    responses(
        (status = 200, description = "The label.", body = Label),
        (
            status = 400,
            description = "The id is not a positive integer up to 2^53 − 1 (`invalid_id`).",
            body = PublicError
        ),
        (
            status = 404,
            description = "No label has the id (`not_found`).",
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
    let Some(label) = found(labels::Model::find_live_by_id(&ctx.db, id).await)? else {
        return Ok(PublicError::new(ErrorCode::NotFound).into_response());
    };
    caching::cacheable_json(&wire_label(label))
}

/// The published posts that carry one label, a page at a time.
///
/// The posts that carry the label, the newest first: by date, and on one
/// date the post with the higher id first, each with the fields of its card,
/// as `/api/v1/posts` lists them, its other labels included. A page holds at
/// most `limit` posts. For the next, older page, send the page's
/// `pageInfo.endCursor` back as `before`, percent-encoded (`#` is `%23`),
/// with the same `limit`: `pageInfo.hasPreviousPage` is `true` while older
/// posts with the label follow and `false` on the label's last page. A label
/// that no published post carries, and a page with no post left, answer
/// `{"items": [], "pageInfo": {"endCursor": null, "hasPreviousPage": false}}`;
/// an id for which `/api/v1/labels/{id}` answers `404` answers `404` here
/// too. Media URLs are absolute and percent-encoded.
// The doc comment above is published as the operation's summary and
// description (docs/design/openapi-spike.md §3, rule 5), so the Rust-only
// notes are here. `pub(crate)`: `PublicApi` lists it, `routes` mounts it.
#[utoipa::path(
    get,
    path = POSTS_ROUTE,
    tag = "labels",
    operation_id = "listLabelPosts",
    params(LabelPath, PostPageQuery),
    responses(
        (status = 200, description = "One page of the label's posts.", body = PostList),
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
            description = "No label has the id (`not_found`).",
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
pub(crate) async fn label_posts(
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
    // Before the posts, which keep their links to a label in the trash.
    let label = labels::Model::find_live_by_id(&ctx.db, id).await;
    pages
        .answer_under(&ctx.db, label, VisibleList::Label(id), paging)
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::api_path::{ApiFamily, api_family};

    // The handlers' answers are pinned by tests/requests/public_labels.rs
    // and the global suite, what they share with the post list by the tests
    // of `super::super::posts`, and the document by the OpenAPI snapshot.

    #[test]
    fn the_routes_are_the_published_paths_under_the_public_api() {
        assert_eq!(ROUTE, "/api/v1/labels/{id}");
        assert_eq!(POSTS_ROUTE, "/api/v1/labels/{id}/posts");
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
