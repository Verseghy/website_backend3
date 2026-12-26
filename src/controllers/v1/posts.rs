//! The posts of the public read API: `GET /api/v1/posts`, the newest
//! published posts a page at a time (public-api.md §5, §6.1, §7.1; parity
//! PUB-01, POS-H02), `GET /api/v1/posts/search`, those that contain a term
//! (§7.2, parity PUB-02), and `GET /api/v1/posts/{id}`, one published post,
//! or a draft in preview, with everything its page shows (§6.2, §7.3; parity
//! POS-H02, POS-H08, POS-H12, POS-H17, POS-H18, PUB-03).
//!
//! **The list** answers one [`PostList`]. Its rules, and where each comes
//! from:
//!
//! - **The query** (§2.5, §7.1): `limit`, 1 to 100 and 20 when absent;
//!   `before`, a cursor `YYYY-MM-DD#<id>` (`domain::cursor`, §5.2); and
//!   `featured`, exactly `true` or `false`. Each is read from its first value
//!   and checked by `domain::v1_params` before any query, in §8's order, so
//!   the first refused one answers: `400 invalid_limit`, `400 invalid_cursor`
//!   with backend2's text for the mistake, or `400 invalid_query`. Every other
//!   parameter is ignored (§2.1).
//! - **The page** is `posts::Model::find_live_visible_page`, the one paged
//!   read of every public post list: the visible posts (§3), only the
//!   featured ones for `featured=true` (`false` and no value are no filter,
//!   backend2's meaning), strictly older than the cursor by §5.3's keyset,
//!   `date DESC, id DESC`, and one row more than the limit, which only sets
//!   `hasPreviousPage`, so the flag is computed within the filter. A cursor is
//!   a position, so one whose post has since changed or gone still works
//!   (§5.2). Its day becomes the stored instant in `domain::cursor`.
//! - **Three queries a page** (§7.1, point 4): the posts, then their live
//!   authors and their live labels, each in one query for the whole page, so
//!   the count never grows with `limit`; an empty page takes one.
//! - **Each item** ([`PostSummary`]) is a post's card, made as the detail
//!   makes the same fields: the media URLs, the warnings, the date, the live
//!   labels (`labels::Model::find_live_of_posts`, parity LBL-04, LBL-05) and
//!   the author rule below, with the author as an `AuthorRef`, without the
//!   introduction (§6.1).
//! - **The page info** (§5.4): `endCursor` is the cursor of the last item,
//!   `hasPreviousPage` whether older posts of the list exist; an empty page
//!   is `{"items":[],"pageInfo":{"endCursor":null,"hasPreviousPage":false}}`.
//! - **What the other lists share.** Every paged post list (§5.1) checks its
//!   paging with [`Paging`] and answers its page through [`PostPages`], so
//!   they differ only in the [`VisibleList`] that they read. A list under one
//!   record, an author's (`super::authors`) or a label's (`super::labels`),
//!   reads its path and its query with [`record_list_request`], asks for the
//!   live record first and answers with [`PostPages::answer_under`], the one
//!   place that makes a missing record the `404`. An archive month, which is
//!   not paged, makes its items with [`post_items`].
//!
//! **The search** is the list narrowed to the posts whose title, description
//! or body text contains the term `q`: the same order, paging, items and page
//! info, computed within the matches (§7.2). It has no `featured`: §7.2 lists
//! only `q`, `limit` and `before`, and every other parameter is ignored
//! (§2.1).
//!
//! - **The term** (§2.5) is `domain::search_term`'s: the first `q`, trimmed
//!   of Unicode white space, 1 to 200 characters, without U+0000. It is
//!   checked last, after `limit` and `before` (§8), and every refusal is
//!   `400 invalid_query`, a missing `q` too: the search has no "all posts".
//! - **The match** is `models::search`, the one that the admin's lists use
//!   (ADR 0020 §3), over `content_text` for the body, so no markup matches
//!   (§2). It drops the combining accents that `unaccent` knows (U+0300 to
//!   U+0362, every accent of Hungarian among them, and a few enclosing
//!   marks), so a letter with its accent and the plain letter with a
//!   combining accent find the same posts. A term of nothing but such
//!   accents is therefore an empty text to it, which every post contains:
//!   such a `q` answers every visible post, as in the admin's lists, and is
//!   not refused, because §2.5 counts characters as typed.
//! - **The term is the visitor's text.** It reaches PostgreSQL as a bound
//!   value only, no answer repeats it, and no log line holds it: the request
//!   log has the route's template (`controllers::request_log`), Loco's own
//!   span gets the address without its query (`controllers::logger`), and an
//!   error is logged by its kind.
//! - **A share of the pool** (ADR 0130). The search folds the posts' texts
//!   without an index (ADR 0020 §3), so it holds its connection longer than
//!   the other lists do. It therefore reads only under one of the few places
//!   of `models::search_connections`, which it asks for once its parameters
//!   are accepted. A search that gets none in time, or then no connection,
//!   answers `503 server_busy` with `Retry-After` (§7.2, §8), and one that
//!   has started runs to its end after its client has left.
//! - **The path** `/posts/search` is also one that `/posts/{id}` would
//!   match. axum takes the static segment first, whatever the order of the
//!   routes, so `search` is never read as an id.
//!
//! **One post** answers one [`PostDetail`]. The rules, and where each comes
//! from:
//!
//! - **The id** (§2.5): ASCII digits from 1 to 2^53 − 1, leading zeros
//!   allowed, checked by `domain::v1_params::id` before any query; anything
//!   else is `400 invalid_id` (§8).
//! - **Visibility** (§3): without a `token`, a post is answered only while
//!   it is published and not in the trash, the rule of `domain::public_posts`,
//!   which the model's finder `posts::Model::find_live_visible_by_id` reads
//!   with. A draft, a trashed post and a missing id answer the same `404
//!   not_found`, so the answer never tells a draft from a missing post.
//! - **The preview** (§3, §7.3). A `token` in the query, also an empty one or
//!   one without `=`, asks for a draft: `posts::Model::find_live_preview_by_id`
//!   finds the post only while it is unpublished, not in the trash and its
//!   stored token equals the given one byte for byte. Everything else is the
//!   `404` of a missing post, byte for byte, so that no answer tells a wrong
//!   token from an old one, a published post, a trashed one or a missing id:
//!   the page of a published post is its public address, not its old link.
//!   The first of repeated tokens counts (§2.1), and one that no stored token
//!   can equal (over 255 characters, or with U+0000) is refused by
//!   `domain::v1_params::token` without a query, after the id's `400` (§8).
//!   The two answers share the rest of the handler, and [`Shown`] names
//!   which of them it makes: a draft may have no date, which shows today's
//!   day in Budapest by the application's clock, no author and no index
//!   image, which are `null`, and none of the three is a defect.
//! - **The token is a secret** (ADR 0023 §9): whoever holds it reads the
//!   draft. No error, warning or metric here repeats it, and
//!   `crate::controllers::logger` keeps it out of the span that Loco puts
//!   around every line of the request.
//! - **Counted** (§15): a `GET` that answers `200` or `304` is a read of the
//!   post. The handler only notes the post that it found, and that a token
//!   opened it, on the [`AnsweredRecord`] of `super::read_count`, whose layer
//!   sees the final answer; a preview is never counted.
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
//!   parity LBL-04, LBL-05). It reads a whole page of posts in one query,
//!   which is how the list reads its labels too.
//! - **The author** is the post's live author (§3, DEC-5e). A published
//!   post always has one: the admin requires it, the table's CHECK backs it,
//!   and an author's delete is refused while posts have it. A row that
//!   breaks that anyway (an author trashed outside the admin) answers
//!   `author: null` with a warning, as §3 filters the trash on every table. A
//!   draft may have no author, which is no defect and logs nothing; one whose
//!   author is in the trash is as wrong as a published post's (ADR 0011 §3)
//!   and answers `null` with the warning.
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
//!   post's id, rather than a guessed day. A draft without one shows today's
//!   day in Budapest, the day that the admin's form offers for it (§4, §7.3).
//! - **Caching** is that of every public `200` (§9): `no-cache` and the weak
//!   `ETag` of the body (`super::caching::cacheable_json`). A preview is
//!   `no-store` without an `ETag` (`super::caching::preview_json`), as every
//!   error is `no-store`, so nothing of a request with a token stays in a
//!   cache, and `If-None-Match` changes nothing in its answer. The copy of a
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
//! The operations' published names (docs/design/openapi-spike.md §3, rule
//! 2): the tag `posts`, the first segment of the path after `/api/v1`, and
//! the ids `listPosts`, `searchPosts` and `getPost`.

