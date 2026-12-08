//! The trash convention (parity NEW-05; ADR 0011 §2, §3, §5, §6): the one
//! way a record moves to the trash, comes back and is deleted for good. A
//! model module without an entity (ADR 0008 rule 5), because every
//! admin-editable entity with a trash shares it; the labels are the first.
//!
//! | Step | The row | Entry |
//! |---|---|---|
//! | [`move_to_trash`], the admin's delete | a live row gets `deleted_at` and `deleted_by`; nothing else changes | `delete` |
//! | [`restore`] | a trashed row loses them and gets `updated_at` and `updated_by` | `restore` |
//! | [`purge`], the permanent delete | a trashed row is deleted, with its revisions | `purge` |
//!
//! An entity implements [`Trashable`] and offers the three steps as methods
//! of its `ActiveModel` (`labels::ActiveModel::move_to_trash`, `restore` and
//! `purge`), which add what only that entity knows: a refusal while other
//! rows depend on the record, the unique index a restore may hit, the join
//! rows and the owned files of a purge (recipe 13 of the project skill).
//!
//! - **The actor and the transaction are arguments** (ADR 0011 §2, §7). The
//!   entry is written in the same transaction as the row, so a failure of
//!   either leaves nothing behind once the caller rolls back.
//! - **No revision.** A delete and a restore change no content (ADR 0011
//!   §4), so they write only their entry.
//! - **The condition is in the statement.** Each step is one `UPDATE` or
//!   `DELETE` that matches the id only in the state the step starts from,
//!   live or trashed. A concurrent step or save of the record makes it wait
//!   for the row, and PostgreSQL then checks the condition against the row
//!   as the other transaction left it (READ COMMITTED). So of a restore and
//!   a purge of one record only the first happens, and a row that is missing
//!   or in the other state is [`ModelError::EntityNotFound`].
//! - **The entry's label is the stored row's**, read back with `RETURNING`,
//!   so it is the name the record had when the step happened.
//! - **The instants come from PostgreSQL's clock** (research: DECISIONS R15,
//!   D90): `CURRENT_TIMESTAMP`, the start of the transaction, which the
//!   entry's `occurred_at` gets too.
//! - **A list of the trash says when and by whom** ([`trashed_page`],
//!   ADR 0011 §8): „Törölve” and „Törölte” come from the row's own
//!   `deleted_at` and `deleted_by`, which the delete set, not from its entry.
//! - **Columns by name**, as `super::list_page` resolves them: the audit
//!   columns of ADR 0011 §2 have the same names in every table. A table that
//!   lacks one is an error (a `500`), which the trash helper of the tests
//!   (`tests/support/trash.rs`) finds first.

use std::{collections::BTreeSet, str::FromStr};

use loco_rs::prelude::*;
use sea_orm::{
    DatabaseConnection, DatabaseTransaction, Value, prelude::DateTimeWithTimeZone, sea_query::Expr,
};

use super::{
    activity_log::{self, EntityRef, Entry},
    history,
    list_page::{self, Page},
    revisions,
};
use crate::domain::{
    activity::{Action, Actor},
    history::ShownActor,
    list_query::ListQuery,
    revision::RevisionSnapshot,
};

/// An entity whose records have a trash (ADR 0011 §1).
///
/// Its table has a `bigint` `id` and the audit columns `updated_at`,
/// `updated_by`, `deleted_at` and `deleted_by` (ADR 0011 §2).
pub trait Trashable: EntityTrait {
    /// The entity's revision snapshot type. Its `ENTITY_TYPE`, the table's
    /// name, names the record in the activity log, and [`purge`] deletes the
    /// record's revisions of this type.
    type Snapshot: RevisionSnapshot;

    /// The display label of the record's entries: its title or name for a
    /// content record, and `None` for people (users, authors, colleagues),
    /// whose entries keep only the id (ADR 0011 §5).
    ///
    /// - `record`: the stored row.
    fn entry_label(record: &Self::Model) -> Option<String>;

    /// [`Trashable::entry_label`] in SQL, over the entity's own columns, for
    /// the global trash, which lists the records of every type without
    /// reading whole rows (`super::global_trash`); `None` for people.
    fn label_expr() -> Option<Expr>;
}

