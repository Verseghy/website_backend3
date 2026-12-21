//! `GET /api/v1/posts/{id}`: one published post with everything its page
//! shows (public-api.md §6.2, §7.3; parity POS-H02, POS-H17, POS-H18,
//! PUB-03).
//!
//! The answer is one [`PostDetail`]. The rules, and where each comes from:
//!
//! - **The id** (§2.5): ASCII digits from 1 to 2^53 − 1, leading zeros
//!   allowed, checked by `domain::v1_params::id` before any query; anything
//!   else is `400 invalid_id` (§8).
//! - **Visibility** (§3): a post is answered only while it is published and
//!   not in the trash, the rule of `domain::public_posts`, which the model's
//!   finder `posts::Model::find_live_visible_by_id` reads with. A draft, a
//!   trashed post and a missing id answer the same `404 not_found`, so the
//!   answer never tells a draft from a missing post.
//! - **No preview yet.** §7.3's `token`, the draft preview, comes with its
//!   own slice. Until then the operation does not document it, and a `token`
//!   is an unknown parameter that the handler ignores (§2.1), as every
//!   other unknown parameter is: a draft is never answered, and a published
//!   post is answered with or without one. The second is a known gap
//!   against §3 and §7.3 ("A published post is never returned when a token
//!   is given"), which the preview's slice closes with its token rows. It
//!   is not closed here by answering `404` to every `token`: the global
//!   suite (`tests/support/public_samples.rs`) checks each parameter that an
//!   operation documents through a value that the route accepts, which no
//!   `token` is before drafts are served, and sends `token` as an unknown
//!   parameter to every operation that does not document it.
//! - **The body** goes through the read path of stored rich text,
//!   `ContentServing::serve_content` (editor.md §8.2, ADR 0013 §6, ADR 0108),
//!   never the raw column: a body whose integrity tag verifies under the
//!   current policy goes out verbatim, any other (a row changed outside the
//!   write service, an older policy) as the sanitiser's copy, counted and
//!   logged there, or as `""` when the sanitiser refuses it. The reason of a
//!   refusal (`ServedBody::refusal`), which the admin's edit read sends, is
//!   not public: the site shows an empty body either way (D97). A post
//!   without a body (NULL, as in 28 published legacy posts) answers `""`
//!   (DEC-5a, parity POS-H18). When the copy is needed and no sanitiser
//!   permit is free within `settings.rich_text.wait_secs`, the answer is
//!   `503 server_busy` with `Retry-After` (§8, ADR 0108 §2), never the
//!   unverified bytes. The rows are read first, so no connection of the pool
//!   is held while the body waits for a permit.
//! - **The labels** are the post's live labels, the highest id first (parity
//!   POS-H17), through `labels::Model::find_live_of_posts`, which leaves a
//!   label in the trash out while the post keeps its link (ADR 0011 §3,
//!   parity LBL-04, LBL-05). It reads a whole page of posts in one query, so
//!   the lists use it too.
//! - **The author** is the post's live author (§3, DEC-5e). A published
//!   post always has one: the admin requires it, the table's CHECK backs it,
//!   and an author's delete is refused while posts have it. A row that
//!   breaks that anyway (an author trashed outside the admin) answers
//!   `author: null` with a warning, as §3 filters the trash on every table.
//! - **Media URLs** are absolute (§2.3, parity MEDIA-02):
//!   `{media.public_base_url}/{disk}/{path}`, each segment percent-encoded
//!   (`domain::public_media`), from the handle that `App::after_context`
//!   stores (`super::media::PublicMedia`). A stored image value that names
//!   no file (one that `media_rules::relative_segments` refuses) answers
//!   `null` (or is left out of the gallery) with a warning, never a
//!   directory URL (DEC-5d), and a gallery that is no array of strings
//!   answers `[]` with a warning (DEC-5f): one bad value never fails the
//!   post.
//! - **Warnings** about such stored values go through the once-log of
//!   `crate::controllers::row_warnings`, which the admin shares: each is
//!   logged the first time that the process answers it, per row and kind
//!   (the post's index image or gallery, the author's picture on the
//!   author's row, a missing or trashed author), so a client that repeats
//!   the request cannot fill the log with it. No warning repeats a stored
//!   value.
//! - **The date** is the calendar day of the stored Budapest midnight
//!   (`CalendarDate`, ADR 0010). A published post always has one (the
//!   table's CHECK); a row without one, or with a date that is no midnight,
//!   is a defect in the stored data and answers `500`, logged with the
//!   post's id, rather than a guessed day.
//! - **Caching** is that of every public `200` (§9): `no-cache` and the weak
//!   `ETag` of the body (`super::caching::cacheable_json`). The copy of a
//!   body that does not verify may come from Loco's in-memory cache for up
//!   to 60 seconds, keyed by the stored body's hash (ADR 0108), so an edit
//!   is still answered on the next request.
//! - **Hashing on the executor.** Every read checks the body's tag (one
//!   HMAC-SHA256 pass), and every `200` hashes its whole JSON for the `ETag`
//!   (one SHA-256 pass), both on the async executor's thread. Measured for
//!   this route on a CPU without SHA instructions, in a release build: about
//!   1.2 ms a pass for 150 KB, 9 ms for 1 MiB and 32 ms for 4 MiB, the same
//!   for both hashes (ADR 0108's follow-up). The tag check stays where it
//!   is: it is at most half of the hashing that each answer already does on
//!   the executor, and the compression of the answer costs more than both.
//!   A blocking thread for the tag alone would add a hand-over to every
//!   read and leave the larger part of the work where it is; a route that
//!   serves large bodies often moves the check, the `ETag` and the
//!   compression together. editor.md §8.2 records the same.
//!
//! The operation's published names (docs/design/openapi-spike.md §3, rule
//! 2): the tag `posts`, the first segment of the path after `/api/v1`, and
//! the id `getPost`.