use axum::extract::{RawQuery, rejection::PathRejection};
use chrono::{DateTime, Utc};
use loco_rs::prelude::*;

use super::{
    caching,
    media::{PublicMedia, public_media},
    read_count::AnsweredRecord,
    search_connections,
};
use crate::{
    app::clock,
    controllers::{
        admin::content_serving,
        error::HandlerResult,
        row_warnings::{RowWarning, RowWarnings, row_warnings},
    },
    domain::{
        base_url::BaseUrl,
        budapest,
        cursor::{Cursor, Keyset},
        media_rules::EntityImageFolder,
        public_media::entity_media_url,
        public_posts::{GalleryProblem, gallery, public_description},
        v1_params::{
            self, BEFORE_PARAM, FEATURED_PARAM, LIMIT_PARAM, Limit, Query, Rejection, SEARCH_PARAM,
            TOKEN_PARAM,
        },
    },
    dtos::{
        shared::CalendarDate,
        v1::{
            authors::{Author, AuthorRef},
            error::{Error as PublicError, ErrorCode, server_busy_response},
            labels::Label,
            posts::{
                FeaturedQuery, PageInfo, PostDetail, PostList, PostPageQuery, PostSummary,
                PreviewQuery, SearchQuery,
            },
        },
    },
    models::{
        authors, labels,
        posts::{self, VisibleList, VisiblePostPage, VisiblePostSummaryRow, VisiblePosts},
    },
};

/// The route of the newest posts, a page at a time (public-api.md §7.1),
/// written in full, as every `/api/v1` route is
/// (docs/design/openapi-spike.md §3, rule 6).
pub const LIST_ROUTE: &str = "/api/v1/posts";

/// The route of the search among the posts (public-api.md §7.2), written in
/// full.
pub const SEARCH_ROUTE: &str = "/api/v1/posts/search";

/// The route of one post (public-api.md §7.3), written in full.
pub const ROUTE: &str = "/api/v1/posts/{id}";

/// The routes of the posts, without a prefix, for `super::routes`, which
/// adds the layers of every `/api/v1` route.
#[must_use]
pub fn routes() -> Routes {
    // `Routes::get` records the verb directly, so the route table and the
    // route-coverage test see `GET` (recipe 3 step 5 of the project skill).
    Routes::new()
        .get(LIST_ROUTE, list)
        .get(SEARCH_ROUTE, search)
        .get(ROUTE, show)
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
/// the row the value is stored on, and the post, the first time the process
/// meets it. The columns that hold one image get their URL here: a post's
/// index image, an author's picture and a colleague's photo
/// (`super::colleagues`). A post's gallery, which holds several, gets its URLs
/// from [`gallery`], and its warnings from the post's own answer.
///
/// - `base`: `media.public_base_url`.
/// - `warnings`: the once-log of the row warnings.
/// - `post_id`: the post whose answer holds the image, for the warning;
///   `None` in an author's own answer and in a colleague's, whose warning
///   has no `post_id`.
/// - `row`: the row that stores the value and the kind of its warning.
/// - `folder`: the image's folder.
/// - `stored`: the column's value, `None` when it is NULL.
pub(super) fn image_url(
    base: &BaseUrl,
    warnings: &RowWarnings,
    post_id: Option<i64>,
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
                    "a stored image of a public answer names no file; answering none"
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

/// Which of the two answers of `GET /api/v1/posts/{id}` a request gets
/// (public-api.md §7.3): they differ in the finder, in what the row may lack
/// and in the caching (§9), and share everything else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    /// A published post, for a request without a token.
    Published,
    /// A draft, opened with its preview token.
    Preview {
        /// Today's day in Budapest, which a draft without a date shows: the
        /// date that the admin's form offers for it (§4, §7.3).
        today: CalendarDate,
    },
}

impl Shown {
    /// The preview answered at `now`.
    ///
    /// - `now`: the instant of the application's clock.
    ///
    /// # Errors
    ///
    /// An internal error for an instant that has no calendar day of the
    /// years 0001 to 9999 in Budapest.
    fn preview(now: DateTime<Utc>) -> Result<Self> {
        let today = budapest::today(now).map_err(Error::wrap)?;
        let today = CalendarDate::new(today).map_err(Error::wrap)?;
        Ok(Self::Preview { today })
    }

    /// The day that the answer shows as the post's date.
    ///
    /// - `id`: the post's id, for the error.
    /// - `stored`: `posts.date`.
    ///
    /// # Errors
    ///
    /// As for [`calendar_date`]; only a draft may lack a date.
    fn date(self, id: i64, stored: Option<DateTimeWithTimeZone>) -> Result<CalendarDate> {
        match (self, stored) {
            (Self::Preview { today }, None) => Ok(today),
            (Self::Published, None) | (_, Some(_)) => calendar_date(id, stored),
        }
    }
}

/// The wire form of a visible post, or of a draft in preview (public-api.md
/// §6.2, §7.3).
///
/// - `base`: `media.public_base_url`, the start of every media URL.
/// - `warnings`: the once-log of the row warnings, for the stored
///   values that the answer cannot send as stored.
/// - `shown`: which of the two the post is.
/// - `post`: the post's row, read with the rule of `shown`.
/// - `author`: the post's live author, or `None` when it has none.
/// - `labels`: the post's live labels, the highest id first.
/// - `content`: the body that the read path answered, `None` for a post
///   without one.
///
/// # Errors
///
/// An internal error that names the post's id when the stored date of a
/// published post is missing, or that of any post is no Budapest midnight of
/// the years 0001 to 9999: a defect in the stored data, which the table's
/// CHECKs rule out, reported and never guessed at.
fn post_detail(
    base: &BaseUrl,
    warnings: &RowWarnings,
    shown: Shown,
    post: posts::VisiblePostRow,
    author: Option<authors::Model>,
    labels: Vec<labels::Model>,
    content: Option<String>,
) -> Result<PostDetail> {
    let id = post.id;
    let date = shown.date(id, post.date)?;
    let index_image = index_image_url(base, warnings, id, post.index_image.as_deref());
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
                "the stored gallery of a post cannot be answered as it is"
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
        author: author.map(|author| wire_author(base, warnings, Some(id), author)),
        labels: wire_labels(labels),
    })
}

