//! Authors, „szerzők”, the by-lines of posts (parity AUT-01 to AUT-04), on top
//! of the generated `authors` entity: the live-row finders that every read of
//! authors goes through (ADR 0011 §3), the create, the edit and the new
//! image, which write an author under the safety net (ADR 0011 §7), and the
//! three steps of the trash.
//!
//! An author in the trash has `deleted_at` set. [`Model::find_live`] is the
//! one place that leaves such rows out, and every other finder here starts
//! from it, so no read of live authors can forget the filter. The word
//! `live` in their names is what lets the public API call them
//! (`tests/architecture.rs`; recipe 2 step 4 of the project skill).
//!
//! **The writes** ([`Model::create`], [`ActiveModel::edit`],
//! [`ActiveModel::set_image`]) take the transaction, the actor and the checked
//! values, the only ones they write (parity SHR-10), as the labels' do
//! (`super::labels`). Each writes the row, then the author's next revision
//! ([`AuthorRevision`], built from the stored row) and its activity entry
//! through `revisions::record_save`. An author is a person, so the entry has
//! no label and keeps only the id (ADR 0011 §5). Two authors may share a name
//! (ADR 0009 sets no rule), so no index refuses a save.
//!
//! **The image** is an owned file (`super::owned_files`). An upload stores a
//! new file first, and [`ActiveModel::set_image`] then names it on the author;
//! an edit keeps the image, clears it or brings an earlier one back. Neither
//! removes the file of the image it replaces: the author's revisions still
//! show it, and a revert needs it (ADR 0011 §6; parity SHR-15).
//!
//! **The trash** ([`ActiveModel::move_to_trash`], [`ActiveModel::restore`],
//! [`ActiveModel::purge`]) follows `super::trash`, and refuses to take an
//! author away from its posts (parity AUT-04; ADR 0011 §3, §6): a delete while
//! a live post has the author, drafts included, and a purge while any post
//! has it, one in the trash included. The refusal names the posts
//! ([`PostsInTheWay`]).
//!
//! - Both lock the author's row first and read the posts in the next
//!   statement. A post save holds the row of the author that it names `FOR
//!   SHARE` (`super::posts`), so the delete waits for it and then sees its
//!   post, and a save that comes later waits for the delete and then finds no
//!   live author. No post row is locked.
//! - The foreign key `posts.author_id` is `ON DELETE RESTRICT` (ADR 0009), so
//!   even a purge that forgot the check could not leave a post without its
//!   author.
//! - A purge also gives the caller the files of the author's images, those
//!   that only an old revision names included, to remove after the commit
//!   (parity SHR-15).
//!
//! **The history** reads an author through [`Trashable`], which names its
//! snapshot type.
//!
//! [`Model::seed_authors`] is the one write outside the safety net: the
//! invented authors of the development, test and E2E seed, which, like the
//! seed's labels, carry no revision and no activity entry, because only local
//! databases ever hold them (ADR 0040).
//!
//! The entity derives no serde (`[package.metadata.db.entity]` in
//! `Cargo.toml`): an author goes out only through
//! `crate::dtos::admin::authors::AuthorResponse`.

use std::collections::{BTreeMap, BTreeSet};

use loco_rs::prelude::*;
use sea_orm::{
    DatabaseConnection, DatabaseTransaction, PaginatorTrait, QueryOrder, QuerySelect, Select,
    TransactionSession,
    sea_query::{Expr, LockType},
};

pub use super::_entities::authors::{ActiveModel, Column, Entity, Model};
use super::{
    list_page::{self, Page},
    owned_files::{files_of_record, kept_image},
    posts,
    revisions::{self, Save},
    stale_save::Versioned,
    trash::{self, Deletion, Trashable},
};
use crate::domain::{
    activity::Actor,
    authors::{AuthorInput, AuthorRevision, IMAGE_OWNER},
    list_query::ListQuery,
    owned_files::{FileOwner, OwnedPath},
    revision::Reason,
    seed::SeedAuthor,
    trash::{Dependents, MAX_NAMED_DEPENDENTS},
};

/// The `authors` entity, under the name Loco's generated models use.
pub type Authors = Entity;

/// `authors.id = ANY($1)`: whether an author is one of the ids that `$1`
/// lists, as a `bigint[]`, the form of `super::labels`' read of a page's
/// labels: one array parameter, however many ids.
const AUTHOR_OF_IDS_SQL: &str = "authors.id = ANY($1)";

impl Trashable for Entity {
    type Snapshot = AuthorRevision;

