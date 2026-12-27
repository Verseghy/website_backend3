//! The reads of the `export_activity` task: the first instant of the
//! activity log, the entries that the report lists, in bounded batches, and
//! the numbers of the others (ADR 0011 §5; `docs/design/cutover.md` §9.2).
//!
//! A model module without an entity of its own (ADR 0008 rule 5): the table is
//! [`super::activity_log`]'s, whose model reads whole rows. Nothing here
//! selects `label` or `ip`, so neither can reach the report, whatever the code
//! after it does (`crate::domain::activity_export` says why).
//!
//! Every function takes the connection to read on: the task's one `REPEATABLE
//! READ`, `READ ONLY` transaction, so that all batches see one log. A batch
//! goes on behind the last row of the one before (a keyset), so the memory
//! stays flat however long the log is. The entries of one transaction share
//! their instant, so the id is part of every order.

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{ConnectionTrait, DbBackend, FromQueryResult, Statement, Value};

use crate::domain::{
    activity::{Action, ActionGroup, Actor},
    activity_export::{Change, Counted, listed_actions},
    media_trash::{TRASH_ENTITY_TYPE, TRASH_STEPS},
};

/// One row of a batch.
#[derive(Debug, FromQueryResult)]
struct Row {
    /// `id`.
    id: i64,
    /// `occurred_at`.
    occurred_at: DateTime<Utc>,
    /// `actor_id`, which a user's entry always has.
    actor_id: i64,
    /// `action`.
    action: String,
    /// `entity_type`.
    entity_type: Option<String>,
    /// `entity_id`.
    entity_id: Option<i64>,
    /// `request_id`.
    request_id: Option<String>,
    /// `details`.
    details: Option<serde_json::Value>,
    /// The action of the next entry about the same item of the media trash.
    next_step: Option<String>,
}

impl TryFrom<Row> for Change {
    type Error = ModelError;

    fn try_from(row: Row) -> ModelResult<Self> {
        let action = |name: &str| name.parse::<Action>().map_err(ModelError::wrap);
        Ok(Self {
            entry: row.id,
            occurred_at: row.occurred_at,
            actor: row.actor_id,
            action: action(&row.action)?,
            entity_type: row.entity_type,
            entity_id: row.entity_id,
            request_id: row.request_id,
            details: row.details,
            next_step: row.next_step.as_deref().map(action).transpose()?,
        })
    }
}

/// `names` as the elements of an SQL list. They are the fixed names of
/// [`Action`], so nothing from outside reaches the statement.
fn quoted(actions: impl Iterator<Item = Action>) -> String {
    let names: Vec<String> = actions
        .map(|action| format!("'{}'", action.as_str()))
        .collect();
    names.join(", ")
}

/// The condition of a listed entry, on the alias `entry`; `$1` is the
/// instant.
fn listed() -> String {
    format!(
        "entry.occurred_at >= $1 AND entry.actor_kind = '{}' AND entry.action IN ({})",
        Actor::User(0).kind(),
        quoted(listed_actions())
    )
}

/// Reads one batch of listed entries.
///
/// - `db`: the transaction of the report.
/// - `narrowed`: the rest of the `WHERE`, with its `ORDER BY` and `LIMIT`.
/// - `values`: the bound values, the instant first.
///
/// # Errors
///
/// [`ModelError::DbErr`] when the query fails, and [`ModelError::Any`] for an
/// action that this release does not know, which the table's CHECK never lets
/// through.
async fn batch<C: ConnectionTrait>(
    db: &C,
    narrowed: &str,
    values: Vec<Value>,
) -> ModelResult<Vec<Change>> {
    // Whoever took the next step about an item, the 30-day clean-up of the
    // system included, it says where the item is now.
    let sql = format!(
        "SELECT entry.id, entry.occurred_at, entry.actor_id, entry.action, entry.entity_type, \
         entry.entity_id, entry.request_id, entry.details, \
         CASE WHEN entry.action = '{delete}' THEN (SELECT step.action FROM activity_log AS step \
         WHERE step.entity_type = '{TRASH_ENTITY_TYPE}' AND step.entity_id = entry.entity_id \
         AND step.action IN ({steps}) \
         AND (step.occurred_at, step.id) > (entry.occurred_at, entry.id) \
         ORDER BY step.occurred_at, step.id LIMIT 1) END AS next_step \
         FROM activity_log AS entry WHERE {listed} {narrowed}",
        delete = Action::MediaDelete.as_str(),
        steps = quoted(TRASH_STEPS.into_iter()),
        listed = listed(),
    );
    Row::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        sql,
        values,
    ))
    .all(db)
    .await?
    .into_iter()
    .map(Change::try_from)
    .collect()
}

/// The instant of the log's first entry, or `None` for an empty log. The log
/// is append-only (ADR 0011 §5), so the answer never changes once there is
/// one.
///
/// - `db`: the connection or transaction to read on.
///
/// # Errors
///
/// [`ModelError::DbErr`] when the query fails.
pub async fn first_instant<C: ConnectionTrait>(db: &C) -> ModelResult<Option<DateTime<Utc>>> {
    let sql = "SELECT min(occurred_at) FROM activity_log";
    let row = db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await?;
    Ok(row
        .map(|row| row.try_get_by_index::<Option<DateTime<Utc>>>(0))
        .transpose()?
        .flatten())
}

