//! The issues of the student paper Diáktoll, „Diáktoll-számok” (parity
//! NEW-04; ADR 0019 §5), on top of the generated `diaktoll_issues` entity:
//! the live-row finders that every read of issues goes through (ADR 0011
//! §3), the create and the edit of an issue, which write it under the safety
//! net (ADR 0011 §7), and its trash (ADR 0011 §6).
//!
//! An issue in the trash has `deleted_at` set. [`Model::find_live`] is the
//! one place that leaves such rows out, and every live finder starts from
//! it; [`Model::find_trashed`] is its twin for the trash.
//!
//! **Listed on the public site** is a live issue whose `published` flag is
//! set. [`Model::live_public_issues`], the read of the public `GET /diaktoll`,
//! is the one place that states that rule, the order and the cap
//! (public-api.md §3, §7.17); what the answer does with a wrong row is
//! `crate::domain::public_diaktoll`'s.
//!
//! **The writes** ([`Model::create`], [`ActiveModel::edit`]) take the
//! transaction, the actor and a checked
//! [`crate::domain::diaktoll::DiaktollInput`], the only value they write, so
//! a save sets the title, the date, the PDF, the cover and the published
//! flag and nothing else (parity SHR-10). Each writes the row, then the
//! issue's next revision ([`DiaktollRevision`], built from the stored row)
//! and the `create` or `update` entry (`revert` for an edit that was loaded
//! from an earlier revision) that names it, through `revisions::record_save`,
//! in the caller's transaction (ADR 0011 §4, §5, §7). The entries carry the
//! title: an issue is content (ADR 0011 §5). Titles are not unique, so a
//! save looks no other issue up. Whether the PDF's file holds a PDF is
//! [`check_pdf_file`]'s to read, which the caller runs before a create's
//! transaction and inside an edit's, on the locked row: the writes never
//! read the volume, which is no part of the transaction.
//!
//! **The date** is stored as the Budapest midnight of the issue's calendar
//! day (ADR 0010 point 2), which the table's CHECK holds, and read back as
//! the day with [`Model::day`]; a stored instant that is no midnight is a
//! [`ModelError`], never a guess.
//!
//! **The trash** ([`ActiveModel::move_to_trash`], [`ActiveModel::restore`],
//! [`ActiveModel::purge`]) is the shared one of `super::trash`: nothing
//! depends on an issue, so a delete and a restore refuse nothing, and a
//! purge deletes the row and its revisions only. The PDF and the cover are
//! media-library files, which no purge removes (ADR 0011 §6).
//!
//! **The audit columns** (ADR 0011 §2): `created_by` and `updated_by` are the
//! actor's user id, NULL for the system; the instants are PostgreSQL's: an
//! insert leaves `created_at` and `updated_at` to their `CURRENT_TIMESTAMP`
//! defaults, and an edit sets `updated_at` to `Expr::current_timestamp()`, so
//! the row, its revision and its entry carry one instant, the start of the
//! transaction.

use chrono::NaiveDate;
use loco_rs::prelude::*;
use sea_orm::{
    DatabaseConnection, DatabaseTransaction, IntoSimpleExpr, QueryOrder, QuerySelect, Select,
};

pub use super::_entities::diaktoll_issues::{ActiveModel, Column, Entity, Model, Relation};
use super::{
    list_page::{self, Page},
    media_library,
    revisions::{self, Save},
    stale_save::Versioned,
    trash::{self, Deletion, Trashable},
};
use crate::{
    domain::{
        activity::Actor,
        budapest,
        diaktoll::{self, DiaktollInput, DiaktollRevision},
        library_refs::PDF_HEAD_BYTES,
        list_query::ListQuery,
        public_diaktoll::{MAX_ISSUES, StoredIssue},
        revision::Reason,
    },
    settings::MediaSettings,
};

/// The `diaktoll_issues` entity, under the name Loco's generated models use.
pub type DiaktollIssues = Entity;

/// The trash, the global trash and the history of an issue read like any
/// other's (`controllers::admin::trash`, `controllers::admin::history`,
/// recipes 13 and 14 of the project skill).
impl Trashable for Entity {
    type Snapshot = DiaktollRevision;

