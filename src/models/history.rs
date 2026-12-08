//! One record's history, „Előzmények” (parity NEW-06, NEW-07; ADR 0011 §8):
//! its revisions and its activity entries, newest first, each with the name
//! of who wrote it. A model module without an entity (ADR 0008 rule 5),
//! because every entity with a history shares it.
//!
//! The reads take the entity type from the caller, so the caller first checks
//! that the record is one that the account may see (`super::trash::is_outside_trash`).
//!
//! - **A list reads no snapshot.** A post's or a page's holds its whole body,
//!   so a page of them could be megabytes. [`snapshot_fields`] reads one
//!   revision's, when the panel compares it.
//! - **The actor is joined**, so a page is one query. `revisions.created_by`
//!   and `activity_log.actor_id` refer to an account that is never deleted
//!   (ADR 0011 §6), so the name is there whatever the account's state.
//! - **Nothing personal but that name.** The selects leave out the client
//!   address, the request id and the accounts' e-mail addresses.

use std::{
    collections::{BTreeMap, BTreeSet},
    str::FromStr,
};

use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseConnection, DbBackend, EntityTrait, FromQueryResult,
    JoinType, QueryFilter, QuerySelect, RelationTrait, Select, Statement,
    prelude::DateTimeWithTimeZone,
};
use serde_json::Value;

use super::{
    _entities::{activity_log, revisions, users},
    list_page::{self, Page},
};
use crate::domain::{
    activity::{Action, Actor},
    history::{ShownActor, changed_fields, ordered_fields, reference_ids, revision_actor},
    list_query::ListQuery,
    revision::{Reason, RevisionSnapshot, comparable_snapshot},
};

/// A field that a record had at one of its revisions.
#[derive(Debug, Clone, PartialEq)]
pub struct SnapshotField {
    /// The field's name, one of the snapshot type's `FIELDS`.
    pub name: &'static str,
    /// Its value in the snapshot type's current shape.
    pub value: Value,
    /// The ids in `value` that name no row any more, ascending and each once;
    /// empty for a field that is not one of the type's `REFERENCES`.
    pub purged_ids: Vec<i64>,
}

/// A revision as the history lists it, without its snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryRevision {
    /// The record's revision number, from 1.
    pub revision_no: i32,
    /// When it was written.
    pub created_at: DateTimeWithTimeZone,
    /// Why it was written.
    pub reason: Reason,
    /// Who wrote it.
    pub actor: ShownActor,
}

/// An activity entry as the history lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntry {
    /// The entry's id.
    pub id: i64,
    /// When it happened.
    pub occurred_at: DateTimeWithTimeZone,
    /// What happened.
    pub action: Action,
    /// Who did it.
    pub actor: ShownActor,
    /// The fields that an update changed; empty for every other action.
    pub changed_fields: Vec<String>,
    /// The number of the revision that the action wrote, if it wrote one.
    pub revision_no: Option<i32>,
}

/// An entry, a revision or a trashed record whose account is not in `users`,
/// which the foreign keys never let happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a stored row names account {id}, which is not in users (ADR 0011 §6)")]
pub struct MissingAccount {
    /// The id that names no account.
    pub id: i64,
}

/// The joined account of a row, all `None` when the row names none.
#[derive(FromQueryResult)]
struct Account {
    name: Option<String>,
    active: Option<bool>,
    deleted_at: Option<DateTimeWithTimeZone>,
}

impl Account {
    /// The columns of the joined `users` row, under this type's names.
    ///
    /// - `select`: a select that joins `users`.
    fn select<E: EntityTrait>(select: Select<E>) -> Select<E> {
        select
            .column_as(users::Column::Name, "name")
            .column_as(users::Column::Active, "active")
            .column_as(users::Column::DeletedAt, "deleted_at")
    }

    /// `actor` as the history shows it.
    ///
    /// - `actor`: who acted, read from the same row.
    fn shown(self, actor: Actor) -> ModelResult<ShownActor> {
        match (actor, self.name) {
            (Actor::User(_), Some(name)) => Ok(ShownActor::User {
                name,
                active: self.active == Some(true) && self.deleted_at.is_none(),
            }),
            (Actor::User(id), None) => Err(ModelError::wrap(MissingAccount { id })),
            (Actor::System, _) => Ok(ShownActor::System),
            (Actor::Import, _) => Ok(ShownActor::Import),
        }
    }
}

/// An account by its id, for [`shown_accounts`].
#[derive(FromQueryResult)]
struct AccountRow {
    id: i64,
    #[sea_orm(nested)]
    account: Account,
}