use axum::extract::rejection::PathRejection;
use loco_rs::prelude::*;

use super::{caching, media::public_media};
use crate::{
    controllers::{
        admin::content_serving,
        error::HandlerResult,
        row_warnings::{RowWarning, RowWarnings, row_warnings},
    },
    domain::{
        base_url::BaseUrl,
        media_rules::EntityImageFolder,
        public_media::entity_media_url,
        public_posts::{GalleryProblem, gallery, public_description},
        v1_params::{self, Rejection},
    },
    dtos::{
        shared::CalendarDate,
        v1::{
            authors::Author,
            error::{Error as PublicError, ErrorCode, server_busy_response},
            labels::Label,
            posts::PostDetail,
        },
    },
    models::{authors, labels, posts},
};

/// The route of one post (public-api.md §7.3), written in full, as every
/// `/api/v1` route is (docs/design/openapi-spike.md §3, rule 6).
pub const ROUTE: &str = "/api/v1/posts/{id}";

/// The routes of the posts, without a prefix, for `super::routes`, which
/// adds the layers of every `/api/v1` route.
#[must_use]
pub fn routes() -> Routes {
    // `Routes::get` records the verb directly, so the route table and the
    // route-coverage test see `GET` (recipe 3 step 5 of the project skill).
    Routes::new().get(ROUTE, show)
}

/// The table of a post's own warnings ([`RowWarning::table`]).
const POSTS: &str = "posts";

/// The table of the warning about an author's picture, which is the
/// author's row, so that it is logged once for all of the author's posts.
const AUTHORS: &str = "authors";

/// The kinds of warning that a post's answer logs, once per row and
/// process ([`RowWarning::kind`]; `crate::controllers::row_warnings`).
mod kind {
    /// The post's index image names no file.
    pub(super) const INDEX_IMAGE: &str = "index_image";
    /// The post's gallery is no array of strings (DEC-5f).
    pub(super) const GALLERY_NOT_AN_ARRAY: &str = "gallery_not_an_array";
    /// Entries of the post's gallery name no file (DEC-5d).
    pub(super) const GALLERY_ENTRY: &str = "gallery_entry";
    /// The author's picture names no file; on the author's row.
    pub(super) const AUTHOR_IMAGE: &str = "image";
    /// The post has no author, which `posts_published_has_author` rules out.
    pub(super) const NO_AUTHOR: &str = "no_author";
    /// The post's author is in the trash or gone.
    pub(super) const AUTHOR_TRASHED: &str = "author_trashed";
}

