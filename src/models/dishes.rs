//! The canteen's dishes, „ételek” (ADR 0018 §4; parity DSH-01 to DSH-04),
//! on top of the generated `dishes` entity: the live-row finders that every
//! read of dishes goes through (ADR 0011 §3), the create and the edit of a
//! dish, which write it under the safety net (ADR 0011 §7), and the three
//! steps of the trash.
//!
//! A dish in the trash has `deleted_at` set. [`Model::find_live`] is the one
//! place that leaves such rows out, and every live finder starts from it.
//! The history routes read a dish's revisions and entries through its
//! [`Trashable`] impl (recipe 14 of the project skill).
//!
//! **The trash** ([`ActiveModel::move_to_trash`], [`ActiveModel::restore`],
//! [`ActiveModel::purge`]) follows `super::trash`, and refuses to take a
//! dish away from the canteen days that use it (parity DSH-04; ADR 0011 §3,
//! §6, ADR 0018 §4.1): a delete while a live day uses the dish, and a purge
//! while any day does, one in the trash included. The refusal names the
//! days by their dates and gives their number ([`DaysInTheWay`]). A restore
//! is never refused: no other dish's name stands in its way (DSH-03).
//!
//! - Both refusals lock the dish's row first and read the days in the next
//!   statement. A canteen day save holds the rows of its live dishes
//!   `FOR SHARE` ([`Model::lock_live_ids`]) from its check to its commit,
//!   so the delete's lock, the one that an `UPDATE` takes, waits for it and
//!   then sees its day, and a save that comes later waits for the delete
//!   and then finds no live dish. No day row is locked. A purge locks the
//!   row `FOR UPDATE`, as its `DELETE` would.
//! - The foreign key `canteen_day_dishes.dish_id` is `ON DELETE RESTRICT`
//!   (ADR 0009), so even a purge that forgot the check could not leave a
//!   day without its dish.
//! - A day in the trash that uses a dish in the trash cannot come back on
//!   its own: the restore of a canteen day is refused while one of its
//!   dishes is in the trash (ADR 0011 §3). It locks the day's dishes
//!   `FOR SHARE` in either state ([`Model::lock_by_ids`]), so a delete and
//!   a day's restore that meet each other run one after the other, and the
//!   second sees the first.
//! - Every step runs in a transaction from [`begin_trash_step`], under `READ
//!   COMMITTED`: the read after the lock sees what was committed while the
//!   lock waited only under that level.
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
//! the table has no unique index and these saves look no other dish up.
//!
//! **The dish picker** of a canteen day's slots (ADR 0018 §4.3; parity
//! CAN-03, DSH-03) reads its dishes with [`Model::picker`]: at most 20 live
//! dishes whose name contains the term (ADR 0020 §3, `super::search`),
//! ordered in SQL, since the Hungarian alphabet is PostgreSQL's (ADR 0020
//! §4), with each dish's usage count, the number of live canteen days that
//! use it, and the latest of them, and grouped by `crate::domain::dish_picker`.
//! Its inline create, „Új étel: <név>” ([`Model::create_in_picker`]), is the
//! one save that looks other dishes up: it refuses a name that a live dish
//! of its course has after case and accent folding ([`NameTaken`]). It takes
//! a transaction-level advisory lock per course instead of a unique index,
//! which could not keep the legacy duplicate groups and the „Ételek”
//! create's duplicates, nor fold with `unaccent` (ADR 0020 §3), and it runs
//! under the `READ COMMITTED` of [`begin_inline_create`].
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
    DatabaseConnection, DatabaseTransaction, DbBackend, FromQueryResult, IntoSimpleExpr,
    IsolationLevel, JoinType, Order, QueryOrder, QuerySelect, QueryTrait, Select, Statement,
    sea_query::{Alias, CaseStatement, LockType},
};