/// The columns of [`HistoryRevision`], as stored.
#[derive(FromQueryResult)]
struct RevisionRow {
    revision_no: i32,
    created_at: DateTimeWithTimeZone,
    reason: String,
    created_by: Option<i64>,
    #[sea_orm(nested)]
    account: Account,
}

/// The columns of [`HistoryEntry`], as stored.
#[derive(FromQueryResult)]
struct EntryRow {
    id: i64,
    occurred_at: DateTimeWithTimeZone,
    action: String,
    actor_kind: String,
    actor_id: Option<i64>,
    details: Option<Value>,
    entry_revision_no: Option<i32>,
    #[sea_orm(nested)]
    account: Account,
}

/// One page of a record's revisions and their total.
///
/// - `db`: the pool; the page and the total are read in one snapshot
///   ([`list_page::fetch_rows`]).
/// - `entity_type`: the record's table, for example `labels`.
/// - `entity_id`: the record's id.
/// - `query`: the request, checked against `crate::domain::history::REVISIONS`.
///
/// # Errors
///
/// A database error, or a stored reason, action or actor kind that this
/// release does not know. The table's CHECKs let only known ones in, so only a
/// newer release that this one was rolled back from can have written it; the
/// whole page is refused then.
pub async fn revisions_page(
    db: &DatabaseConnection,
    entity_type: &str,
    entity_id: i64,
    query: &ListQuery,
) -> ModelResult<Page<HistoryRevision>> {
    let select = Account::select(
        of_record(entity_type, entity_id)
            .select_only()
            .columns([
                revisions::Column::RevisionNo,
                revisions::Column::CreatedAt,
                revisions::Column::Reason,
                revisions::Column::CreatedBy,
            ])
            .join(JoinType::LeftJoin, revisions::Relation::Users.def()),
    );
    let page = list_page::fetch_rows::<revisions::Entity, RevisionRow>(db, select, query).await?;
    try_map(page, |row| {
        let reason = Reason::from_str(&row.reason).map_err(ModelError::wrap)?;
        Ok(HistoryRevision {
            revision_no: row.revision_no,
            created_at: row.created_at,
            reason,
            actor: row.account.shown(revision_actor(reason, row.created_by))?,
        })
    })
}

/// The fields that a record had at one of its revisions, without its rich
/// text, in the order `S` declares them and in its current shape
/// ([`ordered_fields`], [`comparable_snapshot`]): what the panel compares, and
/// what a revert loads into the edit form (ADR 0011 §4, "Revert").
///
/// A field that holds ids of other rows says which of them were permanently
/// deleted since. A row in the trash can come back, so its id stays.
///
/// - `db`: the connection or transaction to read with.
/// - `entity_id`: the record's id.
/// - `revision_no`: the revision's number.
///
/// # Errors
///
/// - [`ModelError::EntityNotFound`] when the record has no such revision;
/// - [`ModelError::Any`] when the stored snapshot cannot be upcast;
/// - [`ModelError::DbErr`] when a query fails.
pub async fn snapshot_fields<S: RevisionSnapshot>(
    db: &impl ConnectionTrait,
    entity_id: i64,
    revision_no: i32,
) -> ModelResult<Vec<SnapshotField>> {
    let revision = of_record(S::ENTITY_TYPE, entity_id)
        .filter(revisions::Column::RevisionNo.eq(revision_no))
        .one(db)
        .await?
        .ok_or(ModelError::EntityNotFound)?;
    let snapshot = comparable_snapshot::<S>(revision.schema_version, revision.snapshot)
        .map_err(ModelError::wrap)?;
    let mut fields = Vec::new();
    for (name, value) in ordered_fields::<S>(snapshot) {
        let purged_ids = match S::REFERENCES.iter().find(|named| named.field == name) {
            Some(reference) => missing_ids(db, reference.table, reference_ids(&value)).await?,
            None => Vec::new(),
        };
        fields.push(SnapshotField {
            name,
            value,
            purged_ids,
        });
    }
    Ok(fields)
}

/// Those of `ids` that name no row of `table`, ascending and each once.
///
/// - `db`: the connection or transaction to read with.
/// - `table`: the table of a snapshot type's reference. It is written into the
///   statement: a constant, which `comparable_snapshot` has checked to be
///   `snake_case`, so it cannot carry SQL.
/// - `ids`: the ids to look up; none needs no query.
async fn missing_ids(
    db: &impl ConnectionTrait,
    table: &'static str,
    ids: Vec<i64>,
) -> ModelResult<Vec<i64>> {
    if ids.is_empty() {
        return Ok(ids);
    }
    let found = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!("SELECT id FROM {table} WHERE id = ANY($1)"),
            [ids.clone().into()],
        ))
        .await?
        .iter()
        .map(|row| row.try_get_by_index::<i64>(0))
        .collect::<Result<BTreeSet<_>, _>>()?;
    let named: BTreeSet<i64> = ids.into_iter().collect();
    Ok(named.difference(&found).copied().collect())
}

