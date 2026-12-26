//! The activity log (ADR 0011 §5): [`record`] appends one entry, and
//! [`with_permanent_delete_flag`] marks the one kind of transaction in which
//! an entry may change at all.
//!
//! The table is append-only. Its triggers refuse every `DELETE` and
//! `TRUNCATE`, and every `UPDATE` except one that only sets `ip` to NULL
//! inside a permanent-delete transaction (the migration
//! `m20261031_223930_activity_log` has the details). So nothing here updates
//! or deletes an entry, and [`record`] checks an entry against the rules of
//! [`crate::domain::activity::check_entry`] before it inserts it: a mistake
//! that reached the table could never be corrected.
//!
//! - **The actor is an argument** (ADR 0011 §2): a user id, or the system or
//!   the importer. There is no "current user" anywhere (ADR 0008).
//! - **The same transaction as the change** (ADR 0011 §5): an entry for a
//!   data change is recorded on the transaction that makes the change, so a
//!   failed insert of the entry rolls the change back, and a rolled-back
//!   change leaves no entry. A failed sign-in changes no data but its
//!   own throttle counter, and its entry commits with that counter, on a
//!   transaction of its own (`super::users::record_failed_sign_in`).
//! - **The instant comes from PostgreSQL's clock** (research: DECISIONS R15,
//!   D90): [`record`] leaves `occurred_at` to its `CURRENT_TIMESTAMP`
//!   default, the start of the transaction, which is also the instant that
//!   the change's own audit columns get from their defaults and from
//!   `Expr::current_timestamp()`.
//! - **The request id is passed in**, in [`Entry::request_id`]: the controller
//!   takes it from Loco's `LocoRequestId` request extension, so the entries
//!   of one request (a week-editor save, a bulk action) can be grouped. It is
//!   always an id the server made: backend3 drops any `x-request-id` header
//!   a client sends before Loco reads it (`crate::controllers::request_id`;
//!   research: DECISIONS R23 (D119)).
//! - **What the dashboard counts** ([`edits_per_user`], ADR 0019 §6) is read
//!   here as well, in one statement over the entries of its days.
//! - **A request's two parts travel together**, as a [`RequestContext`]: the
//!   request id and the client address, which an account entry records and
//!   a model method cannot read for itself (ADR 0008 rule 3).
//!
//! It holds the client address as `ipnetwork::IpNetwork`, the type Sea-ORM's
//! `with-ipnetwork` feature maps `inet` to; callers pass a plain
//! [`IpAddr`].

use std::{collections::BTreeSet, net::IpAddr};

use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{
    ActiveModelTrait, ActiveValue, ColumnTrait, ConnectionTrait, DatabaseTransaction, DbBackend,
    EntityTrait, FromQueryResult, PaginatorTrait, QueryFilter, QuerySelect, Select, Statement,
    entity::prelude::{ActiveModelBehavior, IpNetwork},
};
use serde_json::{Map, Value};

pub use super::_entities::activity_log::{self, ActiveModel, Column, Entity, Model};
use crate::domain::{
    activity::{Action, Actor, EntryShape, StoredActorError, UnknownAction, check_entry},
    dashboard::{
        ACCOUNTS, EDITOR_ROWS, EditsPerUser, UserEdits, days::EditPeriods, edit_action_names,
    },
    owned_files::FILE_OWNERS,
};

/// The transaction-local setting that marks a permanent-delete transaction,
/// which [`with_permanent_delete_flag`] sets to `on` and the table's `UPDATE`
/// trigger reads (ADR 0011 §5). The migration spells the same name in its
/// trigger function; the model tests fail if the two differ.
pub const PERMANENT_DELETE_FLAG: &str = "backend3.permanent_delete";

/// No save hooks: an entry is only ever inserted, by [`record`], and the
/// database fills in its id and instant. The table has no `updated_at`, so
/// the `before_save` that `cargo loco db entities` generated only returned
/// the model unchanged, and is left out.
impl ActiveModelBehavior for ActiveModel {}

/// The record or table an entry concerns (`entity_type`, `entity_id`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntityRef {
    /// The resource name, the record's table, for example `posts`
    /// (ADR 0011 §4). A constant of the calling code, never client input.
    pub entity_type: &'static str,
    /// The record's id, or `None` for an entry about a whole table, such as
    /// the importer's one entry per table (ADR 0011 §5).
    pub entity_id: Option<i64>,
}

