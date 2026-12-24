//! Colleagues, „munkatársak”, the school's staff directory (parity COL-01,
//! COL-02, COL-04, COL-05, COL-06), on top of the generated `colleagues`
//! entity: the live-row finders that every read of colleagues goes through
//! (ADR 0011 §3), the create and the edit of a colleague, which write it
//! under the safety net (ADR 0011 §7), and the three steps of the trash.
//!
//! A colleague in the trash has `deleted_at` set. [`Model::find_live`] is the
//! one place that leaves such rows out, and every other finder here starts
//! from it, so no read of live colleagues can forget the filter. The word
//! `live` in their names is what lets the public API call them
//! (`tests/architecture.rs`; recipe 2 step 4 of the project skill).
//!
//! The name order leaves a leading `Dr. ` out
//! (`crate::domain::colleagues::NAME_SORT`, ADR 0020 §4), and
//! `super::list_page` writes it into the SQL of both lists: the admin's
//! ([`Model::list_live_page`]), for which this module only passes the checked
//! query on, and the public one ([`Model::live_in_public_order`]), which is
//! every live colleague at once.
//!
//! **The writes** ([`Model::create`], [`ActiveModel::edit`],
//! [`ActiveModel::set_image`]) take the transaction, the actor and the
//! checked values, the only ones they write (parity SHR-10), as the authors'
//! do (`super::authors`). Each writes the row, then the colleague's next
//! revision ([`ColleagueRevision`], built from the stored row) and its
//! activity entry through `revisions::record_save`. A colleague is a person,
//! so the entry has no label and keeps only the id (ADR 0011 §5). Two
//! colleagues may share a name (ADR 0009 sets no rule), so no index refuses a
//! save.
//!
//! **The image** is an owned file (`super::owned_files`,
//! `crate::domain::colleagues::IMAGE_OWNER`), as an author's is. An upload
//! stores a new file first, and [`ActiveModel::set_image`] then names it on
//! the colleague; an edit keeps the image, clears it or brings an earlier one
//! back. Neither removes the file of the image it replaces: the colleague's
//! revisions still show it, and a revert needs it (ADR 0011 §6; parity
//! SHR-15). Only the colleague's permanent delete lets those files go.
//!
//! **The trash** ([`ActiveModel::move_to_trash`], [`ActiveModel::restore`],
//! [`ActiveModel::purge`]) follows `super::trash` with no refusal of its own
//! (ADR 0011 §3, §6): no other row refers to a colleague, no unique index
//! covers its columns, and it depends on no content record. A delete and a
//! restore leave the image's file alone, so a restore brings the colleague
//! back with its image (§3). The purge deletes the row and its revisions and
//! gives the caller the files of every image that the row or a revision
//! named, to remove after the commit (parity COL-05, SHR-15, MEDIA-01): the
//! `DeleteOwnedFiles` job removes each one that nothing refers to any more.
//!
//! **The history** reads a colleague through [`Trashable`], which names its
//! snapshot type (recipe 14 of the project skill).
//!
//! **The audit columns** (ADR 0011 §2): `created_by` and `updated_by` are the
//! actor's user id, NULL for the system; the instants are PostgreSQL's: an
//! insert leaves `created_at` and `updated_at` to their `CURRENT_TIMESTAMP`
//! defaults, and an edit sets `updated_at` to `Expr::current_timestamp()`,
//! so the row, its revision and its entry carry one instant, the start of
//! the transaction.
//!
//! [`Model::seed_colleagues`] is the one write outside the safety net: the
//! invented colleagues of the development, test and E2E seed, which, like the
//! seed's labels and authors, carry no revision and no activity entry,
//! because only local databases ever hold them (ADR 0040).
//!
//! The entity derives no serde (`[package.metadata.db.entity]` in
//! `Cargo.toml`): a colleague goes out only through
//! `crate::dtos::admin::colleagues::ColleagueResponse` and, with its public
//! columns alone, `crate::dtos::v1::colleagues::Colleague`.

