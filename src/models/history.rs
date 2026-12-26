//! One record's history, „Előzmények” (parity NEW-06, NEW-07; ADR 0011 §8):
//! its revisions and its activity entries, newest first, each with the name
//! of who wrote it; and the activity log of all records, „Tevékenységnapló”,
//! which is read the same way. A model module without an entity (ADR 0008
//! rule 5), because every entity with a history shares it.
//!
//! The reads of one record take the entity type from the caller, so the
//! caller first checks that the record is one that the account may see
//! ([`HistoryOwner::shows_history`]: for an entity with a trash,
//! `super::trash::is_outside_trash`).
//!
//! - **A list reads no snapshot.** A post's or a page's holds its whole body,
//!   so a page of them could be megabytes. [`snapshot_fields`] reads one
//!   revision's, when the panel compares it, and hands its rich text over
//!   apart ([`StoredRichText`]), for the caller to send its display copy.
//!   [`original_body`] reads the legacy body of an `import_original` revision
//!   as it is stored, for the raw download alone.
//! - **The actor is joined**, so a page is one query. `revisions.created_by`
//!   and `activity_log.actor_id` refer to an account that is never deleted
//!   (ADR 0011 §6), so the name is there whatever the account's state.
//! - **Nothing personal but that name** in a record's history: the selects
//!   leave out the request id and the accounts' e-mail addresses, and only
//!   [`log_page`] reads the client address, for the holders of `view logs`
//!   (research: DECISIONS R46 (D200)).
//! - **The log itself says where a record is now** ([`record_states`]): the
//!   log names records of every type, and a look into each type's table would
//!   need a registry of them. A purged record is in none of them anyway.
//! - **A menu item's move to another parent names both parents**
//!   ([`parent_names`], ADR 0098; research: DECISIONS R63 (D285)): the entry
//!   stores their ids ([`crate::domain::menu::moved_parents`] reads them, and
//!   nothing else of `details`), and the page's parents are named after the
//!   page is read, as the records' states are: by the row's name, live or in
//!   the trash, and for an item deleted for good by the label of the newest
//!   labelled entry about it, the name that the log keeps of it (ADR 0011 §5).

use std::{
    collections::{BTreeMap, BTreeSet},
    future::Future,
    net::IpAddr,
    str::FromStr,
};

use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, DatabaseConnection, DbBackend, EntityTrait, ExprTrait,
    FromQueryResult, JoinType, Order, QueryFilter, QueryOrder, QuerySelect, QueryTrait,
    RelationTrait, Select, Statement,
    prelude::{DateTimeWithTimeZone, IpNetwork},
};
use serde_json::Value;

use super::{
    _entities::{activity_log, revisions, users},
    list_page::{self, Page},
    menu_items,
    trash::{Trashable, is_outside_trash},
};
use crate::domain::{
    activity::{Action, Actor, media_paths},
    history::{
        self as rules, OrderedField, ParentChange, RecordState, ShownActor, changed_fields,
        ordered_fields, parent_change, reference_ids, revision_actor, wall_time_value,
    },
    list_query::{Collation, Direction, ListQuery, OrderTerm},
    menu::{MenuItemRevision, MovedParents, moved_parents},
    owned_files::{FILE_OWNERS, column_addresses},
    revision::{Reason, RevisionSnapshot, comparable_snapshot},
};

/// An entity whose records have a history, „Előzmények”: the three history
/// routes of `controllers::admin::history` are generic over it (recipe 14 of
/// the project skill).
///
/// Every entity with a trash has it through [`Trashable`]: its records show
/// a history while they are outside the trash
/// ([`super::trash::is_outside_trash`]), and a missing or trashed one
/// answers `404 not_found`. An entity without a trash implements it itself;
/// the site settings are the first, a single record that cannot be deleted
/// (`super::site_settings`).
pub trait HistoryOwner: EntityTrait {
    /// The entity's revision snapshot type. Its `ENTITY_TYPE`, the table's
    /// name, names the record's revisions and activity entries.
    type Snapshot: RevisionSnapshot;

