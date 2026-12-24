//! Posts, „bejegyzések”, the school's news (ADR 0018 §1), on top of the
//! generated `posts` entity: the live-row finders that every read of posts
//! goes through (ADR 0011 §3), and the create and the edit, which write a
//! post under the safety net (ADR 0011 §7).
//!
//! A post in the trash has `deleted_at` set. [`Model::find_live`] is the one
//! place that leaves such rows out, and every other finder starts from it.
//! Live is not public: a live post may be a draft, so a public read also asks
//! for `published` (public-api.md §3).
//!
//! The admin reads [`PostRow`], which leaves the body out and adds the
//! author's name and the ids of the labels. The public read API reads
//! through [`Model::find_live_visible`], which adds the visibility rule of
//! `crate::domain::public_posts` (public-api.md §3) to the live posts, and
//! one post's answer as a [`VisiblePostRow`], with its body for the read path
//! (`super::content_serve`) and without the columns that never reach the
//! wire. A draft's preview reads the same row through a finder of its own
//! ([`Model::find_live_preview_by_id`]), the only public read that finds a
//! draft: by its id and its preview token together (public-api.md §7.3). The
//! post lists read one page at a time through
//! [`Model::find_live_visible_page`], the one paged read of every public post
//! list ([`VisibleList`] names which posts a list holds): the keyset of
//! public-api.md §5.3, a page of [`VisiblePostSummaryRow`]s, and the page's
//! live authors and labels in one query each ([`VisiblePosts`]). The archive
//! reads the same rows for one month, not paged
//! ([`Model::find_live_visible_between`]), and counts the visible posts of
//! each month ([`Model::count_live_visible_by_month`]).
//!
//! **The writes** ([`Model::create`], [`ActiveModel::edit`]) take the
//! transaction, the actor and a checked [`PostInput`], the only value they
//! write (parity SHR-10), as the authors' do (`super::authors`): the title,
//! the description, the date, the labels, the author, the colour, `featured`
//! and `published`, and beside it the index image and, for an edit, the
//! gallery (below). An edit also writes the body when the request sent one,
//! through the content write service (`super::content`): only a
//! [`StoredContent`] reaches the body columns, which [`PostEdit`] carries and
//! the edit's own `UPDATE` sets with the other columns, with the body's
//! integrity tag for this post (ADR 0013 §6; [`Model::stored_body`] reads it
//! back for `crate::domain::rich_text::integrity::verify`). An edit without one
//! leaves the stored body as it is, and a create writes none. Each writes the
//! row, the rows of [`super::post_labels`], then the post's next revision
//! ([`PostRevision`], which holds the body) and its activity entry, whose
//! label is the title, through `revisions::record_save`, all in that one
//! transaction (SHR-11). The row is written also when only the labels
//! changed, so its `updated_at` and `updated_by` always name the last save
//! (POS-H16). Whether an account may make a save at all is the caller's
//! question, the writer lock (`crate::domain::authz::check_post_save`), asked
//! of the row that [`Model::lock_live_by_id`] holds.
//!
//! **A published post has a live author** (ADR 0018 §1.3), or
//! [`refused_publish`] says what it lacks, on every save of one and not only
//! when it is published. The table's CHECK is the backstop.
//!
//! **Every post has an index image** (parity POS-H13; ADR 0009, "Post index
//! image"), an owned file (`super::owned_files`). The create takes the value of
//! a file that is in place already, and so does
//! [`ActiveModel::set_index_image`], which replaces the image. An edit keeps
//! the image or brings back one that the post had ([`kept_image`]). No write
//! takes "none", so no save can clear it. A replaced file stays until the post
//! is purged, because a revision shows it (ADR 0011 §6). Only a draft that
//! came without an image has none, and its next edit needs one.
//!
//! **The gallery** (POS-F02) is an ordered list of owned files. A new post has
//! none: it gets its images one by one, each from a file that is in place
//! already, through [`ActiveModel::add_gallery_image`], which puts it last. So
//! each has a revision of its own (ADR 0011 §4: every update writes one). An
//! edit keeps the list, takes files out of it, or brings earlier ones back
//! ([`kept_images`]). A legacy file that is no image stays like any other.
//!
//! **Publishing and unpublishing have an entry of their own.** A save that
//! changes `published` writes a `publish` or `unpublish` entry after its
//! `create`, `update` or `revert` entry, about the same revision, so that the
//! log's action filter finds every publish, and every save still has its own
//! entry. ADR 0011 §5 names the two actions and not whether they replace the
//! save's entry; the maintainer's answer keeps both ("Yes, two entries",
//! research: DECISIONS R49 (D210)).
//!
//! **The labels and the author of a save are live ones** (POS-H11), or
//! `revisions::refused_field` names the refused field. They are locked until
//! the save ends, so nobody can trash or purge one under it. The author is
//! checked on every save, a label only when the save adds it: a post keeps the
//! link of a label in the trash, so that a restore brings it back (ADR 0011
//! §3; research: DECISIONS R48 (D208)), and an edit of such a post sends it
//! along with the others.
//!
//! **The preview token** is made by the insert, in `before_save`: every post
//! has one from its first moment, and opening a form or saving a post again
//! writes none (ADR 0018 §1.5, parity POS-H09). [`Model::find_live_link_row`]
//! reads what the post's address outside the admin is made of (POS-H07), and
//! [`ActiveModel::regenerate_preview_token`] gives a draft a new token, which
//! ends its old preview link, with a `preview_link_regenerated` entry (POS-H06).
//! That is no content update, an exception to ADR 0011 §2 and §4 that ADR 0068
//! records (research: DECISIONS R51 (D224)): it writes no revision and leaves
//! `updated_at` and `updated_by` alone, because the token is a secret, no
//! content field, and never in a revision (`PostRevision`), and ADR 0018 §1.5
//! has the activity log record who replaced it. So it states no version and
//! makes no open post form stale (ADR 0064 §4).
//!
//! **The history** reads a post through [`Trashable`], which names its
//! snapshot type.
//!
//! **The trash** (parity POS-H01, POS-H10; ADR 0011 §3, §6) has the three
//! steps of `super::trash`: [`ActiveModel::move_to_trash`],
//! [`ActiveModel::restore`] and [`ActiveModel::purge`]. A post in the trash
//! keeps its author, its labels and its files, so a restore brings it back
//! whole. A restore is refused while the post's author is in the trash
//! ([`AuthorInTrash`]): a published post must have a live author (ADR 0018
//! §1.3), and ADR 0011 §3 refuses the restore of every post whose author is
//! trashed. Whether an account may take a step at all is the caller's
//! question, the writer lock (`crate::domain::authz::may_edit_post`), asked of
//! the row that [`Model::lock_live_by_id`] or [`Model::lock_trashed_by_id`]
//! holds. A purge deletes the row, its revisions and, through the foreign
//! key's `ON DELETE CASCADE`, its rows of [`super::post_labels`], and returns
//! the owned files that the row and its revisions named (the index image and
//! the gallery), which the caller removes after the commit. The editor's
//! uploads under `uploads/posts/<id>/` are no owned files: they stay, because
//! other documents may link to them (ADR 0011 §6).
//!
//! **The dashboard's figures** (ADR 0019 §6, parity NEW-12) are counted in
//! the submodule `dashboard`: [`Model::dashboard_statistics`] and
//! [`Model::waiting_drafts`].
//!
//! **The sitemap** (ADR 0019 §4). A model cannot queue a job (ADR 0008), so
//! the caller of a write asks what the write did to the sitemap
//! ([`Model::sitemap_entry`]) and commits with
//! `crate::workers::generate_sitemap::commit_then_enqueue`.
//! `tests/architecture/sitemap_writes.rs` fails for a write here, and for a
//! caller of one, that is not on its list with a decision about the sitemap.
//!
//! [`Model::seed_posts`] is the one write outside the safety net: the
//! invented posts of the development, test and E2E seed, without a revision
//! or an activity entry, as for the authors (ADR 0040).
//!
//! Nothing here may use `publish_at`, which is reserved for scheduled
//! publishing (ADR 0018 §1.6); `tests/architecture/publish_at.rs` checks it.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    ops::Range,
};

use chrono::{DateTime, NaiveDate, Utc};
use loco_rs::{hash, prelude::*};
use sea_orm::{
    DatabaseConnection, DatabaseTransaction, FromQueryResult, IntoSimpleExpr, PaginatorTrait,
    QueryOrder, QuerySelect, QueryTrait, Select, TransactionSession, UpdateMany, Value as SqlValue,
    sea_query::CaseStatement,
};
use serde_json::Value;

pub use super::_entities::posts::{ActiveModel, Column, Entity, Model};
use super::{
    activity_log::{self, EntityRef, Entry},
    authors,
    content::StoredContent,
    labels,
    list_page::{self, Page},
    owned_files::{files_of_record, kept_image, kept_images},
    post_labels,
    revisions::{self, Save},
    search,
    stale_save::Versioned,
    trash::{self, Deletion, Trashable},
};
use crate::domain::{
    activity::{Action, Actor},
    budapest,
    cursor::Keyset,
    input::{FieldError, FieldRule},
    list_query::ListQuery,
    owned_files::{FileOwner, OwnedPath},
    post_links::{LinkedPost, PreviewTokenRefusal, check_preview_regeneration},
    posts::{
        AUTHOR_ID_FIELD, GALLERY_OWNER, INDEX_IMAGE_OWNER, LABEL_IDS_FIELD, PostInput,
        PostRevision, PublishError,
    },
    public_posts::{PREVIEWABLE, PostState, VISIBLE},
    revision::{Reason, RevisionSnapshot},
    rich_text::integrity::{ContentEntity, StoredBody},
    search_term::SearchTerm,
    seed::{SEED_POST_COLOR, SEED_POST_IMAGE, SeedPost},
    sitemap::PostEntry,
    v1_params::Limit,
};

