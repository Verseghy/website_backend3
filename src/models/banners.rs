//! The partner banners of the home page, „partnerbannerek” (parity NEW-02;
//! ADR 0019 §5, ADR 0082), on top of the generated `banners` entity: the
//! live-row finders that every read of banners goes through (ADR 0011 §3),
//! the create and the edit of a banner under the safety net (ADR 0011 §7),
//! its move up or down the list, and its trash (ADR 0011 §6).
//!
//! A banner in the trash has `deleted_at` set. [`Model::find_live`] is the
//! one place that leaves such rows out, and every live finder starts from
//! it; [`Model::find_trashed`] is its counterpart for the trash. The history
//! routes and the global trash read a banner's revisions, entries and label
//! through its [`Trashable`] impl (recipes 13 and 14 of the project skill).
//!
//! **Visible on the home page** is a live banner whose `visible` flag is set.
//! [`Model::live_public_banners`], the read of the public `GET /banners`, is
//! the one place that states that rule (public-api.md §3, §7.15), over the
//! flag that the admin's list and form show and set; the order of the answer,
//! and what it does with a wrong row, are `crate::domain::public_banners`'s.
//!
//! **The writes** ([`Model::create`], [`ActiveModel::edit`]) take the
//! transaction, the actor and a checked
//! [`crate::domain::banners::BannerInput`], the only value they write besides
//! a create's position, so a save sets the image, the alternative text, the
//! link, the height and the visibility and nothing else (parity SHR-10).
//! Each writes the row, then the banner's next revision ([`BannerRevision`],
//! built from the stored row) and the `create` or `update` entry (`revert`
//! for an edit that was loaded from an earlier revision) that names it,
//! through `revisions::record_save`, in the caller's transaction (ADR 0011
//! §4, §5, §7). The entries carry the alternative text: a banner is content
//! (ADR 0011 §5), and the text is what an editor reads on the image.
//!
//! **The order.** The live banners hold the dense positions `0..n-1`, which
//! the partial unique index `banners_live_position` keeps unique (ADR 0082):
//!
//! - **A create appends the banner last**, at one more than the largest live
//!   position, 0 for the first. It first takes [`APPEND_LOCK`], `LOCK TABLE
//!   banners IN SHARE ROW EXCLUSIVE MODE`, as a menu item's create does
//!   (`super::menu_items`): it lets every read through, waits for the writes
//!   of banners in progress and keeps the next ones, the other creates among
//!   them, waiting until it commits, so two creates never read the same last
//!   position. It takes no row lock before its insert.
//! - **A restore puts the banner last** in the same way, under the same
//!   lock, through `trash::restore_with` (ADR 0082 §3): the place that it had
//!   may be another banner's by then, and the list may have changed around
//!   it.
//! - **A move** ([`ActiveModel::move_to`], „Fel” and „Le”) takes the banner
//!   out of the list, inserts it at the requested index, clamped, and gives
//!   the list the positions `0..n-1` in their new order, in two steps
//!   (`crate::domain::tree` says why), with one `reorder` entry.
//! - **A delete closes the gap**: the banners after the deleted one move up
//!   by one in the same transaction, so the positions stay dense and the
//!   admin's „Fel” and „Le” always move a banner by one place.
//!
//! A move and a delete run in a transaction from [`begin_reorder`], at `READ
//! COMMITTED`, which first locks every live banner `FOR NO KEY UPDATE`, in
//! the order of the ids, as a menu move locks its siblings (ADR 0080 §1):
//!
//! - **Two of them** wait for each other, and the second reads the positions
//!   that the first committed: under `READ COMMITTED` a row lock that waited
//!   returns the row's newest version, and a row that the first moved to the
//!   trash no longer matches. Both lock in the order of the ids, so they
//!   never wait in a cycle.
//! - **An edit** locks only its own row, with the same lock
//!   (`super::stale_save`), so it waits for a reorder or a reorder waits for
//!   it, never both.
//! - **A create or a restore** holds [`APPEND_LOCK`], which a reorder's row
//!   locks let through and its `UPDATE` waits for, while the create or the
//!   restore waits for no row lock of the reorder. A banner that it adds
//!   while a reorder waits goes after the reorder's list, at a position above
//!   it, so the positions stay unique. A move keeps the number of live
//!   banners, so they stay dense too; a delete reads the live banners again
//!   after its own `UPDATE`, which waited for that commit, and renumbers them
//!   with the added one.
//! - The reorder takes no table lock: an edit that holds its row and waits
//!   for that lock with its `UPDATE` would wait for the reorder, and the
//!   reorder for the edit's row.
//!
//! **A position change is no content update** (ADR 0082, which reads ADR
//! 0080 §2 for the banners): the place of a banner is no field of its form,
//! so its snapshot holds no position, and a move or a delete writes no
//! revision for the banners whose place changes and leaves their
//! `updated_at` and `updated_by` alone: the version that an open form states
//! (ADR 0064) still matches. A move that leaves every position as stored
//! writes nothing. A restore is a trash step and sets the audit columns as
//! every restore does.
//!
//! **The image** is a media-library file that the banner names by its path
//! (`crate::domain::banners`), never an owned file (ADR 0011 §6): the
//! purge removes the row and its revisions and leaves the file.
//!
//! **The audit columns** (ADR 0011 §2): `created_by` and `updated_by` are the
//! actor's user id, NULL for the system; the instants are PostgreSQL's: an
//! insert leaves `created_at` and `updated_at` to their `CURRENT_TIMESTAMP`
//! defaults, and an edit sets `updated_at` to `Expr::current_timestamp()`, so
//! the row, its revision and its entry carry one instant, the start of the
//! transaction.