use loco_rs::prelude::*;
use sea_orm::{
    DatabaseConnection, DatabaseTransaction, PaginatorTrait, QueryOrder, QuerySelect, Select,
    TransactionSession,
    sea_query::{Expr, LockType},
};

pub use super::_entities::colleagues::{ActiveModel, Column, Entity, Model};
use super::{
    list_page::{self, Page},
    owned_files::{files_of_record, kept_image},
    revisions::{self, Save},
    stale_save::Versioned,
    trash::{self, Deletion, Trashable},
};
use crate::domain::{
    activity::Actor,
    colleagues::{ColleagueCategory, ColleagueInput, ColleagueRevision, IMAGE_OWNER, PUBLIC_ORDER},
    list_query::ListQuery,
    owned_files::{FileOwner, OwnedPath},
    revision::Reason,
    seed::SeedColleague,
};

/// The `colleagues` entity, under the name Loco's generated models use.
pub type Colleagues = Entity;

/// Colleagues join the shared trash convention (`super::trash`, recipe 13):
/// the steps of [`ActiveModel`], the list of the trash, the global trash
/// (`controllers::admin::trash::REGISTRY`) and the history
/// (`controllers::admin::history`, recipe 14) read them through this.
impl Trashable for Entity {
    type Snapshot = ColleagueRevision;

    /// No label: a colleague is a person, and the log keeps only the id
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

/// Every update of a colleague states the version that it is based on (ADR
/// 0064).
impl Versioned for Entity {
    fn live_rows() -> Select<Self> {
        Model::find_live()
    }

    fn id_column() -> Column {
        Column::Id
    }

    fn updated_at_column() -> Column {
        Column::UpdatedAt
    }
}

/// Why a write of an [`ActiveModel`] ([`ActiveModel::edit`],
/// [`ActiveModel::set_image`]) refused a colleague before it read or wrote
/// anything. A programming error of the caller, never of the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EditColleagueError {
    /// The active model has no `id`, so no row can be addressed.
    #[error(
        "the write needs the colleague's id: build the active model from a stored row \
         (`into_active_model`)"
    )]
    NoId,
}

/// A stored `category` that is none of the five codes
/// ([`ColleagueCategory::from_code`]). The table's CHECK
/// (`colleagues_category_known`) keeps such a value out of the column, so it
/// is a broken invariant of the database, never a refusal of a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "colleague {id} has the category {code}, which the colleagues_category_known CHECK refuses"
)]
pub struct UnknownCategory {
    /// The colleague's id.
    pub id: i64,
    /// The stored code.
    pub code: i16,
}

/// The columns that a create and an edit both write from the checked
/// fields; the others stay unset, the image among them: a create has none,
/// and an edit sets it beside these.
///
/// - `actor`: who saves the colleague; its user id becomes `updated_by`.
/// - `input`: the checked fields; a free text without a value is NULL
///   (SHR-09), and the category is stored as its code.
fn saved_columns(actor: Actor, input: &ColleagueInput) -> ActiveModel {
    ActiveModel {
        name: ActiveValue::Set(input.name().to_owned()),
        jobs: ActiveValue::Set(input.jobs().map(str::to_owned)),
        subjects: ActiveValue::Set(input.subjects().map(str::to_owned)),
        roles: ActiveValue::Set(input.roles().map(str::to_owned)),
        category: ActiveValue::Set(input.category().code()),
        awards: ActiveValue::Set(input.awards().map(str::to_owned)),
        updated_by: ActiveValue::Set(actor.user_id()),
        ..Default::default()
    }
}

