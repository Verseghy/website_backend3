//! The database side of the `content_normalize` task (editor.md §8.3,
//! data-migration.md §7.3): it reads every stored body of `posts` and
//! `pages` in bounded batches, writes a new tag or a new body only while the
//! row is still the one it read, and records what it wrote (ADR 0011 §4,
//! §5). A model module without an entity (ADR 0008 rule 5), because it works
//! on both tables.
//!
//! - **The reads** ([`read_batch`]): the rows with a body, live or in the
//!   trash, by id, at most [`ReadBatches::TASK`] rows and bytes at a time,
//!   as `rebuild_search_text` reads the posts (`super::content`), so a few
//!   large bodies never fill the pod's memory. A trashed row counts, because
//!   a restore brings it back as it is stored. `export_rich_text_bodies`
//!   reads the same way, the rows without a body too
//!   ([`read_batch_of_every_row`]).
//! - **The writes** ([`retag`], [`rewrite`]): each is a compare-and-set on
//!   the row's `updated_at` and its bytes as [`read_batch`] read them. An
//!   admin save of the row that commits before it, or holds the row's lock
//!   while it waits, changes `updated_at`, so the write finds no row and
//!   leaves the save's body as it is; the next run looks at that body again.
//!   A write outside the write service that changed only the bytes is caught
//!   by the second comparison. Nothing is locked between the read and the
//!   write: the task holds no transaction over the normaliser's seconds.
//! - **The tags** come from the content write service's own type
//!   ([`StoredContent`]): the new body, or the read bytes when they are
//!   already at the fixed point, with its tag for the row
//!   (`StoredContent::post_columns`, `StoredContent::page_columns`,
//!   `StoredContent::tag`), as every write of a body gets it (ADR 0013 §6).
//! - **The history**: a new body is an `update` by the system, with its
//!   revision and its entry in the transaction that writes it, `updated_at`
//!   from PostgreSQL's clock and `updated_by` NULL (ADR 0011 §2, §4); its
//!   entry's details are the caller's (`domain::content_normalize::rewrite_details`).
//!   A new tag alone is no change of the record: no revision, `updated_at`
//!   and `updated_by` stay, and one entry per table and run, about the
//!   table, counts these rows ([`record_retags`]).

use std::num::NonZeroU64;

use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{
    ActiveValue, ColumnTrait, Condition, ConnectionTrait, DatabaseConnection, EntityTrait,
    FromQueryResult, QueryFilter, QueryOrder, QuerySelect, TransactionTrait,
    prelude::DateTimeWithTimeZone, sea_query::Expr,
};
use serde_json::{Map, Value};

use super::{
    _entities::{pages, posts},
    activity_log::{self, EntityRef, Entry},
    content::StoredContent,
    revisions::{self, Save, Saved},
};
use crate::domain::{
    activity::{Action, Actor},
    revision::Reason,
    rich_text::{
        POLICY_VERSION,
        integrity::{ContentEntity, StoredBody},
        search_text::posts_within_bytes,
    },
};

/// How many rows, and how many bytes of their bodies, one read of
/// [`read_batch`] takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadBatches {
    /// The most rows that one batch reads.
    pub rows: NonZeroU64,
    /// The most bytes of `content` that one batch reads
    /// (`posts_within_bytes`); its first row is read whatever its size.
    pub bytes: u64,
}

impl ReadBatches {
    /// The task's batches: 100 rows and 16 MiB, as `rebuild_search_text`
    /// reads (`super::content::SearchTextBatches::TASK`). A batch of the
    /// usual bodies, a few KiB each, is 100 rows; one of the largest that the
    /// write service stores is a single row.
    pub const TASK: Self = Self {
        rows: NonZeroU64::new(100).expect("positive"),
        bytes: 16 * 1024 * 1024,
    };
}

/// A stored body as the task reads it: the columns that
/// `crate::domain::rich_text::integrity::verify` reads, and the `updated_at`
/// that the write compares.
#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult)]
pub struct StoredRow {
    /// The row's id.
    pub id: i64,
    /// Its body, never `None` in what [`read_batch`] returns, which reads no
    /// NULL body.
    pub content: Option<String>,
    /// Its `content_policy`.
    pub content_policy: Option<String>,
    /// Its `content_mac`.
    pub content_mac: Option<String>,
    /// Its `updated_at` as read, which [`retag`] and [`rewrite`] compare.
    pub updated_at: DateTimeWithTimeZone,
}

