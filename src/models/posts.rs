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
//! author's name. The public reads come with their own slice.
//!
//! **The writes** ([`Model::create`], [`ActiveModel::edit`]) take the
//! transaction, the actor and a checked [`PostInput`], the only value they
//! write (parity SHR-10), as the authors' do (`super::authors`): the title,
//! the description, the date and the colour. The labels, which are the rows
//! of [`super::post_labels`], the author, the content, the images, `featured`
//! and `published` come with their own slices, and a save leaves them as they
//! are. Each writes the row, then the post's next revision ([`PostRevision`])
//! and its activity entry, whose label is the title, through
//! `revisions::record_save`. Whether an account may edit a post at all is the
//! caller's question (`crate::domain::authz::may_edit_post`), asked of the
//! row that [`Model::lock_live_by_id`] holds.
//!
//! **The preview token** is made by the insert, in `before_save`: every post
//! has one from its first moment, and opening a form or saving a post again
//! writes none (ADR 0018 §1.5, parity POS-H09).
//!
//! **The history** reads a post through [`Trashable`], which names its
//! snapshot type. The steps of the trash come with their own slice.
//!
//! [`Model::seed_posts`] is the one write outside the safety net: the
//! invented posts of the development, test and E2E seed, without a revision
//! or an activity entry, as for the authors (ADR 0040).
//!
//! Nothing here may use `publish_at`, which is reserved for scheduled
//! publishing (ADR 0018 §1.6); `tests/architecture/publish_at.rs` checks it.

use loco_rs::{hash, prelude::*};
use sea_orm::{
    DatabaseConnection, DatabaseTransaction, FromQueryResult, IntoSimpleExpr, PaginatorTrait,
    QueryOrder, QuerySelect, Select, TransactionSession,
};

pub use super::_entities::posts::{ActiveModel, Column, Entity, Model};
use super::{
    authors,
    list_page::{self, Page},
    post_labels,
    revisions::{self, Save},
    trash::Trashable,
};
use crate::domain::{
    activity::Actor,
    budapest,
    list_query::ListQuery,
    posts::{PostInput, PostRevision},
    revision::Reason,
    seed::{SEED_POST_COLOR, SEED_POST_IMAGE, SeedPost},
};

/// The `posts` entity, under the name Loco's generated models use.
pub type Posts = Entity;

/// How long a new preview token is, in ASCII letters and digits (ADR 0018
/// §1.5, parity POS-H09). An imported post keeps its legacy token of 80
/// (POS-H05).
const PREVIEW_TOKEN_CHARS: usize = 32;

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
    /// `authors.name` of the post's author.
    pub author_name: Option<String>,
    /// `posts.featured`.
    pub featured: bool,
    /// `posts.date`, a Europe/Budapest midnight.
    pub date: Option<DateTimeWithTimeZone>,
    /// `posts.published`.
    pub published: bool,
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
            self.preview_token = ActiveValue::Set(hash::random_string(PREVIEW_TOKEN_CHARS));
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

    /// The select of every live post as a [`PostRow`]: the columns of the row
    /// alone, with the author left-joined, because a draft may have none.
    fn find_live_rows() -> Select<Entity> {
        Self::find_live()
            .left_join(authors::Entity)
            .select_only()
            .columns([
                Column::Id,
                Column::Title,
                Column::Description,
                Column::Color,
                Column::IndexImage,
                Column::Featured,
                Column::Date,
                Column::Published,
            ])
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

    /// Creates a post as `actor`, a draft: the row, then its revision 1 and
    /// its `create` entry, in `txn` (ADR 0011 §7), and returns the stored
    /// row.
    ///
    /// - `txn`: the save's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who creates it; its user id becomes `created_by` and
    ///   `updated_by`, NULL for [`Actor::System`] (ADR 0011 §2).
    /// - `input`: the checked properties.
    /// - `request_id`: Loco's request id, written on the revision and the
    ///   entry; `None` outside a request.
    ///
    /// # Errors
    ///
    /// Every error of `revisions::record_save`, among them a refused activity
    /// entry, and [`ModelError::DbErr`] when the insert fails.
    pub async fn create(
        txn: &DatabaseTransaction,
        actor: Actor,
        input: &PostInput,
        request_id: Option<String>,
    ) -> ModelResult<Self> {
        let post = ActiveModel {
            created_by: ActiveValue::Set(actor.user_id()),
            // The other columns stay unset: `before_save` makes the preview
            // token, and the database fills in the rest, so the post is a
            // draft that is not featured, without an author and images.
            ..saved_columns(actor, input)
        }
        .insert(txn)
        .await?;
        record_save(txn, actor, &post, Reason::Create, None, request_id).await?;
        Ok(post)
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
        })
    }
}