mod dashboard;

/// The `posts` entity, under the name Loco's generated models use.
pub type Posts = Entity;

/// How long a new preview token is, in ASCII letters and digits (ADR 0018
/// §1.5, parity POS-H09). An imported post keeps its legacy token of 80
/// (POS-H05).
pub const PREVIEW_TOKEN_CHARS: usize = 32;

/// A new preview token: [`PREVIEW_TOKEN_CHARS`] random ASCII letters and
/// digits from `loco_rs::hash::random_string` (rand's thread generator, a
/// cryptographic one), about 190 bits, which survive any decoding of a query
/// string (ADR 0018 §1.5, POS-H09). It is not checked against the other posts'
/// tokens: the unique index `posts_preview_token_key` refuses the
/// astronomically unlikely repeat. The legacy import gives it to the drafts
/// that come without a token (`tasks::import_mysql::posts`, ADR 0018 §1.5).
#[must_use]
pub fn new_preview_token() -> String {
    hash::random_string(PREVIEW_TOKEN_CHARS)
}

/// The ids of a post's labels in a select of `posts`, ascending, those of
/// trashed labels included: [`post_labels::Model::label_ids`] for every row
/// of a list at once. An empty array for a post without labels, never NULL.
const LABEL_IDS_SQL: &str = "ARRAY(SELECT post_labels.label_id FROM post_labels \
     WHERE post_labels.post_id = posts.id ORDER BY post_labels.label_id)";

/// `(posts.date, posts.id) < ($1, $2)`: whether a post is strictly older
/// than a position of the public lists' order, `date DESC, id DESC`, given
/// as the stored instant `$1` and the id `$2` (`crate::domain::cursor::Keyset`).
/// A row comparison is public-api.md §5.3's
/// `date < d OR (date = d AND id < i)` in one term, which PostgreSQL reads
/// as a range of the index `posts_published_date_id_idx`. The day became
/// its instant in Rust, never in SQL (ADR 0010 point 5).
const OLDER_THAN_SQL: &str = "(posts.date, posts.id) < ($1, $2)";

/// The first day of the Budapest calendar month of `posts.date`, a `date`:
/// what the archive's months (public-api.md §7.6) and the dashboard's
/// (`dashboard`, ADR 0019 §6) are grouped by, so that a post counts in the
/// same month in both.
///
/// The column stores the Budapest midnight of a day, which is 22:00 or 23:00
/// UTC of the day before, so in the session's zone, UTC, a post of the first
/// of a month would count in the month before. SQL that takes a month from
/// an instant therefore names the school's zone (ADR 0010 points 4 and 10;
/// `crate::domain::budapest::ZONE_NAME`), and truncates the wall time that
/// this gives, which has no zone any more.
const MONTH_SQL: &str = "(date_trunc('month', posts.date AT TIME ZONE 'Europe/Budapest'))::date";

impl Trashable for Entity {
    type Snapshot = PostRevision;

    /// The title, as the activity log keeps it (ADR 0011 §5).
    ///
    /// - `record`: the post.
    fn entry_label(record: &Model) -> Option<String> {
        Some(record.title.clone())
    }

    fn label_expr() -> Option<Expr> {
        Some(Column::Title.into_simple_expr())
    }
}

/// Why [`ActiveModel::edit`] refused a post before it wrote anything. A
/// programming error of the caller, never of the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EditPostError {
    /// The active model has no `id`, so no row can be addressed.
    #[error(
        "edit needs the post's id: build the active model from a stored row \
         (`into_active_model`)"
    )]
    NoId,
}

/// What a published post lacks, when that is why a save was refused
/// ([`PublishError`]): the posts' counterpart of `revisions::refused_field`.
///
/// - `error`: the error of [`Model::create`] or [`ActiveModel::edit`].
///
/// `None` for every other error.
#[must_use]
pub fn refused_publish(error: &ModelError) -> Option<PublishError> {
    match error {
        ModelError::Any(source) => source.downcast_ref().copied(),
        _ => None,
    }
}

/// The images that an edit keeps on the post or brings back from its history,
/// each by its address as the request sent it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditedImages<'a> {
    /// The address of the index image ([`kept_image`]).
    pub index_image: &'a str,
    /// The addresses of the whole gallery after the save, in order
    /// ([`kept_images`]).
    pub gallery: &'a [String],
}

/// What an edit of a post saves ([`ActiveModel::edit`]): the properties, the
/// images and, when the request sent one, the body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PostEdit<'a> {
    /// The checked properties.
    pub input: &'a PostInput,
    /// The index image and the gallery.
    pub images: EditedImages<'a>,
    /// The body that the content write service accepted, or `None` to keep
    /// the stored one.
    pub content: Option<&'a StoredContent>,
}

impl<'a> PostEdit<'a> {
    /// An edit of the properties and the images that keeps the stored body.
    ///
    /// - `input`: the checked properties.
    /// - `images`: the index image and the gallery.
    #[must_use]
    pub const fn new(input: &'a PostInput, images: EditedImages<'a>) -> Self {
        Self {
            input,
            images,
            content: None,
        }
    }

    /// This edit with `content` as the post's new body.
    ///
    /// - `content`: the body that the content write service accepted.
    #[must_use]
    pub const fn with_content(self, content: &'a StoredContent) -> Self {
        Self {
            content: Some(content),
            ..self
        }
    }
}

/// Why a preview token was not replaced, when that is why
/// [`ActiveModel::regenerate_preview_token`] failed: the posts' counterpart of
/// `revisions::refused_field`.
///
/// - `error`: the error of the write method.
///
/// `None` for every other error.
#[must_use]
pub fn refused_regeneration(error: &ModelError) -> Option<PreviewTokenRefusal> {
    match error {
        ModelError::Any(source) => source.downcast_ref().copied(),
        _ => None,
    }
}

/// The refusal of a restore of a post whose author is in the trash (ADR 0011
/// §3). [`author_in_trash`] reads it from the error.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the post's author, {author_id}, is in the trash")]
pub struct AuthorInTrash {
    /// The author's id.
    pub author_id: i64,
    /// The author's name, which the Hungarian message names: the row that
    /// blocks the restore.
    pub name: String,
}

/// The author in the trash that kept a post from being restored, for the
/// caller's `409` (`crate::dtos::admin::posts::restore_author_trashed_envelope`).
///
/// - `error`: the error of [`ActiveModel::restore`].
///
/// `None` for every other error.
#[must_use]
pub fn author_in_trash(error: &ModelError) -> Option<&AuthorInTrash> {
    match error {
        ModelError::Any(source) => source.downcast_ref(),
        _ => None,
    }
}

/// What the address of a post outside the admin is made of (parity POS-H07):
/// the columns that `crate::domain::post_links::post_link` reads, and no
/// other, so the body is not read for it.
///
/// Its `Debug` form hides the token, which lets anybody read the draft, as
/// `LinkedPost`'s does (`crate::domain::post_links`).
#[derive(Clone, PartialEq, Eq, FromQueryResult)]
pub struct LinkRow {
    /// `posts.id`.
    pub id: i64,
    /// `posts.published`.
    pub published: bool,
    /// `posts.author_id`.
    pub author_id: Option<i64>,
    /// `posts.preview_token`, which only a draft's link shows.
    pub preview_token: String,
}

impl fmt::Debug for LinkRow {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LinkRow")
            .field("id", &self.id)
            .field("published", &self.published)
            .field("author_id", &self.author_id)
            .field("preview_token", &format_args!("<redacted>"))
            .finish()
    }
}

/// A post's body as stored, with its policy and its integrity tag: the
/// columns that `crate::domain::rich_text::integrity::verify` reads, and no
/// other, for the admin's read of the body for editing (editor.md §8.2).
#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult)]
pub struct BodyRow {
    /// `posts.id`.
    pub id: i64,
    /// `posts.content`; `None` for a post that never had a body.
    pub content: Option<String>,
    /// `posts.content_policy`.
    pub content_policy: Option<String>,
    /// `posts.content_mac`.
    pub content_mac: Option<String>,
}

impl BodyRow {
    /// The body with what its tag binds, as [`Model::stored_body`] gives it
    /// for the whole row.
    #[must_use]
    pub fn stored_body(&self) -> StoredBody<'_> {
        StoredBody {
            entity: ContentEntity::Posts,
            id: self.id,
            content: self.content.as_deref(),
            policy: self.content_policy.as_deref(),
            mac: self.content_mac.as_deref(),
        }
    }
}

/// One post as the public read API answers it (public-api.md §6.2, §7.3): the
/// columns of `dtos::v1::posts::PostDetail` and the body with its policy and
/// integrity tag, for the read path of stored rich text
/// (`super::content_serve`), and none of the others: not the search text,
/// the flags, the preview token or the audit columns, which never reach the
/// wire (§6.2). A visible post ([`Model::find_live_visible_by_id`]), or a
/// draft that its preview token opened ([`Model::find_live_preview_by_id`]),
/// which alone may lack a date, an index image or an author.
#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult)]
pub struct VisiblePostRow {
    /// `posts.id`.
    pub id: i64,
    /// `posts.title`.
    pub title: String,
    /// `posts.description`.
    pub description: Option<String>,
    /// `posts.color`, `#rrggbb`.
    pub color: String,
    /// `posts.date`, a Europe/Budapest midnight; set for every published
    /// post (`posts_published_has_date`).
    pub date: Option<DateTimeWithTimeZone>,
    /// `posts.index_image`, `index/<name>`; set for every published post
    /// (`posts_published_has_index_image`).
    pub index_image: Option<String>,
    /// `posts.images`, a JSON array of `<name>`.
    pub images: Value,
    /// `posts.author_id`; set for every published post
    /// (`posts_published_has_author`).
    pub author_id: Option<i64>,
    /// `posts.content`; `None` for a post that never had a body.
    pub content: Option<String>,
    /// `posts.content_policy`.
    pub content_policy: Option<String>,
    /// `posts.content_mac`.
    pub content_mac: Option<String>,
}