impl EntityRef {
    /// One record: `entity_type` and its `id`.
    ///
    /// - `entity_type`: the resource name, for example `posts`.
    /// - `id`: the record's id.
    #[must_use]
    pub const fn record(entity_type: &'static str, id: i64) -> Self {
        Self {
            entity_type,
            entity_id: Some(id),
        }
    }

    /// A whole table, without a record id.
    ///
    /// - `entity_type`: the resource name, for example `labels`.
    #[must_use]
    pub const fn table(entity_type: &'static str) -> Self {
        Self {
            entity_type,
            entity_id: None,
        }
    }
}

/// One activity entry before it is written: everything except the actor,
/// which [`record`] takes on its own, and the instant and id, which the
/// database sets.
///
/// Build it from [`Entry::new`] with struct-update syntax, setting only the
/// parts the action has:
///
/// ```
/// use backend3::{
///     domain::activity::{Action, changed_fields_details},
///     models::activity_log::{EntityRef, Entry},
/// };
///
/// let entry = Entry {
///     entity: Some(EntityRef::record("labels", 7)),
///     label: Some("Hírek".to_owned()),
///     details: Some(changed_fields_details(&["color".to_owned()])),
///     request_id: Some("4bf92f35-request".to_owned()),
///     ..Entry::new(Action::Update)
/// };
/// assert_eq!(entry.action, Action::Update);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// What happened.
    pub action: Action,
    /// The record or table concerned, if any.
    pub entity: Option<EntityRef>,
    /// The revision the action wrote, if any (ADR 0011 §4); it needs a
    /// record in [`Entry::entity`].
    pub revision_id: Option<i64>,
    /// A display label for a content record (a post or page title, a label
    /// or dish name, ...), so the log stays readable after a purge. Set only
    /// with [`Entry::entity`], never on a sign-in or account entry, never
    /// for people (users, authors, colleagues), whose entries keep only the
    /// id, and never blank (ADR 0011 §5). A media operation names its paths
    /// in [`Entry::details`] instead.
    pub label: Option<String>,
    /// Facts about the action as a JSON object: the changed field names of an
    /// update ([`crate::domain::activity::changed_fields_details`]), the old
    /// and new path and the size of a media operation, the counts of a batch
    /// action (ADR 0011 §5), and the ids of the old and the new parent of a
    /// menu item's move to another parent, `null` for the top level
    /// ([`crate::domain::menu::move_entry_details`]). Never the changed
    /// values, but for that move's parents: ADR 0090 §2 amends ADR 0011 §5
    /// for them (research: DECISIONS R61 (D277)), and they are ids, never
    /// free text.
    pub details: Option<Map<String, Value>>,
    /// The request id that groups the entries of one request: Loco's
    /// `LocoRequestId`, 1 to 255 characters. `None` outside a request (tasks,
    /// queue jobs, the importer). It is always a UUID v4 that Loco made for
    /// the request: Loco would keep a client's `x-request-id` header as the
    /// id, so backend3 drops that header from every request before Loco's
    /// middlewares run (`crate::controllers::request_id`; research:
    /// DECISIONS R23 (D119)), and no entry ever holds text that a caller
    /// chose, whether the caller has signed in or not. The same id is in the
    /// request's log lines and the response's `x-request-id` header.
    pub request_id: Option<String>,
    /// The client address, only for sign-in and account events (ADR 0011
    /// §5): the address Loco's `remote_ip` middleware resolved.
    pub ip: Option<IpAddr>,
}

impl Entry {
    /// An entry of `action` with no other part set.
    ///
    /// - `action`: what happened.
    #[must_use]
    pub const fn new(action: Action) -> Self {
        Self {
            action,
            entity: None,
            revision_id: None,
            label: None,
            details: None,
            request_id: None,
            ip: None,
        }
    }

    /// The parts of the entry that [`check_entry`] reads.
    fn shape(&self) -> EntryShape<'_> {
        EntryShape {
            action: self.action,
            entity_type: self.entity.map(|entity| entity.entity_type),
            has_entity_id: self.entity.is_some_and(|entity| entity.entity_id.is_some()),
            has_revision_id: self.revision_id.is_some(),
            label: self.label.as_deref(),
            request_id: self.request_id.as_deref(),
            has_client_address: self.ip.is_some(),
        }
    }
}

