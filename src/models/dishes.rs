//! The canteen's dishes, „ételek” (ADR 0018 §4; parity DSH-01, DSH-02,
//! DSH-03), on top of the generated `dishes` entity: the live-row finders
//! that every read of dishes goes through (ADR 0011 §3), and the create and
//! the edit of a dish, which write it under the safety net (ADR 0011 §7).
//!
//! A dish in the trash has `deleted_at` set. [`Model::find_live`] is the one
//! place that leaves such rows out, and every live finder starts from it.
//! The history routes read a dish's revisions and entries through its
//! [`Trashable`] impl (recipe 14 of the project skill), before dishes have a
//! trash.
//!
//! **The writes** ([`Model::create`], [`ActiveModel::edit`]) take the
//! transaction, the actor and a checked
//! [`crate::domain::dishes::DishInput`], the only value they write, so a save
//! sets the name and the course and nothing else (parity SHR-10). Each writes
//! the row, then the dish's next revision ([`DishRevision`], built from the
//! stored row) and the `create` or `update` entry (`revert` for an edit that
//! was loaded from an earlier revision) that names it, through
//! `revisions::record_save`, in the caller's transaction (ADR 0011 §4, §5,
//! §7). The entries carry the name: a dish is content (ADR 0011 §5). A name
//! that another dish has is no conflict: names are not unique (DSH-03), so
//! the table has no unique index and a save looks no other dish up.
//!
//! **The course** is stored as its code, the `smallint` 0 to 2 that the
//! table's CHECK allows (ADR 0009), and read back with
//! [`Model::course`]; a stored code outside that range, which the CHECK
//! refuses, is an [`UnknownCourse`] error, never a guess.
//!
//! **The audit columns** (ADR 0011 §2): `created_by` and `updated_by` are the
//! actor's user id, NULL for the system; the instants are PostgreSQL's: an
//! insert leaves `created_at` and `updated_at` to their `CURRENT_TIMESTAMP`
//! defaults, and an edit sets `updated_at` to `Expr::current_timestamp()`, so
//! the row, its revision and its entry carry one instant, the start of the
//! transaction.

use std::collections::BTreeSet;

use loco_rs::prelude::*;
use sea_orm::{
    DatabaseConnection, DatabaseTransaction, IntoSimpleExpr, QueryOrder, QuerySelect, Select,
};

pub use super::_entities::dishes::{ActiveModel, Column, Entity, Model, Relation};
use super::{
    list_page::{self, Page},
    revisions::{self, Save},
    stale_save::Versioned,
    trash::Trashable,
};
use crate::domain::{
    activity::Actor,
    dishes::{DishCourse, DishInput, DishRevision},
    list_query::ListQuery,
    revision::Reason,
};

/// The `dishes` entity, under the name Loco's generated models use.
pub type Dishes = Entity;

/// The history of a dish reads like any other's
/// (`controllers::admin::history`, recipe 14 of the project skill): the
/// handlers find the record and its revisions through this trait. Dishes
/// have no trash route yet, and none is in the global trash
/// (`controllers::admin::trash::REGISTRY`): the trash comes with its own
/// slice, which also refuses the delete of a dish that a live canteen day
/// uses (ADR 0011 §3, ADR 0018 §4.1).
impl Trashable for Entity {
    type Snapshot = DishRevision;

    /// The dish's name: a dish is content, not a person (ADR 0011 §5).
    ///
    /// - `record`: the stored dish.
    fn entry_label(record: &Model) -> Option<String> {
        Some(record.name.clone())
    }

    fn label_expr() -> Option<Expr> {
        Some(Column::Name.into_simple_expr())
    }
}

/// Every update of a dish states the version that it is based on (ADR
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

/// Why [`ActiveModel::edit`] refused a dish before it wrote anything. A
/// programming error of the caller, never of the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EditDishError {
    /// The active model has no `id`, so no row can be addressed.
    #[error(
        "edit needs the dish's id: build the active model from a stored row \
         (`into_active_model`)"
    )]
    NoId,
}

/// A stored dish whose `course` is no course: a defect in the stored data,
/// which the `dishes_course_known` CHECK keeps out of the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "dish {id} has the course {code}, which the dishes_course_known CHECK refuses \
     (0 soup, 1 main dish, 2 dessert)"
)]
pub struct UnknownCourse {
    /// The dish's id.
    pub id: i64,
    /// The stored code.
    pub code: i16,
}

/// Writes the revision and the entry of a stored dish save
/// (`revisions::record_save`), labelled with the name (ADR 0011 §5).
///
/// - `txn`: the save's transaction.
/// - `actor`: who saves it.
/// - `dish`: the dish as stored by the save.
/// - `reason`: why it was saved.
/// - `revert_of`: the revision that an edit was loaded from, if any.
/// - `request_id`: Loco's request id; `None` outside a request.
///
/// # Errors
///
/// [`UnknownCourse`] inside [`ModelError::Any`] for a stored course that is
/// none of the three, and every error of `revisions::record_save`.
async fn record_save(
    txn: &DatabaseTransaction,
    actor: Actor,
    dish: &Model,
    reason: Reason,
    revert_of: Option<i32>,
    request_id: Option<String>,
) -> ModelResult<()> {
    let snapshot = dish.revision_snapshot()?;
    revisions::record_save(
        txn,
        actor,
        Save {
            revert_of,
            label: Some(dish.name.clone()),
            request_id,
            ..Save::new(dish.id, reason, &snapshot)
        },
    )
    .await?;
    Ok(())
}

