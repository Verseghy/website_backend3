//! The home page's notices, „értesítések” (parity NEW-01; ADR 0019 §5), on
//! top of the generated `notices` entity: the live-row finders that every
//! read of notices goes through (ADR 0011 §3), the create and the edit, which
//! write a notice under the safety net (ADR 0011 §7), and the three steps of
//! the trash (ADR 0011 §6).
//!
//! A notice in the trash has `deleted_at` set. [`Model::find_live`] is the
//! one place that leaves such rows out, and every other finder here starts
//! from it, so no read of live notices can forget the filter. The word
//! `live` in their names is what lets the public API call them
//! (`tests/architecture.rs`; recipe 2 step 4 of the project skill). The admin
//! list reads live rows too, unless its trash filter asks for the trash
//! ([`Model::list_trashed_page`], ADR 0011 §8). [`Model::find_trashed`] is
//! the opposite select, for the restore and the purge.
//!
//! **Visible on the home page** is a live notice until the end that it has.
//! [`Model::live_public_notices`], the read of the public `GET /notices`, is
//! the one place that states that rule (public-api.md §3, §7.14); the order of
//! the answer, and what it does with a wrong row, are
//! `crate::domain::public_notices`'s.
//!
//! The end of a notice's visibility is stored as an instant (ADR 0010), and
//! this module reads and writes it only as one: the admin sends it as a
//! Europe/Budapest wall time, as an event's times, which
//! `crate::domain::notices::NoticeInput::check` has converted (ADR 0097 §3,
//! which amends ADR 0010's "Wire formats" for it; research: DECISIONS R62
//! (D279)).
//!
//! **The writes** ([`Model::create`], [`ActiveModel::edit`]) take the
//! transaction, the actor and a checked
//! [`crate::domain::notices::NoticeInput`], the only value they write, so a
//! save can set the message, the link, the priority and the end of the
//! visibility and nothing else (parity SHR-10). Each writes the row, then the
//! notice's next revision ([`NoticeRevision`], built from the stored row) and
//! the `create` or `update` entry (`revert` for an edit that was loaded from
//! an earlier revision), labelled with the message, that names it and, for
//! an edit, its changed fields, through `revisions::record_save`, in the
//! caller's transaction (ADR 0011 §4, §5, §7): a failure of any part fails
//! the save, and the caller's rollback leaves nothing behind. Every update
//! states the version that it is based on ([`Versioned`], ADR 0064).
//!
//! **The audit columns** (ADR 0011 §2): `created_by` and `updated_by` are
//! the actor's user id, NULL for the system; the instants are PostgreSQL's
//! (research: DECISIONS R15, D90): an insert leaves `created_at` and
//! `updated_at` to their `CURRENT_TIMESTAMP` defaults, and an edit sets
//! `updated_at` to `Expr::current_timestamp()`. The hook below therefore
//! stamps nothing.
//!
//! **The trash** ([`ActiveModel::move_to_trash`], [`ActiveModel::restore`],
//! [`ActiveModel::purge`]) is the shared convention of `super::trash`, with
//! nothing of the notices' own (ADR 0011 §3, §6): a notice is content, so its
//! `delete`, `restore` and `purge` entries carry its message; no other row
//! refers to a notice, so nothing refuses its delete or its purge; no unique
//! index covers its columns, so nothing refuses its restore; and it owns no
//! file, so its purge deletes the row and its revisions and nothing else. The
//! edit matches a live row only, so a notice that a delete moves to the trash
//! while a form is open is a missing one for that form's save.
//!
//! Notices have no seed: the cut-over seeds none (ADR 0019 §5, public-api.md
//! §10), and the E2E tests write the notices they need through the admin.
//!
//! The entity derives no serde (`[package.metadata.db.entity]` in
//! `Cargo.toml`): a notice goes out only through
//! `crate::dtos::admin::notices::NoticeResponse` and, publicly, through
//! `crate::dtos::v1::notices::Notice`.

use chrono::{DateTime, Utc};
use loco_rs::prelude::*;
use sea_orm::{Condition, DatabaseConnection, DatabaseTransaction, IntoSimpleExpr, Select};