use loco_rs::prelude::*;
use sea_orm::{
    DatabaseConnection, DatabaseTransaction, IntoSimpleExpr, IsolationLevel, QueryOrder,
    QuerySelect, Select, TransactionTrait,
    sea_query::{CaseStatement, LockType},
};

pub use super::_entities::banners::{ActiveModel, Column, Entity, Model, Relation};
use super::{
    activity_log::{self, EntityRef, Entry},
    list_page::{self, Page},
    revisions::{self, Save},
    stale_save::Versioned,
    trash::{self, Deletion, Trashable},
};
use crate::domain::{
    activity::{Action, Actor},
    banners::{BannerInput, BannerRevision},
    list_query::ListQuery,
    public_banners::StoredBanner,
    revision::{Reason, RevisionSnapshot},
    tree::{self, MoveError, PositionChange, Sibling},
};

/// The `banners` entity, under the name Loco's generated models use.
pub type Banners = Entity;

/// The statement that serialises the creates and restores of banners, the
/// two writes that append a banner to the list (the module documentation
/// says why).
const APPEND_LOCK: &str = "LOCK TABLE banners IN SHARE ROW EXCLUSIVE MODE";

/// The history and the trash of a banner read like any other's
/// (`controllers::admin::history`, `controllers::admin::trash`; recipes 13
/// and 14 of the project skill).
impl Trashable for Entity {
    type Snapshot = BannerRevision;

    /// The banner's alternative text: a banner is content, not a person
    /// (ADR 0011 §5), and the text says what its image shows.
    ///
    /// - `record`: the stored banner.
    fn entry_label(record: &Model) -> Option<String> {
        Some(record.alt.clone())
    }

    fn label_expr() -> Option<Expr> {
        Some(Column::Alt.into_simple_expr())
    }
}

/// Every update of a banner states the version that it is based on (ADR
/// 0064).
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

impl From<Model> for StoredBanner {
    /// The row as the rules of the public banners read it, without its flag,
    /// which the read has applied, and its audit columns. The conversion is
    /// here, because `crate::domain` knows nothing of the database (ADR
    /// 0008).
    ///
    /// - `row`: the stored banner.
    fn from(row: Model) -> Self {
        Self {
            id: row.id,
            image: row.image,
            alt: row.alt,
            link: row.link,
            height: row.height,
            position: row.position,
        }
    }
}