/// The wire form of a live author with the introduction (public-api.md
/// §6.4): the author's own answer (§7.4), and the author of a post's detail
/// (§6.2). These four members are all that is public of the stored row.
///
/// - `base`: `media.public_base_url`.
/// - `warnings`: the once-log of the row warnings.
/// - `post_id`: the post whose answer names the author, for the warning;
///   `None` in the author's own answer.
/// - `author`: the live author.
pub(super) fn wire_author(
    base: &BaseUrl,
    warnings: &RowWarnings,
    post_id: Option<i64>,
    author: authors::Model,
) -> Author {
    Author {
        image: author_image_url(base, warnings, post_id, &author),
        id: author.id,
        name: author.name,
        description: public_description(author.description.as_deref()).map(str::to_owned),
    }
}

/// The absolute URL of a post's index image, or `None` when the stored
/// value names no file, with a warning on the post's row ([`image_url`]).
///
/// - `base`: `media.public_base_url`.
/// - `warnings`: the once-log of the row warnings.
/// - `post_id`: the post.
/// - `stored`: `posts.index_image`, `None` when it is NULL.
fn index_image_url(
    base: &BaseUrl,
    warnings: &RowWarnings,
    post_id: i64,
    stored: Option<&str>,
) -> Option<String> {
    image_url(
        base,
        warnings,
        Some(post_id),
        RowWarning {
            table: POSTS,
            id: post_id,
            kind: kind::INDEX_IMAGE,
        },
        EntityImageFolder::PostIndexImages,
        stored,
    )
}

/// The absolute URL of an author's picture, or `None` when the author has
/// none or its stored value names no file, with a warning on the author's
/// row, so that it is logged once for the author's own answer and all of
/// the author's posts ([`image_url`]).
///
/// - `base`: `media.public_base_url`.
/// - `warnings`: the once-log of the row warnings.
/// - `post_id`: the post whose answer names the author, for the warning;
///   `None` in the author's own answer.
/// - `author`: the live author.
fn author_image_url(
    base: &BaseUrl,
    warnings: &RowWarnings,
    post_id: Option<i64>,
    author: &authors::Model,
) -> Option<String> {
    image_url(
        base,
        warnings,
        post_id,
        RowWarning {
            table: AUTHORS,
            id: author.id,
            kind: kind::AUTHOR_IMAGE,
        },
        EntityImageFolder::AuthorImages,
        author.image.as_deref(),
    )
}

/// The wire form of a post's live labels, in the order given, which
/// `labels::Model::find_live_of_posts` makes the highest id first.
///
/// - `labels`: the post's live labels.
fn wire_labels(labels: Vec<labels::Model>) -> Vec<Label> {
    labels.into_iter().map(wire_label).collect()
}

/// The wire form of a live label (public-api.md §6.4): the label's own
/// answer (§7.5), and each label of a post (§6.1). These three members are
/// all that is public of the stored row.
///
/// - `label`: the live label.
pub(super) fn wire_label(label: labels::Model) -> Label {
    Label {
        id: label.id,
        name: label.name,
        color: label.color,
    }
}

/// The author that a post's answer names: its live author, or `None`, with
/// a warning the first time the process meets the post so, when the post
/// has no author or its author is in the trash or gone, which the admin's
/// rules prevent for a published post (public-api.md §3, DEC-5e). A draft
/// without an author does not come here ([`live_author`]).
///
/// - `warnings`: the once-log of the row warnings.
/// - `post_id`: the post.
/// - `author_id`: `posts.author_id`.
/// - `live`: the live author with that id, as the read found it, or `None`.
fn answered_author(
    warnings: &RowWarnings,
    post_id: i64,
    author_id: Option<i64>,
    live: Option<authors::Model>,
) -> Option<authors::Model> {
    let Some(author_id) = author_id else {
        if warnings.first(RowWarning {
            table: POSTS,
            id: post_id,
            kind: kind::NO_AUTHOR,
        }) {
            tracing::warn!(
                post_id,
                "a public post has no author, which posts_published_has_author rules out; \
                 answering none"
            );
        }
        return None;
    };
    if live.is_none()
        && warnings.first(RowWarning {
            table: POSTS,
            id: post_id,
            kind: kind::AUTHOR_TRASHED,
        })
    {
        tracing::warn!(
            post_id,
            author_id,
            "the author of a live post is in the trash; answering none"
        );
    }
    live
}

/// The wire form of a post in a list (public-api.md §6.1): its card, made
/// as [`post_detail`] makes the same fields.
///
/// - `base`: `media.public_base_url`, the start of every media URL.
/// - `warnings`: the once-log of the row warnings.
/// - `post`: the post's row, read with the visibility rule.
/// - `author`: the post's live author, or `None`.
/// - `labels`: the post's live labels, the highest id first.
///
/// # Errors
///
/// An internal error that names the post's id when its stored date is
/// missing or is no Budapest midnight of the years 0001 to 9999, as for
/// [`post_detail`].
fn post_summary(
    base: &BaseUrl,
    warnings: &RowWarnings,
    post: VisiblePostSummaryRow,
    author: Option<authors::Model>,
    labels: Vec<labels::Model>,
) -> Result<PostSummary> {
    let id = post.id;
    Ok(PostSummary {
        id,
        date: calendar_date(id, post.date)?,
        index_image: index_image_url(base, warnings, id, post.index_image.as_deref()),
        title: post.title,
        description: public_description(post.description.as_deref()).map(str::to_owned),
        color: post.color,
        author: author.map(|author| AuthorRef {
            image: author_image_url(base, warnings, Some(id), &author),
            id: author.id,
            name: author.name,
        }),
        labels: wire_labels(labels),
    })
}

/// The wire forms of the posts of a list, in its order (public-api.md §6.1):
/// the items of a paged list and of an archive month alike.
///
/// - `base`: `media.public_base_url`, the start of every media URL.
/// - `warnings`: the once-log of the row warnings.
/// - `posts`: the posts that the model read, with their live authors and
///   labels.
///
/// # Errors
///
/// An internal error that names the post, for a stored date that
/// [`post_summary`] refuses.
pub(super) fn post_items(
    base: &BaseUrl,
    warnings: &RowWarnings,
    posts: VisiblePosts,
) -> Result<Vec<PostSummary>> {
    let VisiblePosts {
        rows,
        authors,
        mut labels,
    } = posts;
    rows.into_iter()
        .map(|post| {
            let live = post.author_id.and_then(|id| authors.get(&id).cloned());
            let author = answered_author(warnings, post.id, post.author_id, live);
            let labels = labels.remove(&post.id).unwrap_or_default();
            post_summary(base, warnings, post, author, labels)
        })
        .collect()
}

/// The wire form of one page of a post list (public-api.md §5.4, §6.3).
///
/// - `base`: `media.public_base_url`, the start of every media URL.
/// - `warnings`: the once-log of the row warnings.
/// - `page`: the page that the model read, with its posts' live authors and
///   labels.
///
/// # Errors
///
/// An internal error that names the post, for a stored date that
/// [`post_items`] refuses, and for a last post whose id no cursor can
/// carry, above 2^53 − 1, which no stored post reaches.
fn post_list(base: &BaseUrl, warnings: &RowWarnings, page: VisiblePostPage) -> Result<PostList> {
    let VisiblePostPage { posts, has_older } = page;
    let items = post_items(base, warnings, posts)?;
    let end_cursor = items
        .last()
        .map(|last| {
            Cursor::new(last.date.date(), last.id)
                .map(|cursor| cursor.to_string())
                .map_err(|error| {
                    Error::string(&format!(
                        "post {}: its position has no cursor to send: {error}",
                        last.id
                    ))
                })
        })
        .transpose()?;
    Ok(PostList {
        // §5.4: `false` for an empty page, as the model's flag is for one.
        page_info: PageInfo {
            end_cursor,
            has_previous_page: has_older,
        },
        items,
    })
}

