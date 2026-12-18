//! The canteen's days, „menzanapok” (parity CAN-01; ADR 0018 §4), on top of
//! the generated `canteen_days` entity: the live-row finders that every read
//! of canteen days goes through (ADR 0011 §3), and the rows of the
//! „Menzanapok” list, each day with its dishes.
//!
//! A day in the trash has `deleted_at` set. [`Model::find_live`] is the one
//! place that leaves such rows out, and every other finder here starts from
//! it, so no read of live days can forget the filter. The word `live` in
//! their names is what lets the public API call them
//! (`tests/architecture.rs`; recipe 2 step 4 of the project skill).
//!
//! **The date** is stored as the instant of the day's Europe/Budapest
//! midnight (ADR 0010 point 2). This module reads and writes it only as an
//! instant: the calendar day of the API is `crate::dtos::shared::CalendarDate`'s,
//! and the seed's is converted by `crate::domain::budapest`, the one
//! conversion module (ADR 0010 point 5).
//!
//! **The dishes of a listed day** ([`CanteenDayRow`]) come in the same
//! statement as the day, as three arrays over its `canteen_day_dishes` rows
//! in slot order: the ids, the names and the stored courses. A list reads its
//! page and its total in one snapshot (`super::list_page`), so a day and its
//! dishes are always read together, as one save left them;
//! `crate::domain::canteen::listed_dishes` then orders them by course. Each
//! array orders by `position`, which is unique per day
//! (`canteen_day_dishes_canteen_day_id_position_key`), so the three agree on
//! the order. The arrays list a day's links as stored, trashed dishes
//! included: a form that did not know a link would drop it with its next
//! save. A live day should never hold a trashed dish, because the dish trash
//! will refuse to trash a dish that a live day uses (ADR 0011 §3); the dishes
//! have no trash yet, and the list shows such a link all the same.
//!
//! The writes under the safety net (ADR 0011 §7: the single-day form and the
//! week editor, with the rule of 2 or 3 dishes) come with their own slices.
//! [`Model::seed_canteen_days`] is the one write so far: the invented days of
//! the development, test and E2E seed, which, like the seed's labels and
//! events, carry no revision and no activity entry, because only local
//! databases ever hold them (ADR 0040).
//!
//! The entity derives no serde (`[package.metadata.db.entity]` in
//! `Cargo.toml`): a day goes out only through
//! `crate::dtos::admin::canteen_days::CanteenDayResponse`.

use loco_rs::prelude::*;
use sea_orm::{
    DatabaseConnection, FromQueryResult, PaginatorTrait, QueryOrder, QuerySelect, Select,
    TransactionSession, TransactionTrait, sea_query::Expr,
};

pub use super::_entities::canteen_days::{ActiveModel, Column, Entity, Model};
use super::{
    canteen_day_dishes, dishes,
    list_page::{self, Page},
};
use crate::domain::{
    budapest,
    canteen::{self, DayDish, StoredDishesError},
    list_query::ListQuery,
    seed::SeedCanteenDay,
};

/// The `canteen_days` entity, under the name Loco's generated models use.
pub type CanteenDays = Entity;

/// The ids of a day's dishes in a select of `canteen_days`, in slot order:
/// an empty array for a day without links, never NULL.
const DISH_IDS_SQL: &str = "ARRAY(SELECT dishes.id FROM canteen_day_dishes \
     JOIN dishes ON dishes.id = canteen_day_dishes.dish_id \
     WHERE canteen_day_dishes.canteen_day_id = canteen_days.id \
     ORDER BY canteen_day_dishes.position)";

/// The names of a day's dishes, in the order of [`DISH_IDS_SQL`].
const DISH_NAMES_SQL: &str = "ARRAY(SELECT dishes.name FROM canteen_day_dishes \
     JOIN dishes ON dishes.id = canteen_day_dishes.dish_id \
     WHERE canteen_day_dishes.canteen_day_id = canteen_days.id \
     ORDER BY canteen_day_dishes.position)";

/// The stored courses of a day's dishes (`dishes.course`, 0 to 2), in the
/// order of [`DISH_IDS_SQL`].
const DISH_COURSES_SQL: &str = "ARRAY(SELECT dishes.course FROM canteen_day_dishes \
     JOIN dishes ON dishes.id = canteen_day_dishes.dish_id \
     WHERE canteen_day_dishes.canteen_day_id = canteen_days.id \
     ORDER BY canteen_day_dishes.position)";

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

/// A canteen day as its list and its record read it: the day and its
/// dishes, in one row.
#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult)]
pub struct CanteenDayRow {
    /// `canteen_days.id`.
    pub id: i64,
    /// `canteen_days.date`, the instant of the day's Europe/Budapest
    /// midnight.
    pub date: DateTimeWithTimeZone,
    /// The ids of the day's dishes, in slot order.
    pub dish_ids: Vec<i64>,
    /// Their names, in the same order.
    pub dish_names: Vec<String>,
    /// Their stored courses, in the same order.
    pub dish_courses: Vec<i16>,
}