/// One page of the activity entries about a record and their total.
///
/// - `db`: the pool, as for [`revisions_page`].
/// - `entity_type`: the record's table.
/// - `entity_id`: the record's id.
/// - `query`: the request, checked against `crate::domain::history::ACTIVITY`.
///
/// # Errors
///
/// As for [`revisions_page`].
pub async fn activity_page(
    db: &DatabaseConnection,
    entity_type: &str,
    entity_id: i64,
    query: &ListQuery,
) -> ModelResult<Page<HistoryEntry>> {
    let select = Account::select(
        activity_log::Entity::find()
            .filter(activity_log::Column::EntityType.eq(entity_type))
            .filter(activity_log::Column::EntityId.eq(entity_id))
            .select_only()
            .columns([
                activity_log::Column::Id,
                activity_log::Column::OccurredAt,
                activity_log::Column::Action,
                activity_log::Column::ActorKind,
                activity_log::Column::ActorId,
                activity_log::Column::Details,
            ])
            .column_as(revisions::Column::RevisionNo, "entry_revision_no")
            .join(JoinType::LeftJoin, activity_log::Relation::Users.def())
            // No foreign key: a purge deletes the revisions and keeps the
            // entries (ADR 0011 §6). `id` is the key, so one row at most.
            .join(
                JoinType::LeftJoin,
                activity_log::Entity::belongs_to(revisions::Entity)
                    .from(activity_log::Column::RevisionId)
                    .to(revisions::Column::Id)
                    .into(),
            ),
    );
    let page = list_page::fetch_rows::<activity_log::Entity, EntryRow>(db, select, query).await?;
    try_map(page, |row| {
        let actor = Actor::from_stored(&row.actor_kind, row.actor_id).map_err(ModelError::wrap)?;
        Ok(HistoryEntry {
            id: row.id,
            occurred_at: row.occurred_at,
            action: Action::from_str(&row.action).map_err(ModelError::wrap)?,
            actor: row.account.shown(actor)?,
            changed_fields: changed_fields(row.details.as_ref()),
            revision_no: row.entry_revision_no,
        })
    })
}

/// The accounts of `ids` as the history shows them, by their ids: for rows
/// that name an account in an audit column, such as the `deleted_by` of a
/// page of trashed records ([`super::trash::trashed_page`]).
///
/// - `db`: the connection or transaction to read with.
/// - `ids`: the account ids; none reads nothing.
///
/// # Errors
///
/// [`ModelError::DbErr`] when the query fails, and [`ModelError::Any`] with
/// [`MissingAccount`] when an id names no account.
pub async fn shown_accounts(
    db: &impl ConnectionTrait,
    ids: &BTreeSet<i64>,
) -> ModelResult<BTreeMap<i64, ShownActor>> {
    if ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    let select = users::Entity::find()
        .filter(users::Column::Id.is_in(ids.iter().copied()))
        .select_only()
        .column(users::Column::Id);
    let mut accounts: BTreeMap<i64, Account> = Account::select(select)
        .into_model::<AccountRow>()
        .all(db)
        .await?
        .into_iter()
        .map(|row| (row.id, row.account))
        .collect();
    ids.iter()
        .map(|&id| {
            let account = accounts
                .remove(&id)
                .ok_or_else(|| ModelError::wrap(MissingAccount { id }))?;
            Ok((id, account.shown(Actor::User(id))?))
        })
        .collect()
}

/// The select of a record's revisions.
///
/// - `entity_type`: the record's table.
/// - `entity_id`: the record's id.
fn of_record(entity_type: &str, entity_id: i64) -> Select<revisions::Entity> {
    revisions::Entity::find()
        .filter(revisions::Column::EntityType.eq(entity_type))
        .filter(revisions::Column::EntityId.eq(entity_id))
}

/// `page` with every row converted, or the first row's refusal.
///
/// - `page`: the page as read.
/// - `convert`: reads the stored strings of one row.
fn try_map<R, T>(page: Page<R>, convert: impl FnMut(R) -> ModelResult<T>) -> ModelResult<Page<T>> {
    Ok(Page {
        total: page.total,
        rows: page
            .rows
            .into_iter()
            .map(convert)
            .collect::<ModelResult<_>>()?,
    })
}