/// Writes the revision of a save of `colleague` and its activity entry,
/// without a label (ADR 0011 §4, §5): the second half of every write here.
///
/// - `txn`: the save's transaction, which wrote `colleague`.
/// - `actor`: who saved it.
/// - `colleague`: the stored row after the write, which the snapshot is
///   built from.
/// - `reason`: [`Reason::Create`], or an edit's [`Reason::of_edit`].
/// - `revert_of`: the revision that a revert was loaded from.
/// - `request_id`: Loco's request id, if any.
///
/// # Errors
///
/// [`ModelError::Any`] with [`UnknownCategory`] for a stored category that
/// the CHECK refuses, and every error of `revisions::record_save`.
async fn record_save(
    txn: &DatabaseTransaction,
    actor: Actor,
    colleague: &Model,
    reason: Reason,
    revert_of: Option<i32>,
    request_id: Option<String>,
) -> ModelResult<()> {
    let snapshot = colleague.revision_snapshot()?;
    let save = Save {
        revert_of,
        request_id,
        ..Save::new(colleague.id, reason, &snapshot)
    };
    revisions::record_save(txn, actor, save).await?;
    Ok(())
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
    /// The select of every live colleague, those not in the trash: the
    /// live-row helper of ADR 0011 §3, which every other finder of
    /// colleagues starts from.
    #[must_use]
    pub fn find_live() -> Select<Entity> {
        Entity::find().filter(Column::DeletedAt.is_null())
    }

    /// The live colleague with `id`.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the colleague's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no colleague has the id or it is
    /// in the trash, so a trashed colleague reads like a missing one; a
    /// database error otherwise.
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

    /// The select of every colleague in the trash.
    #[must_use]
    pub fn find_trashed() -> Select<Entity> {
        Entity::find().filter(Column::DeletedAt.is_not_null())
    }

    /// The colleague with `id` in the trash.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the colleague's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no colleague has the id or it is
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

    /// One page of the live colleagues and their total, as a checked list
    /// request asks (the shared admin list contract,
    /// `crate::domain::list_query`; the request was checked against
    /// `crate::domain::colleagues::LIST`).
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

    /// Every live colleague in the order of the public list
    /// (`GET /api/v1/colleagues`, public-api.md §7.13; parity COL-06): by
    /// name in the Hungarian alphabet without one leading „Dr. ”
    /// (`crate::domain::colleagues::PUBLIC_ORDER`), and colleagues whose
    /// names are then equal by id, ascending (ADR 0020 §4). The expression is
    /// the admin list's own ([`list_page::order_expr`]).
    ///
    /// - `db`: the connection or transaction to read with; one query, whose
    ///   rows PostgreSQL sorts. No index serves the order: the table holds
    ///   the school's staff, a few dozen rows.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn live_in_public_order<C>(db: &C) -> ModelResult<Vec<Self>>
    where
        C: ConnectionTrait,
    {
        let by_name = list_page::order_expr::<Entity>(&PUBLIC_ORDER)?;
        Ok(Self::find_live()
            .order_by(by_name, list_page::order(PUBLIC_ORDER.direction))
            .order_by_asc(Column::Id)
            .all(db)
            .await?)
    }

    /// One page of the colleagues in the trash and their total, each with
    /// when and by whom it was deleted, as a checked list request with the
    /// trash filter asks ([`trash::trashed_page`]): the live list's sorts and
    /// search, by name without a leading „Dr. ” by default.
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

    /// Creates the seed's colleagues that no live colleague names yet: the
    /// invented colleagues of the development, test and E2E seed
    /// (`crate::domain::seed::SEED_COLLEAGUES`), which `Hooks::seed` passes
    /// after it has checked the environment.
    ///
    /// - `db`: the connection to write with; the colleagues are written in
    ///   one transaction of their own.
    /// - `colleagues`: the colleagues to create, in order, so their ids grow
    ///   in that order.
    ///
    /// A colleague whose name a live colleague already has is left out, and
    /// the live colleague stays as it is, so seeding twice gives the result
    /// of seeding once. No index enforces that (colleagues may share a
    /// name), so two seeds that run at the same time may both write.
    /// `created_by` and `updated_by` stay NULL: the system created them.
    ///
    /// Returns how many colleagues it created.
    ///
    /// # Errors
    ///
    /// [`ModelError::DbErr`] when a query fails. Nothing is written then.
    pub async fn seed_colleagues<C>(db: &C, colleagues: &[SeedColleague]) -> ModelResult<u64>
    where
        C: ConnectionTrait + TransactionTrait,
    {
        let txn = db.begin().await?;
        let mut created = 0;
        for colleague in colleagues {
            let same_name = Self::find_live().filter(Column::Name.eq(colleague.name));
            if same_name.count(&txn).await? > 0 {
                continue;
            }
            ActiveModel {
                name: ActiveValue::Set(colleague.name.to_owned()),
                jobs: ActiveValue::Set(colleague.jobs.map(str::to_owned)),
                image: ActiveValue::Set(colleague.image.map(str::to_owned)),
                category: ActiveValue::Set(colleague.category.code()),
                ..Default::default()
            }
            .insert(&txn)
            .await?;
            created += 1;
        }
        txn.commit().await?;
        Ok(created)
    }

    /// The stored category of this colleague.
    ///
    /// # Errors
    ///
    /// [`ModelError::Any`] with [`UnknownCategory`] for a code that is none
    /// of the five, which the table's CHECK keeps out of the column.
    pub fn stored_category(&self) -> ModelResult<ColleagueCategory> {
        ColleagueCategory::from_code(self.category).ok_or_else(|| {
            ModelError::wrap(UnknownCategory {
                id: self.id,
                code: self.category,
            })
        })
    }

    /// Creates a colleague as `actor`: the row, then its revision 1 and its
    /// `create` entry, in `txn` (ADR 0011 §7), and returns the stored row.
    ///
    /// - `txn`: the save's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who creates it: the signed-in account ([`Actor::User`]),
    ///   whose id becomes `created_by` and `updated_by`, or [`Actor::System`],
    ///   which leaves both NULL (ADR 0011 §2).
    /// - `input`: the checked fields.
    /// - `request_id`: Loco's request id, written on the revision and the
    ///   entry; `None` outside a request.
    ///
    /// `id`, `created_at` and `updated_at` come from the database: the
    /// identity and the `CURRENT_TIMESTAMP` defaults, the start of `txn`. A
    /// new colleague has no image.
    ///
    /// # Errors
    ///
    /// Every error of `revisions::record_save`, among them a refused activity
    /// entry, and [`ModelError::DbErr`] when the insert fails.
    pub async fn create(
        txn: &DatabaseTransaction,
        actor: Actor,
        input: &ColleagueInput,
        request_id: Option<String>,
    ) -> ModelResult<Self> {
        let colleague = ActiveModel {
            created_by: ActiveValue::Set(actor.user_id()),
            // `id`, the instants, the image and the trash columns stay unset:
            // the INSERT leaves them out, and the database fills them in.
            ..saved_columns(actor, input)
        }
        .insert(txn)
        .await?;
        record_save(txn, actor, &colleague, Reason::Create, None, request_id).await?;
        Ok(colleague)
    }

    /// The colleague's revision snapshot: its fields as stored, the category
    /// by its name (ADR 0011 §4).
    ///
    /// # Errors
    ///
    /// [`ModelError::Any`] with [`UnknownCategory`] for a stored category
    /// that the CHECK refuses ([`Self::stored_category`]).
    pub fn revision_snapshot(&self) -> ModelResult<ColleagueRevision> {
        Ok(ColleagueRevision {
            name: self.name.clone(),
            jobs: self.jobs.clone(),
            subjects: self.subjects.clone(),
            roles: self.roles.clone(),
            category: self.stored_category()?,
            awards: self.awards.clone(),
            image: self.image.clone(),
        })
    }
}