pub use super::_entities::notices::{ActiveModel, Column, Entity, Model};
use super::{
    list_page::{self, Page},
    revisions::{self, Save},
    stale_save::Versioned,
    trash::{self, Deletion, Trashable},
};
use crate::domain::{
    activity::Actor,
    list_query::ListQuery,
    notices::{NoticeInput, NoticeRevision},
    public_notices::StoredNotice,
    revision::Reason,
};

/// The `notices` entity, under the name Loco's generated models use.
pub type Notices = Entity;

/// Notices join the shared trash convention (`super::trash`, recipe 13):
/// the steps of [`ActiveModel`], the list of the trash, the global trash
/// (`controllers::admin::trash::REGISTRY`) and the history
/// (`controllers::admin::history`, recipe 14) read them through this.
impl Trashable for Entity {
    type Snapshot = NoticeRevision;

    /// The notice's message: a notice is content, not a person (ADR 0011
    /// §5).
    ///
    /// - `record`: the stored notice.
    fn entry_label(record: &Model) -> Option<String> {
        Some(record.message.clone())
    }

    fn label_expr() -> Option<Expr> {
        Some(Column::Message.into_simple_expr())
    }
}

/// Every update of a notice states the version that it is based on (ADR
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

impl From<Model> for StoredNotice {
    /// The row as the rules of the public notices read it, without its audit
    /// columns. The conversion is here, because `crate::domain` knows nothing
    /// of the database (ADR 0008).
    ///
    /// - `row`: the stored notice.
    fn from(row: Model) -> Self {
        Self {
            id: row.id,
            message: row.message,
            link: row.link,
            priority: row.priority,
            visible_until: row.visible_until.map(|instant| instant.to_utc()),
        }
    }
}