/// The parts of an entry that come from the request it is written for: the
/// request id and the client address (ADR 0011 §5).
///
/// The admin controllers build it with the extractor
/// `crate::controllers::admin::client_context::ClientContext` and pass it
/// down to the model method that records the event, which cannot read the
/// request itself (ADR 0008 rule 3). [`RequestContext::default`] has
/// neither, as for work outside a request.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RequestContext {
    /// The request id, for [`Entry::request_id`]: the id that Loco made for
    /// the request, or `None` when there is none.
    pub request_id: Option<String>,
    /// The client address, for [`Entry::ip`]: the address that Loco's
    /// `remote_ip` middleware resolved (ADR 0023 §2), always in full, or
    /// `None` when it resolved none. Only sign-in and account entries may
    /// hold it, so a content entry leaves it out.
    pub ip: Option<IpAddr>,
}

/// Appends one entry to the activity log and returns the stored row.
///
/// - `db`: the transaction of the change the entry records, so that both
///   commit or roll back together (ADR 0011 §5). Only an entry that records
///   no data change, such as a failed sign-in, is written on a transaction of
///   its own.
/// - `actor`: who did it; [`Actor::User`] needs the id of an existing
///   account.
/// - `entry`: what happened, to what, in which request.
///
/// `occurred_at` is left to the column default, the start of the
/// transaction on PostgreSQL's clock (research: DECISIONS R15, D90); the
/// returned row holds it.
///
/// # Errors
///
/// - [`ModelError::Any`] holding a
///   [`crate::domain::activity::EntryError`] when the entry breaks a
///   rule of [`check_entry`]; nothing is written then.
/// - [`ModelError::DbErr`] when the insert fails, for example for a user id
///   that names no account (`activity_log_actor_id_fkey`). The table's
///   CHECKs repeat the rules of [`check_entry`] that keep personal data out,
///   but an entry that passes [`check_entry`] also passes them.
pub async fn record<C>(db: &C, actor: Actor, entry: Entry) -> ModelResult<Model>
where
    C: ConnectionTrait,
{
    check_entry(&entry.shape()).map_err(ModelError::wrap)?;
    let entity = entry.entity;
    let row = ActiveModel {
        actor_id: ActiveValue::Set(actor.user_id()),
        actor_kind: ActiveValue::Set(actor.kind().to_owned()),
        action: ActiveValue::Set(entry.action.as_str().to_owned()),
        entity_type: ActiveValue::Set(entity.map(|entity| entity.entity_type.to_owned())),
        entity_id: ActiveValue::Set(entity.and_then(|entity| entity.entity_id)),
        revision_id: ActiveValue::Set(entry.revision_id),
        label: ActiveValue::Set(entry.label),
        details: ActiveValue::Set(entry.details.map(Value::Object)),
        request_id: ActiveValue::Set(entry.request_id),
        // A single address becomes a host network (/32 or /128): `inet`
        // stores an address with its prefix length, and `host(ip)` gives the
        // address back.
        ip: ActiveValue::Set(entry.ip.map(IpNetwork::from)),
        // `id` and `occurred_at` stay unset, so the INSERT leaves them out
        // and the database fills them in.
        ..Default::default()
    };
    Ok(row.insert(db).await?)
}

/// Marks `txn` as a permanent-delete transaction (ADR 0011 §5, §6): the
/// only kind in which the `activity_log` trigger lets an `UPDATE` through,
/// and then only one that sets `ip` to NULL, and in which the `revisions`
/// trigger lets a `DELETE` through.
///
/// - `txn`: the outermost transaction of the permanent delete. A
///   transaction, not a connection: the flag is set with `SET LOCAL`, so it
///   ends with the transaction, also when it rolls back, and never stays on
///   the pooled connection. (Outside a transaction block PostgreSQL would
///   ignore `SET LOCAL` with a warning.)
///
/// **Set it on the outermost transaction.** A Sea-ORM nested transaction
/// (`txn.begin()`) is a savepoint, and PostgreSQL ties a `SET LOCAL` to the
/// whole transaction, not to the savepoint: committing the nested
/// transaction (`RELEASE SAVEPOINT`) keeps the flag on until the outermost
/// transaction ends, so the work after it in that transaction runs with the
/// flag too. Only rolling the nested transaction back undoes it. The model
/// test `a_flag_set_in_a_savepoint_lasts_until_the_outer_transaction_ends`
/// pins this.
///
/// Only a permanent delete calls this (ADR 0011 §6): the purge of a record,
/// which deletes the record's revisions with it, and the anonymisation of a
/// user, which deletes the revisions of the account record and clears the
/// address of that user's own sign-in and account entries. Both delete the
/// revisions with [`super::revisions::delete_for_record`], after they have
/// written the record: it locks the record's row before it deletes, so a
/// save of the record that is still running cannot leave a revision behind.
/// The flag lets no `DELETE` or `TRUNCATE` of `activity_log` through, and
/// no `UPDATE` or `TRUNCATE` of `revisions`.
///
/// # Errors
///
/// Returns [`ModelError::DbErr`] when the statement fails.
pub async fn with_permanent_delete_flag(txn: &DatabaseTransaction) -> ModelResult<()> {
    txn.execute_unprepared(&format!("SET LOCAL {PERMANENT_DELETE_FLAG} = 'on'"))
        .await?;
    Ok(())
}