pub use super::_entities::dishes::{ActiveModel, Column, Entity, Model, Relation};
use super::{
    canteen_day_dishes, canteen_days,
    list_page::{self, Page},
    revisions::{self, Save},
    search,
    stale_save::Versioned,
    trash::{self, Deletion, Trashable},
};
use crate::domain::{
    activity::Actor,
    budapest,
    dish_picker::{
        PickerGroup, PickerQuery, PickerRow, course_order, inline_create_lock_key, picker_groups,
    },
    dishes::{DishCourse, DishInput, DishRevision, day_label},
    list_query::ListQuery,
    revision::Reason,
    search_term::SearchTerm,
    trash::{Dependents, MAX_NAMED_DEPENDENTS},
};

/// The `dishes` entity, under the name Loco's generated models use.
pub type Dishes = Entity;

/// The history and the trash of a dish read and write like any other's
/// (`controllers::admin::history`, recipe 14 of the project skill;
/// `super::trash`, recipe 13): the handlers find the record and its
/// revisions through this trait, and the global trash lists a dish under its
/// name (`controllers::admin::trash::REGISTRY`).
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

/// The refusal of a delete or a purge of a dish that canteen days use
/// (ADR 0011 §3, §6, ADR 0018 §4.1). [`days_in_the_way`] reads it from the
/// error.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{} canteen days use the dish", days.total)]
pub struct DaysInTheWay {
    /// The days, each as its date's `crate::domain::dishes::day_label`, the
    /// latest first: the live ones for a delete, and those in the trash too
    /// for a purge.
    pub days: Dependents,
}

/// The canteen days that kept a dish from being deleted or purged, for the
/// caller's `409` (`crate::dtos::admin::dishes::has_days_envelope`).
///
/// - `error`: the error of [`ActiveModel::move_to_trash`] or
///   [`ActiveModel::purge`].
///
/// `None` for every other error.
#[must_use]
pub fn days_in_the_way(error: &ModelError) -> Option<&Dependents> {
    match error {
        ModelError::Any(source) => source
            .downcast_ref::<DaysInTheWay>()
            .map(|refusal| &refusal.days),
        _ => None,
    }
}

/// The refusal of the dish picker's inline create („Új étel”): a live dish
/// of the course has the name already, compared after case and accent
/// folding (ADR 0018 §4.3). [`name_taken`] reads it from the error, and the
/// picker offers this dish instead.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "dish {id} has the name and the course already, compared without regard to case \
     and accents"
)]
pub struct NameTaken {
    /// The id of the live dish that has the name, the one that the picker
    /// lists first where several have it (the legacy duplicates, DSH-03).
    pub id: i64,
    /// That dish's name, as stored.
    pub name: String,
}

/// The dish that kept the picker's inline create from creating another, for
/// the caller's `409` (`crate::dtos::admin::dishes::name_taken_envelope`).
///
/// - `error`: the error of [`Model::create_in_picker`].
///
/// `None` for every other error.
#[must_use]
pub fn name_taken(error: &ModelError) -> Option<&NameTaken> {
    match error {
        ModelError::Any(source) => source.downcast_ref::<NameTaken>(),
        _ => None,
    }
}

/// The alias of the picker's derived table of each dish's live canteen days
/// ([`picker_select`]).
const USAGE_ALIAS: &str = "dish_usage";

/// A dish as the picker's query answers it: the columns of
/// [`PickerRow`] as PostgreSQL gives them.
#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult)]
struct PickerDbRow {
    /// `dishes.id`.
    id: i64,
    /// `dishes.name`.
    name: String,
    /// `dishes.course`, the stored code.
    course: i16,
    /// The number of live canteen days that use the dish.
    days: i64,
    /// The stored midnight of the latest of them; `None` for none.
    last_used: Option<DateTimeWithTimeZone>,
    /// The number of live dishes of the course with the same folded name,
    /// this one included.
    same_name: i64,
    /// Whether the folded name is the folded term.
    exact: bool,
}

