//! The dishes of each canteen day (ADR 0018 §4.1) on top of the generated
//! `canteen_day_dishes` entity: one row per day and dish,
//! `(canteen_day_id, dish_id)`, with the dish's slot of the day in
//! `position`, 0 to 2.
//!
//! The table's keys hold the rules that no save may break: a dish is on a
//! day at most once (the primary key), a slot holds one dish
//! (`canteen_day_dishes_canteen_day_id_position_key`), and a day has at most
//! three slots (`canteen_day_dishes_position_slot`). That a saved day has 2
//! or 3 dishes (CAN-02) is the save's rule, which comes with the single-day
//! form and the week editor: a day with fewer is a state between two
//! statements of one save.
//!
//! The rows are written with their day, in its save's transaction (so far
//! only the seed's, `super::canteen_days::Model::seed_canteen_days`), and
//! read with it, as the arrays of `super::canteen_days::CanteenDayRow`. A
//! change of a day's dishes is recorded in the day's revision and activity
//! log, never as a history of its own (ADR 0011 §1, the join-table row).
//!
//! A link stays while its day is in the trash, so a restore brings it back.
//! A permanent delete of the day removes its links (`ON DELETE CASCADE`),
//! while a dish that a day names, live or trashed, cannot be deleted for
//! good (`ON DELETE RESTRICT`). The dishes have no trash yet, so that key is
//! the one guard so far; the dish trash will refuse the delete of a dish
//! that a live day uses and the purge of one that any day names, before the
//! key is reached (ADR 0011 §3, ADR 0018 §4.1).

use sea_orm::entity::prelude::*;

pub use super::_entities::canteen_day_dishes::{ActiveModel, Column, Entity, Model, Relation};

/// The `canteen_day_dishes` entity, under the name Loco's generated models
/// use.
pub type CanteenDayDishes = Entity;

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