/// Whether the activity log holds an `import` entry: whether the legacy
/// import has committed into this database.
///
/// - `db`: the connection or transaction to read on.
///
/// The import writes one `import` entry per table, all with its run's
/// commit (data-migration.md §5.4); a dry run rolls them back. Only the
/// release-1 seed writes that action too, and never before the import: it asks
/// for the import's own entries first
/// (`crate::domain::release1_seed::check_imported`, ADR 0142), so its entries
/// change no answer. The log is append-only (ADR 0011 §5), so the
/// answer never turns back to `false`. The account-creation task asks it
/// before it creates an account where its pre-import guard is on
/// (`crate::domain::create_account::ImportGuard`; `AGENTS.md`, "The
/// pre-import invariant"), and any `import` entry answers `true` for it. So
/// does the 30-day clean-up of the media trash, before it deletes an item
/// that no entry lists (`crate::domain::media_trash::leftover_step`).
/// The `orphan_sweep` task guards its folders per table instead
/// ([`imported_tables`]; research: DECISIONS R65 (D298)), and asks this
/// only for what its error advises: an import that has committed will not
/// run again on the database (data-migration.md §4.2;
/// `crate::domain::orphan_sweep::ImportHistory`).
///
/// # Errors
///
/// [`ModelError::DbErr`] when the query fails.
pub async fn has_import_entry<C>(db: &C) -> ModelResult<bool>
where
    C: ConnectionTrait,
{
    let found = Entity::find()
        .filter(Column::Action.eq(Action::Import.as_str()))
        .one(db)
        .await?;
    Ok(found.is_some())
}

/// Which of `tables` the legacy import has written into this database:
/// those for which the activity log holds the entry that the import's table
/// writer records for a table (`tasks::import_mysql::writer`, its
/// `record_entry`; data-migration.md §5.4).
///
/// - `db`: the connection or transaction to read on.
/// - `tables`: the table names to ask about, such as the owner tables of
///   the file-owner registry (`crate::domain::orphan_sweep::owner_tables`).
///
/// That entry, and only that one, has the action `import`, the `import`
/// actor (`actor_kind` `import`, no `actor_id`), the name of the table it
/// wrote as `entity_type` (for an entity table its snapshot type's
/// `RevisionSnapshot::ENTITY_TYPE`, which is also the `FileOwner::entity` of
/// the table's owned columns), and no `entity_id`. The writer records it for
/// every table that its run steps through, also for one without rows, with
/// the run's commit; a dry run rolls it back. An `import` entry of another
/// table, of a record, or by another actor answers nothing here.
///
/// The release-1 seed writes an entry of the same form for each of the three
/// tables that it fills, `crate::domain::release1_seed::SEEDED_TABLES`, none of
/// which the import writes. So for those tables the answer is about the seed,
/// and for every other one about the import (ADR 0142).
///
/// One statement, which reads the distinct `entity_type` of the matching
/// entries and nothing else of them: never their details. An empty `tables`
/// reads nothing. The `orphan_sweep` task asks it which owner tables have
/// their entry, and sweeps a folder only once all of its owner tables have
/// (`crate::domain::orphan_sweep::sweep_plan`; research: DECISIONS R65
/// (D298)).
///
/// # Errors
///
/// [`ModelError::DbErr`] when the query fails.
pub async fn imported_tables<C>(db: &C, tables: &[&str]) -> ModelResult<BTreeSet<String>>
where
    C: ConnectionTrait,
{
    if tables.is_empty() {
        return Ok(BTreeSet::new());
    }
    let found: Vec<Option<String>> = imported_tables_query(tables).into_tuple().all(db).await?;
    // `entity_type` is nullable, but the filter keeps only named tables.
    Ok(found.into_iter().flatten().collect())
}