impl PickerDbRow {
    /// The row as the pure rules take it.
    ///
    /// # Errors
    ///
    /// [`UnknownCourse`] inside [`ModelError::Any`] for a stored course that
    /// is none of the three, which the table's CHECK refuses.
    fn into_domain(self) -> ModelResult<PickerRow> {
        let course = DishCourse::from_code(self.course).ok_or_else(|| {
            ModelError::wrap(UnknownCourse {
                id: self.id,
                code: self.course,
            })
        })?;
        Ok(PickerRow {
            id: self.id,
            name: self.name,
            course,
            days: self.days,
            last_used: self.last_used.map(|instant| instant.to_utc()),
            same_name: self.same_name,
            exact: self.exact,
        })
    }
}

/// The live dishes as [`PickerDbRow`]s, in the picker's order for a slot of
/// `slot`'s course (ADR 0018 §4.3): the courses in
/// `crate::domain::dish_picker::course_order`, then the most used first,
/// then by name in the Hungarian alphabet (ADR 0020 §4), then the newer
/// first, the `id` tie-break of every admin list (SHR-03). Neither filtered
/// by a term nor cut: [`Model::picker`] and [`Model::create_in_picker`] add
/// theirs.
///
/// - `slot`: the course of the slot that the picker fills.
/// - `term`: the text whose fold each row's `exact` compares the name's with
///   ([`search::same_folded`]): the picker's checked term, or the inline
///   create's name; `None` while no term is typed, which marks no row.
///
/// `exact` is the mark by which the admin decides on „Új étel” (research:
/// DECISIONS R66 (D306)): it is PostgreSQL's comparison, the one the
/// inline create's refusal makes, so the admin never folds a name itself.
///
/// The usage count is that of the live canteen days only: a day in the
/// trash is no menu that anybody sees, and the dish trash counts the same
/// days (`dish.has_live_days`; `crate::domain::dish_picker` says more). The
/// days come from a derived table, grouped by dish, left-joined so that an
/// unused dish counts 0. The number of dishes with the same folded name is a
/// window over the course and [`search::folded`] name, which PostgreSQL
/// counts over the rows that the `WHERE` kept, before the `LIMIT`. That is
/// the whole group: the search matches the folded name and nothing else
/// ([`search::contains`]), so two names with one fold both match a term or
/// neither does.
fn picker_select(slot: DishCourse, term: Option<&str>) -> Select<Entity> {
    let usage = Alias::new(USAGE_ALIAS);
    let used = canteen_days::Model::find_live()
        .inner_join(canteen_day_dishes::Entity)
        .select_only()
        .column(canteen_day_dishes::Column::DishId)
        .expr_as(Expr::cust("COUNT(*)"), "days")
        .expr_as(canteen_days::Column::Date.max(), "last_used")
        .group_by(canteen_day_dishes::Column::DishId)
        .into_query();
    let days = Expr::cust_with_exprs(
        "COALESCE($1, 0)",
        [Expr::col((usage.clone(), Alias::new("days")))],
    );
    let [first, second, _] = course_order(slot);
    let course_rank = CaseStatement::new()
        .case(Column::Course.eq(first.code()), 0)
        .case(Column::Course.eq(second.code()), 1)
        .finally(2);
    let mut select = Model::find_live()
        .select_only()
        .columns([Column::Id, Column::Name, Column::Course])
        .expr_as(days.clone(), "days")
        .expr_as(
            Expr::col((usage.clone(), Alias::new("last_used"))),
            "last_used",
        )
        .expr_as(
            Expr::cust_with_exprs(
                "COUNT(*) OVER (PARTITION BY $1, $2)",
                [
                    Column::Course.into_simple_expr(),
                    search::folded(Column::Name.into_simple_expr()),
                ],
            ),
            "same_name",
        )
        .expr_as(
            term.map_or_else(
                || Expr::val(false),
                |term| search::same_folded(Column::Name.into_simple_expr(), term),
            ),
            "exact",
        )
        .order_by(Into::<Expr>::into(course_rank), Order::Asc)
        .order_by(days, Order::Desc)
        .order_by(
            Expr::cust_with_expr("$1 COLLATE hu_icu", Column::Name.into_simple_expr()),
            Order::Asc,
        )
        .order_by_desc(Column::Id);
    join_usage(&mut select, used, usage);
    select
}