/// Why [`ActiveModel::edit`] refused a notice before it wrote anything. A
/// programming error of the caller, never of the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EditNoticeError {
    /// The active model has no `id`, so no row can be addressed.
    #[error(
        "edit needs the notice's id: build the active model from a stored row \
         (`into_active_model`)"
    )]
    NoId,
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
    /// The select of every live notice, those not in the trash: the
    /// live-row helper of ADR 0011 §3, which every other finder of notices
    /// starts from.
    #[must_use]
    pub fn find_live() -> Select<Entity> {
        Entity::find().filter(Column::DeletedAt.is_null())
    }

    /// The live notice with `id`.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the notice's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no notice has the id or it is in
    /// the trash, so a trashed notice reads like a missing one; a database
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

    /// The notices that the public site shows at `now`, in no particular
    /// order: `crate::domain::public_notices::public_notices` orders them
    /// (public-api.md §3, §7.14).
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `now`: the instant of the request, from the app clock (ADR 0010
    ///   point 7).
    ///
    /// A live notice is shown while it has no end of the visibility or one
    /// later than `now`: at the instant of its end it is gone. PostgreSQL
    /// keeps microseconds, so the comparison takes `now` down to the last
    /// whole one. That moves no notice: an end is a whole microsecond too, so
    /// it is later than `now` exactly when it is later than that.
    ///
    /// One query, however many notices there are. No index serves it: a
    /// school's notices, the expired ones included, fit in a few pages, which
    /// PostgreSQL reads faster than an index.
    ///
    /// # Errors
    ///
    /// A database error, also for a visible notice whose end chrono cannot
    /// hold (PostgreSQL's `infinity`, or a year beyond chrono's range).
    pub async fn live_public_notices<C>(
        db: &C,
        now: DateTime<Utc>,
    ) -> ModelResult<Vec<StoredNotice>>
    where
        C: ConnectionTrait,
    {
        let rows = Self::find_live()
            .filter(
                Condition::any()
                    .add(Column::VisibleUntil.is_null())
                    .add(Column::VisibleUntil.gt(now.fixed_offset())),
            )
            .all(db)
            .await?;
        Ok(rows.into_iter().map(StoredNotice::from).collect())
    }

    /// The select of every notice in the trash.
    #[must_use]
    pub fn find_trashed() -> Select<Entity> {
        Entity::find().filter(Column::DeletedAt.is_not_null())
    }

    /// The notice with `id` in the trash.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the notice's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no notice has the id or it is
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

    /// One page of the live notices and their total, as a checked list
    /// request asks (the shared admin list contract,
    /// `crate::domain::list_query`; the request was checked against
    /// `crate::domain::notices::LIST`).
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

    /// One page of the notices in the trash and their total, each with when
    /// and by whom it was deleted, as a checked list request with the trash
    /// filter asks ([`trash::trashed_page`]): the live list's sorts and
    /// search, the newest first by default.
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

    /// Creates a notice as `actor`: the row, then its revision 1 and its
    /// `create` entry, in `txn` (ADR 0011 §7), and returns the stored row.
    ///
    /// - `txn`: the save's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who creates it: the signed-in account
    ///   ([`Actor::User`]), whose id becomes `created_by` and `updated_by`,
    ///   or [`Actor::System`], which leaves both NULL (ADR 0011 §2).
    /// - `input`: the checked fields.
    /// - `request_id`: Loco's request id, written on the revision and the
    ///   entry; `None` outside a request.
    ///
    /// `id`, `created_at` and `updated_at` come from the database: the
    /// identity and the `CURRENT_TIMESTAMP` defaults, the start of `txn`. The
    /// entry is labelled with the message, so the log stays readable after a
    /// purge (ADR 0011 §5).
    ///
    /// # Errors
    ///
    /// - every error of `revisions::record_save`, among them a refused
    ///   activity entry;
    /// - [`ModelError::DbErr`] when another statement fails, the priority's
    ///   CHECK included, which [`NoticeInput::check`] keeps from happening.
    pub async fn create(
        txn: &DatabaseTransaction,
        actor: Actor,
        input: &NoticeInput,
        request_id: Option<String>,
    ) -> ModelResult<Self> {
        let notice = ActiveModel {
            created_by: ActiveValue::Set(actor.user_id()),
            // `id`, the instants of the audit and the trash columns stay
            // unset: the INSERT leaves them out, and the database fills them
            // in.
            ..fields_of(input, actor)
        }
        .insert(txn)
        .await?;
        record_save(txn, actor, &notice, Reason::Create, None, request_id).await?;
        Ok(notice)
    }

    /// The notice's revision snapshot: its editable fields as stored
    /// (ADR 0011 §4), the end of the visibility as the stored instant in
    /// UTC.
    #[must_use]
    pub fn revision_snapshot(&self) -> NoticeRevision {
        NoticeRevision {
            message: self.message.clone(),
            link: self.link.clone(),
            priority: self.priority.clone(),
            visible_until: self.visible_until.map(|instant| instant.to_utc()),
        }
    }
}