/// The one statement of [`imported_tables`]: the distinct `entity_type` of
/// the writer's `import` entries about any of `tables`, and no other column.
/// It filters on the leading columns of the table's
/// `(entity_type, entity_id, occurred_at)` index.
///
/// - `tables`: the table names to ask about; not empty.
fn imported_tables_query(tables: &[&str]) -> Select<Entity> {
    Entity::find()
        .select_only()
        .column(Column::EntityType)
        .distinct()
        .filter(Column::Action.eq(Action::Import.as_str()))
        .filter(Column::ActorKind.eq(Actor::Import.kind()))
        .filter(Column::ActorId.is_null())
        .filter(Column::EntityId.is_null())
        .filter(Column::EntityType.is_in(tables.iter().copied()))
}

/// How many entries the log holds about `table`: about the table as a whole
/// and about its records, whoever wrote them.
///
/// - `db`: the connection or transaction to read on.
/// - `table`: the table's name, which the entries hold as `entity_type`.
///
/// Every write of an admin-editable entity records an entry in its own
/// transaction, and no entry goes again (ADR 0011 §5, §7). So `0` says that
/// nobody has ever written a record of `table` through the models, and an
/// unchanged number that nobody has since. The release-1 seed asks it to tell
/// its own rows from an editor's work (`crate::domain::release1_seed::plan`).
///
/// # Errors
///
/// [`ModelError::DbErr`] when the query fails.
pub async fn count_about<C>(db: &C, table: &str) -> ModelResult<u64>
where
    C: ConnectionTrait,
{
    Ok(Entity::find()
        .filter(Column::EntityType.eq(table))
        .count(db)
        .await?)
}

/// The edits of the last days by person, in one row for each person, with how
/// many people there are (`crate::domain::dashboard`, "What an edit is").
///
/// `entries` are the edits' entries, each with whether it is an upload of a
/// record's image: an update that changed one column of the file-owner registry
/// and nothing else (`FILE_OWNERS`). `counted` has one row for each edit:
///
/// - each request, its uploads of images aside, because one request is one
///   edit; an entry without a request id stands for itself, under a text that
///   no request id has;
/// - each record of which a person changed nothing but images on a Budapest day.
///   With any other entry about it, the images belong to that one.
///
/// `latest` is an instant of the request, or of the day, and tells whether the
/// shorter period has it too: both periods begin at a Budapest midnight, so none
/// cuts a day in two. `activity_log_occurred_at_idx` serves the range. What the
/// system and the importer did has no actor, so the join leaves it out.
///
/// `$1` and `$2` are where the longer and the shorter period begin, `$3` is
/// where both end, `$4` the actions that are edits, `$5` the entity type that
/// is left out, `$6` the number of rows, and `$7` and `$8` the entities and the
/// columns of the images, pair by pair.
const EDITS_PER_USER: &str = "WITH entries AS (\
         SELECT id, actor_id, occurred_at, request_id, entity_type, entity_id, \
             (action = 'update' AND (entity_type, details->'changed_fields') IN (\
                 SELECT entity, jsonb_build_array(member) \
                 FROM UNNEST($7::text[], $8::text[]) AS owned (entity, member)\
             )) IS TRUE AS image_only \
         FROM activity_log \
         WHERE occurred_at >= $1 AND occurred_at < $3 \
         AND action = ANY($4) \
         AND entity_type IS DISTINCT FROM $5\
     ) \
     SELECT users.id, users.name, \
         users.active AND users.deleted_at IS NULL AS active, \
         edits.long, edits.short, COUNT(*) OVER () AS people \
     FROM (\
         SELECT actor_id, COUNT(*) AS long, \
             COUNT(*) FILTER (WHERE latest >= $2) AS short \
         FROM (\
             SELECT actor_id, MAX(occurred_at) AS latest \
             FROM entries \
             WHERE NOT image_only \
             GROUP BY actor_id, COALESCE(request_id, '#' || id) \
             UNION ALL \
             SELECT actor_id, MAX(occurred_at) AS latest \
             FROM entries \
             GROUP BY actor_id, entity_type, entity_id, \
                 (occurred_at AT TIME ZONE 'Europe/Budapest')::date \
             HAVING BOOL_AND(image_only)\
         ) AS counted \
         GROUP BY actor_id\
     ) AS edits \
     JOIN users ON users.id = edits.actor_id \
     ORDER BY edits.long DESC, edits.short DESC, users.name COLLATE hu_icu, users.id \
     LIMIT $6";