/// Why a trash step was refused before it wrote anything. A programming
/// error of the caller, never of the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TrashError {
    /// The active model has no `id`, so no row can be addressed.
    #[error(
        "a trash step of {entity_type} needs the record's id: build the active model from a \
         stored row (`into_active_model`)"
    )]
    NoId {
        /// The record's table.
        entity_type: &'static str,
    },
}

/// When a record was moved to the trash, and by whom (ADR 0011 §8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deletion {
    /// The record's `deleted_at`.
    pub at: DateTimeWithTimeZone,
    /// The account of `deleted_by`; the system when that is NULL.
    pub by: ShownActor,
}

/// One page of the records of `E` in the trash and their total, each with
/// its [`Deletion`], as a checked list request asks: what a resource's list
/// answers for `trashed=true` ([`ListQuery::in_trash`]).
///
/// - `db`: the pool; the page and the total are read in one snapshot
///   ([`list_page::fetch`]). The names of the accounts come from a second
///   read ([`history::shown_accounts`]): an account is never deleted
///   (ADR 0011 §6), so they are there.
/// - `query`: the checked request.
///
/// The caller has checked that the account may see the trash of `E`
/// (ADR 0011 §8).
///
/// # Errors
///
/// - [`ModelError::DbErr`] when a query fails;
/// - [`ModelError::Message`] when the table lacks a column of the trash.
pub async fn trashed_page<E>(
    db: &DatabaseConnection,
    query: &ListQuery,
) -> ModelResult<Page<(E::Model, Deletion)>>
where
    E: Trashable,
    E::Model: Sync,
{
    let deleted_at = column::<E>("deleted_at")?;
    let deleted_by = column::<E>("deleted_by")?;
    let page = list_page::fetch(db, E::find().filter(deleted_at.is_not_null()), query).await?;
    let by = |row: &E::Model| match row.get(deleted_by) {
        Value::BigInt(id) => id,
        _ => None,
    };
    let ids: BTreeSet<i64> = page.rows.iter().filter_map(by).collect();
    let accounts = history::shown_accounts(db, &ids).await?;
    let rows = page.rows.into_iter().map(|row| {
        let Value::ChronoDateTimeWithTimeZone(Some(at)) = row.get(deleted_at) else {
            return Err(ModelError::Message(format!(
                "{:?}.deleted_at is not the timestamptz that the trash needs (ADR 0011 §2)",
                E::default().table_name()
            )));
        };
        let by = by(&row)
            .and_then(|id| accounts.get(&id).cloned())
            .unwrap_or(ShownActor::System);
        Ok((row, Deletion { at, by }))
    });
    Ok(Page {
        total: page.total,
        rows: rows.collect::<ModelResult<_>>()?,
    })
}

/// Whether a live record of `E` has the id: one that exists and is not in the
/// trash.
///
/// - `db`: the connection or transaction to read with.
/// - `id`: the record's id.
///
/// Its name has no `live`: that word promises the architecture test a filter
/// it can read in the source (`tests/architecture.rs`), and here the column
/// is looked up by its name. The public API calls only `live` finders.
///
/// # Errors
///
/// - [`ModelError::DbErr`] when the query fails;
/// - [`ModelError::Message`] when the table lacks a column of the trash.
pub async fn is_outside_trash<E: Trashable>(
    db: &impl ConnectionTrait,
    id: i64,
) -> ModelResult<bool> {
    let id_column = column::<E>("id")?;
    let found = E::find()
        .select_only()
        .column(id_column)
        .filter(id_column.eq(id))
        .filter(column::<E>("deleted_at")?.is_null())
        .into_tuple::<i64>()
        .one(db)
        .await?;
    Ok(found.is_some())
}