/// The checked paging of a post list, the same for every paged one
/// (public-api.md §5, §7.1): the limit, and the position that the page starts
/// below.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Paging {
    /// The most posts that the page holds.
    limit: Limit,
    /// The `before` cursor, `None` for the first page.
    before: Option<Cursor>,
}

impl Paging {
    /// Checks the paging parameters of a query, in the order of
    /// public-api.md §8: `limit`, then `before`, each from its first value
    /// (`domain::v1_params`).
    ///
    /// - `query`: the request's decoded query.
    ///
    /// # Errors
    ///
    /// The [`Rejection`] of the first of the two that is refused.
    fn check(query: &Query) -> std::result::Result<Self, Rejection> {
        let limit = v1_params::limit(query.first(LIMIT_PARAM))?;
        let before = v1_params::before(query.first(BEFORE_PARAM))?;
        Ok(Self { limit, before })
    }
}

/// The checked query of the post list or of the search (public-api.md §7.1,
/// §7.2): its paging and which posts it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ListRequest {
    /// The page of the list.
    paging: Paging,
    /// Every visible post, the featured ones, or those that contain a term.
    list: VisibleList,
}

/// Checks the query of the post list, in the order of public-api.md §8:
/// `limit`, then `before`, then `featured`, each from its first value
/// (`domain::v1_params`); every other parameter is ignored (§2.1).
///
/// - `raw`: the request's query string, undecoded, or `None` without one.
///
/// # Errors
///
/// The [`Rejection`] of the first parameter in that order that is refused.
fn list_request(raw: Option<&str>) -> std::result::Result<ListRequest, Rejection> {
    let query = Query::parse(raw);
    let paging = Paging::check(&query)?;
    let list = if v1_params::featured(query.first(FEATURED_PARAM))? {
        VisibleList::Featured
    } else {
        VisibleList::All
    };
    Ok(ListRequest { paging, list })
}

/// Checks the query of the search, in the order of public-api.md §8:
/// `limit`, then `before`, then `q`, each from its first value
/// (`domain::v1_params`), the only parameters of §7.2; every other one,
/// `featured` included, is ignored (§2.1).
///
/// - `raw`: the request's query string, undecoded, or `None` without one.
///
/// # Errors
///
/// The [`Rejection`] of the first parameter in that order that is refused.
fn search_request(raw: Option<&str>) -> std::result::Result<ListRequest, Rejection> {
    let query = Query::parse(raw);
    let paging = Paging::check(&query)?;
    let term = v1_params::search(query.first(SEARCH_PARAM))?;
    Ok(ListRequest {
        paging,
        list: VisibleList::Search(term),
    })
}

/// The checked request of one post (public-api.md §7.3), in the order of §8:
/// the id, then the preview token, from its first value. Every other
/// parameter is ignored (§2.1).
///
/// - `id`: the path segment, as [`path_id`] takes it.
/// - `raw`: the request's query string, undecoded, or `None` without one.
///
/// Returns the id and the token, `None` for a request without one. A token
/// that is present is a token, also an empty one: it asks for a preview.
///
/// # Errors
///
/// [`Rejection::Id`] for a refused id, whatever the token, and otherwise
/// [`Rejection::Token`] for a token that no stored one can equal.
fn post_request(
    id: std::result::Result<Path<String>, PathRejection>,
    raw: Option<&str>,
) -> std::result::Result<(i64, Option<String>), Rejection> {
    let id = path_id(id)?;
    let query = Query::parse(raw);
    let token = v1_params::token(query.first(TOKEN_PARAM))?;
    Ok((id, token.map(str::to_owned)))
}

/// The id of a path `{id}` (public-api.md §2.5).
///
/// - `id`: the segment as text, or why axum could not decode it
///   (percent-encoded bytes that are not UTF-8), which is not digits either.
///
/// # Errors
///
/// [`Rejection::Id`] for anything but digits of an id's range.
pub(super) fn path_id(
    id: std::result::Result<Path<String>, PathRejection>,
) -> std::result::Result<i64, Rejection> {
    let Path(raw) = id.map_err(|_| Rejection::Id)?;
    v1_params::id(&raw)
}

/// The checked request of a list of the posts under one record, an author's
/// or a label's (public-api.md §7.4, §7.5): the record's id, then the paging,
/// in the order of §8. Such a list has no `featured` (DEC-8), which is ignored
/// like every other parameter (§2.1).
///
/// - `id`: the path segment, as [`path_id`] takes it.
/// - `raw`: the request's query string, undecoded, or `None` without one.
///
/// # Errors
///
/// The [`Rejection`] of the first parameter in that order that is refused.
pub(super) fn record_list_request(
    id: std::result::Result<Path<String>, PathRejection>,
    raw: Option<&str>,
) -> std::result::Result<(i64, Paging), Rejection> {
    Ok((path_id(id)?, Paging::check(&Query::parse(raw))?))
}