    /// The issue's title: an issue is content, not a person (ADR 0011 §5).
    ///
    /// - `record`: the stored issue.
    fn entry_label(record: &Model) -> Option<String> {
        Some(record.title.clone())
    }

    fn label_expr() -> Option<Expr> {
        Some(Column::Title.into_simple_expr())
    }
}

/// Every update of an issue states the version that it is based on (ADR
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

impl From<Model> for StoredIssue {
    /// The row as the rules of the public issues read it, without its flag,
    /// which the read has applied, and its audit columns. The conversion is
    /// here, because `crate::domain` knows nothing of the database (ADR
    /// 0008).
    ///
    /// - `row`: the stored issue.
    fn from(row: Model) -> Self {
        Self {
            id: row.id,
            title: row.title,
            date: row.date.to_utc(),
            pdf: row.pdf,
            cover_image: row.cover_image,
        }
    }
}

/// Why [`ActiveModel::edit`] refused an issue before it wrote anything. A
/// programming error of the caller, never of the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EditIssueError {
    /// The active model has no `id`, so no row can be addressed.
    #[error(
        "edit needs the Diáktoll issue's id: build the active model from a stored row \
         (`into_active_model`)"
    )]
    NoId,
}

/// Writes the revision and the entry of a stored issue save
/// (`revisions::record_save_or_seed`), labelled with the title (ADR 0011 §5).
///
/// - `txn`: the save's transaction.
/// - `actor`: who saves it.
/// - `issue`: the issue as stored by the save.
/// - `reason`: why it was saved.
/// - `revert_of`: the revision that an edit was loaded from, if any.
/// - `request_id`: Loco's request id; `None` outside a request.
///
/// # Errors
///
/// The error of [`Model::day`] for a stored date that is no Budapest
/// midnight, and every error of `revisions::record_save_or_seed`.
async fn record_save(
    txn: &DatabaseTransaction,
    actor: Actor,
    issue: &Model,
    reason: Reason,
    revert_of: Option<i32>,
    request_id: Option<String>,
) -> ModelResult<()> {
    let snapshot = issue.revision_snapshot()?;
    revisions::record_save_or_seed(
        txn,
        actor,
        Save {
            revert_of,
            label: Some(issue.title.clone()),
            request_id,
            ..Save::new(issue.id, reason, &snapshot)
        },
    )
    .await
}

/// The columns that a create and an edit both write from the checked
/// fields; the others stay unset.
///
/// - `actor`: who saves the issue; its user id becomes `updated_by`.
/// - `input`: the checked fields.
fn saved_columns(actor: Actor, input: &DiaktollInput) -> ActiveModel {
    ActiveModel {
        title: ActiveValue::Set(input.title().to_owned()),
        date: ActiveValue::Set(input.date().fixed_offset()),
        pdf: ActiveValue::Set(input.pdf().as_str().to_owned()),
        cover_image: ActiveValue::Set(input.cover_image().map(str::to_owned)),
        published: ActiveValue::Set(input.published()),
        updated_by: ActiveValue::Set(actor.user_id()),
        ..Default::default()
    }
}