/// The absolute URL of a stored entity image, or `None` when the value
/// names no file (public-api.md §2.3, DEC-5d), with a warning that names
/// the post and the row the value is stored on, the first time the process
/// meets it.
///
/// - `base`: `media.public_base_url`.
/// - `warnings`: the once-log of the row warnings.
/// - `post_id`: the post whose answer holds the image, for the warning.
/// - `row`: the row that stores the value and the kind of its warning.
/// - `folder`: the image's folder.
/// - `stored`: the column's value, `None` when it is NULL.
fn image_url(
    base: &BaseUrl,
    warnings: &RowWarnings,
    post_id: i64,
    row: RowWarning,
    folder: EntityImageFolder,
    stored: Option<&str>,
) -> Option<String> {
    let stored = stored?;
    entity_media_url(base, folder, stored)
        .inspect_err(|error| {
            if warnings.first(row) {
                tracing::warn!(
                    post_id,
                    table = row.table,
                    id = row.id,
                    folder = folder.path(),
                    %error,
                    "a stored image of a public post names no file; answering none"
                );
            }
        })
        .ok()
}

/// The kind of warning of a gallery's problems. A gallery has problems of
/// one kind only: [`gallery`] answers a value that is no array of strings
/// with that problem alone, and an array of strings with its entries'.
///
/// - `problem`: one of the gallery's problems.
const fn gallery_kind(problem: &GalleryProblem) -> &'static str {
    match problem {
        GalleryProblem::NotAnArrayOfStrings => kind::GALLERY_NOT_AN_ARRAY,
        GalleryProblem::NoFile { .. } => kind::GALLERY_ENTRY,
    }
}

/// The wire form of a visible post (public-api.md §6.2).
///
/// - `base`: `media.public_base_url`, the start of every media URL.
/// - `warnings`: the once-log of the row warnings, for the stored
///   values that the answer cannot send as stored.
/// - `post`: the post's row, read with the visibility rule.
/// - `author`: the post's live author, or `None` when it has none.
/// - `labels`: the post's live labels, the highest id first.
/// - `content`: the body that the read path answered, `None` for a post
///   without one.
///
/// # Errors
///
/// An internal error that names the post's id when its stored date is
/// missing, or is no Budapest midnight of the years 0001 to 9999: a defect
/// in the stored data, which the table's CHECKs rule out for a published
/// post, reported and never guessed at.
fn post_detail(
    base: &BaseUrl,
    warnings: &RowWarnings,
    post: posts::VisiblePostRow,
    author: Option<authors::Model>,
    labels: Vec<labels::Model>,
    content: Option<String>,
) -> Result<PostDetail> {
    let id = post.id;
    let date = calendar_date(id, post.date)?;
    let index_image = image_url(
        base,
        warnings,
        id,
        RowWarning {
            table: POSTS,
            id,
            kind: kind::INDEX_IMAGE,
        },
        EntityImageFolder::PostIndexImages,
        post.index_image.as_deref(),
    );
    let images = gallery(base, &post.images);
    // Every problem of the gallery is logged at the first sighting of its
    // kind, so that one warning lists each entry that is left out.
    if let Some(first) = images.problems.first()
        && warnings.first(RowWarning {
            table: POSTS,
            id,
            kind: gallery_kind(first),
        })
    {
        for problem in &images.problems {
            tracing::warn!(
                post_id = id,
                %problem,
                "the stored gallery of a public post cannot be answered as it is"
            );
        }
    }
    Ok(PostDetail {
        id,
        title: post.title,
        description: public_description(post.description.as_deref()).map(str::to_owned),
        color: post.color,
        date,
        index_image,
        images: images.urls,
        // DEC-5a: a post without a body answers the empty body.
        content: content.unwrap_or_default(),
        author: author.map(|author| Author {
            image: image_url(
                base,
                warnings,
                id,
                RowWarning {
                    table: AUTHORS,
                    id: author.id,
                    kind: kind::AUTHOR_IMAGE,
                },
                EntityImageFolder::AuthorImages,
                author.image.as_deref(),
            ),
            id: author.id,
            name: author.name,
            description: author.description,
        }),
        labels: labels
            .into_iter()
            .map(|label| Label {
                id: label.id,
                name: label.name,
                color: label.color,
            })
            .collect(),
    })
}