/// Moves a live record to the trash as `actor`: sets `deleted_at` and
/// `deleted_by`, writes the `delete` entry, and returns the stored row.
///
/// - `txn`: the delete's transaction; the caller commits it, or rolls it
///   back on any error.
/// - `actor`: who deletes it; its user id becomes `deleted_by`, NULL for
///   [`Actor::System`].
/// - `record`: the record, from a stored row. Only its `id` is read.
/// - `request_id`: Loco's request id, for the entry; `None` outside a
///   request.
///
/// `updated_at` and `updated_by` stay as they are (ADR 0011 §2), and no
/// other row and no file is touched (§3).
///
/// # Errors
///
/// - [`ModelError::Any`] with [`TrashError::NoId`] when `record` has no
///   `id`, before any query;
/// - [`ModelError::EntityNotFound`] when no live record has the id;
/// - every error of [`activity_log::record`];
/// - [`ModelError::DbErr`] when another statement fails.
pub async fn move_to_trash<E: Trashable>(
    txn: &DatabaseTransaction,
    actor: Actor,
    record: E::ActiveModel,
    request_id: Option<String>,
) -> ModelResult<E::Model> {
    let id = record_id::<E>(&record)?;
    let deleted_at = column::<E>("deleted_at")?;
    let row = E::update_many()
        .col_expr(deleted_at, Expr::current_timestamp())
        .col_expr(column::<E>("deleted_by")?, Expr::value(actor.user_id()))
        .filter(column::<E>("id")?.eq(id))
        .filter(deleted_at.is_null())
        .exec_with_returning(txn)
        .await?
        .pop()
        .ok_or(ModelError::EntityNotFound)?;
    record_step::<E>(txn, actor, Action::Delete, id, &row, request_id).await?;
    Ok(row)
}

/// Brings a trashed record back as `actor`: clears `deleted_at` and
/// `deleted_by`, sets `updated_at` and `updated_by`, writes the `restore`
/// entry, and returns the stored row.
///
/// - `txn`: the restore's transaction; the caller commits it, or rolls it
///   back on any error.
/// - `actor`: who restores it; its user id becomes `updated_by`, NULL for
///   [`Actor::System`].
/// - `record`: the record, from a stored row. Only its `id` is read.
/// - `request_id`: Loco's request id, for the entry; `None` outside a
///   request.
///
/// An entity with a uniqueness rule over live rows maps the refusal of its
/// partial unique index with `super::unique_index::conflict_or_error`, as
/// its create and update do.
///
/// # Errors
///
/// - [`ModelError::Any`] with [`TrashError::NoId`] when `record` has no
///   `id`, before any query;
/// - [`ModelError::EntityNotFound`] when no trashed record has the id;
/// - every error of [`activity_log::record`];
/// - [`ModelError::DbErr`] when another statement fails, among them the
///   refusal of a unique index over live rows; `txn` is aborted then.
pub async fn restore<E: Trashable>(
    txn: &DatabaseTransaction,
    actor: Actor,
    record: E::ActiveModel,
    request_id: Option<String>,
) -> ModelResult<E::Model> {
    let id = record_id::<E>(&record)?;
    let deleted_at = column::<E>("deleted_at")?;
    // `Expr::null()` is the keyword, not a bound value: a bound NULL has a
    // type, and the two cleared columns differ in theirs.
    let row = E::update_many()
        .col_expr(deleted_at, Expr::null())
        .col_expr(column::<E>("deleted_by")?, Expr::null())
        .col_expr(column::<E>("updated_at")?, Expr::current_timestamp())
        .col_expr(column::<E>("updated_by")?, Expr::value(actor.user_id()))
        .filter(column::<E>("id")?.eq(id))
        .filter(deleted_at.is_not_null())
        .exec_with_returning(txn)
        .await?
        .pop()
        .ok_or(ModelError::EntityNotFound)?;
    record_step::<E>(txn, actor, Action::Restore, id, &row, request_id).await?;
    Ok(row)
}

/// Deletes a trashed record for good as `actor`: the row and all of its
/// revisions, with a `purge` entry, and returns the row as it was
/// (ADR 0011 §6). The record's earlier activity entries stay.
///
/// - `txn`: the **outermost** transaction of the permanent delete, never a
///   nested one: this sets the permanent-delete flag on it
///   ([`activity_log::with_permanent_delete_flag`] says why). The caller
///   commits it, or rolls it back on any error.
/// - `actor`: who purges it. The admin API lets only the `admin` role do so
///   (ADR 0007 §2), which its route checks, not this function.
/// - `record`: the record, from a stored row. Only its `id` is read.
/// - `request_id`: Loco's request id, for the entry; `None` outside a
///   request.
///
/// A record with owned files has them collected before this call and
/// removed after the commit (recipe 2 step 7 of the project skill). Users
/// are anonymised, never purged (ADR 0011 §6).
///
/// # Errors
///
/// - [`ModelError::Any`] with [`TrashError::NoId`] when `record` has no
///   `id`, before any query;
/// - [`ModelError::EntityNotFound`] when no trashed record has the id, a
///   live one included: only a record in the trash can be purged;
/// - every error of [`revisions::delete_for_record`] and
///   [`activity_log::record`];
/// - [`ModelError::DbErr`] when another statement fails, for example while
///   a row of another table still references the record.
pub async fn purge<E: Trashable>(
    txn: &DatabaseTransaction,
    actor: Actor,
    record: E::ActiveModel,
    request_id: Option<String>,
) -> ModelResult<E::Model> {
    let id = record_id::<E>(&record)?;
    activity_log::with_permanent_delete_flag(txn).await?;
    // The row first: only this statement tells whether the record may go,
    // and it takes the lock that `delete_for_record` relies on.
    let row = E::delete_many()
        .filter(column::<E>("id")?.eq(id))
        .filter(column::<E>("deleted_at")?.is_not_null())
        .exec_with_returning(txn)
        .await?
        .pop()
        .ok_or(ModelError::EntityNotFound)?;
    revisions::delete_for_record::<E::Snapshot>(txn, id).await?;
    record_step::<E>(txn, actor, Action::Purge, id, &row, request_id).await?;
    Ok(row)
}