impl VisiblePostRow {
    /// The columns that the row is read from, one for each field.
    const COLUMNS: [Column; 11] = [
        Column::Id,
        Column::Title,
        Column::Description,
        Column::Color,
        Column::Date,
        Column::IndexImage,
        Column::Images,
        Column::AuthorId,
        Column::Content,
        Column::ContentPolicy,
        Column::ContentMac,
    ];

    /// The body with what its tag binds, as [`Model::stored_body`] gives it
    /// for the whole row.
    #[must_use]
    pub fn stored_body(&self) -> StoredBody<'_> {
        StoredBody {
            entity: ContentEntity::Posts,
            id: self.id,
            content: self.content.as_deref(),
            policy: self.content_policy.as_deref(),
            mac: self.content_mac.as_deref(),
        }
    }
}

/// A visible post as a public list shows it (public-api.md §6.1): the
/// columns of `dtos::v1::posts::PostSummary`, without the body, the gallery
/// or any column that never reaches the wire.
#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult)]
pub struct VisiblePostSummaryRow {
    /// `posts.id`.
    pub id: i64,
    /// `posts.title`.
    pub title: String,
    /// `posts.description`.
    pub description: Option<String>,
    /// `posts.color`, `#rrggbb`.
    pub color: String,
    /// `posts.date`, a Europe/Budapest midnight; set for every published
    /// post (`posts_published_has_date`).
    pub date: Option<DateTimeWithTimeZone>,
    /// `posts.index_image`, `index/<name>`; set for every published post
    /// (`posts_published_has_index_image`).
    pub index_image: Option<String>,
    /// `posts.author_id`; set for every published post
    /// (`posts_published_has_author`).
    pub author_id: Option<i64>,
}

/// Which visible posts a public post list holds: its filter, within which
/// its page info is computed too (public-api.md §5.4). Every list has the
/// order, the keyset and the page of [`Model::find_live_visible_page`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VisibleList {
    /// Every visible post: `GET /posts`, and `featured=false` (§7.1).
    All,
    /// The visible posts that are featured: `GET /posts?featured=true`.
    Featured,
    /// The visible posts of the author with this id:
    /// `GET /authors/{id}/posts` (§7.4). The list does not ask whether the
    /// author is live, which decides the route's `404`: the caller does, with
    /// `authors::Model::find_live_by_id`.
    Author(i64),
    /// The visible posts that carry the label with this id, each once,
    /// whatever other labels they carry: `GET /labels/{id}/posts` (§7.5). A
    /// label in the trash keeps its links (`super::post_labels`), and the
    /// list does not ask whether the label is live, which decides the route's
    /// `404`: the caller does, with `labels::Model::find_live_by_id`.
    Label(i64),
    /// The visible posts whose title, description or body text contains the
    /// term, without regard to case and accents: `GET /posts/search` (§7.2).
    /// The body text is `content_text`, what a reader of the body sees, so
    /// no markup matches (ADR 0020 §2).
    Search(SearchTerm),
}

/// Posts of a public list, with what its items name, each read in one query
/// for all of them (public-api.md §7.1, point 4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisiblePosts {
    /// The posts, `date DESC, id DESC`.
    pub rows: Vec<VisiblePostSummaryRow>,
    /// The live authors of the posts, by id. A post whose author is missing
    /// here, which no write leaves, is the caller's to report.
    pub authors: BTreeMap<i64, authors::Model>,
    /// The live labels of the posts, by post id, the highest label id first;
    /// a post without a live label has no entry
    /// (`labels::Model::find_live_of_posts`).
    pub labels: BTreeMap<i64, Vec<labels::Model>>,
}

/// One page of a paged public post list (public-api.md §5.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisiblePostPage {
    /// The page's posts, at most the page's limit.
    pub posts: VisiblePosts,
    /// Whether at least one more post of the same list, older than the
    /// page's last, exists: the page info's `hasPreviousPage` (§5.4).
    /// `false` for an empty page.
    pub has_older: bool,
}

/// One calendar month with visible posts, as the archive counts them
/// (public-api.md §6.5, §7.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, FromQueryResult)]
pub struct VisibleMonthRow {
    /// The month's first day in the school's calendar. Never NULL: every
    /// published post has a date (`posts_published_has_date`).
    pub first_day: NaiveDate,
    /// How many visible posts have their date in the month, at least 1.
    pub posts: i64,
}

impl VisiblePosts {
    /// The posts `rows` with their live authors and labels, each read in one
    /// query for all of them. Neither query runs when there is no post.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `rows`: the posts, in the order of the list, which is kept.
    async fn of_rows<C>(db: &C, rows: Vec<VisiblePostSummaryRow>) -> ModelResult<Self>
    where
        C: ConnectionTrait,
    {
        let author_ids: Vec<i64> = rows.iter().filter_map(|row| row.author_id).collect();
        let post_ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
        // Each reads nothing for an empty list.
        let authors = authors::Model::find_live_by_ids(db, &author_ids).await?;
        let labels = labels::Model::find_live_of_posts(db, &post_ids).await?;
        Ok(Self {
            rows,
            authors,
            labels,
        })
    }
}

impl LinkRow {
    /// The stored post as `post_link` reads it.
    #[must_use]
    pub fn linked(&self) -> LinkedPost<'_> {
        LinkedPost {
            id: self.id,
            published: self.published,
            has_author: self.author_id.is_some(),
            preview_token: &self.preview_token,
        }
    }
}

impl From<Model> for LinkRow {
    /// The link columns of a stored row, such as the one that a write
    /// returns.
    ///
    /// - `post`: the row.
    fn from(post: Model) -> Self {
        Self {
            id: post.id,
            published: post.published,
            author_id: post.author_id,
            preview_token: post.preview_token,
        }
    }
}

/// A post as the admin list, the post's page and its form show it (parity
/// POS-L01, POS-F01): never its body, which may be long and which no list
/// shows.
#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult)]
pub struct PostRow {
    /// `posts.id`.
    pub id: i64,
    /// `posts.title`.
    pub title: String,
    /// `posts.description`.
    pub description: Option<String>,
    /// `posts.color`, `#rrggbb`.
    pub color: String,
    /// `posts.index_image`, `index/<name>`.
    pub index_image: Option<String>,
    /// `posts.images`, a JSON array of `<name>`.
    pub images: Value,
    /// The ids of the post's labels, ascending, those of trashed labels
    /// included.
    pub label_ids: Vec<i64>,
    /// `posts.author_id`.
    pub author_id: Option<i64>,
    /// `authors.name` of the post's author.
    pub author_name: Option<String>,
    /// `posts.featured`.
    pub featured: bool,
    /// `posts.date`, a Europe/Budapest midnight.
    pub date: Option<DateTimeWithTimeZone>,
    /// `posts.published`.
    pub published: bool,
    /// `posts.updated_at`, the version that an update of the post states
    /// (ADR 0064).
    pub updated_at: DateTimeWithTimeZone,
}

/// A post in the trash as its list reads it: the [`PostRow`] and the audit
/// columns of the delete, which `trash::with_deletions` turns into a
/// [`Deletion`].
#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult)]
struct TrashedPostRow {
    /// The post's columns, read under their own names.
    #[sea_orm(nested)]
    post: PostRow,
    /// `posts.deleted_at`, set for every post in the trash.
    deleted_at: DateTimeWithTimeZone,
    /// `posts.deleted_by`; NULL for the system.
    deleted_by: Option<i64>,
}

/// Every update of a post states the version that it is based on (ADR 0064).
impl Versioned for Entity {
    fn live_rows() -> sea_orm::Select<Self> {
        Model::find_live()
    }

    fn id_column() -> Column {
        Column::Id
    }

    fn updated_at_column() -> Column {
        Column::UpdatedAt
    }
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    /// Gives a new post its preview token, and otherwise saves the row
    /// unchanged.
    ///
    /// - `_db`: unused; the hook needs no query.
    /// - `insert`: whether the row is inserted. An update never changes the
    ///   token: a preview link that was sent to somebody keeps working.
    ///
    /// The token is [`PREVIEW_TOKEN_CHARS`] random ASCII letters and digits
    /// (`loco_rs::hash::random_string`), which survive any decoding of a
    /// query string (POS-H09). One that the caller set stays: the legacy
    /// import brings a post with its own (POS-H05).
    ///
    /// Loco's generated hook stamps `updated_at` from the system time on an
    /// update. backend3 takes stored instants from PostgreSQL's clock
    /// (recipe 7 steps 5 and 6 of the project skill), and the write paths
    /// set the audit columns themselves (ADR 0011 §2, §7).
    async fn before_save<C>(mut self, _db: &C, insert: bool) -> std::result::Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        if insert && self.preview_token.is_not_set() {
            self.preview_token = ActiveValue::Set(new_preview_token());
        }
        Ok(self)
    }
}

impl Model {
    /// The select of every live post, drafts included: the live-row helper
    /// of ADR 0011 §3, which every other finder of posts starts from.
    #[must_use]
    pub fn find_live() -> Select<Entity> {
        Entity::find().filter(Column::DeletedAt.is_null())
    }