/// The calendar day of a visible post's stored date.
///
/// - `id`: the post's id, for the error.
/// - `date`: `posts.date`.
///
/// # Errors
///
/// An internal error that names the post for a missing date or one that is
/// no Budapest midnight of the years 0001 to 9999.
fn calendar_date(id: i64, date: Option<DateTimeWithTimeZone>) -> Result<CalendarDate> {
    let midnight = date.ok_or_else(|| {
        Error::string(&format!(
            "post {id}: a published post has no stored date, which posts_published_has_date \
             rules out"
        ))
    })?;
    CalendarDate::from_midnight(midnight.to_utc()).map_err(|error| {
        Error::string(&format!(
            "post {id}: the stored date has no calendar day to send: {error}"
        ))
    })
}

/// The post's live author, or `None` when its author is in the trash or
/// gone, which the admin's rules prevent (public-api.md §3), with a warning
/// the first time the process meets the post so.
///
/// - `db`: the connection to read with.
/// - `warnings`: the once-log of the row warnings.
/// - `post`: the post's row.
///
/// # Errors
///
/// A database error.
async fn live_author(
    db: &DatabaseConnection,
    warnings: &RowWarnings,
    post: &posts::VisiblePostRow,
) -> Result<Option<authors::Model>> {
    let Some(author_id) = post.author_id else {
        if warnings.first(RowWarning {
            table: POSTS,
            id: post.id,
            kind: kind::NO_AUTHOR,
        }) {
            tracing::warn!(
                post_id = post.id,
                "a public post has no author, which posts_published_has_author rules out; \
                 answering none"
            );
        }
        return Ok(None);
    };
    match authors::Model::find_live_by_id(db, author_id).await {
        Ok(author) => Ok(Some(author)),
        Err(ModelError::EntityNotFound) => {
            if warnings.first(RowWarning {
                table: POSTS,
                id: post.id,
                kind: kind::AUTHOR_TRASHED,
            }) {
                tracing::warn!(
                    post_id = post.id,
                    author_id,
                    "the author of a public post is in the trash; answering none"
                );
            }
            Ok(None)
        }
        Err(error) => Err(error.into()),
    }
}