impl ActiveModel {
    /// Saves `input` and the image over this live colleague as `actor`: the
    /// row, then its next revision and the `update` entry (`revert` for a save
    /// that was loaded from an earlier revision) with the names of the fields
    /// that changed since the latest revision, in `txn` (ADR 0011 §7), and
    /// returns the stored row.
    ///
    /// - `self`: the colleague, from a stored row (`into_active_model`). Only
    ///   its `id` is read: the columns the edit writes come from `input` and
    ///   `image`, so a column set on `self` is never written (parity SHR-10).
    /// - `txn`: the save's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who saves it; its user id becomes `updated_by`, NULL for
    ///   [`Actor::System`]. `created_at` and `created_by` stay as they are.
    /// - `input`: the checked fields.
    /// - `image`: the address of the image to keep or to bring back, as the
    ///   request sent it; `None` clears it ([`kept_image`]).
    /// - `revert_of`: the number of the revision that the editor loaded into
    ///   the form before this save, if any (ADR 0011 §4, "Revert"), as the
    ///   request gave it.
    /// - `request_id`: Loco's request id, written on the revision and the
    ///   entry; `None` outside a request.
    ///
    /// Only a live row is read and written, so a colleague that was moved to
    /// the trash after the caller read it is not found. The row is locked from
    /// the read on, so the image that the address is compared with is the one
    /// that this save replaces. No file is removed: a replaced or cleared
    /// image stays in the revisions (ADR 0011 §6). A save that changes nothing
    /// still writes a revision and an entry that lists no field: ADR 0011 §4
    /// writes one revision per update.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditColleagueError::NoId`] when `self`
    ///   has no `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no live colleague has the id;
    /// - the errors of [`kept_image`], among them an address that is no image
    ///   of the colleague (`super::revisions::refused_field`);
    /// - every error of `revisions::record_save`, among them a `revert_of`
    ///   that names no revision of the colleague
    ///   (`revisions::unknown_revert_of`) and a refused activity entry;
    /// - [`ModelError::DbErr`] when another statement fails.
    pub async fn edit(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        input: &ColleagueInput,
        image: Option<&str>,
        revert_of: Option<i32>,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = self.stored_id()?;
        let current = lock_live(txn, id).await?;
        let stored =
            kept_image::<ColleagueRevision>(txn, IMAGE_OWNER, id, current.image.as_deref(), image)
                .await?;
        let columns = ActiveModel {
            image: ActiveValue::Set(stored),
            ..saved_columns(actor, input)
        };
        let colleague = update_live(txn, id, columns).await?;
        record_save(
            txn,
            actor,
            &colleague,
            Reason::of_edit(revert_of),
            revert_of,
            request_id,
        )
        .await?;
        Ok(colleague)
    }