impl ActiveModel {
    /// Saves `input` over this live notice as `actor`: the row, then its
    /// next revision and the `update` entry (`revert` for a save that was
    /// loaded from an earlier revision) with the names of the fields that
    /// changed since the latest revision, in `txn` (ADR 0011 §7), and returns
    /// the stored row.
    ///
    /// - `self`: the notice, from a stored row (`into_active_model`). Only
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
    /// One `UPDATE ... WHERE id = $id AND deleted_at IS NULL RETURNING *`
    /// writes the row, with `updated_at` set to `CURRENT_TIMESTAMP`, the
    /// start of `txn`. A notice that was moved to the trash after the caller
    /// read it matches nothing. A save that changes nothing still writes a
    /// revision and an entry that lists no field: ADR 0011 §4 writes one
    /// revision per update. The changed fields compare the stored instant, so
    /// a save that sends the wall time of the stored end again lists no
    /// change of `visible_until`.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditNoticeError::NoId`] when `self` has
    ///   no `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no live notice has the id;
    /// - every error of `revisions::record_save`, among them a `revert_of`
    ///   that names no revision of the notice
    ///   (`revisions::unknown_revert_of`) and a refused activity entry;
    /// - [`ModelError::DbErr`] when another statement fails.
    pub async fn edit(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        input: &NoticeInput,
        revert_of: Option<i32>,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = match self.id {
            ActiveValue::Set(id) | ActiveValue::Unchanged(id) => id,
            ActiveValue::NotSet => return Err(ModelError::wrap(EditNoticeError::NoId)),
        };
        // The id addresses the row and is never part of the `SET` list.
        let notice = Entity::update_many()
            .set(fields_of(input, actor))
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
            &notice,
            Reason::of_edit(revert_of),
            revert_of,
            request_id,
        )
        .await?;
        Ok(notice)
    }

    /// Moves this live notice to the trash as `actor`, with a `delete` entry
    /// that carries its message ([`trash::move_to_trash`]), and returns the
    /// stored row. Every live finder leaves it out from then on, so the home
    /// page will not show it (ADR 0011 §3).
    ///
    /// - `self`: the notice, from a stored row; only its `id` is read.
    /// - `txn`: the delete's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who deletes it; its user id becomes `deleted_by`.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no live notice has the id, and
    /// every other error of [`trash::move_to_trash`].
    pub async fn move_to_trash(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        trash::move_to_trash::<Entity>(txn, actor, self, request_id).await
    }

    /// Brings this trashed notice back as `actor`, with a `restore` entry
    /// ([`trash::restore`]), and returns the stored row. Nothing refuses it:
    /// no unique index covers a notice's columns, and a notice depends on no
    /// content record (its audit columns name accounts, which the restore
    /// refusals of ADR 0011 §3 do not count). A notice whose end of
    /// visibility has passed comes back with it and stays off the home page.
    ///
    /// - `self`: the notice, from a stored row; only its `id` is read.
    /// - `txn`: the restore's transaction; the caller commits it, or rolls
    ///   it back on any error.
    /// - `actor`: who restores it; its user id becomes `updated_by`.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no trashed notice has the id, and
    /// every other error of [`trash::restore`].
    pub async fn restore(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        trash::restore::<Entity>(txn, actor, self, request_id).await
    }

    /// Deletes this trashed notice for good as `actor`, with its revisions
    /// and a `purge` entry that keeps its message ([`trash::purge`]), and
    /// returns the row as it was. A notice owns no file and no other row
    /// refers to it, so the row and its revisions are all that go (ADR 0011
    /// §6).
    ///
    /// - `self`: the notice, from a stored row; only its `id` is read.
    /// - `txn`: the **outermost** transaction of the purge, which becomes a
    ///   permanent-delete transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who purges it.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no trashed notice has the id, and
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

/// The columns that a save writes: the checked fields and `updated_by`, and
/// nothing else (parity SHR-10). The create adds `created_by`.
///
/// - `input`: the checked fields.
/// - `actor`: who saves; its user id, NULL for the system.
fn fields_of(input: &NoticeInput, actor: Actor) -> ActiveModel {
    ActiveModel {
        message: ActiveValue::Set(input.message().to_owned()),
        link: ActiveValue::Set(input.link().map(str::to_owned)),
        priority: ActiveValue::Set(input.priority().as_str().to_owned()),
        visible_until: ActiveValue::Set(input.visible_until().map(Into::into)),
        updated_by: ActiveValue::Set(actor.user_id()),
        ..Default::default()
    }
}

/// Writes the revision of a save of `notice` and its activity entry,
/// labelled with the message (ADR 0011 §4, §5): the second half of
/// [`Model::create`] and [`ActiveModel::edit`].
///
/// - `txn`: the save's transaction, which wrote `notice`.
/// - `actor`: who saved it.
/// - `notice`: the stored row after the write; the snapshot is built from
///   it, so the revision is the record as the database holds it.
/// - `reason`: [`Reason::Create`], or an edit's [`Reason::of_edit`].
/// - `revert_of`: the revision that a revert was loaded from.
/// - `request_id`: Loco's request id, if any.
async fn record_save(
    txn: &DatabaseTransaction,
    actor: Actor,
    notice: &Model,
    reason: Reason,
    revert_of: Option<i32>,
    request_id: Option<String>,
) -> ModelResult<()> {
    let snapshot = notice.revision_snapshot();
    revisions::record_save(
        txn,
        actor,
        Save {
            revert_of,
            label: Some(notice.message.clone()),
            request_id,
            ..Save::new(notice.id, reason, &snapshot)
        },
    )
    .await?;
    Ok(())
}