    /// The live post with `id`, a draft or a published one.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the post's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no post has the id or it is in
    /// the trash, so a trashed post reads like a missing one; a database
    /// error otherwise.
    pub async fn find_live_by_id<C>(db: &C, id: i64) -> ModelResult<Self>
    where
        C: ConnectionTrait,
    {
        Self::find_live()
            .filter(Column::Id.eq(id))
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// The live post with `id`, its row locked until `txn` ends (`FOR
    /// UPDATE`): the read of an edit.
    ///
    /// - `txn`: the edit's transaction.
    /// - `id`: the post's id.
    ///
    /// The lock holds what the caller decides from the row true until the
    /// edit is committed: nobody can publish a draft in between, which would
    /// turn the edit into one of a published post (ADR 0018 §1.2).
    ///
    /// # Errors
    ///
    /// As for [`Model::find_live_by_id`].
    pub async fn lock_live_by_id(txn: &DatabaseTransaction, id: i64) -> ModelResult<Self> {
        Self::find_live()
            .filter(Column::Id.eq(id))
            .lock_exclusive()
            .one(txn)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// The select of every post in the trash, drafts included.
    #[must_use]
    pub fn find_trashed() -> Select<Entity> {
        Entity::find().filter(Column::DeletedAt.is_not_null())
    }

    /// The post with `id` in the trash.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the post's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no post has the id or it is live;
    /// a database error otherwise.
    pub async fn find_trashed_by_id<C>(db: &C, id: i64) -> ModelResult<Self>
    where
        C: ConnectionTrait,
    {
        Self::find_trashed()
            .filter(Column::Id.eq(id))
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// The post with `id` in the trash, its row locked until `txn` ends
    /// (`FOR UPDATE`): the read of a restore and of a purge.
    ///
    /// - `txn`: the step's transaction.
    /// - `id`: the post's id.
    ///
    /// The lock is the one that the step's own statement takes, so whether
    /// the post is published, which decides who may restore it (ADR 0018
    /// §1.2), and the author it has stay as read until the step is committed:
    /// a second restore or a purge waits, and then finds no post in the trash.
    ///
    /// # Errors
    ///
    /// As for [`Model::find_trashed_by_id`].
    pub async fn lock_trashed_by_id(txn: &DatabaseTransaction, id: i64) -> ModelResult<Self> {
        Self::find_trashed()
            .filter(Column::Id.eq(id))
            .lock_exclusive()
            .one(txn)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// The select of every live post as a [`PostRow`]. [`Model::rows_of`]
    /// says what it reads.
    fn find_live_rows() -> Select<Entity> {
        Self::rows_of(Self::find_live())
    }

    /// `posts` as [`PostRow`]s: the columns of the row alone, with the author
    /// left-joined, because a draft may have none. The labels are a
    /// subselect, not a join, so a post stays one row.
    ///
    /// - `posts`: the posts to read, live ones or those in the trash.
    fn rows_of(posts: Select<Entity>) -> Select<Entity> {
        posts
            .left_join(authors::Entity)
            .select_only()
            .columns([
                Column::Id,
                Column::Title,
                Column::Description,
                Column::Color,
                Column::IndexImage,
                Column::Images,
                Column::AuthorId,
                Column::Featured,
                Column::Date,
                Column::Published,
                Column::UpdatedAt,
            ])
            .expr_as(Expr::cust(LABEL_IDS_SQL), "label_ids")
            .column_as(authors::Column::Name, "author_name")
    }

    /// One page of the live posts, drafts included, and their total, as a
    /// checked list request asks (the shared admin list contract,
    /// `crate::domain::list_query`; the request was checked against
    /// `crate::domain::posts::LIST`).
    ///
    /// - `db`: the pool; the page and the total are read in one snapshot
    ///   ([`list_page::fetch_rows`]).
    /// - `query`: the checked request.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn list_live_page(
        db: &DatabaseConnection,
        query: &ListQuery,
    ) -> ModelResult<Page<PostRow>> {
        list_page::fetch_rows(db, Self::find_live_rows(), query).await
    }

    /// One page of the posts in the trash, drafts included, and their total,
    /// each with when and by whom it was deleted, as a checked list request
    /// with the trash filter asks: the [`PostRow`] of the live list, so the
    /// trash shows the same columns.
    ///
    /// - `db`: the pool; the page and the total are read in one snapshot
    ///   ([`list_page::fetch_rows`]), the names of the accounts in a second
    ///   read (`trash::with_deletions`).
    /// - `query`: the checked request.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn list_trashed_page(
        db: &DatabaseConnection,
        query: &ListQuery,
    ) -> ModelResult<Page<(PostRow, Deletion)>> {
        let select = Self::rows_of(Self::find_trashed())
            .column(Column::DeletedAt)
            .column(Column::DeletedBy);
        let page = list_page::fetch_rows::<Entity, TrashedPostRow>(db, select, query).await?;
        let rows = page
            .rows
            .into_iter()
            .map(|row| (row.post, row.deleted_at, row.deleted_by))
            .collect();
        Ok(Page {
            total: page.total,
            rows: trash::with_deletions(db, rows).await?,
        })
    }

    /// The live post with `id`, as the list shows it.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the post's id.
    ///
    /// # Errors
    ///
    /// As for [`Model::find_live_by_id`].
    pub async fn find_live_row_by_id<C>(db: &C, id: i64) -> ModelResult<PostRow>
    where
        C: ConnectionTrait,
    {
        Self::find_live_rows()
            .filter(Column::Id.eq(id))
            .into_model::<PostRow>()
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// The post with `id` in the trash, as the list shows it: what a delete
    /// answers, read in its transaction.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the post's id.
    ///
    /// # Errors
    ///
    /// As for [`Model::find_trashed_by_id`].
    pub async fn find_trashed_row_by_id<C>(db: &C, id: i64) -> ModelResult<PostRow>
    where
        C: ConnectionTrait,
    {
        Self::rows_of(Self::find_trashed())
            .filter(Column::Id.eq(id))
            .into_model::<PostRow>()
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// What the address of the live post `id` outside the admin is made of
    /// (parity POS-H07). It writes nothing: the token is the one that the
    /// insert made, or the last regeneration (POS-H06).
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the post's id.
    ///
    /// # Errors
    ///
    /// As for [`Model::find_live_by_id`].
    pub async fn find_live_link_row<C>(db: &C, id: i64) -> ModelResult<LinkRow>
    where
        C: ConnectionTrait,
    {
        Self::find_live()
            .select_only()
            .columns([
                Column::Id,
                Column::Published,
                Column::AuthorId,
                Column::PreviewToken,
            ])
            .filter(Column::Id.eq(id))
            .into_model::<LinkRow>()
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// The body of the live post `id` as stored, with its policy and its
    /// tag, and none of the other columns (the search text is as long as the
    /// body): what the admin's read of the body for editing serves through
    /// `super::content_serve::ContentServing::serve_content`.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the post's id.
    ///
    /// # Errors
    ///
    /// As for [`Model::find_live_by_id`].
    pub async fn find_live_body_row<C>(db: &C, id: i64) -> ModelResult<BodyRow>
    where
        C: ConnectionTrait,
    {
        Self::find_live()
            .select_only()
            .columns([
                Column::Id,
                Column::Content,
                Column::ContentPolicy,
                Column::ContentMac,
            ])
            .filter(Column::Id.eq(id))
            .into_model::<BodyRow>()
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// The select of every post that the public read API shows: the live
    /// posts in the state of `crate::domain::public_posts::VISIBLE`,
    /// published and not in the trash (public-api.md §3). Every public read
    /// of posts starts from it, so the post by id, the lists, the feeds and
    /// the sitemap show the same posts; a draft's preview has its own rule
    /// (§7.3).
    #[must_use]
    pub fn find_live_visible() -> Select<Entity> {
        // `find_live` leaves the trash out, which the rule asks for; the
        // assertion fails the build if the rule ever changes that.
        const { assert!(!VISIBLE.in_trash) };
        Self::find_live().filter(Column::Published.eq(VISIBLE.published))
    }

    /// Every visible post as the sitemap looks at it
    /// (`crate::domain::sitemap`, ADR 0019 §4), in no order: the id, the last
    /// change and the state, by which the sitemap's own selection judges the
    /// post once more. Never a body, a title or an author.
    ///
    /// - `db`: the connection or transaction to read with.
    ///
    /// # Errors
    ///
    /// [`ModelError::DbErr`] when the query fails.
    pub async fn find_live_visible_for_sitemap<C>(db: &C) -> ModelResult<Vec<PostEntry>>
    where
        C: ConnectionTrait,
    {
        type Row = (
            i64,
            bool,
            Option<DateTimeWithTimeZone>,
            DateTimeWithTimeZone,
        );
        let rows: Vec<Row> = Self::find_live_visible()
            .select_only()
            .columns([
                Column::Id,
                Column::Published,
                Column::DeletedAt,
                Column::UpdatedAt,
            ])
            .into_tuple()
            .all(db)
            .await?;
        Ok(rows
            .into_iter()
            .map(|(id, published, deleted_at, updated_at)| PostEntry {
                id,
                state: PostState {
                    published,
                    in_trash: deleted_at.is_some(),
                },
                updated_at: updated_at.to_utc(),
            })
            .collect())
    }

    /// The visible post `id` with the columns that its public answer is made
    /// of (public-api.md §6.2).
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the post's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no post has the id, or it is a
    /// draft or in the trash, so that none of them can be told apart; a
    /// database error otherwise.
    pub async fn find_live_visible_by_id<C>(db: &C, id: i64) -> ModelResult<VisiblePostRow>
    where
        C: ConnectionTrait,
    {
        Self::find_live_visible()
            .select_only()
            .columns(VisiblePostRow::COLUMNS)
            .filter(Column::Id.eq(id))
            .into_model::<VisiblePostRow>()
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// The draft `id` that the preview token `token` opens, with the columns
    /// of [`Model::find_live_visible_by_id`]: a live post in the state of
    /// `crate::domain::public_posts::PREVIEWABLE`, unpublished and not in the
    /// trash, whose stored token equals `token` byte for byte (public-api.md
    /// §3, §7.3).
    ///
    /// The id, the state and the token are one condition of one query, so
    /// the caller cannot learn which of them failed, and nothing compares a
    /// token outside the database.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the post's id.
    /// - `token`: the token as the request sent it, checked by
    ///   `crate::domain::v1_params::token`, because PostgreSQL refuses a text
    ///   with U+0000. It is a secret: nothing here logs it.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no post has the id, when it is
    /// published or in the trash, and when it has another token, so that none
    /// of them can be told apart; a database error otherwise.
    pub async fn find_live_preview_by_id<C>(
        db: &C,
        id: i64,
        token: &str,
    ) -> ModelResult<VisiblePostRow>
    where
        C: ConnectionTrait,
    {
        // As in `find_live_visible`: `find_live` leaves the trash out.
        const { assert!(!PREVIEWABLE.in_trash) };
        Self::find_live()
            .select_only()
            .columns(VisiblePostRow::COLUMNS)
            .filter(Column::Published.eq(PREVIEWABLE.published))
            .filter(Column::Id.eq(id))
            // Byte equality: the column has no collation of its own, so `=`
            // compares under the database's, and PostgreSQL only takes a
            // deterministic one there, under which two texts are equal only
            // when their bytes are. So another case, a space at the end or
            // another Unicode form of a letter is another token.
            .filter(Column::PreviewToken.eq(token))
            .into_model::<VisiblePostRow>()
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// One page of a public post list (public-api.md §5.3, §5.4, §7.1): the
    /// visible posts of `list` strictly older than `before`, the newest
    /// first, at most `limit` of them, with their live authors and labels.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `list`: which visible posts the list holds.
    /// - `before`: the position that the page starts below, from the
    ///   `before` cursor (`crate::domain::cursor::Cursor::keyset`), or `None`
    ///   for the first page.
    /// - `limit`: the most posts that the page holds, checked to be 1 to 100.
    ///
    /// The posts are ordered `date DESC, id DESC`, the order of the index
    /// `posts_published_date_id_idx`, and compared with `before` as the row
    /// `(date, id)`, which is §5.3's `date < d OR (date = d AND id < i)`: a
    /// backdated post, older than a post with a lower id, is never skipped.
    /// One more row than `limit` is read, and only tells whether older posts
    /// follow. The authors and the labels are read in one query each for the
    /// whole page, so a page takes three queries whatever its limit, and an
    /// empty page one.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn find_live_visible_page<C>(
        db: &C,
        list: VisibleList,
        before: Option<Keyset>,
        limit: Limit,
    ) -> ModelResult<VisiblePostPage>
    where
        C: ConnectionTrait,
    {
        let mut select = Self::find_live_visible();
        match list {
            VisibleList::All => {}
            VisibleList::Featured => select = select.filter(Column::Featured.eq(true)),
            VisibleList::Author(id) => select = select.filter(Column::AuthorId.eq(id)),
            VisibleList::Label(id) => select = select.filter(carries_label(id)),
            VisibleList::Search(term) => select = select.filter(contains_term(&term)),
        }
        if let Some(keyset) = before {
            // The stored column is `timestamptz`; the instant binds as one.
            let values = [
                SqlValue::from(keyset.date.fixed_offset()),
                SqlValue::from(keyset.id),
            ];
            select = select.filter(Expr::cust_with_values(OLDER_THAN_SQL, values));
        }
        let page_size = usize::from(limit.get());
        let mut rows = summaries_newest_first(select)
            .limit(u64::from(limit.get()) + 1)
            .into_model::<VisiblePostSummaryRow>()
            .all(db)
            .await?;
        let has_older = rows.len() > page_size;
        rows.truncate(page_size);
        Ok(VisiblePostPage {
            posts: VisiblePosts::of_rows(db, rows).await?,
            has_older,
        })
    }

    /// Every visible post whose date lies in `dates`, the newest first, with
    /// their live authors and labels: the posts of one archive month
    /// (public-api.md §7.7), not paged.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `dates`: the range of stored dates, its start included and its end
    ///   excluded, for example the bounds of a month
    ///   (`crate::domain::calendar_month::CalendarMonth::bounds`).
    ///
    /// The bare column is compared with two instants that Rust converted from
    /// their days (ADR 0010 point 5), so the read is a range of the index
    /// `posts_published_date_id_idx`, whose order, `date DESC, id DESC`, is
    /// the answer's. Three queries whatever the number of posts, and one for
    /// a range without any, as for a page ([`Self::find_live_visible_page`]).
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn find_live_visible_between<C>(
        db: &C,
        dates: Range<DateTime<Utc>>,
    ) -> ModelResult<VisiblePosts>
    where
        C: ConnectionTrait,
    {
        let select = Self::find_live_visible()
            .filter(Column::Date.gte(dates.start.fixed_offset()))
            .filter(Column::Date.lt(dates.end.fixed_offset()));
        let rows = summaries_newest_first(select)
            .into_model::<VisiblePostSummaryRow>()
            .all(db)
            .await?;
        VisiblePosts::of_rows(db, rows).await
    }

    /// The calendar months that have visible posts, the newest first, each
    /// with the number of its posts: the archive's index (public-api.md
    /// §7.6). A month without posts has no row.
    ///
    /// - `db`: the connection or transaction to read with.
    ///
    /// One query, which reads every visible post once: the months are counted
    /// from the posts on every request, so there is no copy that a save could
    /// leave out of date. PostgreSQL scans the table for it: nearly every post
    /// is visible, so a range of an index would leave out next to nothing.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn count_live_visible_by_month<C>(db: &C) -> ModelResult<Vec<VisibleMonthRow>>
    where
        C: ConnectionTrait,
    {
        Ok(Self::find_live_visible()
            .select_only()
            .column_as(Expr::cust(MONTH_SQL), "first_day")
            .column_as(Column::Id.count(), "posts")
            .group_by(Expr::cust(MONTH_SQL))
            .order_by_desc(Expr::cust(MONTH_SQL))
            .into_model::<VisibleMonthRow>()
            .all(db)
            .await?)
    }

    /// Creates the seed's posts that no live post names yet: the invented
    /// posts of the development, test and E2E seed
    /// (`crate::domain::seed::SEED_POSTS`), which `Hooks::seed` passes after
    /// it has checked the environment and seeded their authors.
    ///
    /// - `db`: the connection to write with; the posts are written in one
    ///   transaction of their own.
    /// - `posts`: the posts to create, in order, so their ids grow in that
    ///   order.
    ///
    /// A post whose title a live post already has is left out, as
    /// [`authors::Model::seed_authors`] leaves out a name. The insert gives
    /// each post a preview token of its own, so none is committed.
    ///
    /// Returns how many posts it created.
    ///
    /// # Errors
    ///
    /// [`ModelError::Message`] when no live author has a post's author name
    /// or its date has no midnight that can be stored, and
    /// [`ModelError::DbErr`] when a query fails. Nothing is written then.
    pub async fn seed_posts<C>(db: &C, posts: &[SeedPost]) -> ModelResult<u64>
    where
        C: ConnectionTrait + TransactionTrait,
    {
        let txn = db.begin().await?;
        let mut created = 0;
        for post in posts {
            let same_title = Self::find_live().filter(Column::Title.eq(post.title));
            if same_title.count(&txn).await? > 0 {
                continue;
            }
            let author_id = match post.author {
                Some(name) => {
                    let author = authors::Model::find_live()
                        .filter(authors::Column::Name.eq(name))
                        .order_by_asc(authors::Column::Id)
                        .one(&txn)
                        .await?
                        .ok_or_else(|| {
                            ModelError::Message(format!(
                                "the seed post {:?} needs the author {name:?}; seed the authors \
                                 first",
                                post.title
                            ))
                        })?;
                    Some(author.id)
                }
                None => None,
            };
            let date = post
                .date
                .map(budapest::date_to_stored_midnight)
                .transpose()
                .map_err(|error| {
                    ModelError::Message(format!(
                        "the date of the seed post {:?}: {error}",
                        post.title
                    ))
                })?;
            ActiveModel {
                title: ActiveValue::Set(post.title.to_owned()),
                color: ActiveValue::Set(SEED_POST_COLOR.to_owned()),
                index_image: ActiveValue::Set(post.published.then(|| SEED_POST_IMAGE.to_owned())),
                author_id: ActiveValue::Set(author_id),
                date: ActiveValue::Set(date.map(Into::into)),
                featured: ActiveValue::Set(post.featured),
                published: ActiveValue::Set(post.published),
                ..Default::default()
            }
            .insert(&txn)
            .await?;
            created += 1;
        }
        txn.commit().await?;
        Ok(created)
    }

    /// Creates a post as `actor`: the row and its labels, then its revision 1
    /// and its `create` entry, in `txn` (ADR 0011 §7), and returns the stored
    /// row.
    ///
    /// - `txn`: the save's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who creates it; its user id becomes `created_by` and
    ///   `updated_by`, NULL for [`Actor::System`] (ADR 0011 §2).
    /// - `input`: the checked properties.
    /// - `index_image`: the value of the post's image
    ///   (`super::media::StoredImage::stored_value`), whose file must be in
    ///   place already: never a value from a request.
    /// - `request_id`: Loco's request id, written on the revision and the
    ///   entry; `None` outside a request.
    ///
    /// # Errors
    ///
    /// - the errors of [`Model::check_new`], before any write;
    /// - every error of `revisions::record_save`, among them a refused
    ///   activity entry;
    /// - [`ModelError::DbErr`] when another statement fails.
    pub async fn create(
        txn: &DatabaseTransaction,
        actor: Actor,
        input: &PostInput,
        index_image: String,
        request_id: Option<String>,
    ) -> ModelResult<Self> {
        Self::check_new(txn, input).await?;
        let post = ActiveModel {
            created_by: ActiveValue::Set(actor.user_id()),
            index_image: ActiveValue::Set(Some(index_image)),
            // The other columns stay unset: `before_save` makes the preview
            // token, and the database fills in the rest, so the post starts
            // without a gallery, whose images come one by one after it.
            ..saved_columns(actor, input)
        }
        .insert(txn)
        .await?;
        post_labels::Model::replace_label_ids(txn, post.id, &BTreeSet::new(), input.label_ids())
            .await?;
        record_save(txn, actor, &post, false, Reason::Create, None, request_id).await?;
        Ok(post)
    }

    /// Checks what [`Model::create`] refuses of `input`, and writes nothing:
    /// the question to ask before the new post's image is received, which can
    /// take minutes and would leave its file behind.
    ///
    /// - `txn`: a transaction, in which the named records stay locked.
    /// - `input`: the checked properties.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with a [`FieldError`] when a label or the author
    ///   is not a live one (`revisions::refused_field`);
    /// - [`ModelError::Any`] with a [`PublishError`] for a post to publish
    ///   without a live author ([`refused_publish`]);
    /// - [`ModelError::DbErr`] when a query fails.
    pub async fn check_new(txn: &DatabaseTransaction, input: &PostInput) -> ModelResult<()> {
        check_references(txn, input, &BTreeSet::new()).await
    }

    /// The post's body as stored, with its policy, its integrity tag and
    /// what the tag binds, for `crate::domain::rich_text::integrity::verify`
    /// (editor.md §8.1, §8.2): whether these bytes may leave backend3
    /// verbatim, and whether `content_normalize` re-tags them.
    #[must_use]
    pub fn stored_body(&self) -> StoredBody<'_> {
        StoredBody {
            entity: ContentEntity::Posts,
            id: self.id,
            content: self.content.as_deref(),
            policy: self.content_policy.as_deref(),
            mac: self.content_mac.as_deref(),
        }
    }

    /// The post as the sitemap looks at it (`crate::domain::sitemap`). A
    /// caller that writes a post asks `SitemapEffect::of_post` with the row
    /// before the write and the row that the write returned.
    #[must_use]
    pub fn sitemap_entry(&self) -> PostEntry {
        PostEntry {
            id: self.id,
            state: PostState {
                published: self.published,
                in_trash: self.deleted_at.is_some(),
            },
            updated_at: self.updated_at.to_utc(),
        }
    }

    /// The post's revision snapshot: its fields as stored, with the ids of
    /// its labels (ADR 0011 §4).
    ///
    /// - `db`: the connection or transaction to read the labels with.
    ///
    /// # Errors
    ///
    /// [`ModelError::Any`] with a [`budapest::BudapestTimeError`] for a
    /// stored date that is no Budapest midnight, which the column's check
    /// rules out, and [`ModelError::DbErr`] when the query fails.
    pub async fn revision_snapshot<C>(&self, db: &C) -> ModelResult<PostRevision>
    where
        C: ConnectionTrait,
    {
        Ok(PostRevision {
            title: self.title.clone(),
            description: self.description.clone(),
            date: self
                .date
                .map(|midnight| budapest::midnight_to_date(midnight.to_utc()))
                .transpose()
                .map_err(ModelError::wrap)?,
            label_ids: post_labels::Model::label_ids(db, self.id).await?,
            author_id: self.author_id,
            color: self.color.clone(),
            index_image: self.index_image.clone(),
            images: self.images.clone(),
            featured: self.featured,
            published: self.published,
            content: self.content.clone(),
        })
    }
}

impl ActiveModel {
    /// Saves `edit` over this live post as `actor`: the row and its labels,
    /// then its next revision and the `update` entry (`revert` for a save that
    /// was loaded from an earlier revision) with the names of the changed
    /// fields, in `txn` (ADR 0011 §7), and returns the stored row.
    ///
    /// - `self`: the post, from a stored row (`into_active_model`). Only its
    ///   `id` is read, so a column set on `self` is never written (parity
    ///   SHR-10).
    /// - `txn`: the save's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who saves it; its user id becomes `updated_by`, NULL for
    ///   [`Actor::System`]. `created_at` and `created_by` stay as they are.
    /// - `edit`: the checked properties, the index image and the gallery, and
    ///   the body that the content write service accepted, if the request
    ///   sent one ([`PostEdit`]).
    /// - `revert_of`: the number of the revision that the editor loaded into
    ///   the form before this save, if any (ADR 0011 §4, "Revert"), as the
    ///   request gave it.
    /// - `request_id`: Loco's request id, written on the revision and the
    ///   entry; `None` outside a request.
    ///
    /// A save that changes `published` also writes the `publish` or
    /// `unpublish` entry (the module documentation). A body is written in the
    /// same `UPDATE` as the other columns, with its search text, its policy
    /// version and its integrity tag for this post
    /// ([`StoredContent::post_columns`]), so the revision holds it;
    /// without one, the stored body stays. It saves whatever `edit` says: the
    /// caller asks `crate::domain::authz::check_post_save` first, of a row it
    /// holds with [`Model::lock_live_by_id`].
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditPostError::NoId`] when `self` has no
    ///   `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no live post has the id;
    /// - [`ModelError::Any`] with a [`FieldError`] when a label that the post
    ///   does not have yet, or the author, is not a live one
    ///   (`revisions::refused_field`), before any write;
    /// - [`ModelError::Any`] with a [`PublishError`] when the post would be
    ///   published without a live author ([`refused_publish`]), before any
    ///   write;
    /// - the errors of [`kept_image`] and [`kept_images`], among them an
    ///   address that is no image of the post (`revisions::refused_field`),
    ///   before any write;
    /// - every error of `revisions::record_save`, among them a `revert_of`
    ///   that names no revision of the post (`revisions::unknown_revert_of`)
    ///   and a refused activity entry;
    /// - [`ModelError::DbErr`] when another statement fails.
    pub async fn edit(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        edit: PostEdit<'_>,
        revert_of: Option<i32>,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let PostEdit {
            input,
            images,
            content,
        } = edit;
        let id = self.stored_id()?;
        // Before the links are read: a second save of the post waits here, and
        // then compares with what this one stored.
        let stored = Model::lock_live_by_id(txn, id).await?;
        let stored_labels = post_labels::Model::label_ids(txn, id)
            .await?
            .into_iter()
            .collect();
        check_references(txn, input, &stored_labels).await?;
        let current = stored.index_image.as_deref();
        let address = Some(images.index_image);
        let index_image =
            kept_image::<PostRevision>(txn, INDEX_IMAGE_OWNER, id, current, address).await?;
        let (current, addresses) = (&stored.images, images.gallery);
        let gallery =
            kept_images::<PostRevision>(txn, GALLERY_OWNER, id, current, addresses).await?;
        let columns = ActiveModel {
            index_image: ActiveValue::Set(index_image),
            images: ActiveValue::Set(gallery.into()),
            ..saved_columns(actor, input)
        };
        // One statement for the body and the other columns: the body, its
        // search text, its policy version and its tag, made for this row,
        // never disagree (ADR 0013 §6).
        let columns = match content {
            Some(content) => content.post_columns(id, columns),
            None => columns,
        };
        let post = update_live(txn, id, Entity::update_many().set(columns)).await?;
        post_labels::Model::replace_label_ids(txn, id, &stored_labels, input.label_ids()).await?;
        let reason = Reason::of_edit(revert_of);
        record_save(
            txn,
            actor,
            &post,
            stored.published,
            reason,
            revert_of,
            request_id,
        )
        .await?;
        Ok(post)
    }

    /// Gives this live post a new index image as `actor`: the row, then its
    /// next revision and an `update` entry, in `txn`, as [`Self::edit`] writes
    /// them, and returns the stored row. The other fields and the labels stay
    /// as they are.
    ///
    /// - `self`, `txn`, `actor`, `request_id`: as for [`Self::edit`]. The
    ///   caller asks the writer lock first here too.
    /// - `stored_value`: the value of the new file
    ///   (`super::media::StoredImage::stored_value`), which must be in place
    ///   already: never a value from a request.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditPostError::NoId`] when `self` has no
    ///   `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no live post has the id;
    /// - every error of `revisions::record_save`, and [`ModelError::DbErr`]
    ///   when another statement fails.
    pub async fn set_index_image(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        stored_value: String,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let update =
            Entity::update_many().col_expr(Column::IndexImage, Expr::value(Some(stored_value)));
        self.save_new_image(txn, actor, update, request_id).await
    }

    /// Adds an image to the end of this live post's gallery as `actor`, and
    /// otherwise does what [`Self::set_index_image`] does, with the same
    /// arguments and errors.
    ///
    /// The database appends it to the list that the row has then, so two
    /// uploads at once both stay.
    ///
    /// # Errors
    ///
    /// As for [`Self::set_index_image`].
    pub async fn add_gallery_image(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        stored_value: String,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let longer =
            Expr::cust_with_values("images || jsonb_build_array($1::text)", [stored_value]);
        let update = Entity::update_many().col_expr(Column::Images, longer);
        self.save_new_image(txn, actor, update, request_id).await
    }

    /// The save of a new image: the row with `update` and `updated_by`, the
    /// next revision and an `update` entry.
    ///
    /// - `self`, `txn`, `actor`, `request_id`: as for
    ///   [`Self::set_index_image`].
    /// - `update`: sets the image's column.
    async fn save_new_image(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        update: UpdateMany<Entity>,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let update = update.col_expr(Column::UpdatedBy, Expr::value(actor.user_id()));
        let post = update_live(txn, self.stored_id()?, update).await?;
        // The flags are not written, so the post was published if it is.
        let reason = Reason::Update;
        record_save(txn, actor, &post, post.published, reason, None, request_id).await?;
        Ok(post)
    }

    /// Gives this live draft a new preview token as `actor`, so that its old
    /// preview link stops working, and writes the `preview_link_regenerated`
    /// entry, labelled with the title, in `txn` (ADR 0018 §1.5, parity
    /// POS-H06), and returns the stored row.
    ///
    /// - `self`: the post. Only its `id` is read, so an active model with
    ///   nothing but the id, `ActiveModel { id: Unchanged(id), ..Default::default() }`,
    ///   is enough; the method locks and reads the row itself, so the caller
    ///   neither locks it nor reads it first.
    /// - `txn`: the write's transaction; the caller commits it, or rolls it
    ///   back on any error, so the token and the entry go together.
    /// - `actor`: who replaces it, the entry's actor.
    /// - `request_id`: Loco's request id, written on the entry; `None`
    ///   outside a request.
    ///
    /// The row is locked first, so a save that publishes the post at the same
    /// time either comes before, and the post is refused as published, or
    /// after. Every account that may edit posts may replace a draft's token
    /// (ADR 0018 §1.2), so the caller asks no writer lock. No revision is
    /// written and `updated_at` and `updated_by` stay as they are (the module
    /// documentation says why), so the post's history shows the entry only.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditPostError::NoId`] when `self` has no
    ///   `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no live post has the id;
    /// - [`ModelError::Any`] with [`PreviewTokenRefusal::NotDraft`] for a
    ///   published post ([`refused_regeneration`]), before any write;
    /// - every error of `activity_log::record`, among them a refused entry;
    /// - [`ModelError::DbErr`] when another statement fails.
    pub async fn regenerate_preview_token(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = self.stored_id()?;
        let stored = Model::lock_live_by_id(txn, id).await?;
        check_preview_regeneration(stored.published).map_err(ModelError::wrap)?;
        let post = Entity::update_many()
            .col_expr(Column::PreviewToken, Expr::value(new_preview_token()))
            .filter(Column::Id.eq(id))
            .filter(Column::DeletedAt.is_null())
            .exec_with_returning(txn)
            .await?
            .into_iter()
            .next()
            .ok_or(ModelError::EntityNotFound)?;
        let entry = Entry {
            entity: Some(EntityRef::record(PostRevision::ENTITY_TYPE, id)),
            label: Entity::entry_label(&post),
            request_id,
            ..Entry::new(Action::PreviewLinkRegenerated)
        };
        activity_log::record(txn, actor, entry).await?;
        Ok(post)
    }

    /// Moves this live post to the trash as `actor`, with a `delete` entry
    /// ([`trash::move_to_trash`]), and returns the stored row. Its author,
    /// its labels and its files stay, so a restore brings it back whole
    /// (parity POS-H10).
    ///
    /// - `self`: the post, from a stored row; only its `id` is read.
    /// - `txn`: the delete's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who deletes it; its user id becomes `deleted_by`.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// A published post may be moved only by an account with `publish
    /// posts` (ADR 0018 §1.2): the caller asks that of the row that
    /// [`Model::lock_live_by_id`] holds, before it calls this.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no live post has the id, and every
    /// other error of [`trash::move_to_trash`].
    pub async fn move_to_trash(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        trash::move_to_trash::<Entity>(txn, actor, self, request_id).await
    }

    /// Brings this trashed post back as `actor`, with a `restore` entry
    /// ([`trash::restore`]), and returns the stored row, a published post
    /// published again.
    ///
    /// - `self`: the post, from a stored row; only its `id` is read.
    /// - `txn`: the restore's transaction; the caller commits it, or rolls
    ///   it back on any error.
    /// - `actor`: who restores it; its user id becomes `updated_by`.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// The post's row is locked first, then its author's `FOR SHARE`, the
    /// order of a save. The author's lock conflicts with the one that an
    /// author's delete takes, so of the two steps the second sees the first:
    /// a delete that came first refuses nothing and this restore is refused,
    /// and a delete that waited finds the restored post and is refused
    /// itself. A label in the trash refuses nothing: the post keeps its link
    /// (research: DECISIONS R48 (D208)). A published post may be restored only
    /// by an account with `publish posts` (ADR 0018 §1.2), which the caller
    /// asks before it calls this.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditPostError::NoId`] when `self` has no
    ///   `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no trashed post has the id;
    /// - [`ModelError::Any`] with [`AuthorInTrash`] while the post's author is
    ///   in the trash; nothing was written then;
    /// - every other error of [`trash::restore`].
    pub async fn restore(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = self.stored_id()?;
        let post = Model::lock_trashed_by_id(txn, id).await?;
        if let Some(author_id) = post.author_id {
            refuse_with_trashed_author(txn, author_id).await?;
        }
        trash::restore::<Entity>(txn, actor, self, request_id).await
    }

    /// Deletes this trashed post for good as `actor`, with its revisions, its
    /// links to labels and a `purge` entry that keeps its title
    /// ([`trash::purge`]), and returns the row as it was and the files of the
    /// images that the row and the revisions named (ADR 0011 §6).
    ///
    /// - `self`: the post, from a stored row; only its `id` is read.
    /// - `txn`: the **outermost** transaction of the purge, which becomes a
    ///   permanent-delete transaction. The caller ends it with
    ///   `crate::workers::delete_owned_files::commit_then_enqueue` and the
    ///   returned files, or rolls it back on any error.
    /// - `actor`: who purges it.
    /// - `owners`: the file-owner registry
    ///   (`crate::workers::delete_owned_files::OwnedFiles`).
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// The rows of [`super::post_labels`] go with the row, through the
    /// foreign key's `ON DELETE CASCADE`; the labels themselves stay. The
    /// files are those of [`files_of_record`]: the index image and the
    /// gallery of the row and of every revision. The editor's uploads under
    /// `uploads/posts/<id>/` are not among them and stay.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditPostError::NoId`] when `self` has no
    ///   `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no trashed post has the id;
    /// - [`ModelError::Any`] with an `OwnedFilesError` of
    ///   [`files_of_record`];
    /// - every other error of [`trash::purge`].
    pub async fn purge(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        owners: &[FileOwner],
        request_id: Option<String>,
    ) -> ModelResult<(Model, Vec<OwnedPath>)> {
        let id = self.stored_id()?;
        // The lock that the DELETE takes, from here on: a restore, after which
        // the post could get other images, waits.
        Model::lock_trashed_by_id(txn, id).await?;
        // Nothing names the files any more once the purge has run.
        let files = files_of_record::<PostRevision>(txn, owners, id)
            .await
            .map_err(ModelError::wrap)?;
        let post = trash::purge::<Entity>(txn, actor, self, request_id).await?;
        Ok((post, files))
    }

    /// The id of the post that an edit saves.
    ///
    /// # Errors
    ///
    /// [`ModelError::Any`] with [`EditPostError::NoId`] when `self` has none.
    fn stored_id(&self) -> ModelResult<i64> {
        match self.id {
            ActiveValue::Set(id) | ActiveValue::Unchanged(id) => Ok(id),
            ActiveValue::NotSet => Err(ModelError::wrap(EditPostError::NoId)),
        }
    }
}

/// `select` with the columns of a [`VisiblePostSummaryRow`], in the order of
/// every public post list, `date DESC, id DESC` (public-api.md §5.3): the
/// newest first, and of two posts of one day the higher id.
///
/// - `select`: the visible posts to list ([`Model::find_live_visible`] with
///   the list's filter).
fn summaries_newest_first(select: Select<Entity>) -> Select<Entity> {
    select
        .select_only()
        .columns([
            Column::Id,
            Column::Title,
            Column::Description,
            Column::Color,
            Column::Date,
            Column::IndexImage,
            Column::AuthorId,
        ])
        .order_by_desc(Column::Date)
        .order_by_desc(Column::Id)
}

/// Whether a post carries the label `id`: whether its id is among those that
/// the label's links name. A question about the post and no join, so a post
/// is one row of the list however many labels it carries.
///
/// - `id`: the label's id. Its links are read as they are stored, those of a
///   label in the trash too ([`VisibleList::Label`] says who asks).
///
/// PostgreSQL can answer it from either side, and each has its index: from the
/// posts, by `posts_published_date_id_idx`, whose order is the list's, with
/// each post's link looked up by the primary key of `post_labels` until the
/// page is full, which suits a label on many posts; or from the label's
/// links, by `post_labels_label_id_idx`, with those posts sorted, which suits
/// one on few.
fn carries_label(id: i64) -> Expr {
    Column::Id.in_subquery(
        post_labels::Entity::find()
            .select_only()
            .column(post_labels::Column::PostId)
            .filter(post_labels::Column::LabelId.eq(id))
            .into_query(),
    )
}

/// Whether a post's title, description or body text contains `term`
/// (public-api.md §7.2), by the one match of `super::search`. The two short
/// texts come first: a post that one of them finds is not asked for its
/// body text, whose folding is most of a search's cost.
///
/// - `term`: the checked term.
///
/// The match is the condition of a `CASE`, which is true for exactly the
/// same rows and only changes PostgreSQL's plan. The planner cannot tell how
/// many posts a folded `LIKE` finds and expects next to none, so it would
/// fold the texts of every visible post and sort what matched. It takes a
/// `CASE` as true for half of the rows, and so walks
/// `posts_published_date_id_idx`, whose order is the list's, and stops at the
/// page's last post: a term that many posts contain costs a page, not the
/// table. A term that few contain still reads every post (ADR 0020 §3, "No
/// index").
fn contains_term(term: &SearchTerm) -> Expr {
    let texts = [Column::Title, Column::Description, Column::ContentText];
    let found = search::any_contains(texts.map(IntoSimpleExpr::into_simple_expr), term);
    // Literals, not bound values: they are constants of the statement.
    CaseStatement::new()
        .case(found, Expr::cust("TRUE"))
        .finally(Expr::cust("FALSE"))
        .into()
}

/// Checks that a save names live records only (POS-H11), in the order of the
/// post form: the labels that it adds, then its author, which a published
/// post must have.
///
/// - `txn`: the save's transaction, in which the records stay locked.
/// - `input`: the checked properties.
/// - `stored_labels`: the ids of the labels that the post already has, which
///   are not asked about (the module documentation says why).
///
/// # Errors
///
/// [`ModelError::Any`] with a [`FieldError`] on the refused field, or with
/// [`PublishError::AuthorRequired`] for a published post without a live
/// author, and [`ModelError::DbErr`] when a query fails.
async fn check_references(
    txn: &DatabaseTransaction,
    input: &PostInput,
    stored_labels: &BTreeSet<i64>,
) -> ModelResult<()> {
    let unavailable =
        |field| ModelError::wrap(FieldError::new(field, FieldRule::UnavailableRecord));
    let added_labels = input.label_ids() - stored_labels;
    let live_labels = labels::Model::find_live();
    if !lock_every(txn, live_labels, labels::Column::Id, &added_labels).await? {
        return Err(unavailable(LABEL_IDS_FIELD));
    }
    let published = input.flags().published;
    if published && input.author_id().is_none() {
        return Err(ModelError::wrap(PublishError::AuthorRequired));
    }
    let author = input.author_id().into_iter().collect();
    let live_authors = authors::Model::find_live();
    match lock_every(txn, live_authors, authors::Column::Id, &author).await? {
        true => Ok(()),
        false if published => Err(ModelError::wrap(PublishError::AuthorRequired)),
        false => Err(unavailable(AUTHOR_ID_FIELD)),
    }
}

/// Refuses a restore while the post's author is in the trash (ADR 0011 §3),
/// and otherwise keeps the author's row locked until the restore ends.
///
/// - `txn`: the restore's transaction, which has locked the post's row.
/// - `author_id`: the post's author.
///
/// The author's row is locked `FOR SHARE` whether it is live or not, so a
/// delete of the author cannot pass between this check and the commit
/// ([`ActiveModel::restore`] says how the two meet). An author that no row
/// has cannot be: the foreign key restricts its purge.
///
/// # Errors
///
/// [`ModelError::Any`] with [`AuthorInTrash`], and [`ModelError::DbErr`].
async fn refuse_with_trashed_author(txn: &DatabaseTransaction, author_id: i64) -> ModelResult<()> {
    let author = authors::Entity::find_by_id(author_id)
        .lock_shared()
        .one(txn)
        .await?;
    match author {
        Some(author) if author.deleted_at.is_some() => Err(ModelError::wrap(AuthorInTrash {
            author_id,
            name: author.name,
        })),
        Some(_) | None => Ok(()),
    }
}

/// Runs `update`, with `updated_at`, on the live post `id` and returns the
/// stored row.
///
/// - `txn`: the save's transaction, whose start `updated_at` becomes.
/// - `id`: the post's id.
/// - `update`: sets the columns to write, never `id`.
///
/// # Errors
///
/// [`ModelError::EntityNotFound`] when no live post has the id, and
/// [`ModelError::DbErr`].
async fn update_live(
    txn: &DatabaseTransaction,
    id: i64,
    update: UpdateMany<Entity>,
) -> ModelResult<Model> {
    update
        .col_expr(Column::UpdatedAt, Expr::current_timestamp())
        .filter(Column::Id.eq(id))
        .filter(Column::DeletedAt.is_null())
        .exec_with_returning(txn)
        .await?
        .into_iter()
        .next()
        .ok_or(ModelError::EntityNotFound)
}

/// Locks the rows of `select` with the ids `ids` until `txn` ends, and
/// returns whether every one of them is there.
///
/// - `txn`: the save's transaction.
/// - `select`: the rows that the save may name, the live ones.
/// - `id_column`: their id column.
/// - `ids`: the ids; none asks nothing.
///
/// The lock is `FOR SHARE`: other saves may name the same records, while a
/// move to the trash or a permanent delete waits. Otherwise a save could be
/// committed with a label that went to the trash meanwhile, or fail with a
/// foreign key error. The rows are locked in the order of their ids.
async fn lock_every<E: EntityTrait>(
    txn: &DatabaseTransaction,
    select: Select<E>,
    id_column: E::Column,
    ids: &BTreeSet<i64>,
) -> ModelResult<bool> {
    if ids.is_empty() {
        return Ok(true);
    }
    // One array parameter and no list of them: PostgreSQL takes at most
    // 65,535 parameters, and a body has room for more ids.
    let found = select
        .select_only()
        .column(id_column)
        .filter(id_column.eq_any(ids.iter().copied()))
        .order_by_asc(id_column)
        .lock_shared()
        .into_tuple::<i64>()
        .all(txn)
        .await?;
    Ok(found.len() == ids.len())
}

/// The columns that a create and an edit both write from the checked
/// properties; the others stay unset.
///
/// - `actor`: who saves the post.
/// - `input`: the checked properties; no description is NULL (SHR-09).
fn saved_columns(actor: Actor, input: &PostInput) -> ActiveModel {
    ActiveModel {
        title: ActiveValue::Set(input.title().to_owned()),
        description: ActiveValue::Set(input.description().map(str::to_owned)),
        date: ActiveValue::Set(Some(input.midnight().into())),
        author_id: ActiveValue::Set(input.author_id()),
        color: ActiveValue::Set(input.color().to_owned()),
        featured: ActiveValue::Set(input.flags().featured),
        published: ActiveValue::Set(input.flags().published),
        updated_by: ActiveValue::Set(actor.user_id()),
        ..Default::default()
    }
}

/// Writes the revision of a save of `post` and its activity entry, labelled
/// with the title (ADR 0011 §4, §5), and then the `publish` or `unpublish`
/// entry of a save that changed `published` (the module documentation says
/// why): the second half of every write here.
///
/// - `txn`: the save's transaction, which wrote `post`.
/// - `actor`: who saved it.
/// - `post`: the stored row after the write, which the snapshot is built
///   from.
/// - `was_published`: whether the post was published before the save; `false`
///   for a create.
/// - `reason`: [`Reason::Create`], or an edit's [`Reason::of_edit`].
/// - `revert_of`: the revision that a revert was loaded from.
/// - `request_id`: Loco's request id, if any.
async fn record_save(
    txn: &DatabaseTransaction,
    actor: Actor,
    post: &Model,
    was_published: bool,
    reason: Reason,
    revert_of: Option<i32>,
    request_id: Option<String>,
) -> ModelResult<()> {
    let snapshot = post.revision_snapshot(txn).await?;
    let save = Save {
        label: Entity::entry_label(post),
        revert_of,
        request_id,
        ..Save::new(post.id, reason, &snapshot)
    };
    let saved = revisions::record_save(txn, actor, save).await?;
    let action = match (was_published, post.published) {
        (false, true) => Action::Publish,
        (true, false) => Action::Unpublish,
        (false, false) | (true, true) => return Ok(()),
    };
    let entry = Entry {
        entity: Some(EntityRef::record(PostRevision::ENTITY_TYPE, post.id)),
        revision_id: Some(saved.revision.id),
        label: saved.entry.label,
        request_id: saved.entry.request_id,
        ..Entry::new(action)
    };
    activity_log::record(txn, actor, entry).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use sea_orm::DbBackend;

    use super::*;

    #[test]
    fn a_post_s_month_is_taken_in_the_school_s_zone() {
        // ADR 0010 point 10: the literal names the one zone that Rust
        // converts the same dates in. What the archive and the dashboard
        // count with it is tested in tests/models/posts.rs and
        // tests/models/dashboard.rs.
        assert_eq!(MONTH_SQL.matches(budapest::ZONE_NAME).count(), 1);
    }

    /// A label's list asks about the post's id and joins nothing, so no post
    /// is twice in it. What it finds is tested in tests/models/posts.rs.
    #[test]
    fn a_label_s_posts_are_those_whose_id_its_links_name() {
        let statement = Entity::find()
            .select_only()
            .column(Column::Id)
            .filter(carries_label(7))
            .build(DbBackend::Postgres);
        assert_eq!(
            statement.sql,
            r#"SELECT "posts"."id" FROM "posts" WHERE "posts"."id" IN (SELECT "post_labels"."post_id" FROM "post_labels" WHERE "post_labels"."label_id" = $1)"#
        );
        assert_eq!(statement.values.expect("values").0, [SqlValue::from(7_i64)]);
    }

    /// The search asks the short texts first and binds the term, never
    /// writes it into the statement. What it finds is tested in
    /// tests/models/posts.rs, and the predicate itself in `super::search`.
    #[test]
    fn a_search_matches_the_title_the_description_and_then_the_body_text() {
        let term = SearchTerm::parse("50%'").expect("valid").expect("a term");
        let statement = Entity::find()
            .select_only()
            .column(Column::Id)
            .filter(contains_term(&term))
            .build(DbBackend::Postgres);
        let places: Vec<usize> = ["title", "description", "content_text"]
            .map(|column| format!(r#"lower("posts"."{column}" COLLATE hu_icu)"#))
            .iter()
            .map(|folded| statement.sql.find(folded.as_str()).expect(folded))
            .collect();
        assert!(places.is_sorted(), "{}", statement.sql);
        assert!(statement.sql.contains("(CASE WHEN "), "{}", statement.sql);
        assert!(
            statement.sql.ends_with(" THEN TRUE ELSE FALSE END)"),
            "{}",
            statement.sql
        );
        assert!(!statement.sql.contains("50%"), "{}", statement.sql);
        let bound = vec![SqlValue::from("50%'"); 3];
        assert_eq!(statement.values.expect("values").0, bound);
    }
}