impl ActiveModel {
    /// Saves `input` over this live post as `actor`: the row, then its next
    /// revision and the `update` entry (`revert` for a save that was loaded
    /// from an earlier revision) with the names of the changed fields, in
    /// `txn` (ADR 0011 §7), and returns the stored row.
    ///
    /// - `self`: the post, from a stored row (`into_active_model`). Only its
    ///   `id` is read, so a column set on `self` is never written (parity
    ///   SHR-10).
    /// - `txn`: the save's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who saves it; its user id becomes `updated_by`, NULL for
    ///   [`Actor::System`]. `created_at` and `created_by` stay as they are.
    /// - `input`: the checked properties.
    /// - `revert_of`: the number of the revision that the editor loaded into
    ///   the form before this save, if any (ADR 0011 §4, "Revert"), as the
    ///   request gave it.
    /// - `request_id`: Loco's request id, written on the revision and the
    ///   entry; `None` outside a request.
    ///
    /// It edits a published post too: the caller asks
    /// `crate::domain::authz::may_edit_post` first, of a row it holds with
    /// [`Model::lock_live_by_id`].
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditPostError::NoId`] when `self` has no
    ///   `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no live post has the id;
    /// - every error of `revisions::record_save`, among them a `revert_of`
    ///   that names no revision of the post (`revisions::unknown_revert_of`)
    ///   and a refused activity entry;
    /// - [`ModelError::DbErr`] when another statement fails.
    pub async fn edit(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        input: &PostInput,
        revert_of: Option<i32>,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = match self.id {
            ActiveValue::Set(id) | ActiveValue::Unchanged(id) => id,
            ActiveValue::NotSet => return Err(ModelError::wrap(EditPostError::NoId)),
        };
        let post = Entity::update_many()
            .set(saved_columns(actor, input))
            .col_expr(Column::UpdatedAt, Expr::current_timestamp())
            .filter(Column::Id.eq(id))
            .filter(Column::DeletedAt.is_null())
            .exec_with_returning(txn)
            .await?
            .into_iter()
            .next()
            .ok_or(ModelError::EntityNotFound)?;
        let reason = Reason::of_edit(revert_of);
        record_save(txn, actor, &post, reason, revert_of, request_id).await?;
        Ok(post)
    }
}

/// The columns that every post save writes; the others stay unset.
///
/// - `actor`: who saves the post.
/// - `input`: the checked properties; no description is NULL (SHR-09).
fn saved_columns(actor: Actor, input: &PostInput) -> ActiveModel {
    ActiveModel {
        title: ActiveValue::Set(input.title().to_owned()),
        description: ActiveValue::Set(input.description().map(str::to_owned)),
        date: ActiveValue::Set(Some(input.midnight().into())),
        color: ActiveValue::Set(input.color().to_owned()),
        updated_by: ActiveValue::Set(actor.user_id()),
        ..Default::default()
    }
}

/// Writes the revision of a save of `post` and its activity entry, labelled
/// with the title (ADR 0011 §4, §5): the second half of [`Model::create`] and
/// [`ActiveModel::edit`].
///
/// - `txn`: the save's transaction, which wrote `post`.
/// - `actor`: who saved it.
/// - `post`: the stored row after the write, which the snapshot is built
///   from.
/// - `reason`: [`Reason::Create`], or an edit's [`Reason::of_edit`].
/// - `revert_of`: the revision that a revert was loaded from.
/// - `request_id`: Loco's request id, if any.
async fn record_save(
    txn: &DatabaseTransaction,
    actor: Actor,
    post: &Model,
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
    revisions::record_save(txn, actor, save).await?;
    Ok(())
}
