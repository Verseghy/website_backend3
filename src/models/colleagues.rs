//! Colleagues, „munkatársak”, the school's staff directory (parity COL-01,
//! COL-02, COL-04, COL-06), on top of the generated `colleagues` entity: the
//! live-row finders that every read of colleagues goes through (ADR 0011
//! §3), and the create and the edit of a colleague, which write it under the
//! safety net (ADR 0011 §7).
//!
//! A colleague in the trash has `deleted_at` set. [`Model::find_live`] is the
//! one place that leaves such rows out, and every other finder here starts
//! from it, so no read of live colleagues can forget the filter. The word
//! `live` in their names is what lets the public API call them
//! (`tests/architecture.rs`; recipe 2 step 4 of the project skill).
//!
//! The list's name order leaves a leading `Dr. ` out
//! (`crate::domain::colleagues::LIST`, ADR 0020 §4); `super::list_page`
//! writes it into the SQL, so this module only passes the checked query on.
//!
//! **The writes** ([`Model::create`], [`ActiveModel::edit`]) take the
//! transaction, the actor and a checked
//! [`crate::domain::colleagues::ColleagueInput`], the only values they write
//! (parity SHR-10), as the authors' do (`super::authors`). Each writes the
//! row, then the colleague's next revision ([`ColleagueRevision`], built
//! from the stored row) and its activity entry through
//! `revisions::record_save`. A colleague is a person, so the entry has no
//! label and keeps only the id (ADR 0011 §5). Two colleagues may share a
//! name (ADR 0009 sets no rule), so no index refuses a save. No write here
//! changes the image: the upload comes with its own slice, and the
//! revisions hold the image as stored.
//!
//! **The history** reads a colleague through [`Trashable`], which names its
//! snapshot type, before the colleagues have a trash (recipe 14 of the
//! project skill), as the menu items do.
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
//! `crate::dtos::admin::colleagues::ColleagueResponse`.

use loco_rs::prelude::*;
use sea_orm::{
    DatabaseConnection, DatabaseTransaction, PaginatorTrait, Select, TransactionSession,
    sea_query::Expr,
};

pub use super::_entities::colleagues::{ActiveModel, Column, Entity, Model};
use super::{
    list_page::{self, Page},
    revisions::{self, Save},
    stale_save::Versioned,
    trash::Trashable,
};
use crate::domain::{
    activity::Actor,
    colleagues::{ColleagueCategory, ColleagueInput, ColleagueRevision},
    list_query::ListQuery,
    revision::Reason,
    seed::SeedColleague,
};

/// The `colleagues` entity, under the name Loco's generated models use.
pub type Colleagues = Entity;

/// The history of a colleague reads like any other's
/// (`controllers::admin::history`, recipe 14 of the project skill): the
/// handlers find the record and its revisions through this trait. Colleagues
/// have no trash route yet, and none is in the global trash
/// (`controllers::admin::trash::REGISTRY`): the trash comes with its own
/// slice.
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

/// Why [`ActiveModel::edit`] refused a colleague before it read or wrote
/// anything. A programming error of the caller, never of the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EditColleagueError {
    /// The active model has no `id`, so no row can be addressed.
    #[error(
        "edit needs the colleague's id: build the active model from a stored row \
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
/// fields; the others stay unset, the image among them.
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
    /// Saves `input` over this live colleague as `actor`: the row, then its
    /// next revision and the `update` entry (`revert` for a save that was
    /// loaded from an earlier revision) with the names of the fields that
    /// changed since the latest revision, in `txn` (ADR 0011 §7), and returns
    /// the stored row.
    ///
    /// - `self`: the colleague, from a stored row (`into_active_model`). Only
    ///   its `id` is read: the columns the edit writes come from `input`, so a
    ///   column set on `self` is never written (parity SHR-10).
    /// - `txn`: the save's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who saves it; its user id becomes `updated_by`, NULL for
    ///   [`Actor::System`]. `created_at` and `created_by` stay as they are,
    ///   and so does the image.
    /// - `input`: the checked fields.
    /// - `revert_of`: the number of the revision that the editor loaded into
    ///   the form before this save, if any (ADR 0011 §4, "Revert"), as the
    ///   request gave it.
    /// - `request_id`: Loco's request id, written on the revision and the
    ///   entry; `None` outside a request.
    ///
    /// A colleague that was moved to the trash after the caller read it
    /// matches nothing. A save that changes nothing still writes a revision
    /// and an entry that lists no field: ADR 0011 §4 writes one revision per
    /// update.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditColleagueError::NoId`] when `self`
    ///   has no `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no live colleague has the id;
    /// - every error of `revisions::record_save`, among them a `revert_of`
    ///   that names no revision of the colleague
    ///   (`revisions::unknown_revert_of`) and a refused activity entry;
    /// - [`ModelError::DbErr`] when another statement fails.
    pub async fn edit(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        input: &ColleagueInput,
        revert_of: Option<i32>,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = match self.id {
            ActiveValue::Set(id) | ActiveValue::Unchanged(id) => id,
            ActiveValue::NotSet => return Err(ModelError::wrap(EditColleagueError::NoId)),
        };
        // The id addresses the row and is never part of the `SET` list.
        let colleague = Entity::update_many()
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
            &colleague,
            Reason::of_edit(revert_of),
            revert_of,
            request_id,
        )
        .await?;
        Ok(colleague)
    }
}