/// Left-joins `used`, the derived table of each dish's live canteen days, to
/// `select` as `usage`, on its `dish_id`.
///
/// - `select`: the dishes' select.
/// - `used`: the derived table.
/// - `usage`: its alias.
fn join_usage(
    select: &mut Select<Entity>,
    used: sea_orm::sea_query::SelectStatement,
    usage: Alias,
) {
    // Here only, for `equals` on a joined column: in a wider scope, its `eq`
    // would compete with `ColumnTrait::eq` (`super::pages` says the same).
    use sea_orm::sea_query::ExprTrait as _;

    // sea-orm's `Select` joins entities and relations only; a derived table
    // is joined on the statement underneath.
    QueryTrait::query(select).join_subquery(
        JoinType::LeftJoin,
        used,
        usage.clone(),
        Expr::col((usage, canteen_day_dishes::Column::DishId)).equals((Entity, Column::Id)),
    );
}

/// Begins the transaction of the picker's inline create
/// ([`Model::create_in_picker`]) under `READ COMMITTED`, whatever the
/// `default_transaction_isolation` of the server, the database or the role.
///
/// - `db`: the application's pool.
///
/// The create waits for the advisory lock of its course and then looks for
/// a dish with the name, so that it sees the dish that the create it waited
/// for committed. Under `REPEATABLE READ` or `SERIALIZABLE` the snapshot is
/// that of the lock's statement, taken before the wait ended, so the look-up
/// would miss that dish and the create would make a second one.
///
/// # Errors
///
/// A database error when the transaction cannot begin.
pub async fn begin_inline_create(db: &DatabaseConnection) -> Result<DatabaseTransaction, DbErr> {
    db.begin_with_config(Some(IsolationLevel::ReadCommitted), None)
        .await
}

/// Which canteen days keep a dish from a step of the trash (ADR 0011 §3,
/// §6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DayScope {
    /// The live days: a delete's.
    Live,
    /// Every day, those in the trash included: a purge's.
    Any,
}