    /// Gives this live colleague a new image as `actor`: the row, then its
    /// next revision and an `update` entry, in `txn`, as [`Self::edit`] writes
    /// them, and returns the stored row. The other fields stay as they are,
    /// and so does the file of the image that it replaces (ADR 0011 §6).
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
        let colleague = update_live(txn, self.stored_id()?, columns).await?;
        record_save(txn, actor, &colleague, Reason::Update, None, request_id).await?;
        Ok(colleague)
    }

    /// Moves this live colleague to the trash as `actor`, with a `delete`
    /// entry that has no label ([`trash::move_to_trash`]), and returns the
    /// stored row. The image's file stays, so a restore brings the colleague
    /// back with it (ADR 0011 §3). Every live finder leaves the colleague out
    /// from then on, so the public staff page will not show it.
    ///
    /// - `self`: the colleague, from a stored row; only its `id` is read.
    /// - `txn`: the delete's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who deletes it; its user id becomes `deleted_by`.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// Nothing refuses it but its state: no other row refers to a colleague
    /// (ADR 0011 §3). The `UPDATE` takes the row's lock, so a delete that
    /// meets a running save waits for it and then trashes what it saved, and
    /// a save that comes later finds no live colleague.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no live colleague has the id, and
    /// every other error of [`trash::move_to_trash`].
    pub async fn move_to_trash(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        trash::move_to_trash::<Entity>(txn, actor, self, request_id).await
    }

    /// Brings this trashed colleague back as `actor`, with a `restore` entry
    /// that has no label ([`trash::restore`]), and returns the stored row,
    /// its image included. Nothing refuses it: two colleagues may share a
    /// name, and a colleague depends on no content record (its audit columns
    /// name accounts, which the restore refusals of ADR 0011 §3 do not
    /// count).
    ///
    /// - `self`: the colleague, from a stored row; only its `id` is read.
    /// - `txn`: the restore's transaction; the caller commits it, or rolls
    ///   it back on any error.
    /// - `actor`: who restores it; its user id becomes `updated_by`.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no trashed colleague has the id,
    /// and every other error of [`trash::restore`].
    pub async fn restore(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        trash::restore::<Entity>(txn, actor, self, request_id).await
    }

    /// Deletes this trashed colleague for good as `actor`, with its revisions
    /// and a `purge` entry that keeps only the id ([`trash::purge`], ADR 0011
    /// §5, §6), and returns the row as it was and the files of the images
    /// that the row and the revisions named (parity COL-05, SHR-15).
    ///
    /// - `self`: the colleague, from a stored row; only its `id` is read.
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
    /// The returned files are candidates, not a verdict: the job removes
    /// only those that no row and no revision names after the commit
    /// (ADR 0011 §6), so a file that another record still names stays.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditColleagueError::NoId`] when `self`
    ///   has no `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no trashed colleague has the id;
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
        // The lock that the DELETE takes, from here on: a restore, after
        // which the colleague could get another image, waits for the purge,
        // and a purge that waited for a restore, an upload and a new delete
        // reads the image that they left.
        Model::find_trashed()
            .filter(Column::Id.eq(id))
            .lock_exclusive()
            .one(txn)
            .await?
            .ok_or(ModelError::EntityNotFound)?;
        // Read before the purge: nothing names the files once it has run.
        let files = files_of_record::<ColleagueRevision>(txn, owners, id)
            .await
            .map_err(ModelError::wrap)?;
        let colleague = trash::purge::<Entity>(txn, actor, self, request_id).await?;
        Ok((colleague, files))
    }

    /// The id of the stored row that this active model was built from.
    ///
    /// # Errors
    ///
    /// [`ModelError::Any`] with [`EditColleagueError::NoId`] when it has none.
    fn stored_id(&self) -> ModelResult<i64> {
        match self.id {
            ActiveValue::Set(id) | ActiveValue::Unchanged(id) => Ok(id),
            ActiveValue::NotSet => Err(ModelError::wrap(EditColleagueError::NoId)),
        }
    }
}

/// Reads the live colleague `id` and locks its row until `txn` ends.
///
/// - `txn`: the transaction of the edit.
/// - `id`: the colleague's id.
///
/// The lock is the one that an `UPDATE` takes, as for an author
/// (`super::authors`): it holds off another save of the row, and no more.
///
/// # Errors
///
/// [`ModelError::EntityNotFound`] when no live colleague has the id, and
/// [`ModelError::DbErr`].
async fn lock_live(txn: &DatabaseTransaction, id: i64) -> ModelResult<Model> {
    Model::find_live()
        .filter(Column::Id.eq(id))
        .lock(LockType::NoKeyUpdate)
        .one(txn)
        .await?
        .ok_or(ModelError::EntityNotFound)
}

/// Writes `columns` and the save's instant on the live colleague `id`, and
/// returns the stored row.
///
/// - `txn`: the save's transaction.
/// - `id`: the colleague's id; it addresses the row and is never part of the
///   `SET` list.
/// - `columns`: the columns to write; an unset one stays as it is.
///
/// # Errors
///
/// [`ModelError::EntityNotFound`] when no live colleague has the id, and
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