impl CanteenDayRow {
    /// The day's dishes, by course, two of one course in slot order, as the
    /// list shows them (`crate::domain::canteen::listed_dishes`).
    ///
    /// # Errors
    ///
    /// A [`StoredDishesError`] for a stored course that is none of the three,
    /// or arrays of different lengths: a defect in the stored data or in the
    /// query, never the client's.
    pub fn listed_dishes(&self) -> Result<Vec<DayDish>, StoredDishesError> {
        canteen::listed_dishes(
            self.dish_ids.clone(),
            self.dish_names.clone(),
            self.dish_courses.clone(),
        )
    }
}

impl Model {
    /// The select of every live canteen day, those not in the trash: the
    /// live-row helper of ADR 0011 §3, which every other finder of canteen
    /// days starts from.
    #[must_use]
    pub fn find_live() -> Select<Entity> {
        Entity::find().filter(Column::DeletedAt.is_null())
    }

    /// The select of the live days as [`CanteenDayRow`]s: the day's id and
    /// date with the arrays of its dishes.
    #[must_use]
    pub fn find_live_rows() -> Select<Entity> {
        Self::find_live()
            .select_only()
            .columns([Column::Id, Column::Date])
            .expr_as(Expr::cust(DISH_IDS_SQL), "dish_ids")
            .expr_as(Expr::cust(DISH_NAMES_SQL), "dish_names")
            .expr_as(Expr::cust(DISH_COURSES_SQL), "dish_courses")
    }

    /// One page of the live canteen days with their dishes, and their total,
    /// as a checked list request asks (the shared admin list contract,
    /// `crate::domain::list_query`; the request was checked against
    /// `crate::domain::canteen::LIST`).
    ///
    /// - `db`: the pool; the page and the total are read in one snapshot
    ///   ([`list_page::fetch_rows`]), the days' dishes with them.
    /// - `query`: the checked request.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn list_live_page(
        db: &DatabaseConnection,
        query: &ListQuery,
    ) -> ModelResult<Page<CanteenDayRow>> {
        list_page::fetch_rows(db, Self::find_live_rows(), query).await
    }

    /// The live canteen day with `id`, with its dishes.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the day's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no day has the id or it is in the
    /// trash, so a trashed day reads like a missing one; a database error
    /// otherwise.
    pub async fn find_live_row_by_id<C>(db: &C, id: i64) -> ModelResult<CanteenDayRow>
    where
        C: ConnectionTrait,
    {
        Self::find_live_rows()
            .filter(Column::Id.eq(id))
            .into_model::<CanteenDayRow>()
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// Creates the seed's canteen days whose date no live day has yet, with
    /// their dishes: the invented days of the development, test and E2E seed
    /// (`crate::domain::seed::SEED_CANTEEN_DAYS`), which `Hooks::seed`
    /// passes after it has checked the environment.
    ///
    /// - `db`: the connection to write with; the days are written in one
    ///   transaction of their own.
    /// - `days`: the days to create, in order, so their ids grow in that
    ///   order.
    ///
    /// A day whose date a live day already has is left out, and the live day
    /// stays as it is, so seeding twice gives the result of seeding once.
    /// Each dish of a created day is the live dish with its name and course,
    /// the oldest if several have them, or a new one when none has; its link
    /// takes the dish's slot in the seed's order (`position` 0, 1, 2). Each
    /// date becomes its Budapest midnight through
    /// `budapest::date_to_stored_midnight` (ADR 0010 point 2). `created_by`
    /// and `updated_by` stay NULL: the system created them.
    ///
    /// Returns how many days it created.
    ///
    /// # Errors
    ///
    /// [`ModelError::Message`] when a date has no stored midnight, and
    /// [`ModelError::DbErr`] when a query fails, the tables' checks and the
    /// one-live-day index included. Nothing is written then.
    pub async fn seed_canteen_days<C>(db: &C, days: &[SeedCanteenDay]) -> ModelResult<u64>
    where
        C: ConnectionTrait + TransactionTrait,
    {
        let txn = db.begin().await?;
        let mut created = 0;
        for day in days {
            let midnight = budapest::date_to_stored_midnight(day.date).map_err(|error| {
                ModelError::Message(format!("the seed canteen day {}: {error}", day.date))
            })?;
            let same_date = Self::find_live().filter(Column::Date.eq(midnight));
            if same_date.count(&txn).await? > 0 {
                continue;
            }
            let stored = ActiveModel {
                date: ActiveValue::Set(midnight.into()),
                ..Default::default()
            }
            .insert(&txn)
            .await?;
            for (position, dish) in (0_i16..).zip(day.dishes) {
                let existing = dishes::Model::find_live()
                    .filter(dishes::Column::Name.eq(dish.name))
                    .filter(dishes::Column::Course.eq(dish.course.code()))
                    .order_by_asc(dishes::Column::Id)
                    .one(&txn)
                    .await?;
                let dish_id = match existing {
                    Some(existing) => existing.id,
                    None => {
                        dishes::ActiveModel {
                            name: ActiveValue::Set(dish.name.to_owned()),
                            course: ActiveValue::Set(dish.course.code()),
                            ..Default::default()
                        }
                        .insert(&txn)
                        .await?
                        .id
                    }
                };
                canteen_day_dishes::ActiveModel {
                    canteen_day_id: ActiveValue::Set(stored.id),
                    dish_id: ActiveValue::Set(dish_id),
                    position: ActiveValue::Set(position),
                }
                .insert(&txn)
                .await?;
            }
            created += 1;
        }
        txn.commit().await?;
        Ok(created)
    }
}