/// Why a write of a banner was refused before it wrote anything. A
/// programming error of the caller, never of the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BannerWriteError {
    /// The active model has no `id`, so no row can be addressed.
    #[error(
        "a banner write needs the banner's id: build the active model from a stored row \
         (`into_active_model`)"
    )]
    NoId,
}

/// Begins the transaction of a move ([`ActiveModel::move_to`]) or a delete
/// ([`ActiveModel::move_to_trash`]) under `READ COMMITTED`, whatever the
/// `default_transaction_isolation` of the server, the database or the role.
///
/// - `db`: the application's pool.
///
/// A reorder that waited for another one's row locks must go on with the
/// positions that the other one committed; only `READ COMMITTED` hands a
/// waiting row lock the row's newest version (the module documentation).
/// sea-orm sets the level right after `BEGIN`, before any query, as
/// PostgreSQL requires.
///
/// # Errors
///
/// A database error when the transaction cannot begin.
pub async fn begin_reorder(db: &DatabaseConnection) -> Result<DatabaseTransaction, DbErr> {
    db.begin_with_config(Some(IsolationLevel::ReadCommitted), None)
        .await
}

/// Every live banner, locked `FOR NO KEY UPDATE` until `txn` ends, in the
/// order of the ids (the module documentation says why both).
///
/// - `txn`: the reorder's transaction ([`begin_reorder`]).
///
/// # Errors
///
/// A database error.
async fn lock_live_banners(txn: &DatabaseTransaction) -> ModelResult<Vec<Model>> {
    Ok(Model::find_live()
        .order_by_asc(Column::Id)
        .lock(LockType::NoKeyUpdate)
        .all(txn)
        .await?)
}

/// The live banners of `banners` as the planner of `crate::domain::tree`
/// reads them: their ids and stored positions.
///
/// - `banners`: the rows, in any order.
fn siblings(banners: &[Model]) -> Vec<Sibling<i64>> {
    banners
        .iter()
        .map(|banner| Sibling {
            id: banner.id,
            position: banner.position,
        })
        .collect()
}

/// Writes one step of a renumbering: each changed banner's position becomes
/// `value` of its change, in one `UPDATE` (`crate::domain::tree` says why
/// two such steps never meet `banners_live_position`, whatever order
/// PostgreSQL writes the rows in).
///
/// - `txn`: the reorder's transaction, which holds the rows' locks.
/// - `changes`: the changes of the plan; not empty.
/// - `value`: the step's value of a change, its `temporary` or its `to`.
///
/// `updated_at` and `updated_by` stay as they are (the module documentation
/// says why), and no save hook runs: `update_many` writes only the column.
///
/// # Errors
///
/// A database error, and [`ModelError::Message`] when the statement did not
/// write exactly the changed rows, which the locks keep live.
async fn write_positions(
    txn: &DatabaseTransaction,
    changes: &[PositionChange<i64>],
    value: fn(&PositionChange<i64>) -> i32,
) -> ModelResult<()> {
    let position = changes.iter().fold(CaseStatement::new(), |case, change| {
        case.case(Column::Id.eq(change.id), value(change))
    });
    let written = Entity::update_many()
        .col_expr(Column::Position, position.into())
        .filter(Column::Id.is_in(changes.iter().map(|change| change.id)))
        .filter(Column::DeletedAt.is_null())
        .exec(txn)
        .await?
        .rows_affected;
    if usize::try_from(written).ok() == Some(changes.len()) {
        Ok(())
    } else {
        Err(ModelError::Message(format!(
            "a banner reorder wrote {written} positions instead of {}",
            changes.len()
        )))
    }
}

/// Writes both steps of a renumbering, or nothing for a plan without changes.
///
/// - `txn`: the reorder's transaction, which holds the rows' locks.
/// - `changes`: the changes of the plan.
///
/// # Errors
///
/// The errors of [`write_positions`].
async fn renumber(txn: &DatabaseTransaction, changes: &[PositionChange<i64>]) -> ModelResult<()> {
    if changes.is_empty() {
        return Ok(());
    }
    write_positions(txn, changes, |change| change.temporary).await?;
    write_positions(txn, changes, |change| change.to).await
}