    /// No label: an author is a person, and the log keeps only the id
    /// (ADR 0011 §5).
    ///
    /// - `_record`: unused.
    fn entry_label(_record: &Model) -> Option<String> {
        None
    }

    fn label_expr() -> Option<Expr> {
        None
    }
}

/// Why a write of an [`ActiveModel`] refused an author before it read or
/// wrote anything. A programming error of the caller, never of the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EditAuthorError {
    /// The active model has no `id`, so no row can be addressed.
    #[error(
        "the write needs the author's id: build the active model from a stored row \
         (`into_active_model`)"
    )]
    NoId,
}

/// The refusal of a delete or a purge of an author that posts still have
/// (ADR 0011 §3, §6). [`posts_in_the_way`] reads it from the error.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{} posts have the author", posts.total)]
pub struct PostsInTheWay {
    /// The posts, the newest first: the live ones for a delete, and those in
    /// the trash too for a purge.
    pub posts: Dependents,
}

/// The posts that kept an author from being deleted or purged, for the
/// caller's `409` (`crate::dtos::admin::authors::has_posts_envelope`).
///
/// - `error`: the error of [`ActiveModel::move_to_trash`] or
///   [`ActiveModel::purge`].
///
/// `None` for every other error.
#[must_use]
pub fn posts_in_the_way(error: &ModelError) -> Option<&Dependents> {
    match error {
        ModelError::Any(source) => source
            .downcast_ref::<PostsInTheWay>()
            .map(|refusal| &refusal.posts),
        _ => None,
    }
}

/// Every update of an author states the version that it is based on (ADR 0064).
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
    /// The select of every live author, those not in the trash: the
    /// live-row helper of ADR 0011 §3, which every other finder of authors
    /// starts from.
    #[must_use]
    pub fn find_live() -> Select<Entity> {
        Entity::find().filter(Column::DeletedAt.is_null())
    }

    /// The live author with `id`.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the author's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no author has the id or it is in
    /// the trash, so a trashed author reads like a missing one; a database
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

    /// The live authors among `ids`, by id: the read through which a public
    /// list takes the authors of its page of posts, so that one query serves
    /// the whole page (public-api.md §7.1, point 4) and an author in the
    /// trash is never named (§3).
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `ids`: the authors' ids, usually those of a page of posts, which the
    ///   caller read with its own finder. A repeated id counts once; an empty
    ///   list sends no query. The ids go to the database as one array
    ///   parameter, so no number of them meets PostgreSQL's limit of bind
    ///   parameters.
    ///
    /// An id without a live author, missing or in the trash, has no entry.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn find_live_by_ids<C>(db: &C, ids: &[i64]) -> ModelResult<BTreeMap<i64, Self>>
    where
        C: ConnectionTrait,
    {
        if ids.is_empty() {
            return Ok(BTreeMap::new());
        }
        let ids: Vec<i64> = ids
            .iter()
            .copied()
            .collect::<BTreeSet<i64>>()
            .into_iter()
            .collect();
        let authors = Self::find_live()
            .filter(Expr::cust_with_values(AUTHOR_OF_IDS_SQL, [ids]))
            .all(db)
            .await?;
        Ok(authors
            .into_iter()
            .map(|author| (author.id, author))
            .collect())
    }

    /// The select of every author in the trash.
    #[must_use]
    pub fn find_trashed() -> Select<Entity> {
        Entity::find().filter(Column::DeletedAt.is_not_null())
    }

    /// The author with `id` in the trash.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the author's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no author has the id or it is
    /// live; a database error otherwise.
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

    /// One page of the live authors and their total, as a checked list
    /// request asks (the shared admin list contract,
    /// `crate::domain::list_query`; the request was checked against
    /// `crate::domain::authors::LIST`).
    ///
    /// - `db`: the pool; the page and the total are read in one snapshot
    ///   ([`list_page::fetch`]).
    /// - `query`: the checked request.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn list_live_page(
        db: &DatabaseConnection,
        query: &ListQuery,
    ) -> ModelResult<Page<Self>> {
        list_page::fetch(db, Self::find_live(), query).await
    }

    /// One page of the authors in the trash and their total, each with when
    /// and by whom it was deleted, as a checked list request with the trash
    /// filter asks ([`trash::trashed_page`]).
    ///
    /// - `db`: the pool; the page and the total are read in one snapshot.
    /// - `query`: the checked request.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn list_trashed_page(
        db: &DatabaseConnection,
        query: &ListQuery,
    ) -> ModelResult<Page<(Self, Deletion)>> {
        trash::trashed_page::<Entity>(db, query).await
    }

    /// Creates the seed's authors that no live author names yet: the
    /// invented authors of the development, test and E2E seed
    /// (`crate::domain::seed::SEED_AUTHORS`), which `Hooks::seed` passes
    /// after it has checked the environment.
    ///
    /// - `db`: the connection to write with; the authors are written in one
    ///   transaction of their own.
    /// - `authors`: the authors to create, in order, so their ids grow in
    ///   that order.
    ///
    /// An author whose name a live author already has is left out, and the
    /// live author stays as it is, so seeding twice gives the result of
    /// seeding once. No index enforces that (authors may share a name), so
    /// two seeds that run at the same time may both write. `created_by` and
    /// `updated_by` stay NULL: the system created them.
    ///
    /// Returns how many authors it created.
    ///
    /// # Errors
    ///
    /// [`ModelError::DbErr`] when a query fails. Nothing is written then.
    pub async fn seed_authors<C>(db: &C, authors: &[SeedAuthor]) -> ModelResult<u64>
    where
        C: ConnectionTrait + TransactionTrait,
    {
        let txn = db.begin().await?;
        let mut created = 0;
        for author in authors {
            let same_name = Self::find_live().filter(Column::Name.eq(author.name));
            if same_name.count(&txn).await? > 0 {
                continue;
            }
            ActiveModel {
                name: ActiveValue::Set(author.name.to_owned()),
                description: ActiveValue::Set(author.description.map(str::to_owned)),
                image: ActiveValue::Set(author.image.map(str::to_owned)),
                ..Default::default()
            }
            .insert(&txn)
            .await?;
            created += 1;
        }
        txn.commit().await?;
        Ok(created)
    }

    /// Creates an author as `actor`: the row, then its revision 1 and its
    /// `create` entry, in `txn` (ADR 0011 §7), and returns the stored row.
    ///
    /// - `txn`: the save's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who creates it; its user id becomes `created_by` and
    ///   `updated_by`, NULL for [`Actor::System`] (ADR 0011 §2).
    /// - `input`: the checked name and description.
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
        input: &AuthorInput,
        request_id: Option<String>,
    ) -> ModelResult<Self> {
        let author = ActiveModel {
            created_by: ActiveValue::Set(actor.user_id()),
            // `id`, the instants, the image and the trash columns stay unset:
            // the INSERT leaves them out, and the database fills them in.
            ..saved_columns(actor, input)
        }
        .insert(txn)
        .await?;
        record_save(txn, actor, &author, Reason::Create, None, request_id).await?;
        Ok(author)
    }

    /// The author's revision snapshot: its fields as stored (ADR 0011 §4).
    #[must_use]
    pub fn revision_snapshot(&self) -> AuthorRevision {
        AuthorRevision {
            name: self.name.clone(),
            description: self.description.clone(),
            image: self.image.clone(),
        }
    }
}