/// Reads the first bytes of the PDF that `input` names from the media
/// library and judges them (`crate::domain::diaktoll::check_pdf_file`): the
/// check that a create makes, and an edit that picks another PDF (the
/// domain module says why only then).
///
/// - `media`: the media settings; `root` is used.
/// - `input`: the checked fields, whose PDF path is read.
///
/// The volume is no part of a database transaction, so the caller may run
/// this before its transaction or inside it, on the locked row.
///
/// # Errors
///
/// [`ModelError::Any`] with the PDF field's [`crate::domain::input::FieldError`]
/// (`field_missing_library_file` or `field_not_pdf`), which
/// `models::revisions::refused_field` reads as the request's refusal, and
/// [`ModelError::Any`] with the [`media_library::LibraryError`] when the
/// volume cannot be read: the media root is missing, `uploads` is a file or a
/// link, or the file system fails.
pub async fn check_pdf_file(media: &MediaSettings, input: &DiaktollInput) -> ModelResult<()> {
    let head = media_library::file_head(media, input.pdf(), PDF_HEAD_BYTES)
        .await
        .map_err(ModelError::wrap)?;
    diaktoll::check_pdf_file(head.as_deref()).map_err(ModelError::wrap)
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
    /// The select of every live issue: the live-row helper of ADR 0011 §3,
    /// which every other live finder of issues starts from.
    #[must_use]
    pub fn find_live() -> Select<Entity> {
        Entity::find().filter(Column::DeletedAt.is_null())
    }

    /// The select of every issue in the trash, which every trash finder
    /// starts from.
    #[must_use]
    pub fn find_trashed() -> Select<Entity> {
        Entity::find().filter(Column::DeletedAt.is_not_null())
    }

    /// One page of the live issues and their total, as a checked list
    /// request asks (the shared admin list contract,
    /// `crate::domain::list_query`; the request was checked against
    /// `crate::domain::diaktoll::LIST`).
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

    /// One page of the issues in the trash and their total, each with when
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

    /// The live issue with `id`.
    ///
    /// - `db`: the connection or transaction to read with; a save reads its
    ///   record in its own transaction.
    /// - `id`: the issue's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no issue has the id or it is in
    /// the trash, so a trashed issue reads like a missing one; a database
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

    /// The issues that the public site lists (`GET /api/v1/diaktoll`,
    /// public-api.md §3, §7.17): the live ones whose `published` flag is set,
    /// by date, the latest first, and two of one date by id, the higher
    /// first; at most the [`MAX_ISSUES`] newest.
    ///
    /// - `db`: the connection or transaction to read with; one query, whose
    ///   rows PostgreSQL sorts and caps.
    ///
    /// # Errors
    ///
    /// A database error, also for a listed issue whose date chrono cannot
    /// hold (PostgreSQL's `infinity`, which the table's CHECK lets by).
    pub async fn live_public_issues<C>(db: &C) -> ModelResult<Vec<StoredIssue>>
    where
        C: ConnectionTrait,
    {
        let rows = Self::find_live()
            .filter(Column::Published.eq(true))
            .order_by_desc(Column::Date)
            .order_by_desc(Column::Id)
            .limit(MAX_ISSUES)
            .all(db)
            .await?;
        Ok(rows.into_iter().map(StoredIssue::from).collect())
    }

    /// The issue with `id` in the trash.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the issue's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no issue has the id or it is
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

    /// Creates an issue as `actor`: the row, then its revision 1 and its
    /// `create` entry, in `txn` (ADR 0011 §7), and returns the stored row.
    ///
    /// - `txn`: the save's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who creates it: the signed-in account ([`Actor::User`]),
    ///   whose id becomes `created_by` and `updated_by`, or [`Actor::System`],
    ///   which leaves both NULL (ADR 0011 §2). So does [`Actor::Import`], the
    ///   release-1 seed, whose issue gets an `import` revision and no entry of
    ///   its own (ADR 0142).
    /// - `input`: the checked fields; the caller has checked the PDF's file.
    /// - `request_id`: Loco's request id, written on the revision and the
    ///   entry; `None` outside a request.
    ///
    /// `id`, `created_at` and `updated_at` come from the database: the
    /// identity and the `CURRENT_TIMESTAMP` defaults, the start of `txn`.
    ///
    /// # Errors
    ///
    /// Every error of `revisions::record_save`, among them a refused
    /// activity entry, and [`ModelError::DbErr`] when the insert fails.
    pub async fn create(
        txn: &DatabaseTransaction,
        actor: Actor,
        input: &DiaktollInput,
        request_id: Option<String>,
    ) -> ModelResult<Self> {
        let issue = ActiveModel {
            created_by: ActiveValue::Set(actor.user_id()),
            ..saved_columns(actor, input)
        }
        .insert(txn)
        .await?;
        record_save(txn, actor, &issue, Reason::Create, None, request_id).await?;
        Ok(issue)
    }

    /// The issue's calendar day, read from its stored Budapest midnight.
    ///
    /// # Errors
    ///
    /// [`ModelError::Any`] when the stored instant is no Budapest midnight,
    /// which the table's CHECK refuses.
    pub fn day(&self) -> ModelResult<NaiveDate> {
        budapest::midnight_to_date(self.date.to_utc()).map_err(ModelError::wrap)
    }

    /// The issue's revision snapshot: its fields as stored (ADR 0011 §4).
    ///
    /// # Errors
    ///
    /// The error of [`Model::day`].
    pub fn revision_snapshot(&self) -> ModelResult<DiaktollRevision> {
        Ok(DiaktollRevision {
            title: self.title.clone(),
            date: self.day()?,
            pdf: self.pdf.clone(),
            cover_image: self.cover_image.clone(),
            published: self.published,
        })
    }
}