/// The next listed entries by time, whatever they are about: the lines of the
/// JSON file.
///
/// - `db`: the transaction of the report.
/// - `since`: the instant from which on an entry is listed, itself included.
/// - `last`: the last entry of the batch before, `None` for the first batch.
/// - `limit`: the most entries of one batch.
///
/// # Errors
///
/// As every batch: [`ModelError::DbErr`] when the query fails, and
/// [`ModelError::Any`] for an unknown action.
pub async fn by_time<C: ConnectionTrait>(
    db: &C,
    since: DateTime<Utc>,
    last: Option<&Change>,
    limit: u32,
) -> ModelResult<Vec<Change>> {
    let (at, id) = last.map_or((since, i64::MIN), |last| (last.occurred_at, last.entry));
    batch(
        db,
        "AND (entry.occurred_at, entry.id) > ($2, $3) \
         ORDER BY entry.occurred_at, entry.id LIMIT $4",
        vec![since.into(), at.into(), id.into(), i64::from(limit).into()],
    )
    .await
}

/// The next listed operations of the media library, the newest first: the
/// order in which they are undone.
///
/// - `db`, `since`, `last`, `limit`: as for [`by_time`].
///
/// # Errors
///
/// As [`by_time`].
pub async fn media_backwards<C: ConnectionTrait>(
    db: &C,
    since: DateTime<Utc>,
    last: Option<&Change>,
    limit: u32,
) -> ModelResult<Vec<Change>> {
    // The action tells a media operation: only those of the trash have an
    // `entity_type`.
    let media = quoted(listed_actions().filter(|action| action.group() == ActionGroup::Media));
    let mut values = vec![since.into(), i64::from(limit).into()];
    let behind = if let Some(last) = last {
        values.extend([last.occurred_at.into(), last.entry.into()]);
        "AND (entry.occurred_at, entry.id) < ($3, $4)"
    } else {
        ""
    };
    batch(
        db,
        &format!(
            "AND entry.action IN ({media}) {behind} \
             ORDER BY entry.occurred_at DESC, entry.id DESC LIMIT $2"
        ),
        values,
    )
    .await
}

/// The next listed entries about the records of one resource: the records by
/// id, and the entries of a record by time.
///
/// - `db`, `since`, `last`, `limit`: as for [`by_time`].
/// - `resource`: the `entity_type`, one of [`resources`].
///
/// # Errors
///
/// As [`by_time`].
pub async fn by_record<C: ConnectionTrait>(
    db: &C,
    since: DateTime<Utc>,
    resource: &str,
    last: Option<&Change>,
    limit: u32,
) -> ModelResult<Vec<Change>> {
    // An entry about a whole table has no id. It comes first.
    let (record, at, id) = last.map_or((i64::MIN, since, i64::MIN), |last| {
        (last.entity_id.unwrap_or(0), last.occurred_at, last.entry)
    });
    batch(
        db,
        "AND entry.entity_type = $2 \
         AND (COALESCE(entry.entity_id, 0), entry.occurred_at, entry.id) > ($3, $4, $5) \
         ORDER BY COALESCE(entry.entity_id, 0), entry.occurred_at, entry.id LIMIT $6",
        vec![
            since.into(),
            resource.into(),
            record.into(),
            at.into(),
            id.into(),
            i64::from(limit).into(),
        ],
    )
    .await
}

/// The resources that have a listed entry about a record, the items of the
/// media trash left out, which [`media_backwards`] reads.
///
/// - `db`, `since`: as for [`by_time`].
///
/// # Errors
///
/// [`ModelError::DbErr`] when the query fails.
pub async fn resources<C: ConnectionTrait>(
    db: &C,
    since: DateTime<Utc>,
) -> ModelResult<BTreeSet<String>> {
    let sql = format!(
        "SELECT DISTINCT entry.entity_type FROM activity_log AS entry WHERE {} \
         AND entry.entity_type <> '{TRASH_ENTITY_TYPE}'",
        listed()
    );
    let rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            sql,
            [since.into()],
        ))
        .await?;
    Ok(rows
        .iter()
        .map(|row| row.try_get_by_index(0))
        .collect::<Result<_, _>>()?)
}

/// How many entries are listed.
///
/// - `db`, `since`: as for [`by_time`].
///
/// # Errors
///
/// [`ModelError::DbErr`] when the query fails.
pub async fn count_listed<C: ConnectionTrait>(db: &C, since: DateTime<Utc>) -> ModelResult<u64> {
    let sql = format!(
        "SELECT count(*) FROM activity_log AS entry WHERE {}",
        listed()
    );
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            sql,
            [since.into()],
        ))
        .await?;
    let count: i64 = row.map_or(Ok(0), |row| row.try_get_by_index(0))?;
    Ok(count.unsigned_abs())
}

/// The numbers of every entry since the instant that is not listed, by who
/// wrote it, its resource and its action. With [`count_listed`] they are the
/// whole log since then, because the condition is the listed one's opposite.
///
/// - `db`, `since`: as for [`by_time`].
///
/// # Errors
///
/// [`ModelError::DbErr`] when the query fails.
pub async fn counted<C: ConnectionTrait>(
    db: &C,
    since: DateTime<Utc>,
) -> ModelResult<Vec<Counted>> {
    let sql = format!(
        "SELECT entry.actor_kind, entry.entity_type, entry.action, count(*) AS entries \
         FROM activity_log AS entry WHERE entry.occurred_at >= $1 AND NOT ({}) \
         GROUP BY entry.actor_kind, entry.entity_type, entry.action \
         ORDER BY entry.actor_kind, entry.entity_type, entry.action",
        listed()
    );
    let rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            sql,
            [since.into()],
        ))
        .await?;
    rows.iter()
        .map(|row| {
            Ok(Counted {
                actor_kind: row.try_get("", "actor_kind")?,
                entity_type: row.try_get("", "entity_type")?,
                action: row.try_get("", "action")?,
                entries: row.try_get("", "entries")?,
            })
        })
        .collect::<Result<_, sea_orm::DbErr>>()
        .map_err(ModelError::from)
}