impl StoredRow {
    /// The body with what its tag binds, for `integrity::verify`.
    ///
    /// - `entity`: the table that the row was read from.
    #[must_use]
    pub fn stored_body(&self, entity: ContentEntity) -> StoredBody<'_> {
        StoredBody {
            entity,
            id: self.id,
            content: self.content.as_deref(),
            policy: self.content_policy.as_deref(),
            mac: self.content_mac.as_deref(),
        }
    }
}

/// The rows of `entity` with a body and an id above `after`, by id: as many
/// as `batches` allows, and at least one while there is one.
///
/// - `db`: the application's pool.
/// - `entity`: the table.
/// - `after`: the id of the last row of the batch before, or `i64::MIN`
///   for the first.
/// - `batches`: the bound on the rows and the bytes ([`ReadBatches::TASK`]
///   for the task).
///
/// It reads the sizes of the next rows first: `octet_length` gives a
/// value's stored size from its header, without reading a value that
/// PostgreSQL keeps out of line, so the first read stays small whatever the
/// bodies hold. An empty answer means that no row is left.
///
/// # Errors
///
/// [`ModelError::DbErr`] when a query fails.
pub async fn read_batch(
    db: &impl ConnectionTrait,
    entity: ContentEntity,
    after: i64,
    batches: ReadBatches,
) -> ModelResult<Vec<StoredRow>> {
    read_entity(db, entity, after, batches, Rows::WithBody).await
}

/// The rows of `entity` with an id above `after`, by id, those without a
/// body included, whose `content` is then `None`; otherwise as
/// [`read_batch`]. `export_rich_text_bodies` reads with it, because its file
/// has a line for every row (editor.md §13.4).
///
/// - `db`: the export's transaction, whose snapshot every batch reads.
/// - `entity`, `after`, `batches`: as for [`read_batch`].
///
/// # Errors
///
/// [`ModelError::DbErr`] when a query fails.
pub async fn read_batch_of_every_row(
    db: &impl ConnectionTrait,
    entity: ContentEntity,
    after: i64,
    batches: ReadBatches,
) -> ModelResult<Vec<StoredRow>> {
    read_entity(db, entity, after, batches, Rows::Every).await
}

/// Which rows a batch reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rows {
    /// Those with a body.
    WithBody,
    /// Those without one too.
    Every,
}

/// [`read_batch`] of `rows`, with the columns of the table of `entity`.
///
/// - `db`, `entity`, `after`, `batches`: as for [`read_batch`].
/// - `rows`: which rows to read.
async fn read_entity(
    db: &impl ConnectionTrait,
    entity: ContentEntity,
    after: i64,
    batches: ReadBatches,
    rows: Rows,
) -> ModelResult<Vec<StoredRow>> {
    match entity {
        ContentEntity::Posts => {
            read_rows::<posts::Entity>(
                db,
                after,
                batches,
                rows,
                [
                    posts::Column::Id,
                    posts::Column::Content,
                    posts::Column::ContentPolicy,
                    posts::Column::ContentMac,
                    posts::Column::UpdatedAt,
                ],
            )
            .await
        }
        ContentEntity::Pages => {
            read_rows::<pages::Entity>(
                db,
                after,
                batches,
                rows,
                [
                    pages::Column::Id,
                    pages::Column::Content,
                    pages::Column::ContentPolicy,
                    pages::Column::ContentMac,
                    pages::Column::UpdatedAt,
                ],
            )
            .await
        }
    }
}

/// [`read_entity`] over the table of `E`.
///
/// - `db`, `after`, `batches`, `rows`: as for [`read_entity`].
/// - `columns`: the table's `id`, `content`, `content_policy`,
///   `content_mac` and `updated_at`, in that order, which [`StoredRow`]
///   reads by their names.
async fn read_rows<E>(
    db: &impl ConnectionTrait,
    after: i64,
    batches: ReadBatches,
    rows: Rows,
    columns: [E::Column; 5],
) -> ModelResult<Vec<StoredRow>>
where
    E: EntityTrait,
{
    let [id, content, ..] = columns;
    // `None` adds no condition.
    let with_body = (rows == Rows::WithBody).then(|| content.is_not_null());
    let sizes: Vec<(i64, i64)> = E::find()
        .select_only()
        .column(id)
        .column_as(
            Expr::cust("coalesce(octet_length(content), 0)::bigint"),
            "bytes",
        )
        .filter(Condition::all().add_option(with_body.clone()))
        .filter(id.gt(after))
        .order_by_asc(id)
        .limit(batches.rows.get())
        .into_tuple()
        .all(db)
        .await?;
    let bytes: Vec<u64> = sizes
        .iter()
        .map(|&(_, size)| u64::try_from(size).unwrap_or_default())
        .collect();
    let taken = posts_within_bytes(&bytes, batches.bytes);
    let Some(&(last, _)) = taken.checked_sub(1).and_then(|index| sizes.get(index)) else {
        return Ok(Vec::new());
    };
    // The rows up to the last one that fits; a row purged since the first
    // read is no longer there, and ids only grow, so no other comes in
    // between.
    Ok(E::find()
        .select_only()
        .columns(columns)
        .filter(Condition::all().add_option(with_body))
        .filter(id.gt(after))
        .filter(id.lte(last))
        .order_by_asc(id)
        .into_model::<StoredRow>()
        .all(db)
        .await?)
}