/// One published post: everything that the post's page shows.
///
/// The post's card fields (title, description, colour, date, index image,
/// author and labels) with its body, its gallery and its author's
/// introduction. Only a published post is answered; any other id, a draft's
/// included, answers `404`. The body is HTML that the server has sanitised,
/// to be shown as it is. Media URLs are absolute and percent-encoded.
// The doc comment above is published as the operation's summary and
// description (docs/design/openapi-spike.md §3, rule 5), so the Rust-only
// notes are here. `pub(crate)`: `PublicApi` lists it, `routes` mounts it.
//
// Errors: a refused id is `400 invalid_id` and an id that no visible post has
// `404`, both answered here as the public `Error`, never as a `loco_rs::Error`
// (which Loco would log as a server failure). A database failure, a missing
// handle, a panicked sanitiser run and a stored date that is no midnight are
// `500`s through `?`, logged by `crate::controllers::error`.
#[utoipa::path(
    get,
    path = ROUTE,
    tag = "posts",
    operation_id = "getPost",
    params(
        (
            "id" = i64,
            Path,
            description = "The post's id: ASCII digits, from 1 to 2^53 − 1; leading zeros are \
                           allowed.",
            minimum = 1,
            maximum = 9_007_199_254_740_991_i64
        ),
    ),
    responses(
        (status = 200, description = "The post.", body = PostDetail),
        (
            status = 400,
            description = "The id is not a positive integer up to 2^53 − 1 (`invalid_id`).",
            body = PublicError
        ),
        (
            status = 404,
            description = "No published post has the id (`not_found`).",
            body = PublicError
        ),
        (
            status = 500,
            description = "A database failure or a bug; the body has no internal details.",
            body = PublicError
        ),
        (
            status = 503,
            description = "The server could not prepare the post's body in time \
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
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    // A path value that axum cannot decode into UTF-8 is not digits either
    // (`domain::v1_params`).
    let id = id
        .map_err(|_| Rejection::Id)
        .and_then(|Path(raw)| v1_params::id(&raw));
    let id = match id {
        Ok(id) => id,
        Err(rejection) => return Ok(PublicError::from(rejection).into_response()),
    };
    // The handles first, so that a missing one is a 500 before any query.
    let media = public_media(&ctx)?;
    let warnings = row_warnings(&ctx)?;
    let serving = content_serving(&ctx)?;
    let post = match posts::Model::find_live_visible_by_id(&ctx.db, id).await {
        Ok(post) => post,
        Err(ModelError::EntityNotFound) => {
            return Ok(PublicError::new(ErrorCode::NotFound).into_response());
        }
        Err(error) => return Err(error.into()),
    };
    let author = live_author(&ctx.db, &warnings, &post).await?;
    let labels = labels::Model::find_live_of_posts(&ctx.db, &[post.id])
        .await?
        .remove(&post.id)
        .unwrap_or_default();
    // Every row is read: no connection is held while the body waits for the
    // sanitiser (ADR 0108 §2).
    let content = match serving
        .serve_content(&ctx.cache, &post.stored_body())
        .await?
    {
        // Only the body: a refusal's reason is the admin's (D325), and the
        // public site shows `""` for a refused body as for an empty one
        // (D97), so `refusal` stays here.
        Ok(served) => served.content,
        Err(busy) => return Ok(server_busy_response(busy.retry_after_secs)),
    };
    caching::cacheable_json(&post_detail(
        &media.base,
        &warnings,
        post,
        author,
        labels,
        content,
    )?)
}

#[cfg(test)]
mod tests {
    use chrono::{FixedOffset, TimeZone as _};
    use serde_json::{Value, json};

    use super::*;
    use crate::domain::api_path::{ApiFamily, api_family};

    // The handler's answers are pinned by tests/requests/public_posts.rs and
    // the global suite; the document by the OpenAPI snapshot. These cases
    // build the answer from rows that the database could not hold.

    fn base() -> BaseUrl {
        BaseUrl::parse("https://media.example.org/storage").expect("a base")
    }

    /// 2026-09-01 00:00 in Budapest (summer time), as `posts.date` stores it.
    fn midnight() -> DateTimeWithTimeZone {
        FixedOffset::east_opt(2 * 3600)
            .expect("an offset")
            .with_ymd_and_hms(2026, 9, 1, 0, 0, 0)
            .single()
            .expect("an instant")
    }

    fn row() -> posts::VisiblePostRow {
        posts::VisiblePostRow {
            id: 612,
            title: "Tanévnyitó".to_owned(),
            description: Some("Leírás".to_owned()),
            color: "#1e88e5".to_owned(),
            date: Some(midnight()),
            index_image: Some("index/a b.jpg".to_owned()),
            images: json!(["x.JPG", "y.pdf"]),
            author_id: Some(3),
            content: Some("<p>Szöveg</p>".to_owned()),
            content_policy: None,
            content_mac: None,
        }
    }

    fn author(image: Option<&str>) -> authors::Model {
        authors::Model {
            created_at: midnight(),
            updated_at: midnight(),
            id: 3,
            name: "Szerkesztőség".to_owned(),
            description: None,
            image: image.map(str::to_owned),
            created_by: None,
            updated_by: None,
            deleted_at: None,
            deleted_by: None,
        }
    }

    fn label(id: i64) -> labels::Model {
        labels::Model {
            created_at: midnight(),
            updated_at: midnight(),
            id,
            name: format!("Címke {id}"),
            color: "#8e24aa".to_owned(),
            created_by: None,
            updated_by: None,
            deleted_at: None,
            deleted_by: None,
        }
    }

    /// An empty once-log of the server's size.
    fn warnings() -> RowWarnings {
        RowWarnings::new(crate::controllers::row_warnings::ROW_WARNING_CAPACITY)
    }

    /// Whether `warnings` has already noted the warning of `kind` about row
    /// `id` of `table`, so that it would not log it again. It notes it
    /// itself when it had not, as the next answer would.
    fn noted(warnings: &RowWarnings, table: &'static str, id: i64, kind: &'static str) -> bool {
        !warnings.first(RowWarning { table, id, kind })
    }

    #[test]
    fn the_route_is_the_published_path_under_the_public_api() {
        assert_eq!(ROUTE, "/api/v1/posts/{id}");
        assert_eq!(api_family(ROUTE), Some(ApiFamily::V1));
        let routes = routes();
        assert_eq!(routes.prefix, None);
        assert_eq!(routes.handlers.len(), 1);
        assert_eq!(routes.handlers[0].uri, ROUTE);
        assert_eq!(routes.handlers[0].actions, [axum::http::Method::GET]);
    }

    #[test]
    fn a_post_is_answered_with_absolute_urls_its_author_and_its_labels_in_order() {
        let detail = post_detail(
            &base(),
            &warnings(),
            row(),
            Some(author(Some("c.png"))),
            vec![label(12), label(1)],
            Some("<p>Szöveg</p>".to_owned()),
        )
        .expect("a detail");
        assert_eq!(
            serde_json::to_value(detail).expect("serializes"),
            json!({
                "id": 612,
                "title": "Tanévnyitó",
                "description": "Leírás",
                "color": "#1e88e5",
                "date": "2026-09-01",
                "indexImage": "https://media.example.org/storage/posts_images/index/a%20b.jpg",
                "images": [
                    "https://media.example.org/storage/posts_images/x.JPG",
                    "https://media.example.org/storage/posts_images/y.pdf"
                ],
                "content": "<p>Szöveg</p>",
                "author": {
                    "id": 3,
                    "name": "Szerkesztőség",
                    "description": null,
                    "image": "https://media.example.org/storage/authors_images/c.png"
                },
                "labels": [
                    { "id": 12, "name": "Címke 12", "color": "#8e24aa" },
                    { "id": 1, "name": "Címke 1", "color": "#8e24aa" }
                ]
            })
        );
    }

    #[test]
    fn missing_and_unusable_values_are_null_or_empty_and_never_fail_the_post() {
        let post = posts::VisiblePostRow {
            description: Some(String::new()),
            index_image: Some(String::new()),
            images: json!({ "0": "x.jpg" }),
            ..row()
        };
        let detail = post_detail(
            &base(),
            &warnings(),
            post,
            Some(author(Some("../c.png"))),
            Vec::new(),
            None,
        )
        .expect("a detail");
        let value = serde_json::to_value(detail).expect("serializes");
        assert_eq!(value["description"], Value::Null);
        assert_eq!(value["indexImage"], Value::Null);
        assert_eq!(value["images"], json!([]));
        assert_eq!(value["content"], "", "DEC-5a");
        assert_eq!(value["author"]["image"], Value::Null);
        assert_eq!(value["labels"], json!([]));
        let without_author =
            post_detail(&base(), &warnings(), row(), None, Vec::new(), None).expect("a detail");
        assert_eq!(without_author.author, None);
    }

    #[test]
    fn each_unusable_value_is_noted_once_on_the_row_that_stores_it() {
        // A post whose stored values are all usable notes nothing.
        let clean = warnings();
        post_detail(
            &base(),
            &clean,
            row(),
            Some(author(Some("c.png"))),
            Vec::new(),
            None,
        )
        .expect("a detail");
        for (table, id, kind) in [
            (POSTS, 612, kind::INDEX_IMAGE),
            (POSTS, 612, kind::GALLERY_NOT_AN_ARRAY),
            (POSTS, 612, kind::GALLERY_ENTRY),
            (AUTHORS, 3, kind::AUTHOR_IMAGE),
        ] {
            assert!(!noted(&clean, table, id, kind), "{table} {id} {kind}");
        }

        // The index image and the gallery on the post's row, the picture on
        // the author's, so that every post of the author shares its warning.
        let broken = warnings();
        let post = posts::VisiblePostRow {
            index_image: Some("index/".to_owned()),
            images: json!(["a.jpg", "", ".kep.jpg"]),
            ..row()
        };
        let detail = post_detail(
            &base(),
            &broken,
            post,
            Some(author(Some("x\\y.png"))),
            Vec::new(),
            None,
        )
        .expect("a detail");
        assert_eq!(detail.index_image, None);
        assert_eq!(
            detail.images,
            ["https://media.example.org/storage/posts_images/a.jpg"]
        );
        assert!(noted(&broken, POSTS, 612, kind::INDEX_IMAGE));
        assert!(noted(&broken, POSTS, 612, kind::GALLERY_ENTRY));
        assert!(!noted(&broken, POSTS, 612, kind::GALLERY_NOT_AN_ARRAY));
        assert!(noted(&broken, AUTHORS, 3, kind::AUTHOR_IMAGE));
        assert!(!noted(&broken, POSTS, 612, kind::AUTHOR_IMAGE));

        // A gallery that is no array of strings is a kind of its own.
        let not_an_array = warnings();
        post_detail(
            &base(),
            &not_an_array,
            posts::VisiblePostRow {
                images: json!("a.jpg"),
                ..row()
            },
            None,
            Vec::new(),
            None,
        )
        .expect("a detail");
        assert!(noted(&not_an_array, POSTS, 612, kind::GALLERY_NOT_AN_ARRAY));
        assert!(!noted(&not_an_array, POSTS, 612, kind::GALLERY_ENTRY));
    }

    #[test]
    fn a_gallerys_problems_share_one_kind() {
        let base = base();
        for (stored, expected) in [
            (json!(["", "..", "a/./b"]), kind::GALLERY_ENTRY),
            (json!({ "0": "a.jpg" }), kind::GALLERY_NOT_AN_ARRAY),
            (json!(["a.jpg", 5]), kind::GALLERY_NOT_AN_ARRAY),
        ] {
            let problems = gallery(&base, &stored).problems;
            assert!(!problems.is_empty(), "{stored}");
            for problem in &problems {
                assert_eq!(gallery_kind(problem), expected, "{stored}: {problem}");
            }
        }
    }

    #[test]
    fn a_stored_date_that_is_missing_or_no_midnight_is_an_internal_error_naming_the_post() {
        let missing = post_detail(
            &base(),
            &warnings(),
            posts::VisiblePostRow {
                date: None,
                ..row()
            },
            None,
            Vec::new(),
            None,
        )
        .expect_err("no date");
        assert!(missing.to_string().contains("post 612"), "{missing}");
        let noon = FixedOffset::east_opt(2 * 3600)
            .expect("an offset")
            .with_ymd_and_hms(2026, 9, 1, 12, 0, 0)
            .single()
            .expect("an instant");
        let not_midnight = post_detail(
            &base(),
            &warnings(),
            posts::VisiblePostRow {
                date: Some(noon),
                ..row()
            },
            None,
            Vec::new(),
            None,
        )
        .expect_err("no midnight");
        assert!(
            not_midnight.to_string().contains("post 612"),
            "{not_midnight}"
        );
    }
}