/// The error of a plan that the stored positions refused: a defect in the
/// stored data, which `banners_live_position` and the writes keep out.
///
/// - `error`: the planner's refusal.
fn unplannable(error: MoveError) -> ModelError {
    match error {
        MoveError::NotASibling => ModelError::EntityNotFound,
        error => ModelError::Message(format!("the live banners cannot be renumbered: {error}")),
    }
}

/// The position of a new last banner: one more than the largest live
/// position, 0 for the first.
///
/// - `txn`: the create's or the restore's transaction, which holds
///   [`APPEND_LOCK`].
///
/// The largest position, not the count, so a gap that a defect left behind
/// never makes the new banner collide with a live one.
///
/// # Errors
///
/// A database error, and [`ModelError::Message`] when the largest position
/// is `i32::MAX`, which no list of banners reaches.
async fn next_position(txn: &DatabaseTransaction) -> ModelResult<i32> {
    let last = Model::find_live()
        .select_only()
        .column_as(Column::Position.max(), "last")
        .into_tuple::<Option<i32>>()
        .one(txn)
        .await?
        .flatten();
    match last {
        None => Ok(0),
        Some(last) => last.checked_add(1).ok_or_else(|| {
            ModelError::Message(format!(
                "the banner positions reach {last}; no new banner fits"
            ))
        }),
    }
}

/// Writes the revision and the entry of a stored banner save
/// (`revisions::record_save_or_seed`), labelled with the alternative text (ADR
/// 0011 §5).
///
/// - `txn`: the save's transaction.
/// - `actor`: who saves it.
/// - `banner`: the banner as stored by the save.
/// - `reason`: why it was saved.
/// - `revert_of`: the revision that an edit was loaded from, if any.
/// - `request_id`: Loco's request id; `None` outside a request.
///
/// # Errors
///
/// Every error of `revisions::record_save_or_seed`.
async fn record_save(
    txn: &DatabaseTransaction,
    actor: Actor,
    banner: &Model,
    reason: Reason,
    revert_of: Option<i32>,
    request_id: Option<String>,
) -> ModelResult<()> {
    let snapshot = banner.revision_snapshot();
    revisions::record_save_or_seed(
        txn,
        actor,
        Save {
            revert_of,
            label: Some(banner.alt.clone()),
            request_id,
            ..Save::new(banner.id, reason, &snapshot)
        },
    )
    .await
}

/// The columns that a create and an edit both write from the checked
/// fields; the others stay unset.
///
/// - `actor`: who saves the banner; its user id becomes `updated_by`.
/// - `input`: the checked fields.
fn saved_columns(actor: Actor, input: &BannerInput) -> ActiveModel {
    ActiveModel {
        image: ActiveValue::Set(input.image().to_owned()),
        alt: ActiveValue::Set(input.alt().to_owned()),
        link: ActiveValue::Set(input.link().to_owned()),
        height: ActiveValue::Set(input.height()),
        visible: ActiveValue::Set(input.visible()),
        updated_by: ActiveValue::Set(actor.user_id()),
        ..Default::default()
    }
}