    /// Whether record `id` shows its history: `false` makes every history
    /// route of the record answer `404 not_found`, as for a record that does
    /// not exist.
    ///
    /// - `db`: the pool.
    /// - `id`: the id of the request's path.
    ///
    /// # Errors
    ///
    /// A database error.
    fn shows_history(
        db: &DatabaseConnection,
        id: i64,
    ) -> impl Future<Output = ModelResult<bool>> + Send;
}

/// A record of an entity with a trash shows its history while it is outside
/// the trash. A trashed account answers `404` here, although its record route
/// still shows it: only the edit page has the panel, and an account in the
/// trash has none.
impl<E: Trashable + Send + Sync> HistoryOwner for E {
    type Snapshot = <E as Trashable>::Snapshot;

    fn shows_history(
        db: &DatabaseConnection,
        id: i64,
    ) -> impl Future<Output = ModelResult<bool>> + Send {
        is_outside_trash::<E>(db, id)
    }
}

/// A field that a record had at one of its revisions.
#[derive(Debug, Clone, PartialEq)]
pub struct SnapshotField {
    /// The field's name, one of the snapshot type's `FIELDS`.
    pub name: &'static str,
    /// Its value in the snapshot type's current shape, with an image as its
    /// address.
    pub value: Value,
    /// The ids in `value` that name no row any more, ascending and each once;
    /// empty for a field that is not one of the type's `REFERENCES`.
    pub purged_ids: Vec<i64>,
}

/// A rich-text field that a record had at one of its revisions, with its
/// stored HTML. It has no `Serialize` and no wire form on purpose: the
/// panel never gets the stored bytes, and the history sends the display
/// copy that `super::content_serve::ContentServing::display_copy` makes of
/// them (ADR 0011 §4; editor.md §12.3). Only [`original_body`] hands stored
/// bytes over to be sent, as a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredRichText {
    /// The field's name, one of the snapshot type's `RICH_TEXT_FIELDS`.
    pub name: &'static str,
    /// The stored HTML; `None` for `null`. An `import_original` revision's
    /// is the legacy body, which no sanitiser has seen.
    pub stored: Option<String>,
}

/// A field of a revision, as [`snapshot_fields`] reads it.
#[derive(Debug, Clone, PartialEq)]
pub enum RevisionField {
    /// A field that is sent as it is read.
    Plain(SnapshotField),
    /// A rich-text field, sent only as its display copy.
    RichText(StoredRichText),
}

/// The fields that a record had at one of its revisions, and why that
/// revision was written, which decides the display copy of its rich text.
#[derive(Debug, Clone, PartialEq)]
pub struct RevisionFields {
    /// Why the revision was written.
    pub reason: Reason,
    /// The fields in the order that the snapshot type declares them.
    pub fields: Vec<RevisionField>,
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
    /// The old and the new parent of a menu item's move to another parent,
    /// each with its name; `None` for every other entry (ADR 0098).
    pub parent_change: Option<ParentChange>,
}

/// An activity entry as the log of all records lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    /// What the record's own history shows of it.
    pub entry: HistoryEntry,
    /// The type of the record, its table; `None` for a media file.
    pub entity_type: Option<String>,
    /// The record's id; `None` for an entry about a whole table.
    pub entity_id: Option<i64>,
    /// The record's label at the time; `None` for people (ADR 0011 §5).
    pub label: Option<String>,
    /// Where the record is now; `None` without a record.
    pub record_state: Option<RecordState>,
    /// Where the file of a media entry was, below `media.root`.
    pub old_path: Option<String>,
    /// Where it was put.
    pub new_path: Option<String>,
    /// The client address of a sign-in or account entry; `None` for every
    /// other entry, where none was resolved, and once the account's
    /// anonymisation has cleared it (ADR 0011 §5, §6).
    pub client_address: Option<IpAddr>,
}