/// Writes the activity entry of one step: the record, its label, and no
/// revision.
///
/// - `txn`: the step's transaction.
/// - `actor`: who took it.
/// - `action`: [`Action::Delete`], [`Action::Restore`] or [`Action::Purge`].
/// - `id`: the record's id.
/// - `row`: the row the step's statement returned.
/// - `request_id`: Loco's request id, if any.
async fn record_step<E: Trashable>(
    txn: &DatabaseTransaction,
    actor: Actor,
    action: Action,
    id: i64,
    row: &E::Model,
    request_id: Option<String>,
) -> ModelResult<()> {
    let entry = Entry {
        entity: Some(EntityRef::record(E::Snapshot::ENTITY_TYPE, id)),
        label: E::entry_label(row),
        request_id,
        ..Entry::new(action)
    };
    activity_log::record(txn, actor, entry).await?;
    Ok(())
}

/// The id that `record` holds.
///
/// # Errors
///
/// [`ModelError::Any`] with [`TrashError::NoId`] when it holds none.
fn record_id<E: Trashable>(record: &E::ActiveModel) -> ModelResult<i64> {
    match record.get(column::<E>("id")?) {
        ActiveValue::Set(Value::BigInt(Some(id)))
        | ActiveValue::Unchanged(Value::BigInt(Some(id))) => Ok(id),
        _ => Err(ModelError::wrap(TrashError::NoId {
            entity_type: E::Snapshot::ENTITY_TYPE,
        })),
    }
}

/// The entity's column called `name`.
///
/// # Errors
///
/// [`ModelError::Message`], naming the column and the table, when the table
/// has none of that name.
pub(super) fn column<E: Trashable>(name: &str) -> ModelResult<E::Column> {
    E::Column::from_str(name).map_err(|_| {
        ModelError::Message(format!(
            "the table {:?} has no column {name:?}, which the trash needs (ADR 0011 §2); add it \
             in a migration and regenerate the entities",
            E::default().table_name()
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{_entities::roles, labels};

    /// The roles have no trash: the table lacks its columns.
    impl Trashable for roles::Entity {
        type Snapshot = crate::domain::labels::LabelRevision;

        fn entry_label(_record: &roles::Model) -> Option<String> {
            None
        }

        fn label_expr() -> Option<Expr> {
            None
        }
    }

    #[test]
    fn the_id_is_read_from_a_stored_row_and_its_absence_is_refused() {
        for id in [ActiveValue::Set(7), ActiveValue::Unchanged(7)] {
            let label = labels::ActiveModel {
                id,
                ..Default::default()
            };
            assert_eq!(record_id::<labels::Entity>(&label).expect("an id"), 7);
        }
        let no_id = labels::ActiveModel {
            id: ActiveValue::NotSet,
            ..Default::default()
        };
        let error = record_id::<labels::Entity>(&no_id).expect_err("no id, no row");
        assert_eq!(
            error.to_string(),
            TrashError::NoId {
                entity_type: "labels"
            }
            .to_string()
        );
    }

    #[test]
    fn a_table_without_the_trash_columns_is_named_in_the_error() {
        let error = column::<roles::Entity>("deleted_at").expect_err("roles have no trash");
        let text = error.to_string();
        assert!(
            text.contains(r#"the table "roles" has no column "deleted_at""#),
            "{text}"
        );
    }
}