/// The columns that a create and an edit both write from the checked
/// fields; the others stay unset.
///
/// - `actor`: who saves the dish; its user id becomes `updated_by`.
/// - `input`: the checked fields.
fn saved_columns(actor: Actor, input: &DishInput) -> ActiveModel {
    ActiveModel {
        name: ActiveValue::Set(input.name().to_owned()),
        course: ActiveValue::Set(input.course().code()),
        updated_by: ActiveValue::Set(actor.user_id()),
        ..Default::default()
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
    /// The select of every live dish: the live-row helper of ADR 0011 §3,
    /// which every other live finder of dishes starts from.
    #[must_use]
    pub fn find_live() -> Select<Entity> {
        Entity::find().filter(Column::DeletedAt.is_null())
    }

    /// One page of the live dishes and their total, as a checked list
    /// request asks (the shared admin list contract,
    /// `crate::domain::list_query`; the request was checked against
    /// `crate::domain::dishes::LIST`).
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

    /// The live dish with `id`.
    ///
    /// - `db`: the connection or transaction to read with; a save reads its
    ///   record in its own transaction.
    /// - `id`: the dish's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no dish has the id or it is in the
    /// trash, so a trashed dish reads like a missing one; a database error
    /// otherwise.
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

    /// Locks the live dishes among `ids` until `txn` ends, and returns the
    /// ids of those it found: what a canteen day save asks of all its dishes
    /// (`super::canteen_days`; ADR 0018 §4.1, §4.4).
    ///
    /// - `txn`: the save's transaction.
    /// - `ids`: the dishes' ids; none asks nothing.
    ///
    /// The lock is `FOR SHARE`: other saves may name the same dishes, while a
    /// move to the trash or a permanent delete waits, so a day is never
    /// committed with a dish that went to the trash meanwhile, nor fails on a
    /// foreign key. The rows are locked in the order of their ids. A missing
    /// or trashed dish is simply not among the returned ids; the caller names
    /// the slot that held it.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn lock_live_ids(
        txn: &DatabaseTransaction,
        ids: &BTreeSet<i64>,
    ) -> ModelResult<BTreeSet<i64>> {
        if ids.is_empty() {
            return Ok(BTreeSet::new());
        }
        // One array parameter and no list of them, as `posts` locks labels.
        let found: Vec<i64> = Self::find_live()
            .select_only()
            .column(Column::Id)
            .filter(Column::Id.eq_any(ids.iter().copied()))
            .order_by_asc(Column::Id)
            .lock_shared()
            .into_tuple()
            .all(txn)
            .await?;
        Ok(found.into_iter().collect())
    }

    /// Creates a dish as `actor`: the row, then its revision 1 and its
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
    /// name that another dish has is stored like any other (DSH-03).
    ///
    /// # Errors
    ///
    /// Every error of `revisions::record_save`, among them a refused
    /// activity entry, and [`ModelError::DbErr`] when the insert fails.
    pub async fn create(
        txn: &DatabaseTransaction,
        actor: Actor,
        input: &DishInput,
        request_id: Option<String>,
    ) -> ModelResult<Self> {
        let dish = ActiveModel {
            created_by: ActiveValue::Set(actor.user_id()),
            ..saved_columns(actor, input)
        }
        .insert(txn)
        .await?;
        record_save(txn, actor, &dish, Reason::Create, None, request_id).await?;
        Ok(dish)
    }

    /// The dish's course, read from its stored code.
    ///
    /// # Errors
    ///
    /// [`UnknownCourse`] inside [`ModelError::Any`] for a code other than 0,
    /// 1 and 2, which the table's CHECK refuses.
    pub fn course(&self) -> ModelResult<DishCourse> {
        DishCourse::from_code(self.course).ok_or_else(|| {
            ModelError::wrap(UnknownCourse {
                id: self.id,
                code: self.course,
            })
        })
    }

    /// The dish's revision snapshot: its fields as stored (ADR 0011 §4).
    ///
    /// # Errors
    ///
    /// The error of [`Model::course`].
    pub fn revision_snapshot(&self) -> ModelResult<DishRevision> {
        Ok(DishRevision {
            name: self.name.clone(),
            course: self.course()?,
        })
    }
}

impl ActiveModel {
    /// Saves `input` over this live dish as `actor`: the row, then its next
    /// revision and the `update` entry (`revert` for a save that was loaded
    /// from an earlier revision) with the names of the fields that changed
    /// since the latest revision, in `txn` (ADR 0011 §7), and returns the
    /// stored row.
    ///
    /// - `self`: the dish, from a stored row (`into_active_model`). Only its
    ///   `id` is read: the columns the edit writes come from `input`, so a
    ///   column set on `self` is never written (parity SHR-10).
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
    /// A dish that was moved to the trash after the caller read it matches
    /// nothing. A save that changes nothing still writes a revision and an
    /// entry that lists no field: ADR 0011 §4 writes one revision per update.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditDishError::NoId`] when `self` has no
    ///   `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no live dish has the id;
    /// - every error of `revisions::record_save`, among them a `revert_of`
    ///   that names no revision of the dish (`revisions::unknown_revert_of`)
    ///   and a refused activity entry;
    /// - [`ModelError::DbErr`] when the update fails.
    pub async fn edit(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        input: &DishInput,
        revert_of: Option<i32>,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = match self.id {
            ActiveValue::Set(id) | ActiveValue::Unchanged(id) => id,
            ActiveValue::NotSet => return Err(ModelError::wrap(EditDishError::NoId)),
        };
        // The id addresses the row and is never part of the `SET` list.
        let dish = Entity::update_many()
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
            &dish,
            Reason::of_edit(revert_of),
            revert_of,
            request_id,
        )
        .await?;
        Ok(dish)
    }
}
