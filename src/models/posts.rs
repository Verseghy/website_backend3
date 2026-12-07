//! Posts, „bejegyzések”, the school's news (ADR 0018 §1), on top of the
//! generated `posts` entity: the live-row finders that every read of posts
//! goes through (ADR 0011 §3).
//!
//! A post in the trash has `deleted_at` set. [`Model::find_live`] is the one
//! place that leaves such rows out, and every other finder starts from it.
//! Live is not public: a live post may be a draft, so a public read also asks
//! for `published` (public-api.md §3).
//!
//! The admin list reads [`PostRow`], which leaves the body out and adds the
//! author's name. The writes under the safety net (ADR 0011 §7) and the
//! public reads come with their own slices; until then
//! [`Model::seed_posts`], the invented posts of the development, test and E2E
//! seed, is the one write, without a revision or an activity entry, as for
//! the authors (ADR 0040). A post's labels are the rows of
//! [`super::post_labels`].
//!
//! Nothing here may use `publish_at`, which is reserved for scheduled
//! publishing (ADR 0018 §1.6); `tests/architecture/publish_at.rs` checks it.

use loco_rs::{hash, prelude::*};
use sea_orm::{
    DatabaseConnection, FromQueryResult, PaginatorTrait, QueryOrder, QuerySelect, Select,
    TransactionSession,
};

pub use super::_entities::posts::{ActiveModel, Column, Entity, Model};
use super::{
    authors,
    list_page::{self, Page},
};
use crate::domain::{
    budapest,
    list_query::ListQuery,
    seed::{SEED_POST_COLOR, SEED_POST_IMAGE, SeedPost},
};

/// The `posts` entity, under the name Loco's generated models use.
pub type Posts = Entity;

/// How long a new preview token is, in ASCII letters and digits (ADR 0018
/// §1.5, parity POS-H09). An imported post keeps its legacy token of 80
/// (POS-H05).
const PREVIEW_TOKEN_CHARS: usize = 32;

/// A post as the admin list shows it (parity POS-L01): never its body, which
/// may be long and which no list shows.
#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult)]
pub struct PostRow {
    /// `posts.id`.
    pub id: i64,
    /// `posts.title`.
    pub title: String,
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
    /// Saves the row unchanged.
    ///
    /// - `_db`: unused; the hook needs no query.
    /// - `_insert`: unused.
    ///
    /// Loco's generated hook stamps `updated_at` from the system time on an
    /// update. backend3 takes stored instants from PostgreSQL's clock
    /// (recipe 7 steps 5 and 6 of the project skill), and the write paths
    /// set the audit columns themselves (ADR 0011 §2, §7).
    async fn before_save<C>(self, _db: &C, _insert: bool) -> std::result::Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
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

    /// The select of every live post as a [`PostRow`]: the columns of the row
    /// alone, with the author left-joined, because a draft may have none.
    fn find_live_rows() -> Select<Entity> {
        Self::find_live()
            .left_join(authors::Entity)
            .select_only()
            .columns([
                Column::Id,
                Column::Title,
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
    /// [`authors::Model::seed_authors`] leaves out a name. Each post gets a
    /// preview token of its own, made here, so none is committed.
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
                preview_token: ActiveValue::Set(hash::random_string(PREVIEW_TOKEN_CHARS)),
                ..Default::default()
            }
            .insert(&txn)
            .await?;
            created += 1;
        }
        txn.commit().await?;
        Ok(created)
    }
}