/// One row of [`EDITS_PER_USER`].
#[derive(Debug, FromQueryResult)]
struct EditorRow {
    /// `users.id`.
    id: i64,
    /// `users.name`, whatever the account's state: an anonymised account
    /// carries its placeholder there (`super::users`).
    name: String,
    /// Whether the account is active and not in the trash.
    active: bool,
    /// The person's edits in the longer period.
    long: i64,
    /// Those of them in the shorter one.
    short: i64,
    /// How many people have an edit in the longer period.
    people: i64,
}

/// How often each person changed the site's content in the last days, those
/// with the most edits first (ADR 0019 §6): by the longer period, then by the
/// shorter one, then by name in the Hungarian alphabet (ADR 0020 §4), then by
/// id, so that the order never depends on the database's plan.
///
/// - `db`: the connection or transaction to read with; one statement reads
///   the rows and their number.
/// - `periods`: the days to count, from the app clock's "now".
///
/// Everybody with an edit is named, also when the account is deactivated or in
/// the trash since, as the activity log names them; a person without one is
/// left out.
///
/// # Errors
///
/// A database error.
pub async fn edits_per_user<C>(db: &C, periods: EditPeriods) -> ModelResult<EditsPerUser>
where
    C: ConnectionTrait,
{
    let actions: Vec<String> = edit_action_names().into_iter().map(Into::into).collect();
    let (image_entities, image_columns): (Vec<String>, Vec<String>) = FILE_OWNERS
        .iter()
        .map(|owner| (owner.entity.to_owned(), owner.column.to_owned()))
        .unzip();
    let rows = EditorRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        EDITS_PER_USER,
        [
            periods.long.from().into(),
            periods.short.from().into(),
            periods.long.until().into(),
            actions.into(),
            ACCOUNTS.into(),
            i64::try_from(EDITOR_ROWS).unwrap_or(i64::MAX).into(),
            image_entities.into(),
            image_columns.into(),
        ],
    ))
    .all(db)
    .await?;
    // No row at all means that nobody edited, and nobody is left over.
    let people = rows.first().map_or(0, |row| row.people);
    let rows: Vec<UserEdits> = rows
        .into_iter()
        .map(|row| UserEdits {
            id: row.id,
            name: row.name,
            active: row.active,
            long: row.long,
            short: row.short,
        })
        .collect();
    let named = i64::try_from(rows.len()).unwrap_or(i64::MAX);
    Ok(EditsPerUser {
        rows,
        others: people.saturating_sub(named),
    })
}

impl Model {
    /// Who did it, read back from `actor_kind` and `actor_id`.
    ///
    /// # Errors
    ///
    /// Returns [`StoredActorError`] for columns that name no actor, which
    /// the table's CHECKs never let through.
    pub fn actor(&self) -> Result<Actor, StoredActorError> {
        Actor::from_stored(&self.actor_kind, self.actor_id)
    }

    /// What happened, read back from `action`.
    ///
    /// # Errors
    ///
    /// Returns [`UnknownAction`] for a name that is not an [`Action`], which
    /// the table's CHECK never lets through.
    pub fn action(&self) -> Result<Action, UnknownAction> {
        self.action.parse()
    }

    /// The client address the entry holds, if any.
    #[must_use]
    pub fn client_address(&self) -> Option<IpAddr> {
        self.ip.map(|network| network.ip())
    }
}

#[cfg(test)]
mod tests {
    use sea_orm::{DbBackend, QueryTrait};

    use super::*;

    /// The finder reads the one column it needs, once per table, and only
    /// of the entries that the import's table writer records: never their
    /// details or any other column. What it answers is
    /// `tests/models/activity_log.rs`'s.
    #[test]
    fn imported_tables_reads_only_the_distinct_table_names_of_the_writer_s_entries() {
        let sql = imported_tables_query(&["authors", "posts"])
            .build(DbBackend::Postgres)
            .to_string();
        assert_eq!(
            sql,
            r#"SELECT DISTINCT "activity_log"."entity_type" FROM "activity_log" WHERE "activity_log"."action" = 'import' AND "activity_log"."actor_kind" = 'import' AND "activity_log"."actor_id" IS NULL AND "activity_log"."entity_id" IS NULL AND "activity_log"."entity_type" IN ('authors', 'posts')"#
        );
    }
}