/// Begins the transaction of a step of a dish's trash
/// ([`ActiveModel::move_to_trash`], [`ActiveModel::restore`],
/// [`ActiveModel::purge`]) under `READ COMMITTED`, whatever the
/// `default_transaction_isolation` of the server, the database or the role.
///
/// - `db`: the application's pool.
///
/// A delete and a purge lock the dish's row and then read the canteen days
/// that use it, so that they see the day of a save that the lock waited for.
/// Under `REPEATABLE READ` or `SERIALIZABLE` the transaction keeps the
/// snapshot of its first statement: a day save that only holds the dish
/// `FOR SHARE` leaves no new row version, so no serialization error comes
/// either, the read misses its day, and the delete would leave a live day
/// with a dish in the trash. A restore and a purge that meet a step
/// committed meanwhile read the row again under `READ COMMITTED`, and find
/// it on the other side of the trash (`404`), where a stricter level fails
/// with a serialization error. sea-orm sets the level right after `BEGIN`,
/// before any query, as PostgreSQL requires.
///
/// # Errors
///
/// A database error when the transaction cannot begin.
pub async fn begin_trash_step(db: &DatabaseConnection) -> Result<DatabaseTransaction, DbErr> {
    db.begin_with_config(Some(IsolationLevel::ReadCommitted), None)
        .await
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

    /// Locks the dishes among `ids`, live or in the trash, until `txn` ends,
    /// and returns them: what the restore of a canteen day asks of its
    /// dishes (`super::canteen_days`; ADR 0011 §3, ADR 0018 §4.1).
    ///
    /// - `txn`: the restore's transaction, under `READ COMMITTED`
    ///   (`super::canteen_days::begin_trash_step`).
    /// - `ids`: the dishes' ids; none asks nothing.
    ///
    /// The lock is `FOR SHARE`, as a day save's ([`Model::lock_live_ids`]),
    /// and it takes a dish in either state, so that the caller can name one
    /// in the trash. Of this lock and the one that a dish's delete takes
    /// ([`ActiveModel::move_to_trash`]) the second waits for the first: a
    /// restore that came second reads the dish as the delete left it, in
    /// the trash, and a delete that came second reads the restored day among
    /// the live days that use the dish. The rows are locked in the order of
    /// their ids, as a day save locks them, and come back in that order. A
    /// missing id is simply not among them.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn lock_by_ids(
        txn: &DatabaseTransaction,
        ids: &BTreeSet<i64>,
    ) -> ModelResult<Vec<Self>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        Ok(Entity::find()
            .filter(Column::Id.eq_any(ids.iter().copied()))
            .order_by_asc(Column::Id)
            .lock_shared()
            .all(txn)
            .await?)
    }

    /// The select of every dish in the trash.
    #[must_use]
    pub fn find_trashed() -> Select<Entity> {
        Entity::find().filter(Column::DeletedAt.is_not_null())
    }

    /// The dish with `id` in the trash.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the dish's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no dish has the id or it is live;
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

    /// One page of the dishes in the trash and their total, each with when
    /// and by whom it was deleted, as a checked list request with the trash
    /// filter asks ([`trash::trashed_page`]): the live list's sorts and
    /// search, by name by default.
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

    /// What the dish picker offers for `query` (ADR 0018 §4.3; parity
    /// CAN-03, DSH-03): at most `crate::domain::search_term::TYPE_AHEAD_LIMIT`
    /// live dishes whose name contains the term ([`search::type_ahead_rows`];
    /// every live dish before the editor typed one), grouped by course, the
    /// slot's first, each with its usage count, and the last day it was used
    /// where its name is repeated in its course
    /// (`crate::domain::dish_picker::picker_groups`).
    ///
    /// - `db`: the connection to read with; the one statement reads one
    ///   snapshot.
    /// - `query`: the checked query: the term and the slot's course.
    ///
    /// # Errors
    ///
    /// [`UnknownCourse`] inside [`ModelError::Any`] for a stored course that
    /// is none of the three, and a database error.
    pub async fn picker<C>(db: &C, query: &PickerQuery) -> ModelResult<Vec<PickerGroup>>
    where
        C: ConnectionTrait,
    {
        let rows: Vec<PickerDbRow> = search::type_ahead_rows(
            db,
            picker_select(query.course(), query.term().map(SearchTerm::as_str)),
            [Column::Name.into_simple_expr()],
            query.term(),
        )
        .await?;
        let rows = rows
            .into_iter()
            .map(PickerDbRow::into_domain)
            .collect::<ModelResult<Vec<_>>>()?;
        Ok(picker_groups(query.course(), rows))
    }

    /// Creates a dish from the picker („Új étel: <név>”) as `actor`, unless
    /// a live dish of its course has its name, compared without regard to
    /// case and accents (ADR 0018 §4.3): then nothing is written, and the
    /// error names that dish, which the picker offers instead. Otherwise it
    /// is [`Model::create`]: the row, its revision 1 and its `create` entry.
    ///
    /// - `txn`: the create's transaction, from [`begin_inline_create`]; the
    ///   caller commits it, or rolls it back on any error.
    /// - `actor`: who creates it, as for [`Model::create`].
    /// - `input`: the checked fields: the name and the slot's course.
    /// - `request_id`: Loco's request id; `None` outside a request.
    ///
    /// Two inline creates of one course never both pass the check: each
    /// takes the transaction-level advisory lock of its course first
    /// (`crate::domain::dish_picker::inline_create_lock_key`), so the second
    /// waits until the first commits or rolls back, and then, under the
    /// `READ COMMITTED` of [`begin_inline_create`], finds the dish that the
    /// first created. The lock serialises nothing else: the „Ételek” create
    /// and edit keep duplicates (DSH-03) and take no lock, and the creates
    /// of the other courses do not wait. The lock ends with `txn`.
    ///
    /// Where several live dishes have the name (the legacy duplicates), the
    /// error names the one that the picker lists first.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`NameTaken`] when a live dish of the
    ///   course has the name; nothing was written then;
    /// - [`UnknownCourse`] inside [`ModelError::Any`] for a stored course
    ///   that is none of the three;
    /// - every error of [`Model::create`].
    pub async fn create_in_picker(
        txn: &DatabaseTransaction,
        actor: Actor,
        input: &DishInput,
        request_id: Option<String>,
    ) -> ModelResult<Self> {
        let course = input.course();
        let (class, key) = inline_create_lock_key(course);
        txn.execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT pg_advisory_xact_lock($1, $2)",
            [class.into(), key.into()],
        ))
        .await?;
        let taken = picker_select(course, Some(input.name()))
            .filter(Column::Course.eq(course.code()))
            .filter(search::same_folded(
                Column::Name.into_simple_expr(),
                input.name(),
            ))
            .into_model::<PickerDbRow>()
            .one(txn)
            .await?;
        if let Some(taken) = taken {
            return Err(ModelError::wrap(NameTaken {
                id: taken.id,
                name: taken.name,
            }));
        }
        Self::create(txn, actor, input, request_id).await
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

    /// Moves this live dish to the trash as `actor`, with a `delete` entry
    /// ([`trash::move_to_trash`]), and returns the stored row.
    ///
    /// - `self`: the dish, from a stored row; only its `id` is read.
    /// - `txn`: the delete's transaction, from [`begin_trash_step`]; the
    ///   caller commits it, or rolls it back on any error.
    /// - `actor`: who deletes it; its user id becomes `deleted_by`.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditDishError::NoId`] when `self` has no
    ///   `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no live dish has the id;
    /// - [`ModelError::Any`] with [`DaysInTheWay`] while a live canteen day
    ///   uses the dish (parity DSH-04); nothing was written then;
    /// - every other error of [`trash::move_to_trash`].
    pub async fn move_to_trash(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = self.stored_id()?;
        lock_live(txn, id).await?;
        refuse_with_days(txn, DayScope::Live, id).await?;
        trash::move_to_trash::<Entity>(txn, actor, self, request_id).await
    }

    /// Brings this trashed dish back as `actor`, with a `restore` entry
    /// ([`trash::restore`]), and returns the stored row. Nothing refuses it:
    /// names are not unique (DSH-03), and a dish refers to no other record.
    ///
    /// - `self`: the dish, from a stored row; only its `id` is read.
    /// - `txn`: the restore's transaction, from [`begin_trash_step`]; the
    ///   caller commits it, or rolls it back on any error.
    /// - `actor`: who restores it; its user id becomes `updated_by`.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no trashed dish has the id, and
    /// every other error of [`trash::restore`].
    pub async fn restore(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        trash::restore::<Entity>(txn, actor, self, request_id).await
    }

    /// Deletes this trashed dish for good as `actor`, with its revisions and
    /// a `purge` entry that keeps its name ([`trash::purge`]), and returns
    /// the row as it was (ADR 0011 §6). A dish owns no file.
    ///
    /// - `self`: the dish, from a stored row; only its `id` is read.
    /// - `txn`: the **outermost** transaction of the purge, from
    ///   [`begin_trash_step`], which becomes a permanent-delete transaction;
    ///   the caller commits it, or rolls it back on any error.
    /// - `actor`: who purges it.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditDishError::NoId`] when `self` has no
    ///   `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no trashed dish has the id;
    /// - [`ModelError::Any`] with [`DaysInTheWay`] while a canteen day, live
    ///   or in the trash, uses the dish; nothing was written then;
    /// - every other error of [`trash::purge`].
    pub async fn purge(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = self.stored_id()?;
        // The lock that the DELETE takes, from here on: a restore, after
        // which a day could use the dish again, waits, and then finds no
        // dish; a purge that waited for a restore finds it live, `404`.
        Model::find_trashed()
            .select_only()
            .column(Column::Id)
            .filter(Column::Id.eq(id))
            .lock(LockType::Update)
            .into_tuple::<i64>()
            .one(txn)
            .await?
            .ok_or(ModelError::EntityNotFound)?;
        refuse_with_days(txn, DayScope::Any, id).await?;
        trash::purge::<Entity>(txn, actor, self, request_id).await
    }

    /// The id of the stored row that this active model was built from.
    ///
    /// # Errors
    ///
    /// [`ModelError::Any`] with [`EditDishError::NoId`] when it has none.
    fn stored_id(&self) -> ModelResult<i64> {
        match self.id {
            ActiveValue::Set(id) | ActiveValue::Unchanged(id) => Ok(id),
            ActiveValue::NotSet => Err(ModelError::wrap(EditDishError::NoId)),
        }
    }
}