/// The id that an active model of a stored banner holds.
///
/// - `model`: the active model.
///
/// # Errors
///
/// [`ModelError::Any`] with [`BannerWriteError::NoId`] when it holds none.
fn stored_id(model: &ActiveModel) -> ModelResult<i64> {
    match model.id {
        ActiveValue::Set(id) | ActiveValue::Unchanged(id) => Ok(id),
        ActiveValue::NotSet => Err(ModelError::wrap(BannerWriteError::NoId)),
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
    /// The select of every live banner: the live-row helper of ADR 0011 §3,
    /// which every other live finder of banners starts from.
    #[must_use]
    pub fn find_live() -> Select<Entity> {
        Entity::find().filter(Column::DeletedAt.is_null())
    }

    /// The banners that the public site shows, in no particular order:
    /// `crate::domain::public_banners::public_banners` orders them
    /// (public-api.md §3, §7.15).
    ///
    /// - `db`: the connection or transaction to read with.
    ///
    /// A banner is shown while it is live and its `visible` flag is set. One
    /// query, however many banners there are: an editor enters each one by
    /// hand, so the table fits in a page or two, which PostgreSQL reads
    /// faster than an index.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn live_public_banners<C>(db: &C) -> ModelResult<Vec<StoredBanner>>
    where
        C: ConnectionTrait,
    {
        let rows = Self::find_live()
            .filter(Column::Visible.eq(true))
            .all(db)
            .await?;
        Ok(rows.into_iter().map(StoredBanner::from).collect())
    }

    /// The select of every banner in the trash.
    #[must_use]
    pub fn find_trashed() -> Select<Entity> {
        Entity::find().filter(Column::DeletedAt.is_not_null())
    }

    /// One page of the live banners and their total, as a checked list
    /// request asks (the shared admin list contract,
    /// `crate::domain::list_query`; the request was checked against
    /// `crate::domain::banners::LIST`).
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

    /// One page of the banners in the trash and their total, each with when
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

    /// The live banner with `id`.
    ///
    /// - `db`: the connection or transaction to read with; a save reads its
    ///   record in its own transaction.
    /// - `id`: the banner's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no banner has the id or it is in
    /// the trash, so a trashed banner reads like a missing one; a database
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

    /// The banner with `id` in the trash.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the banner's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no banner has the id or it is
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

    /// Creates a banner as `actor`, last in the list: the row, then its
    /// revision 1 and its `create` entry, in `txn` (ADR 0011 §7), and
    /// returns the stored row.
    ///
    /// - `txn`: the save's transaction; the caller commits it, or rolls it
    ///   back on any error. It takes [`APPEND_LOCK`] first, which it holds
    ///   until it ends.
    /// - `actor`: who creates it: the signed-in account ([`Actor::User`]),
    ///   whose id becomes `created_by` and `updated_by`, or [`Actor::System`],
    ///   which leaves both NULL (ADR 0011 §2). So does [`Actor::Import`], the
    ///   release-1 seed, whose banner gets an `import` revision and no entry
    ///   of its own (ADR 0142).
    /// - `input`: the checked fields.
    /// - `request_id`: Loco's request id, written on the revision and the
    ///   entry; `None` outside a request.
    ///
    /// `id`, `created_at` and `updated_at` come from the database: the
    /// identity and the `CURRENT_TIMESTAMP` defaults, the start of `txn`.
    ///
    /// # Errors
    ///
    /// The errors of [`next_position`], every error of
    /// `revisions::record_save`, among them a refused activity entry, and
    /// [`ModelError::DbErr`] when the lock or the insert fails.
    pub async fn create(
        txn: &DatabaseTransaction,
        actor: Actor,
        input: &BannerInput,
        request_id: Option<String>,
    ) -> ModelResult<Self> {
        txn.execute_unprepared(APPEND_LOCK).await?;
        let position = next_position(txn).await?;
        let banner = ActiveModel {
            position: ActiveValue::Set(position),
            created_by: ActiveValue::Set(actor.user_id()),
            ..saved_columns(actor, input)
        }
        .insert(txn)
        .await?;
        record_save(txn, actor, &banner, Reason::Create, None, request_id).await?;
        Ok(banner)
    }

    /// The banner's revision snapshot: the fields of its form as stored (ADR
    /// 0011 §4), without its position (ADR 0082).
    #[must_use]
    pub fn revision_snapshot(&self) -> BannerRevision {
        BannerRevision {
            image: self.image.clone(),
            alt: self.alt.clone(),
            link: self.link.clone(),
            height: self.height,
            visible: self.visible,
        }
    }
}

impl ActiveModel {
    /// Saves `input` over this live banner as `actor`: the row, then its
    /// next revision and the `update` entry (`revert` for a save that was
    /// loaded from an earlier revision) with the names of the fields that
    /// changed since the latest revision, in `txn` (ADR 0011 §7), and returns
    /// the stored row. The banner keeps its position.
    ///
    /// - `self`: the banner, from a stored row (`into_active_model`). Only
    ///   its `id` is read: the columns the edit writes come from `input`, so
    ///   a column set on `self` is never written (parity SHR-10).
    /// - `txn`: the save's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who saves it; its user id becomes `updated_by`, NULL for
    ///   [`Actor::System`]. `created_at` and `created_by` stay as they are.
    /// - `input`: the checked fields.
    /// - `revert_of`: the number of the revision that the editor loaded into
    ///   the form before this save, if any (ADR 0011 §4, "Revert"), as the
    ///   request gave it.
    /// - `request_id`: Loco's request id, written on the revision and the
    ///   entry; `None` outside a request.
    ///
    /// A banner that was moved to the trash after the caller read it matches
    /// nothing. A save that changes nothing still writes a revision and an
    /// entry that lists no field: ADR 0011 §4 writes one revision per update.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`BannerWriteError::NoId`] when `self` has
    ///   no `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no live banner has the id;
    /// - every error of `revisions::record_save`, among them a `revert_of`
    ///   that names no revision of the banner (`revisions::unknown_revert_of`)
    ///   and a refused activity entry;
    /// - [`ModelError::DbErr`] when the update fails.
    pub async fn edit(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        input: &BannerInput,
        revert_of: Option<i32>,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = stored_id(&self)?;
        // The id addresses the row and is never part of the `SET` list.
        let banner = Entity::update_many()
            .set(saved_columns(actor, input))
            .col_expr(Column::UpdatedAt, Expr::current_timestamp())
            .filter(Column::Id.eq(id))
            .filter(Column::DeletedAt.is_null())
            .exec_with_returning(txn)
            .await?
            .into_iter()
            .next()
            .ok_or(ModelError::EntityNotFound)?;
        record_save(
            txn,
            actor,
            &banner,
            Reason::of_edit(revert_of),
            revert_of,
            request_id,
        )
        .await?;
        Ok(banner)
    }

    /// Moves this live banner to `index` in the list as `actor` (ADR 0082):
    /// takes it out of the live banners, inserts it at `index`, clamped to
    /// the list, gives the list the positions `0..n-1` in its new order in
    /// two steps, writes the `reorder` entry, labelled with the alternative
    /// text, in `txn`, and returns the stored banner.
    ///
    /// - `self`: an active model with the banner's `id`, the only column
    ///   that is read: the move reads the banner itself, under its lock.
    /// - `txn`: the move's transaction from [`begin_reorder`]; the caller
    ///   commits it, or rolls it back on any error.
    /// - `actor`: who moves it.
    /// - `index`: where the banner goes, from 0, as the request named it;
    ///   any integer, clamped to the list
    ///   (`crate::domain::tree::insertion_index`). „Fel” sends the banner's
    ///   index minus one, „Le” plus one.
    /// - `request_id`: Loco's request id, written on the entry; `None`
    ///   outside a request.
    ///
    /// It locks every live banner first (the module documentation says
    /// how). It writes no revision and leaves the audit columns alone; a
    /// move that changes no position writes nothing at all.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`BannerWriteError::NoId`] when `self`
    ///   has no `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no live banner has the id, one
    ///   moved to the trash while the move waited for its lock included;
    /// - [`ModelError::Message`] when the stored positions cannot be
    ///   renumbered (`crate::domain::tree::MoveError`, a defect in the
    ///   stored data that `banners_live_position` and the writes keep out);
    /// - every error of [`activity_log::record`], among them a refused
    ///   entry;
    /// - [`ModelError::DbErr`] when another statement fails.
    pub async fn move_to(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        index: i64,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = stored_id(&self)?;
        let banners = lock_live_banners(txn).await?;
        let banner = banners
            .iter()
            .find(|banner| banner.id == id)
            .cloned()
            .ok_or(ModelError::EntityNotFound)?;
        let plan = tree::plan_move(&siblings(&banners), id, index).map_err(unplannable)?;
        if plan.changes.is_empty() {
            return Ok(banner);
        }
        renumber(txn, &plan.changes).await?;
        activity_log::record(
            txn,
            actor,
            Entry {
                entity: Some(EntityRef::record(BannerRevision::ENTITY_TYPE, id)),
                label: Some(banner.alt.clone()),
                request_id,
                ..Entry::new(Action::Reorder)
            },
        )
        .await?;
        Model::find_live_by_id(txn, id).await
    }

    /// Moves this live banner to the trash as `actor`, with a `delete` entry
    /// ([`trash::move_to_trash`]), closes its gap in the list, and returns
    /// the stored row (ADR 0082 §2).
    ///
    /// - `self`: the banner, from a stored row; only its `id` is read.
    /// - `txn`: the delete's transaction from [`begin_reorder`]; the caller
    ///   commits it, or rolls it back on any error.
    /// - `actor`: who deletes it; its user id becomes `deleted_by`.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// It locks every live banner first, as a move does, then reads and locks
    /// the live banners again after its own step, a banner that a create or a
    /// restore added meanwhile included, and gives them the positions
    /// `0..n-1` in their order, with no revision and no entry of their own.
    /// The trashed banner keeps its stored position, which no live banner's
    /// index counts and which a restore replaces.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`BannerWriteError::NoId`] when `self`
    ///   has no `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no live banner has the id;
    /// - [`ModelError::Message`] when the others' stored positions cannot be
    ///   renumbered, as for [`ActiveModel::move_to`];
    /// - every other error of [`trash::move_to_trash`].
    pub async fn move_to_trash(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = stored_id(&self)?;
        let banners = lock_live_banners(txn).await?;
        if !banners.iter().any(|banner| banner.id == id) {
            return Err(ModelError::EntityNotFound);
        }
        let deleted = trash::move_to_trash::<Entity>(txn, actor, self, request_id).await?;
        // The list is read again, not taken from the rows locked above: a
        // create or a restore that held `APPEND_LOCK` meanwhile added its
        // banner after them, and the `UPDATE` of the step above waited for
        // it to commit, so this statement's newer snapshot counts that
        // banner and its row gets the same lock. Renumbering the first list
        // would leave a gap below it.
        let others = siblings(&lock_live_banners(txn).await?);
        let changes =
            tree::renumber(&others, &tree::sibling_order(&others)).map_err(unplannable)?;
        renumber(txn, &changes).await?;
        Ok(deleted)
    }

    /// Brings this trashed banner back as `actor`, last in the list, with a
    /// `restore` entry ([`trash::restore_with`]), and returns the stored row
    /// (ADR 0082 §3).
    ///
    /// - `self`: the banner, from a stored row; only its `id` is read.
    /// - `txn`: the restore's transaction; the caller commits it, or rolls
    ///   it back on any error. It takes [`APPEND_LOCK`] first, as a create
    ///   does.
    /// - `actor`: who restores it; its user id becomes `updated_by`.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// # Errors
    ///
    /// - [`ModelError::EntityNotFound`] when no trashed banner has the id;
    /// - the errors of [`next_position`];
    /// - every other error of [`trash::restore_with`].
    pub async fn restore(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        txn.execute_unprepared(APPEND_LOCK).await?;
        let position = next_position(txn).await?;
        trash::restore_with::<Entity>(
            txn,
            actor,
            self,
            vec![(Column::Position, Expr::value(position))],
            request_id,
        )
        .await
    }

    /// Deletes this trashed banner for good as `actor`, with its revisions
    /// and a `purge` entry that keeps its alternative text
    /// ([`trash::purge`]), and returns the row as it was. Its image stays in
    /// the media library, which owns it (ADR 0011 §6).
    ///
    /// - `self`: the banner, from a stored row; only its `id` is read.
    /// - `txn`: the **outermost** transaction of the purge, which becomes a
    ///   permanent-delete transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who purges it.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no trashed banner has the id, and
    /// every other error of [`trash::purge`].
    pub async fn purge(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        trash::purge::<Entity>(txn, actor, self, request_id).await
    }
}