/// The row that a live-row finder read, or `None` when it found none, so
/// that a missing row, one in the trash and one that is not published get the
/// same `404` (public-api.md §3).
///
/// - `read`: what the finder answered.
///
/// # Errors
///
/// Every other error of the finder.
pub(super) fn found<T>(read: ModelResult<T>) -> Result<Option<T>> {
    match read {
        Ok(row) => Ok(Some(row)),
        Err(ModelError::EntityNotFound) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// What a page of any paged post list is answered with, beside the database:
/// the handles that its items need. A handler takes them before its first
/// query, so that a missing one is a `500` on every request and not only on
/// a page that has posts.
pub(super) struct PostPages {
    /// The start of every media URL.
    media: PublicMedia,
    /// The once-log of the row warnings.
    warnings: RowWarnings,
}

impl PostPages {
    /// The handles of this app context.
    ///
    /// - `ctx`: the request's app context.
    ///
    /// # Errors
    ///
    /// An internal error that names the handle that the context lacks.
    pub(super) fn of(ctx: &AppContext) -> Result<Self> {
        Ok(Self {
            media: public_media(ctx)?,
            warnings: row_warnings(ctx)?,
        })
    }

    /// Reads one page of `list` and answers it ([`Self::page_answer`]).
    ///
    /// - `db`: the connection to read with.
    /// - `list`: which visible posts the list holds.
    /// - `paging`: the checked paging of the request.
    ///
    /// # Errors
    ///
    /// A database error, and the internal errors of [`keyset`] and
    /// [`Self::page_answer`].
    pub(super) async fn answer(
        &self,
        db: &DatabaseConnection,
        list: VisibleList,
        paging: Paging,
    ) -> HandlerResult {
        let before = paging.before.map(keyset).transpose()?;
        let page = posts::Model::find_live_visible_page(db, list, before, paging.limit).await?;
        self.page_answer(page)
    }

    /// The `200` with one page of a list (public-api.md §5.4), its page info
    /// computed within the list.
    ///
    /// - `page`: the page that the model read.
    ///
    /// # Errors
    ///
    /// The internal errors of [`post_list`].
    fn page_answer(&self, page: VisiblePostPage) -> HandlerResult {
        caching::cacheable_json(&post_list(&self.media.base, &self.warnings, page)?)
    }

    /// The answer of a list of the posts under one record, an author's or a
    /// label's (public-api.md §7.4, §7.5): the page of `list` as
    /// [`Self::answer`] makes it, or the public `404` when the record is
    /// missing or in the trash, whatever posts still name it (§3), so that
    /// neither is told from the other. A live record without a post of its
    /// own is the empty page.
    ///
    /// - `db`: the connection to read with.
    /// - `record`: what the live-row finder of the record's table answered
    ///   for the id of the path. The caller asks it before this, so the posts
    ///   are read only for a record that is public.
    /// - `list`: the posts under the record.
    /// - `paging`: the checked paging of the request.
    ///
    /// # Errors
    ///
    /// Every error of `record` but a missing row, and those of
    /// [`Self::answer`].
    pub(super) async fn answer_under<T>(
        &self,
        db: &DatabaseConnection,
        record: ModelResult<T>,
        list: VisibleList,
        paging: Paging,
    ) -> HandlerResult {
        if found(record)?.is_none() {
            return Ok(PublicError::new(ErrorCode::NotFound).into_response());
        }
        self.answer(db, list, paging).await
    }
}

/// The stored values that a cursor's page starts below
/// (`Cursor::keyset`).
///
/// - `cursor`: the checked `before`.
///
/// # Errors
///
/// An internal error when the cursor's day and the day after it both have
/// no Budapest midnight, which no day of the tz database has
/// (`domain::cursor`'s tests walk every day of the years in which the clocks
/// changed at midnight).
fn keyset(cursor: Cursor) -> Result<Keyset> {
    cursor.keyset().map_err(|error| {
        Error::string(&format!(
            "the cursor {cursor} has no position among the stored dates: {error}"
        ))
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

/// The post's live author, or `None` when it has none or its author is in
/// the trash or gone, which the admin's rules prevent (public-api.md §3),
/// with the warning of [`answered_author`]. Only a draft may have no author,
/// which is no defect and logs nothing (§7.3).
///
/// - `db`: the connection to read with.
/// - `warnings`: the once-log of the row warnings.
/// - `shown`: whether the post is a published one or a draft in preview.
/// - `post`: the post's row.
///
/// # Errors
///
/// A database error.
async fn live_author(
    db: &DatabaseConnection,
    warnings: &RowWarnings,
    shown: Shown,
    post: &posts::VisiblePostRow,
) -> Result<Option<authors::Model>> {
    let live = match (shown, post.author_id) {
        (Shown::Preview { .. }, None) => return Ok(None),
        (Shown::Published, None) => None,
        (_, Some(author_id)) => found(authors::Model::find_live_by_id(db, author_id).await)?,
    };
    Ok(answered_author(warnings, post.id, post.author_id, live))
}

/// The newest published posts, a page at a time.
///
/// The published posts, the newest first: by date, and on one date the
/// post with the higher id first, each with the fields of its card. A page
/// holds at most `limit` posts. For the next, older page, send the page's
/// `pageInfo.endCursor` back as `before`, percent-encoded (`#` is `%23`),
/// with the same `limit` and `featured`: `pageInfo.hasPreviousPage` is
/// `true` while older posts follow and `false` on the last page. With
/// `featured=true` only the featured posts are listed, and the page info is
/// that of their list. When no post is left, the answer is
/// `{"items": [], "pageInfo": {"endCursor": null, "hasPreviousPage": false}}`.
/// Media URLs are absolute and percent-encoded.
// The doc comment above is published as the operation's summary and
// description (docs/design/openapi-spike.md §3, rule 5), so the Rust-only
// notes are here. `pub(crate)`: `PublicApi` lists it, `routes` mounts it.
//
// The query is taken as the raw string and checked before the database is
// asked (recipe 3 step 3 of the project skill), so that a value that axum's
// `Query` could not hold is the documented `400`. Errors: a refused
// parameter is its `400`, answered here as the public `Error`, never as a
// `loco_rs::Error` (which Loco would log as a server failure). A database
// failure, a missing handle and a stored date that is no midnight are `500`s
// through `?`, logged by `crate::controllers::error`.
#[utoipa::path(
    get,
    path = LIST_ROUTE,
    tag = "posts",
    operation_id = "listPosts",
    params(PostPageQuery, FeaturedQuery),
    responses(
        (status = 200, description = "One page of the posts.", body = PostList),
        (
            status = 400,
            description = "`limit` is not an integer from 1 to 100 (`invalid_limit`), `before` \
                           cannot be read as a cursor (`invalid_cursor`), or `featured` is \
                           neither `true` nor `false` (`invalid_query`). The first of them, in \
                           this order, is reported.",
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
pub(crate) async fn list(State(ctx): State<AppContext>, RawQuery(raw): RawQuery) -> HandlerResult {
    let request = match list_request(raw.as_deref()) {
        Ok(request) => request,
        Err(rejection) => return Ok(PublicError::from(rejection).into_response()),
    };
    PostPages::of(&ctx)?
        .answer(&ctx.db, request.list, request.paging)
        .await
}

/// The published posts that contain a text, the newest first, one page at a
/// time.
///
/// A post is found by its title, its description or the text of its body, as
/// a reader sees it: words that formatting splits are found, and no HTML
/// markup is. The text may stand anywhere, inside a word too. Upper and lower
/// case are the same, and so are letters with and without accents. The items,
/// their order and the paging are those of the list of posts, and the page
/// info counts only the posts that are found: `before` and
/// `hasPreviousPage` stay within the search. When nothing is found, or no
/// post is left, the answer is
/// `{"items": [], "pageInfo": {"endCursor": null, "hasPreviousPage": false}}`.
// The doc comment above is published as the operation's summary and
// description (docs/design/openapi-spike.md §3, rule 5), so the Rust-only
// notes are here. `pub(crate)`: `PublicApi` lists it, `routes` mounts it.
//
// The query is read and the errors are answered as `list` does it, but for
// the `503` of a search that gets no place in the database in time (the
// module documentation).
#[utoipa::path(
    get,
    path = SEARCH_ROUTE,
    tag = "posts",
    operation_id = "searchPosts",
    params(SearchQuery, PostPageQuery),
    responses(
        (status = 200, description = "One page of the posts that are found.", body = PostList),
        (
            status = 400,
            description = "`limit` is not an integer from 1 to 100 (`invalid_limit`), `before` \
                           cannot be read as a cursor (`invalid_cursor`), or `q` is missing, \
                           empty, longer than 200 characters or holds U+0000 \
                           (`invalid_query`). The first of them, in this order, is reported.",
            body = PublicError
        ),
        (
            status = 500,
            description = "A database failure or a bug; the body has no internal details.",
            body = PublicError
        ),
        (
            status = 503,
            description = "The server is busy, for example with other searches, and did not \
                           complete this one (`server_busy`). Repeat the request after the \
                           seconds of `Retry-After`.",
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
pub(crate) async fn search(
    State(ctx): State<AppContext>,
    RawQuery(raw): RawQuery,
) -> HandlerResult {
    let ListRequest { paging, list } = match search_request(raw.as_deref()) {
        Ok(request) => request,
        Err(rejection) => return Ok(PublicError::from(rejection).into_response()),
    };
    let pages = PostPages::of(&ctx)?;
    let connections = search_connections(&ctx)?;
    let before = paging.before.map(keyset).transpose()?;
    // The read owns what it needs, because it may outlive the request.
    let db = ctx.db.clone();
    let read =
        async move { posts::Model::find_live_visible_page(&db, list, before, paging.limit).await };
    match connections.read(read).await? {
        Ok(page) => pages.page_answer(page),
        Err(refused) => Ok(server_busy_response(refused.retry_after_secs)),
    }
}

/// One post: everything that the post's page shows.
///
/// The post's card fields (title, description, colour, date, index image,
/// author and labels) with its body, its gallery and its author's
/// introduction. Without `token` only a published post is answered; any
/// other id, a draft's included, answers `404`. With `token`, the preview
/// of a draft, only the draft that the token belongs to is answered; a wrong
/// or replaced token, and every token of a published post, answer the same
/// `404`. A draft may have no author and no index image, and one without a
/// date shows today's. A preview must not be stored: it is `no-store` and
/// has no `ETag`. The body is HTML that the server has sanitised, to be
/// shown as it is. Media URLs are absolute and percent-encoded.
// The doc comment above is published as the operation's summary and
// description (docs/design/openapi-spike.md §3, rule 5), so the Rust-only
// notes are here. `pub(crate)`: `PublicApi` lists it, `routes` mounts it.
//
// The query is taken as the raw string, as the list's is. Errors: a refused
// id is `400 invalid_id`, and an id that no visible post has, or a token that
// opens nothing, `404`, both answered here as the public `Error`, never as a
// `loco_rs::Error` (which Loco would log as a server failure). A database
// failure, a missing handle, a panicked sanitiser run and a stored date that
// is no midnight are `500`s through `?`, logged by `crate::controllers::error`.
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
        PreviewQuery,
    ),
    responses(
        (
            status = 200,
            description = "The published post, or the draft that `token` opens.",
            body = PostDetail
        ),
        (
            status = 400,
            description = "The id is not a positive integer up to 2^53 − 1 (`invalid_id`).",
            body = PublicError
        ),
        (
            status = 404,
            description = "Without `token`: no published post has the id. With `token`: no draft \
                           has the id and this token. The answer is the same for all of these \
                           (`not_found`).",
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
    RawQuery(raw): RawQuery,
    answered: AnsweredRecord,
) -> HandlerResult {
    let (id, token) = match post_request(id, raw.as_deref()) {
        Ok(request) => request,
        Err(rejection) => return Ok(PublicError::from(rejection).into_response()),
    };
    // The handles first, so that a missing one is a 500 before any query.
    let media = public_media(&ctx)?;
    let warnings = row_warnings(&ctx)?;
    let serving = content_serving(&ctx)?;
    // A token asks for a draft and nothing else (§7.3): each kind of answer
    // has its own finder, and no published post is looked for with a token.
    let (shown, read) = match token {
        None => (
            Shown::Published,
            posts::Model::find_live_visible_by_id(&ctx.db, id).await,
        ),
        Some(token) => (
            Shown::preview(clock(&ctx)?.now())?,
            posts::Model::find_live_preview_by_id(&ctx.db, id, &token).await,
        ),
    };
    let Some(post) = found(read)? else {
        return Ok(PublicError::new(ErrorCode::NotFound).into_response());
    };
    // For the read counter (§15), which waits for the final answer.
    answered.note(post.id, matches!(shown, Shown::Preview { .. }));
    let author = live_author(&ctx.db, &warnings, shown, &post).await?;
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
    let detail = post_detail(&media.base, &warnings, shown, post, author, labels, content)?;
    match shown {
        Shown::Published => caching::cacheable_json(&detail),
        Shown::Preview { .. } => caching::preview_json(&detail),
    }
}

#[cfg(test)]
mod tests {
    use chrono::{FixedOffset, TimeZone as _};
    use serde_json::{Value, json};

    use super::*;
    use crate::domain::{
        api_path::{ApiFamily, api_family},
        search_term::{SearchTerm, SearchTermError},
        v1_params::SearchRejection,
    };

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
    fn the_routes_are_the_published_paths_under_the_public_api() {
        assert_eq!(LIST_ROUTE, "/api/v1/posts");
        assert_eq!(SEARCH_ROUTE, "/api/v1/posts/search");
        assert_eq!(ROUTE, "/api/v1/posts/{id}");
        for route in [LIST_ROUTE, SEARCH_ROUTE, ROUTE] {
            assert_eq!(api_family(route), Some(ApiFamily::V1), "{route}");
        }
        let routes = routes();
        assert_eq!(routes.prefix, None);
        assert_eq!(routes.handlers.len(), 3);
        assert_eq!(routes.handlers[0].uri, LIST_ROUTE);
        assert_eq!(routes.handlers[1].uri, SEARCH_ROUTE);
        assert_eq!(routes.handlers[2].uri, ROUTE);
        for handler in &routes.handlers {
            assert_eq!(
                handler.actions,
                [axum::http::Method::GET],
                "{}",
                handler.uri
            );
        }
    }

    /// A list row of post `id` on 2026-09-01 by author 3.
    fn summary_row(id: i64) -> VisiblePostSummaryRow {
        VisiblePostSummaryRow {
            id,
            title: format!("Bejegyzés {id}"),
            description: Some("Leírás".to_owned()),
            color: "#1e88e5".to_owned(),
            date: Some(midnight()),
            index_image: Some("index/a b.jpg".to_owned()),
            author_id: Some(3),
        }
    }

    /// A page of `rows` with author 3 and the labels given per post.
    fn page(
        rows: Vec<VisiblePostSummaryRow>,
        labels: Vec<(i64, Vec<labels::Model>)>,
        has_older: bool,
    ) -> VisiblePostPage {
        VisiblePostPage {
            posts: VisiblePosts {
                rows,
                authors: [(3, author(Some("c.png")))].into_iter().collect(),
                labels: labels.into_iter().collect(),
            },
            has_older,
        }
    }

    #[test]
    fn a_page_is_answered_with_its_items_in_order_and_the_last_one_s_cursor() {
        let list = post_list(
            &base(),
            &warnings(),
            page(
                vec![summary_row(9), summary_row(4)],
                vec![(4, vec![label(12), label(1)])],
                true,
            ),
        )
        .expect("a list");
        assert_eq!(
            serde_json::to_value(list).expect("serializes"),
            json!({
                "items": [
                    {
                        "id": 9,
                        "title": "Bejegyzés 9",
                        "description": "Leírás",
                        "color": "#1e88e5",
                        "date": "2026-09-01",
                        "indexImage": "https://media.example.org/storage/posts_images/index/a%20b.jpg",
                        "author": {
                            "id": 3,
                            "name": "Szerkesztőség",
                            "image": "https://media.example.org/storage/authors_images/c.png"
                        },
                        "labels": []
                    },
                    {
                        "id": 4,
                        "title": "Bejegyzés 4",
                        "description": "Leírás",
                        "color": "#1e88e5",
                        "date": "2026-09-01",
                        "indexImage": "https://media.example.org/storage/posts_images/index/a%20b.jpg",
                        "author": {
                            "id": 3,
                            "name": "Szerkesztőség",
                            "image": "https://media.example.org/storage/authors_images/c.png"
                        },
                        "labels": [
                            { "id": 12, "name": "Címke 12", "color": "#8e24aa" },
                            { "id": 1, "name": "Címke 1", "color": "#8e24aa" }
                        ]
                    }
                ],
                "pageInfo": { "endCursor": "2026-09-01#4", "hasPreviousPage": true }
            })
        );
    }

    #[test]
    fn the_last_page_and_the_empty_page_say_no_older_posts_follow() {
        let last = post_list(
            &base(),
            &warnings(),
            page(vec![summary_row(2)], Vec::new(), false),
        )
        .expect("a list");
        assert_eq!(
            last.page_info,
            PageInfo {
                end_cursor: Some("2026-09-01#2".to_owned()),
                has_previous_page: false
            }
        );
        let empty =
            post_list(&base(), &warnings(), page(Vec::new(), Vec::new(), false)).expect("a list");
        assert_eq!(
            serde_json::to_value(empty).expect("serializes"),
            json!({ "items": [], "pageInfo": { "endCursor": null, "hasPreviousPage": false } })
        );
    }

    #[test]
    fn an_item_s_unusable_values_are_null_with_their_warnings_on_their_rows() {
        let log = warnings();
        let post = VisiblePostSummaryRow {
            description: Some(String::new()),
            index_image: Some("index/".to_owned()),
            ..summary_row(5)
        };
        let item = post_summary(
            &base(),
            &log,
            post,
            Some(author(Some("../c.png"))),
            Vec::new(),
        )
        .expect("an item");
        assert_eq!(item.description, None, "an empty description is null");
        assert_eq!(item.index_image, None);
        assert_eq!(
            item.author.as_ref().map(|author| author.image.clone()),
            Some(None)
        );
        assert!(noted(&log, POSTS, 5, kind::INDEX_IMAGE));
        assert!(noted(&log, AUTHORS, 3, kind::AUTHOR_IMAGE));
        let missing_date = post_summary(
            &base(),
            &warnings(),
            VisiblePostSummaryRow {
                date: None,
                ..summary_row(5)
            },
            None,
            Vec::new(),
        )
        .expect_err("no date");
        assert!(
            missing_date.to_string().contains("post 5"),
            "{missing_date}"
        );
    }

    #[test]
    fn a_page_names_a_missing_or_trashed_author_as_null_with_its_warning() {
        let log = warnings();
        let without_author = VisiblePostSummaryRow {
            author_id: None,
            ..summary_row(7)
        };
        let trashed_author = VisiblePostSummaryRow {
            author_id: Some(99),
            ..summary_row(6)
        };
        let list = post_list(
            &base(),
            &log,
            page(vec![without_author, trashed_author], Vec::new(), false),
        )
        .expect("a list");
        assert_eq!(list.items[0].author, None);
        assert_eq!(list.items[1].author, None);
        assert!(noted(&log, POSTS, 7, kind::NO_AUTHOR));
        assert!(!noted(&log, POSTS, 7, kind::AUTHOR_TRASHED));
        assert!(noted(&log, POSTS, 6, kind::AUTHOR_TRASHED));
        assert!(!noted(&log, POSTS, 6, kind::NO_AUTHOR));
    }

    #[test]
    fn the_author_rule_warns_once_per_post_and_kind_and_keeps_a_live_author() {
        let log = warnings();
        assert_eq!(answered_author(&log, 1, None, None), None);
        assert_eq!(answered_author(&log, 1, None, None), None);
        assert!(noted(&log, POSTS, 1, kind::NO_AUTHOR));
        assert_eq!(answered_author(&log, 2, Some(3), None), None);
        assert!(noted(&log, POSTS, 2, kind::AUTHOR_TRASHED));
        let live = answered_author(&log, 3, Some(3), Some(author(None)));
        assert_eq!(live.map(|author| author.id), Some(3));
        assert!(!noted(&log, POSTS, 3, kind::AUTHOR_TRASHED));
        assert!(!noted(&log, POSTS, 3, kind::NO_AUTHOR));
    }

    #[test]
    fn an_id_beyond_every_cursor_is_an_internal_error_naming_the_post() {
        let error = post_list(
            &base(),
            &warnings(),
            page(vec![summary_row(9_007_199_254_740_992)], Vec::new(), false),
        )
        .expect_err("no cursor");
        assert!(
            error.to_string().contains("post 9007199254740992"),
            "{error}"
        );
    }

    #[test]
    fn the_list_query_is_checked_in_the_order_of_section_8() {
        let first_page = list_request(None).expect("no query");
        assert_eq!(first_page.paging.limit.get(), 20);
        assert_eq!(first_page.paging.before, None);
        assert_eq!(first_page.list, VisibleList::All);
        let next =
            list_request(Some("featured=true&limit=2&before=2026-02-13%236&x=y")).expect("a query");
        assert_eq!(next.paging.limit.get(), 2);
        assert_eq!(
            next.paging
                .before
                .map(|cursor| cursor.to_string())
                .as_deref(),
            Some("2026-02-13#6")
        );
        assert_eq!(next.list, VisibleList::Featured);
        assert_eq!(
            list_request(Some("featured=false")).map(|request| request.list),
            Ok(VisibleList::All)
        );
        // The first value of a repeated parameter counts (§2.5).
        assert_eq!(
            list_request(Some("limit=3&limit=0")).map(|request| request.paging.limit.get()),
            Ok(3)
        );
        for (raw, rejection) in [
            ("featured=yes&before=x&limit=0", Rejection::Limit),
            ("limit=+5", Rejection::Limit),
            ("limit=101", Rejection::Limit),
            (
                "featured=yes&before=x",
                Rejection::Cursor(crate::domain::cursor::CursorError::WrongFormat),
            ),
            (
                "before=2026-2-13%236",
                Rejection::Cursor(crate::domain::cursor::CursorError::WrongDate),
            ),
            (
                "before=2026-02-13%230",
                Rejection::Cursor(crate::domain::cursor::CursorError::InvalidId),
            ),
            ("featured=yes", Rejection::Featured),
            ("featured=", Rejection::Featured),
        ] {
            assert_eq!(list_request(Some(raw)), Err(rejection), "{raw}");
        }
    }

    #[test]
    fn the_search_query_is_checked_in_the_order_of_section_8_without_featured() {
        let term = |text: &str| {
            VisibleList::Search(SearchTerm::parse(text).expect("valid").expect("a term"))
        };
        let first_page = search_request(Some("q=+%C5%91szi+")).expect("a query");
        assert_eq!(first_page.paging.limit.get(), 20);
        assert_eq!(first_page.paging.before, None);
        assert_eq!(first_page.list, term("őszi"));
        // §7.2 has no `featured`, so a value that `/posts` refuses is ignored
        // (§2.1), and the first `q` counts.
        let next = search_request(Some(
            "featured=yes&q=a&limit=2&before=2026-02-13%236&q=%00&x=y",
        ))
        .expect("a query");
        assert_eq!(next.paging.limit.get(), 2);
        assert_eq!(
            next.paging
                .before
                .map(|cursor| cursor.to_string())
                .as_deref(),
            Some("2026-02-13#6")
        );
        assert_eq!(next.list, term("a"));
        for (raw, rejection) in [
            (Some("q=&before=x&limit=0"), Rejection::Limit),
            (
                Some("q=&before=x"),
                Rejection::Cursor(crate::domain::cursor::CursorError::WrongFormat),
            ),
            (None, Rejection::Search(SearchRejection::Missing)),
            (Some("limit=5"), Rejection::Search(SearchRejection::Missing)),
            (
                Some("q=a%00"),
                Rejection::Search(SearchTermError::InvalidCharacter.into()),
            ),
        ] {
            assert_eq!(search_request(raw), Err(rejection), "{raw:?}");
        }
    }

    #[test]
    fn a_record_s_list_is_checked_id_first_then_its_paging_without_featured() {
        let segment = |text: &str| Ok(Path(text.to_owned()));
        let (id, paging) =
            record_list_request(segment("007"), Some("before=2026-02-13%236&limit=2"))
                .expect("a request");
        assert_eq!((id, paging.limit.get()), (7, 2));
        assert_eq!(
            paging.before.map(|cursor| cursor.to_string()).as_deref(),
            Some("2026-02-13#6")
        );
        // DEC-8: no such parameter, so a value that `/posts` refuses is
        // ignored.
        let first_page = record_list_request(segment("7"), Some("featured=yes"));
        assert_eq!(first_page, record_list_request(segment("7"), None));
        assert_eq!(
            first_page.map(|(id, paging)| (id, paging.limit.get(), paging.before)),
            Ok((7, 20, None))
        );
        for (id, raw, rejection) in [
            ("x", "limit=0&before=x", Rejection::Id),
            ("0", "", Rejection::Id),
            ("7", "before=x&limit=0", Rejection::Limit),
            (
                "7",
                "before=x",
                Rejection::Cursor(crate::domain::cursor::CursorError::WrongFormat),
            ),
        ] {
            assert_eq!(
                record_list_request(segment(id), Some(raw)),
                Err(rejection),
                "{id}?{raw}"
            );
        }
    }

    #[test]
    fn a_finder_s_missing_row_is_none_and_its_other_errors_stay_errors() {
        assert_eq!(found(Ok(5)).expect("a row"), Some(5));
        assert_eq!(
            found::<i64>(Err(ModelError::EntityNotFound)).expect("no row"),
            None
        );
        let error = found::<i64>(Err(ModelError::msg("no connection"))).expect_err("a failure");
        assert!(error.to_string().contains("no connection"), "{error}");
    }

    #[test]
    fn an_author_is_answered_alike_in_a_post_and_alone_with_one_warning() {
        let log = warnings();
        let stored = authors::Model {
            description: Some("Első sor.\nMásodik.".to_owned()),
            created_by: Some(41),
            updated_by: Some(42),
            ..author(Some("a b.png"))
        };
        let alone = wire_author(&base(), &log, None, stored.clone());
        assert_eq!(
            serde_json::to_value(&alone).expect("serializes"),
            json!({
                "id": 3,
                "name": "Szerkesztőség",
                "description": "Első sor.\nMásodik.",
                "image": "https://media.example.org/storage/authors_images/a%20b.png"
            }),
            "the four public members and no other column"
        );
        assert_eq!(wire_author(&base(), &log, Some(612), stored), alone);
        assert!(!noted(&log, AUTHORS, 3, kind::AUTHOR_IMAGE));
        // A picture that names no file is noted on the author's row, under
        // the kind that the author's posts note it under, and an empty
        // introduction is none (§2.1).
        let broken = warnings();
        let unusable = authors::Model {
            description: Some(String::new()),
            ..author(Some("../c.png"))
        };
        let unusable = wire_author(&base(), &broken, None, unusable);
        assert_eq!((unusable.image, unusable.description), (None, None));
        assert!(noted(&broken, AUTHORS, 3, kind::AUTHOR_IMAGE));
    }

    #[test]
    fn a_cursor_s_keyset_is_its_day_s_midnight_or_the_next_one_s() {
        let cursor: Cursor = "2026-09-01#7".parse().expect("a cursor");
        assert_eq!(
            keyset(cursor).expect("a keyset"),
            Keyset {
                date: midnight().to_utc(),
                id: 7
            }
        );
        // A day on which the clocks skipped 00:00 (`domain::budapest`).
        let skipped: Cursor = "1981-03-29#7".parse().expect("a cursor");
        assert_eq!(keyset(skipped).expect("a keyset").id, 1);
    }

    #[test]
    fn a_post_is_answered_with_absolute_urls_its_author_and_its_labels_in_order() {
        let detail = post_detail(
            &base(),
            &warnings(),
            Shown::Published,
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
            Shown::Published,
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
        let without_author = post_detail(
            &base(),
            &warnings(),
            Shown::Published,
            row(),
            None,
            Vec::new(),
            None,
        )
        .expect("a detail");
        assert_eq!(without_author.author, None);
    }

    #[test]
    fn each_unusable_value_is_noted_once_on_the_row_that_stores_it() {
        // A post whose stored values are all usable notes nothing.
        let clean = warnings();
        post_detail(
            &base(),
            &clean,
            Shown::Published,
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
            Shown::Published,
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
            Shown::Published,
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
            Shown::Published,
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
        // A draft may lack a date, but a stored one that is no midnight is as
        // wrong in a draft as in a published post.
        for shown in [Shown::Published, preview()] {
            let not_midnight = post_detail(
                &base(),
                &warnings(),
                shown,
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
                "{shown:?}: {not_midnight}"
            );
        }
    }

    /// A preview on 2026-11-02.
    fn preview() -> Shown {
        Shown::Preview {
            today: "2026-11-02".parse().expect("a day"),
        }
    }

    #[test]
    fn a_draft_without_date_image_or_body_shows_today_null_and_the_empty_text() {
        let log = warnings();
        let bare = posts::VisiblePostRow {
            date: None,
            index_image: None,
            author_id: None,
            ..row()
        };
        let detail =
            post_detail(&base(), &log, preview(), bare, None, Vec::new(), None).expect("a detail");
        assert_eq!(detail.date.to_string(), "2026-11-02");
        assert_eq!(detail.index_image, None);
        assert_eq!(detail.author, None);
        assert_eq!(detail.content, "");
        // A draft may lack all of them, so none is a defect to log.
        for kind in [kind::INDEX_IMAGE, kind::NO_AUTHOR, kind::AUTHOR_TRASHED] {
            assert!(!noted(&log, POSTS, 612, kind), "{kind}");
        }
        // A stored date is shown as it is, never today's.
        let dated =
            post_detail(&base(), &log, preview(), row(), None, Vec::new(), None).expect("a detail");
        assert_eq!(dated.date.to_string(), "2026-09-01");
    }

    #[test]
    fn the_day_of_a_preview_is_the_budapest_day_of_the_clock() {
        // Budapest is two hours ahead of UTC in summer and one in winter, so
        // its midnights are 22:00 and 23:00 UTC.
        for (now, day) in [
            ("2026-07-14T21:59:59Z", "2026-07-14"),
            ("2026-07-14T22:00:00Z", "2026-07-15"),
            ("2026-12-31T22:59:59Z", "2026-12-31"),
            ("2026-12-31T23:00:00Z", "2027-01-01"),
        ] {
            let shown = Shown::preview(now.parse().expect("an instant")).expect("a day");
            assert_eq!(
                shown,
                Shown::Preview {
                    today: day.parse().expect("a day")
                },
                "{now}"
            );
        }
        // An instant outside the years of the wire has no day to show.
        assert!(Shown::preview(DateTime::<Utc>::MAX_UTC).is_err());
    }

    #[test]
    fn one_posts_request_is_checked_id_first_and_takes_the_first_token() {
        let request = |id: &str, raw: Option<&str>| post_request(Ok(Path(id.to_owned())), raw);
        for raw in [None, Some(""), Some("limit=5&Token=Ab1&tokens=Ab1")] {
            assert_eq!(request("0612", raw), Ok((612, None)), "{raw:?}");
        }
        // §7.3: a token that is present asks for a preview, whatever it is.
        for (raw, token) in [
            ("token=Ab1", "Ab1"),
            ("token=", ""),
            ("token", ""),
            ("x=y&%74oken=Ab1&token=Cd2", "Ab1"),
            ("token=&token=Ab1", ""),
            // Form decoding (§2.1): `+` and `%20` are a space, `%2B` a plus.
            ("token=a+b", "a b"),
            ("token=a%20b", "a b"),
            ("token=a%2Bb", "a+b"),
        ] {
            assert_eq!(
                request("612", Some(raw)),
                Ok((612, Some(token.to_owned()))),
                "{raw}"
            );
        }
        // §8: a refused id is a 400 whatever the token, and a token that no
        // stored one can equal is a wrong one.
        let long = format!("token={}", "a".repeat(256));
        for raw in ["token=Ab1", "token=%00", &long] {
            assert_eq!(request("0", Some(raw)), Err(Rejection::Id), "{raw}");
        }
        for raw in ["token=%00", "token=%00&token=Ab1", &long] {
            assert_eq!(request("612", Some(raw)), Err(Rejection::Token), "{raw}");
        }
    }
}