impl ActiveModel {
    /// Saves `input` over this live issue as `actor`: the row, then its next
    /// revision and the `update` entry (`revert` for a save that was loaded
    /// from an earlier revision) with the names of the fields that changed
    /// since the latest revision, in `txn` (ADR 0011 §7), and returns the
    /// stored row.
    ///
    /// - `self`: the issue, from a stored row (`into_active_model`). Only its
    ///   `id` is read: the columns the edit writes come from `input`, so a
    ///   column set on `self` is never written (parity SHR-10).
    /// - `txn`: the save's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who saves it; its user id becomes `updated_by`, NULL for
    ///   [`Actor::System`]. `created_at` and `created_by` stay as they are.
    /// - `input`: the checked fields; the caller has checked a newly picked
    ///   PDF's file.
    /// - `revert_of`: the number of the revision that the editor loaded into
    ///   the form before this save, if any (ADR 0011 §4, "Revert"), as the
    ///   request gave it.
    /// - `request_id`: Loco's request id, written on the revision and the
    ///   entry; `None` outside a request.
    ///
    /// An issue that was moved to the trash after the caller read it matches
    /// nothing. A save that changes nothing still writes a revision and an
    /// entry that lists no field: ADR 0011 §4 writes one revision per update.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditIssueError::NoId`] when `self` has no
    ///   `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no live issue has the id;
    /// - every error of `revisions::record_save`, among them a `revert_of`
    ///   that names no revision of the issue (`revisions::unknown_revert_of`)
    ///   and a refused activity entry;
    /// - [`ModelError::DbErr`] when the update fails.
    pub async fn edit(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        input: &DiaktollInput,
        revert_of: Option<i32>,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = match self.id {
            ActiveValue::Set(id) | ActiveValue::Unchanged(id) => id,
            ActiveValue::NotSet => return Err(ModelError::wrap(EditIssueError::NoId)),
        };
        // The id addresses the row and is never part of the `SET` list.
        let issue = Entity::update_many()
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
            &issue,
            Reason::of_edit(revert_of),
            revert_of,
            request_id,
        )
        .await?;
        Ok(issue)
    }

    /// Moves this live issue to the trash as `actor`, with a `delete` entry
    /// ([`trash::move_to_trash`]), and returns the stored row. The public
    /// site no longer lists it (public-api.md §7.17: live rows only).
    ///
    /// - `self`: the issue, from a stored row; only its `id` is read.
    /// - `txn`: the delete's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who deletes it; its user id becomes `deleted_by`.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no live issue has the id, and
    /// every other error of [`trash::move_to_trash`].
    pub async fn move_to_trash(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        trash::move_to_trash::<Entity>(txn, actor, self, request_id).await
    }

    /// Brings this trashed issue back as `actor`, with a `restore` entry
    /// ([`trash::restore`]), and returns the stored row. Nothing that an
    /// issue refers to can be in the trash, so no restore is refused.
    ///
    /// - `self`: the issue, from a stored row; only its `id` is read.
    /// - `txn`: the restore's transaction; the caller commits it, or rolls
    ///   it back on any error.
    /// - `actor`: who restores it; its user id becomes `updated_by`.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no trashed issue has the id, and
    /// every other error of [`trash::restore`].
    pub async fn restore(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        trash::restore::<Entity>(txn, actor, self, request_id).await
    }

    /// Deletes this trashed issue for good as `actor`, with its revisions
    /// and a `purge` entry that keeps its title ([`trash::purge`]), and
    /// returns the row as it was. Its PDF and its cover stay in the media
    /// library: they are no owned files (ADR 0011 §6).
    ///
    /// - `self`: the issue, from a stored row; only its `id` is read.
    /// - `txn`: the **outermost** transaction of the purge, which becomes a
    ///   permanent-delete transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who purges it.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no trashed issue has the id, and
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
