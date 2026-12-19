//! The dishes of each canteen day (ADR 0018 §4.1) on top of the generated
//! `canteen_day_dishes` entity: one row per day and dish,
//! `(canteen_day_id, dish_id)`, with the dish's slot of the day in
//! `position`, 0 to 2.
//!
//! The table's keys hold the rules that no save may break: a dish is on a
//! day at most once (the primary key), a slot holds one dish
//! (`canteen_day_dishes_canteen_day_id_position_key`), and a day has at most
//! three slots (`canteen_day_dishes_position_slot`). That a saved day has 2
//! or 3 dishes (CAN-02) is the save's rule
//! (`crate::domain::canteen::CanteenDayInput::check`): a day with fewer is a
//! state between two statements of one save.
//!
//! The rows are written with their day, in its save's transaction: the
//! single-day form's create and edit ([`Model::replace_dishes`], from
//! `super::canteen_days`) and the seed's
//! (`super::canteen_days::Model::seed_canteen_days`). A save deletes the
//! day's rows and inserts them again in position order, so the
//! non-deferrable unique constraint of the positions never sees two dishes
//! swap places (ADR 0018 §4.1). They are read with their day, as the arrays
//! of `super::canteen_days::CanteenDayRow`, and in position order for its
//! revision ([`Model::dish_ids`]). A change of a day's dishes is recorded in
//! the day's revision and activity log, never as a history of its own (ADR
//! 0011 §1, the join-table row).
//!
//! A link stays while its day is in the trash, so a restore brings it back.
//! A permanent delete of the day removes its links (`ON DELETE CASCADE`),
//! while a dish that a day names, live or trashed, cannot be deleted for
//! good (`ON DELETE RESTRICT`). The dishes have no trash yet, so that key is
//! the one guard so far; the dish trash will refuse the delete of a dish
//! that a live day uses and the purge of one that any day names, before the
//! key is reached (ADR 0011 §3, ADR 0018 §4.1).

use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{ActiveValue, DatabaseTransaction, QueryOrder, QuerySelect, entity::prelude::*};

pub use super::_entities::canteen_day_dishes::{ActiveModel, Column, Entity, Model, Relation};
use crate::domain::canteen::MAX_DISHES;

/// The `canteen_day_dishes` entity, under the name Loco's generated models
/// use.
pub type CanteenDayDishes = Entity;

/// Why [`Model::replace_dishes`] refused a day's dishes before it wrote
/// anything. A programming error of the caller, never of the request: the
/// checked save holds at most three dishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "canteen day {canteen_day_id} would get {count} dishes: a day has at most 3 slots \
     (positions 0 to 2)"
)]
pub struct TooManyDishes {
    /// The day's id.
    pub canteen_day_id: i64,
    /// How many dishes the caller gave.
    pub count: usize,
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    /// Saves the row unchanged: a link has no columns for a hook to fill.
    ///
    /// - `_db`: unused.
    /// - `_insert`: unused.
    async fn before_save<C>(self, _db: &C, _insert: bool) -> std::result::Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        Ok(self)
    }
}

impl Model {
    /// The ids of the dishes of day `canteen_day_id`, in position order,
    /// those of trashed dishes included: what the day's revision stores
    /// (ADR 0011 §4) and what a save compares with.
    ///
    /// - `db`: the connection or transaction to read with; a save reads them
    ///   in its own transaction, which holds the day's row locked.
    /// - `canteen_day_id`: the day's id.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn dish_ids<C>(db: &C, canteen_day_id: i64) -> ModelResult<Vec<i64>>
    where
        C: ConnectionTrait,
    {
        Ok(Entity::find()
            .select_only()
            .column(Column::DishId)
            .filter(Column::CanteenDayId.eq(canteen_day_id))
            .order_by_asc(Column::Position)
            .into_tuple()
            .all(db)
            .await?)
    }

    /// Gives day `canteen_day_id` the dishes `dish_ids`, in that order: its
    /// links are deleted and inserted again, the first dish at position 0
    /// (ADR 0018 §4.1).
    ///
    /// - `txn`: the transaction of the day's save, which holds the day's row
    ///   locked (or inserted it), so no other save changes the links
    ///   meanwhile.
    /// - `canteen_day_id`: the day's id.
    /// - `dish_ids`: the ids of its dishes in position order, each once, at
    ///   most three. The caller has checked them
    ///   (`crate::domain::canteen::CanteenDayInput`) and locked them.
    ///
    /// Every link is written again, also one that keeps its dish and its
    /// position: the delete comes first, so the unique constraint of the
    /// positions, which is not deferrable, never sees two dishes on one
    /// position, whatever moved where.
    ///
    /// # Errors
    ///
    /// [`TooManyDishes`] inside [`ModelError::Any`] for more than three ids,
    /// before any write, and [`ModelError::DbErr`] when a statement fails,
    /// the foreign key of a dish id that names no dish and the primary key
    /// of a repeated one included.
    pub async fn replace_dishes(
        txn: &DatabaseTransaction,
        canteen_day_id: i64,
        dish_ids: &[i64],
    ) -> ModelResult<()> {
        if dish_ids.len() > MAX_DISHES {
            return Err(ModelError::wrap(TooManyDishes {
                canteen_day_id,
                count: dish_ids.len(),
            }));
        }
        Entity::delete_many()
            .filter(Column::CanteenDayId.eq(canteen_day_id))
            .exec(txn)
            .await?;
        let links = (0_i16..)
            .zip(dish_ids)
            .map(|(position, &dish_id)| ActiveModel {
                canteen_day_id: ActiveValue::Set(canteen_day_id),
                dish_id: ActiveValue::Set(dish_id),
                position: ActiveValue::Set(position),
            });
        // sea-orm sends nothing for an empty list.
        Entity::insert_many(links)
            .exec_without_returning(txn)
            .await?;
        Ok(())
    }
}