/// Reads the live dish `id` and locks its row until `txn` ends.
///
/// - `txn`: the transaction of the delete.
/// - `id`: the dish's id.
///
/// The lock is the one that an `UPDATE` takes, which a canteen day save's
/// `FOR SHARE` on its dishes ([`Model::lock_live_ids`]) and a day restore's
/// ([`Model::lock_by_ids`]) wait for, and which waits for either of them:
/// a stronger one would also hold up the foreign key check of a day that
/// keeps the dish, and the day saves that already hold it.
///
/// # Errors
///
/// [`ModelError::EntityNotFound`] when no live dish has the id, and
/// [`ModelError::DbErr`].
async fn lock_live(txn: &DatabaseTransaction, id: i64) -> ModelResult<()> {
    Model::find_live()
        .select_only()
        .column(Column::Id)
        .filter(Column::Id.eq(id))
        .lock(LockType::NoKeyUpdate)
        .into_tuple::<i64>()
        .one(txn)
        .await?
        .map(|_| ())
        .ok_or(ModelError::EntityNotFound)
}

/// Refuses a step of the trash while a canteen day within `scope` uses the
/// dish, naming the latest [`MAX_NAMED_DEPENDENTS`] days by their dates and
/// giving the number of all.
///
/// - `txn`: the step's transaction, which has locked the dish's row. This
///   statement comes after the lock, so it sees the day of a save that the
///   lock waited for, under the `READ COMMITTED` of [`begin_trash_step`].
/// - `scope`: the days that stand in the step's way: the live ones for a
///   delete, every one for a purge.
/// - `dish_id`: the dish's id.
///
/// The days come by date, the latest first, then by id descending, so that
/// a day in the trash and a live one of the same date keep a fixed order.
///
/// # Errors
///
/// [`ModelError::Any`] with [`DaysInTheWay`]; [`ModelError::Any`] with the
/// `budapest::BudapestTimeError` of a stored date that is no Budapest
/// midnight, which the table's CHECK refuses (ADR 0010 point 2); and
/// [`ModelError::DbErr`].
async fn refuse_with_days(
    txn: &DatabaseTransaction,
    scope: DayScope,
    dish_id: i64,
) -> ModelResult<()> {
    let days = match scope {
        DayScope::Live => canteen_days::Model::find_live(),
        DayScope::Any => canteen_days::Entity::find(),
    };
    // A dish is on a day at most once (the links' primary key), so the join
    // gives one row per day.
    let rows: Vec<(DateTimeWithTimeZone, i64)> = days
        .inner_join(canteen_day_dishes::Entity)
        .filter(canteen_day_dishes::Column::DishId.eq(dish_id))
        .select_only()
        .column(canteen_days::Column::Date)
        // PostgreSQL counts the window before it applies the LIMIT, so each
        // row carries the number of all the days.
        .expr_as(Expr::cust("COUNT(*) OVER ()"), "total")
        .order_by_desc(canteen_days::Column::Date)
        .order_by_desc(canteen_days::Column::Id)
        .limit(MAX_NAMED_DEPENDENTS)
        .into_tuple()
        .all(txn)
        .await?;
    let Some(&(_, total)) = rows.first() else {
        return Ok(());
    };
    let names = rows
        .into_iter()
        .map(|(date, _)| {
            budapest::midnight_to_date(date.to_utc())
                .map(day_label)
                .map_err(ModelError::wrap)
        })
        .collect::<ModelResult<Vec<_>>>()?;
    Err(ModelError::wrap(DaysInTheWay {
        days: Dependents { total, names },
    }))
}