/// An account that the log names as an actor.
#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult)]
pub struct LogActor {
    /// The account's id.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// Whether it is active and not in the trash.
    pub active: bool,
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

impl EntryRow {
    /// The select of these columns of the entries that `entries` keeps.
    ///
    /// - `entries`: the log, narrowed to the entries to list.
    fn select(entries: Select<activity_log::Entity>) -> Select<activity_log::Entity> {
        Account::select(
            entries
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
        )
    }

    /// The parents that the entry names, if it is the `reorder` entry of a
    /// menu item's move to another parent; `None` for every other entry, and
    /// for an action that this release does not know, which
    /// [`EntryRow::entry`] refuses.
    ///
    /// - `entity_type`: the table of the entry's record, `None` without one.
    fn moved_parents(&self, entity_type: Option<&str>) -> Option<MovedParents> {
        let action = Action::from_str(&self.action).ok()?;
        moved_parents(entity_type, action, self.details.as_ref())
    }

    /// The entry, its stored names read.
    ///
    /// - `entity_type`: the table of the entry's record, `None` without one.
    /// - `parents`: the names of the parents of the page's moves
    ///   ([`parent_names`]).
    fn entry(
        self,
        entity_type: Option<&str>,
        parents: &BTreeMap<i64, String>,
    ) -> ModelResult<HistoryEntry> {
        let actor =
            Actor::from_stored(&self.actor_kind, self.actor_id).map_err(ModelError::wrap)?;
        let parent_change = self
            .moved_parents(entity_type)
            .map(|moved| parent_change(moved, parents));
        Ok(HistoryEntry {
            id: self.id,
            occurred_at: self.occurred_at,
            action: Action::from_str(&self.action).map_err(ModelError::wrap)?,
            actor: self.account.shown(actor)?,
            changed_fields: changed_fields(self.details.as_ref()),
            revision_no: self.entry_revision_no,
            parent_change,
        })
    }
}

/// The columns of [`LogEntry`], as stored.
#[derive(FromQueryResult)]
struct LogRow {
    entity_type: Option<String>,
    entity_id: Option<i64>,
    label: Option<String>,
    ip: Option<IpNetwork>,
    #[sea_orm(nested)]
    entry: EntryRow,
}

/// A record by its type and its id.
pub(super) type RecordKey = (String, i64);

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

/// The fields that a record had at one of its revisions, in the order `S`
/// declares them and in its current shape ([`ordered_fields`],
/// [`comparable_snapshot`]), with the revision's reason: what the panel
/// compares, and what a revert loads into the edit form (ADR 0011 §4,
/// "Revert").
///
/// A rich-text field ([`RevisionSnapshot::RICH_TEXT_FIELDS`]) comes as a
/// [`StoredRichText`], whose stored HTML may not leave the server: the
/// history sends its display copy in its place, which the reason decides
/// (`super::content_serve::ContentServing::display_copy`; editor.md §12.3,
/// §12.4).
///
/// A field that holds ids of other rows says which of them were permanently
/// deleted since. A row in the trash can come back, so its id stays.
///
/// An image field ([`FILE_OWNERS`]) holds addresses below `/storage`, as the
/// record's own route sends them and not as the snapshot stores them
/// ([`column_addresses`]): the panel compares the two, and a revert sends the
/// address back (`super::owned_files::kept_image`).
///
/// A field that the admin reads as a Europe/Budapest wall time
/// ([`RevisionSnapshot::WALL_TIME_FIELDS`], an event's start and end and a
/// notice's end of visibility) holds that wall time, as the record's own
/// route sends it, and not the instant that the snapshot stores
/// ([`wall_time_value`]): the panel compares the two, and a revert loads it
/// into the form's input as it is, unless the form keeps the field (a
/// notice's end, ADR 0097).
///
/// - `db`: the connection or transaction to read with.
/// - `entity_id`: the record's id.
/// - `revision_no`: the revision's number.
///
/// # Errors
///
/// - [`ModelError::EntityNotFound`] when the record has no such revision;
/// - [`ModelError::Any`] when the stored snapshot cannot be upcast, holds
///   a wall-time field that is no instant of whole seconds
///   ([`crate::domain::history::WallTimeValueError`]) or a rich-text field
///   that is neither text nor `null`
///   ([`crate::domain::history::RichTextValueError`]), or the stored reason
///   is not one of ADR 0011 §4;
/// - [`ModelError::DbErr`] when a query fails.
pub async fn snapshot_fields<S: RevisionSnapshot>(
    db: &impl ConnectionTrait,
    entity_id: i64,
    revision_no: i32,
) -> ModelResult<RevisionFields> {
    let revision = of_record(S::ENTITY_TYPE, entity_id)
        .filter(revisions::Column::RevisionNo.eq(revision_no))
        .one(db)
        .await?
        .ok_or(ModelError::EntityNotFound)?;
    let reason = Reason::from_str(&revision.reason).map_err(ModelError::wrap)?;
    let snapshot = comparable_snapshot::<S>(revision.schema_version, revision.snapshot)
        .map_err(ModelError::wrap)?;
    let mut fields = Vec::new();
    for field in ordered_fields::<S>(snapshot).map_err(ModelError::wrap)? {
        let (name, value) = match field {
            OrderedField::Plain { name, value } => (name, value),
            OrderedField::RichText { name, stored } => {
                fields.push(RevisionField::RichText(StoredRichText { name, stored }));
                continue;
            }
        };
        let value = match FILE_OWNERS
            .iter()
            .find(|owner| owner.entity == S::ENTITY_TYPE && owner.column == name)
        {
            Some(owner) => column_addresses(owner.folder, &value),
            None if S::WALL_TIME_FIELDS.contains(&name) => {
                wall_time_value(name, &value).map_err(ModelError::wrap)?
            }
            None => value,
        };
        let purged_ids = match S::REFERENCES.iter().find(|named| named.field == name) {
            Some(reference) => missing_ids(db, reference.table, reference_ids(&value)).await?,
            None => Vec::new(),
        };
        fields.push(RevisionField::Plain(SnapshotField {
            name,
            value,
            purged_ids,
        }));
    }
    Ok(RevisionFields { reason, fields })
}

/// The legacy body that an `import_original` revision of a record holds, as it
/// is stored: what the history offers as a download (editor.md §12.3,
/// "Raw bytes"). No sanitiser has seen it, so it may leave the server only
/// as a file, never as HTML ([`crate::domain::history::original_body`]).
///
/// - `db`: the connection or transaction to read with.
/// - `entity_id`: the record's id.
/// - `revision_no`: the revision's number.
///
/// # Errors
///
/// - [`ModelError::EntityNotFound`] when the record has no such revision,
///   when the revision has another reason, since every other body went
///   through the sanitiser and is shown in the panel, and when it holds no
///   body;
/// - [`ModelError::Any`] when the stored snapshot cannot be upcast or its
///   body is neither text nor `null`
///   ([`crate::domain::history::RichTextValueError`]);
/// - [`ModelError::DbErr`] when the query fails.
pub async fn original_body<S: RevisionSnapshot>(
    db: &impl ConnectionTrait,
    entity_id: i64,
    revision_no: i32,
) -> ModelResult<String> {
    let revision = of_record(S::ENTITY_TYPE, entity_id)
        .filter(revisions::Column::RevisionNo.eq(revision_no))
        // In the query, so that no other revision's snapshot is even read.
        .filter(revisions::Column::Reason.eq(Reason::ImportOriginal.as_str()))
        .one(db)
        .await?
        .ok_or(ModelError::EntityNotFound)?;
    let snapshot = comparable_snapshot::<S>(revision.schema_version, revision.snapshot)
        .map_err(ModelError::wrap)?;
    rules::original_body::<S>(snapshot)
        .map_err(ModelError::wrap)?
        .ok_or(ModelError::EntityNotFound)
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
    let select = EntryRow::select(
        activity_log::Entity::find()
            .filter(activity_log::Column::EntityType.eq(entity_type))
            .filter(activity_log::Column::EntityId.eq(entity_id)),
    );
    let page = list_page::fetch_rows::<activity_log::Entity, EntryRow>(db, select, query).await?;
    let parents = parent_names(
        db,
        page.rows
            .iter()
            .filter_map(|row| row.moved_parents(Some(entity_type)))
            .flat_map(MovedParents::ids)
            .collect(),
    )
    .await?;
    try_map(page, |row| row.entry(Some(entity_type), &parents))
}

/// One page of the activity log of all records and the total of its entries.
///
/// - `db`: the pool, as for [`revisions_page`]. The records' states and the
///   names of a move's parents are read after the page.
/// - `query`: the request, checked against `crate::domain::history::LOG`.
///
/// The caller has checked that the account may see the log (ADR 0007 §4).
///
/// # Errors
///
/// As for [`revisions_page`].
pub async fn log_page(db: &DatabaseConnection, query: &ListQuery) -> ModelResult<Page<LogEntry>> {
    let select = EntryRow::select(activity_log::Entity::find()).columns([
        activity_log::Column::EntityType,
        activity_log::Column::EntityId,
        activity_log::Column::Label,
        activity_log::Column::Ip,
    ]);
    let page = list_page::fetch_rows::<activity_log::Entity, LogRow>(db, select, query).await?;
    let records = page
        .rows
        .iter()
        .filter_map(|row| Some((row.entity_type.clone()?, row.entity_id?)))
        .collect();
    let states = record_states(db, records).await?;
    let parents = parent_names(
        db,
        page.rows
            .iter()
            .filter_map(|row| row.entry.moved_parents(row.entity_type.as_deref()))
            .flat_map(MovedParents::ids)
            .collect(),
    )
    .await?;
    try_map(page, |row| {
        let details = row.entry.details.clone();
        let entry = row.entry.entry(row.entity_type.as_deref(), &parents)?;
        let (old_path, new_path) = media_paths(entry.action, details.as_ref());
        Ok(LogEntry {
            record_state: row
                .entity_type
                .clone()
                .zip(row.entity_id)
                .and_then(|record| states.get(&record).copied()),
            old_path: old_path.map(str::to_owned),
            new_path: new_path.map(str::to_owned),
            entry,
            entity_type: row.entity_type,
            entity_id: row.entity_id,
            label: row.label,
            // `inet` holds a network, here always of one address.
            client_address: row.ip.map(|network| network.ip()),
        })
    })
}

/// Where each of `records` is now, read from the log.
///
/// - `db`: the connection or transaction to read with.
/// - `records`: the records; none reads nothing.
///
/// The last step is the one with the highest id, not the latest
/// `occurred_at`: that is the start of its transaction, and a step that
/// waited for another one on the same record may have begun before it.
pub(super) async fn record_states(
    db: &impl ConnectionTrait,
    records: BTreeSet<RecordKey>,
) -> ModelResult<BTreeMap<RecordKey, RecordState>> {
    if records.is_empty() {
        return Ok(BTreeMap::new());
    }
    let named = records
        .iter()
        .fold(Condition::any(), |any, (entity_type, entity_id)| {
            any.add(
                activity_log::Column::EntityType
                    .eq(entity_type.as_str())
                    .and(activity_log::Column::EntityId.eq(*entity_id)),
            )
        });
    let last_steps: BTreeMap<RecordKey, String> = activity_log::Entity::find()
        .select_only()
        .columns([
            activity_log::Column::EntityType,
            activity_log::Column::EntityId,
            activity_log::Column::Action,
        ])
        .distinct_on([
            (activity_log::Entity, activity_log::Column::EntityType),
            (activity_log::Entity, activity_log::Column::EntityId),
        ])
        .filter(activity_log::Column::Action.is_in(RecordState::STEPS.map(Action::as_str)))
        .filter(named)
        .order_by_asc(activity_log::Column::EntityType)
        .order_by_asc(activity_log::Column::EntityId)
        .order_by_desc(activity_log::Column::Id)
        .into_tuple::<(String, i64, String)>()
        .all(db)
        .await?
        .into_iter()
        .map(|(entity_type, entity_id, action)| ((entity_type, entity_id), action))
        .collect();
    records
        .into_iter()
        .map(|record| {
            let step = last_steps
                .get(&record)
                .map(|action| Action::from_str(action))
                .transpose()
                .map_err(ModelError::wrap)?;
            Ok((record, RecordState::after(step)))
        })
        .collect()
}

/// The last stored name of each menu item of `ids`, the parents that the
/// moves of a page of entries name (ADR 0098): the row's name, for an item
/// that is live or in the trash, and for one deleted for good the label of the
/// newest labelled entry about it, which is how the log goes on naming a purged
/// record (ADR 0011 §5: the label keeps the log readable after a purge; the
/// purge's own entry carries the item's name, `Trashable::entry_label`).
///
/// - `db`: the connection or transaction to read with.
/// - `ids`: the parents' ids; none reads nothing.
///
/// An id that neither names is not in the answer, and its parent is shown
/// without a name; every purge writes a labelled entry, so only a row
/// removed by hand leaves one so.
///
/// # Errors
///
/// A database error.
async fn parent_names(
    db: &impl ConnectionTrait,
    ids: BTreeSet<i64>,
) -> ModelResult<BTreeMap<i64, String>> {
    let mut names = menu_items::Model::stored_names(db, &ids).await?;
    let purged: BTreeSet<i64> = ids
        .into_iter()
        .filter(|id| !names.contains_key(id))
        .collect();
    if purged.is_empty() {
        return Ok(names);
    }
    // The newest by id, not by `occurred_at`, as in `record_states`.
    let labels = activity_log::Entity::find()
        .select_only()
        .columns([activity_log::Column::EntityId, activity_log::Column::Label])
        .distinct_on([(activity_log::Entity, activity_log::Column::EntityId)])
        .filter(activity_log::Column::EntityType.eq(MenuItemRevision::ENTITY_TYPE))
        .filter(activity_log::Column::EntityId.is_in(purged))
        .filter(activity_log::Column::Label.is_not_null())
        .order_by_asc(activity_log::Column::EntityId)
        .order_by_desc(activity_log::Column::Id)
        .into_tuple::<(i64, String)>()
        .all(db)
        .await?;
    names.extend(labels);
    Ok(names)
}

/// The accounts that the log names as actors, by name in the Hungarian
/// alphabet: the choices of its filter. An account that has done nothing is
/// not among them.
///
/// - `db`: the connection or transaction to read with.
///
/// # Errors
///
/// [`ModelError::DbErr`] when the query fails, or [`ModelError::Message`]
/// when `users` lacks its name column.
pub async fn log_actors(db: &impl ConnectionTrait) -> ModelResult<Vec<LogActor>> {
    let by_name = list_page::order_expr::<users::Entity>(&OrderTerm {
        column: "name",
        collation: Collation::Hungarian,
        direction: Direction::Asc,
    })?;
    let acted = activity_log::Entity::find()
        .select_only()
        .column(activity_log::Column::ActorId)
        .filter(activity_log::Column::ActorId.is_not_null())
        .into_query();
    let actors = users::Entity::find()
        .select_only()
        .columns([users::Column::Id, users::Column::Name])
        .column_as(
            users::Column::Active
                .eq(true)
                .and(users::Column::DeletedAt.is_null()),
            "active",
        )
        .filter(users::Column::Id.in_subquery(acted))
        .order_by(by_name, Order::Asc)
        .order_by_asc(users::Column::Id)
        .into_model::<LogActor>()
        .all(db)
        .await?;
    Ok(actors)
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