impl ActiveModel {
    /// Saves `input` over this live author as `actor`: the row, then its next
    /// revision and the `update` entry (`revert` for a save that was loaded
    /// from an earlier revision) with the names of the changed fields, in
    /// `txn` (ADR 0011 §7), and returns the stored row.
    ///
    /// - `self`: the author, from a stored row (`into_active_model`). Only
    ///   its `id` is read, so a column set on `self` is never written (parity
    ///   SHR-10).
    /// - `txn`: the save's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who saves it; its user id becomes `updated_by`, NULL for
    ///   [`Actor::System`]. `created_at` and `created_by` stay as they are.
    /// - `input`: the checked name and description.
    /// - `image`: the address of the image to keep or to bring back, as the
    ///   request sent it; `None` clears it ([`kept_image`]).
    /// - `revert_of`: the number of the revision that the editor loaded into
    ///   the form before this save, if any (ADR 0011 §4, "Revert"), as the
    ///   request gave it.
    /// - `request_id`: Loco's request id, written on the revision and the
    ///   entry; `None` outside a request.
    ///
    /// Only a live row is read and written, so an author that was moved to the
    /// trash after the caller read it is not found. The row is locked from the
    /// read on, so the image that the address is compared with is the one that
    /// this save replaces. `updated_at` becomes `CURRENT_TIMESTAMP`, the start
    /// of `txn`.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditAuthorError::NoId`] when `self` has
    ///   no `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no live author has the id;
    /// - the errors of [`kept_image`], among them an address that is no image
    ///   of the author (`super::revisions::refused_field`);
    /// - every error of `revisions::record_save`, among them a `revert_of`
    ///   that names no revision of the author
    ///   (`revisions::unknown_revert_of`) and a refused activity entry;
    /// - [`ModelError::DbErr`] when another statement fails.
    pub async fn edit(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        input: &AuthorInput,
        image: Option<&str>,
        revert_of: Option<i32>,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = self.stored_id()?;
        let current = lock_live(txn, id).await?;
        let stored =
            kept_image::<AuthorRevision>(txn, IMAGE_OWNER, id, current.image.as_deref(), image)
                .await?;
        let columns = ActiveModel {
            image: ActiveValue::Set(stored),
            ..saved_columns(actor, input)
        };
        let author = update_live(txn, id, columns).await?;
        record_save(
            txn,
            actor,
            &author,
            Reason::of_edit(revert_of),
            revert_of,
            request_id,
        )
        .await?;
        Ok(author)
    }