/// A write that was handed a body other than the one it was to compare:
/// a programming error of the caller, never of the data.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "content_normalize: the new tag of {entity} {id} was made for other bytes than the ones that \
     were read, or the row was read without a body; nothing was written"
)]
pub struct NotTheReadBody {
    /// The row's table.
    pub entity: &'static str,
    /// The row's id.
    pub id: i64,
}

/// Writes a new tag for the body of `row`, which is at the fixed point: the
/// current policy and `stored`'s tag for the row, and nothing else, so
/// `updated_at` and `updated_by` stay and no revision is written (editor.md
/// §8.3). Returns whether it wrote: `false` when the row changed after it
/// was read, or is gone.
///
/// - `db`: the application's pool; the write is a statement of its own.
/// - `entity`: the row's table.
/// - `row`: the row as [`read_batch`] read it.
/// - `stored`: `S(normalise(content))` with its tag for the row
///   (`ContentSanitising::renormalise`), whose bytes are the read ones.
///
/// # Errors
///
/// - [`ModelError::Any`] with [`NotTheReadBody`] when `stored` holds other
///   bytes than `row`, before any query;
/// - [`ModelError::DbErr`] when the `UPDATE` fails.
pub async fn retag(
    db: &DatabaseConnection,
    entity: ContentEntity,
    row: &StoredRow,
    stored: &StoredContent,
) -> ModelResult<bool> {
    let read = read_body(entity, row, Some(stored))?;
    let tag = stored.tag(entity, row.id);
    let rows_affected = match entity {
        ContentEntity::Posts => {
            posts::Entity::update_many()
                .set(posts::ActiveModel {
                    content_policy: ActiveValue::Set(Some(POLICY_VERSION.to_owned())),
                    content_mac: ActiveValue::Set(Some(tag)),
                    ..Default::default()
                })
                .filter(posts::Column::Id.eq(row.id))
                .filter(posts::Column::UpdatedAt.eq(row.updated_at))
                .filter(posts::Column::Content.eq(read))
                .exec(db)
                .await?
                .rows_affected
        }
        ContentEntity::Pages => {
            pages::Entity::update_many()
                .set(pages::ActiveModel {
                    content_policy: ActiveValue::Set(Some(POLICY_VERSION.to_owned())),
                    content_mac: ActiveValue::Set(Some(tag)),
                    ..Default::default()
                })
                .filter(pages::Column::Id.eq(row.id))
                .filter(pages::Column::UpdatedAt.eq(row.updated_at))
                .filter(pages::Column::Content.eq(read))
                .exec(db)
                .await?
                .rows_affected
        }
    };
    Ok(rows_affected == 1)
}