    /// Gives this live author a new image as `actor`: the row, then its next
    /// revision and an `update` entry, in `txn`, as [`Self::edit`] writes
    /// them, and returns the stored row. The other fields stay as they are.
    ///
    /// - `self`, `txn`, `actor`, `request_id`: as for [`Self::edit`].
    /// - `stored_value`: the value of the new file
    ///   (`super::media::StoredImage::stored_value`), which must be in place
    ///   already: never a value from a request.
    ///
    /// # Errors
    ///
    /// As for [`Self::edit`], without the refusals of its `image` and
    /// `revert_of`.
    pub async fn set_image(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        stored_value: String,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let columns = ActiveModel {
            image: ActiveValue::Set(Some(stored_value)),
            updated_by: ActiveValue::Set(actor.user_id()),
            ..Default::default()
        };
        let author = update_live(txn, self.stored_id()?, columns).await?;
        record_save(txn, actor, &author, Reason::Update, None, request_id).await?;
        Ok(author)
    }

    /// Moves this live author to the trash as `actor`, with a `delete` entry
    /// ([`trash::move_to_trash`]), and returns the stored row. The image's
    /// file stays, so a restore brings the author back with it.
    ///
    /// - `self`: the author, from a stored row; only its `id` is read.
    /// - `txn`: the delete's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who deletes it; its user id becomes `deleted_by`.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditAuthorError::NoId`] when `self` has
    ///   no `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no live author has the id;
    /// - [`ModelError::Any`] with [`PostsInTheWay`] while a live post, a
    ///   draft included, has the author; nothing was written then;
    /// - every other error of [`trash::move_to_trash`].
    pub async fn move_to_trash(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = self.stored_id()?;
        lock_live(txn, id).await?;
        refuse_with_posts(txn, posts::Model::find_live(), id).await?;
        trash::move_to_trash::<Entity>(txn, actor, self, request_id).await
    }

    /// Brings this trashed author back as `actor`, with a `restore` entry
    /// ([`trash::restore`]), and returns the stored row. Nothing refuses it:
    /// two authors may share a name.
    ///
    /// - `self`: the author, from a stored row; only its `id` is read.
    /// - `txn`: the restore's transaction; the caller commits it, or rolls
    ///   it back on any error.
    /// - `actor`: who restores it; its user id becomes `updated_by`.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no trashed author has the id, and
    /// every other error of [`trash::restore`].
    pub async fn restore(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        trash::restore::<Entity>(txn, actor, self, request_id).await
    }

    /// Deletes this trashed author for good as `actor`, with its revisions
    /// and a `purge` entry ([`trash::purge`]), and returns the row as it was
    /// and the files of the images that the row and the revisions named.
    ///
    /// - `self`: the author, from a stored row; only its `id` is read.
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
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditAuthorError::NoId`] when `self` has
    ///   no `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no trashed author has the id;
    /// - [`ModelError::Any`] with [`PostsInTheWay`] while a post, live or in
    ///   the trash, has the author; nothing was written then;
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
        // the author could get another image, waits.
        Model::find_trashed()
            .filter(Column::Id.eq(id))
            .lock_exclusive()
            .one(txn)
            .await?
            .ok_or(ModelError::EntityNotFound)?;
        refuse_with_posts(txn, posts::Entity::find(), id).await?;
        // Nothing names the files any more once the purge has run.
        let files = files_of_record::<AuthorRevision>(txn, owners, id)
            .await
            .map_err(ModelError::wrap)?;
        let author = trash::purge::<Entity>(txn, actor, self, request_id).await?;
        Ok((author, files))
    }

    /// The id of the stored row that this active model was built from.
    ///
    /// # Errors
    ///
    /// [`ModelError::Any`] with [`EditAuthorError::NoId`] when it has none.
    fn stored_id(&self) -> ModelResult<i64> {
        match self.id {
            ActiveValue::Set(id) | ActiveValue::Unchanged(id) => Ok(id),
            ActiveValue::NotSet => Err(ModelError::wrap(EditAuthorError::NoId)),
        }
    }
}

/// Reads the live author `id` and locks its row until `txn` ends.
///
/// - `txn`: the transaction of the edit or the delete.
/// - `id`: the author's id.
///
/// The lock is the one that an `UPDATE` takes: a stronger one would also hold
/// up the foreign key check of a post that names this author.
///
/// # Errors
///
/// [`ModelError::EntityNotFound`] when no live author has the id, and
/// [`ModelError::DbErr`].
async fn lock_live(txn: &DatabaseTransaction, id: i64) -> ModelResult<Model> {
    Model::find_live()
        .filter(Column::Id.eq(id))
        .lock(LockType::NoKeyUpdate)
        .one(txn)
        .await?
        .ok_or(ModelError::EntityNotFound)
}

/// Refuses a step of the trash while one of `posts` has the author.
///
/// - `txn`: the step's transaction, which has locked the author's row. This
///   statement comes after the lock, so it sees the post of a save that the
///   lock waited for (READ COMMITTED).
/// - `posts`: the posts that stand in the step's way.
/// - `author_id`: the author's id.
///
/// # Errors
///
/// [`ModelError::Any`] with [`PostsInTheWay`], and [`ModelError::DbErr`].
async fn refuse_with_posts(
    txn: &DatabaseTransaction,
    posts: Select<posts::Entity>,
    author_id: i64,
) -> ModelResult<()> {
    let rows: Vec<(String, i64)> = posts
        .select_only()
        .column(posts::Column::Title)
        // PostgreSQL counts the window before it applies the LIMIT, so each
        // row carries the number of all the posts.
        .expr_as(Expr::cust("COUNT(*) OVER ()"), "total")
        .filter(posts::Column::AuthorId.eq(author_id))
        .order_by_desc(posts::Column::Id)
        .limit(MAX_NAMED_DEPENDENTS)
        .into_tuple()
        .all(txn)
        .await?;
    let Some(&(_, total)) = rows.first() else {
        return Ok(());
    };
    let names = rows.into_iter().map(|(title, _)| title).collect();
    Err(ModelError::wrap(PostsInTheWay {
        posts: Dependents { total, names },
    }))
}

/// Writes `columns` and the save's instant on the live author `id`, and
/// returns the stored row.
///
/// - `txn`: the save's transaction.
/// - `id`: the author's id.
/// - `columns`: the columns to write; an unset one stays as it is.
///
/// # Errors
///
/// [`ModelError::EntityNotFound`] when no live author has the id, and
/// [`ModelError::DbErr`].
async fn update_live(
    txn: &DatabaseTransaction,
    id: i64,
    columns: ActiveModel,
) -> ModelResult<Model> {
    Entity::update_many()
        .set(columns)
        .col_expr(Column::UpdatedAt, Expr::current_timestamp())
        .filter(Column::Id.eq(id))
        .filter(Column::DeletedAt.is_null())
        .exec_with_returning(txn)
        .await?
        .into_iter()
        .next()
        .ok_or(ModelError::EntityNotFound)
}

/// The columns that a create and an edit both write; the others stay unset.
///
/// - `actor`: who saves the author.
/// - `input`: the checked name and description; no description is NULL
///   (SHR-09).
fn saved_columns(actor: Actor, input: &AuthorInput) -> ActiveModel {
    ActiveModel {
        name: ActiveValue::Set(input.name().to_owned()),
        description: ActiveValue::Set(input.description().map(str::to_owned)),
        updated_by: ActiveValue::Set(actor.user_id()),
        ..Default::default()
    }
}

/// Writes the revision of a save of `author` and its activity entry, without
/// a label (ADR 0011 §4, §5): the second half of every write here.
///
/// - `txn`: the save's transaction, which wrote `author`.
/// - `actor`: who saved it.
/// - `author`: the stored row after the write, which the snapshot is built
///   from.
/// - `reason`: [`Reason::Create`], or an edit's [`Reason::of_edit`].
/// - `revert_of`: the revision that a revert was loaded from.
/// - `request_id`: Loco's request id, if any.
async fn record_save(
    txn: &DatabaseTransaction,
    actor: Actor,
    author: &Model,
    reason: Reason,
    revert_of: Option<i32>,
    request_id: Option<String>,
) -> ModelResult<()> {
    let snapshot = author.revision_snapshot();
    let save = Save {
        revert_of,
        request_id,
        ..Save::new(author.id, reason, &snapshot)
    };
    revisions::record_save(txn, actor, save).await?;
    Ok(())
}