/// Writes `stored` over the body of `row`, which is off the fixed point,
/// with its revision and its `update` entry by the system, in one
/// transaction (editor.md §8.3, ADR 0011 §4, §5): `content`, its policy and
/// its tag, for a post its search text, `updated_at` from PostgreSQL's clock
/// and `updated_by` NULL. Returns the revision, or `None` when the row
/// changed after it was read, or is gone, and nothing was written.
///
/// - `db`: the application's pool.
/// - `entity`: the row's table.
/// - `row`: the row as [`read_batch`] read it.
/// - `stored`: `S(normalise(content))` with its tag for the row
///   (`ContentSanitising::renormalise`).
/// - `details`: the entry's details beside its changed field names
///   (`domain::content_normalize::rewrite_details`): the SHA-256 of the
///   replaced bytes and the rule counts, never the bytes.
///
/// The record's label in the entry is its title, as every save of a post or
/// a page labels it (ADR 0011 §5). A trashed row is rewritten as a live one:
/// its revision is its history, which a restore brings back.
///
/// # Errors
///
/// - [`ModelError::Any`] with [`NotTheReadBody`] when `row` was read
///   without a body, before any query;
/// - the errors of `revisions::record_save`, and [`ModelError::DbErr`] when
///   a statement fails; the transaction is then rolled back, so the body is
///   written with its revision and its entry or not at all.
pub async fn rewrite(
    db: &DatabaseConnection,
    entity: ContentEntity,
    row: &StoredRow,
    stored: &StoredContent,
    details: Map<String, Value>,
) -> ModelResult<Option<Saved>> {
    let read = read_body(entity, row, None)?;
    let txn = db.begin().await?;
    let saved = match entity {
        ContentEntity::Posts => {
            let columns = stored.post_columns(
                row.id,
                posts::ActiveModel {
                    updated_by: ActiveValue::Set(None),
                    ..Default::default()
                },
            );
            let written = posts::Entity::update_many()
                .set(columns)
                .col_expr(posts::Column::UpdatedAt, Expr::current_timestamp())
                .filter(posts::Column::Id.eq(row.id))
                .filter(posts::Column::UpdatedAt.eq(row.updated_at))
                .filter(posts::Column::Content.eq(read))
                .exec_with_returning(&txn)
                .await?
                .into_iter()
                .next();
            let Some(post) = written else {
                txn.rollback().await?;
                return Ok(None);
            };
            let snapshot = post.revision_snapshot(&txn).await?;
            let save = Save {
                label: Some(post.title.clone()),
                details: Some(details),
                ..Save::new(row.id, Reason::Update, &snapshot)
            };
            revisions::record_save(&txn, Actor::System, save).await?
        }
        ContentEntity::Pages => {
            let columns = stored.page_columns(
                row.id,
                pages::ActiveModel {
                    updated_by: ActiveValue::Set(None),
                    ..Default::default()
                },
            );
            let written = pages::Entity::update_many()
                .set(columns)
                .col_expr(pages::Column::UpdatedAt, Expr::current_timestamp())
                .filter(pages::Column::Id.eq(row.id))
                .filter(pages::Column::UpdatedAt.eq(row.updated_at))
                .filter(pages::Column::Content.eq(read))
                .exec_with_returning(&txn)
                .await?
                .into_iter()
                .next();
            let Some(page) = written else {
                txn.rollback().await?;
                return Ok(None);
            };
            let snapshot = page.revision_snapshot();
            let save = Save {
                label: Some(page.title.clone()),
                details: Some(details),
                ..Save::new(row.id, Reason::Update, &snapshot)
            };
            revisions::record_save(&txn, Actor::System, save).await?
        }
    };
    txn.commit().await?;
    Ok(Some(saved))
}

/// The body that `row` was read with, which a write compares; with
/// `stored`, also checked to be `stored`'s bytes.
///
/// - `entity`: the row's table, for the error.
/// - `row`: the row as read.
/// - `stored`: the body whose tag a retag writes, or `None` for a rewrite.
fn read_body<'a>(
    entity: ContentEntity,
    row: &'a StoredRow,
    stored: Option<&StoredContent>,
) -> ModelResult<&'a str> {
    match (row.content.as_deref(), stored) {
        (Some(read), None) => Ok(read),
        (Some(read), Some(stored)) if read == stored.html() => Ok(read),
        _ => Err(ModelError::wrap(NotTheReadBody {
            entity: entity.as_str(),
            id: row.id,
        })),
    }
}

/// Writes a run's entry for the rows of `entity` whose tag alone it rewrote
/// (editor.md §8.3): an `update` by the system about the whole table, with
/// the table's name as its `entity_type` and no `entity_id`, as the import's
/// entry of a table (data-migration.md §5.4), so that the activity log's
/// type filter finds it (research: DECISIONS R71 (D339)), and no label,
/// since it names no record. Its details count those rows
/// (`domain::content_normalize::retag_details`). The caller writes one per
/// table, and only for a table in which the run rewrote at least one tag,
/// so that a run that changes nothing writes no entry.
///
/// - `db`: the application's pool; the entry is a statement of its own,
///   after the new tags.
/// - `entity`: the table whose new tags the entry counts.
/// - `details`: the count.
///
/// # Errors
///
/// The errors of `activity_log::record`.
pub async fn record_retags(
    db: &DatabaseConnection,
    entity: ContentEntity,
    details: Map<String, Value>,
) -> ModelResult<activity_log::Model> {
    let entry = Entry {
        entity: Some(EntityRef::table(entity.as_str())),
        details: Some(details),
        ..Entry::new(Action::Update)
    };
    activity_log::record(db, Actor::System, entry).await
}
