//! The events step (docs/design/data-migration.md §6.9): `events` from the
//! legacy `events_data`.
//!
//! The rules of an event are pure (`domain::import_mysql::events`): the start
//! and the end, Europe/Budapest wall times in the legacy table, convert to
//! instants by ADR 0010 point 6 (the repeated autumn hour takes summer time,
//! a skipped spring time refuses the row on its field), their seconds kept;
//! a blank description becomes NULL; the other values are copied verbatim.
//! The writing, V1 to V4 and V11, which compares every stored start, end and
//! audit instant, read back, with the legacy value, are the shared
//! [`TableWriter`]'s.
//!
//! A row that a rule of the target refuses (a blank title, a colour off the
//! pattern, a time that the spring change skips, and the table's CHECK
//! `events_ends_after_start` for an end before the start) stops `apply`,
//! naming the table, the row and the rule; a dry run lists it and goes on
//! without it (ADR 0047 §2). Events have no defect of §8 and name no file,
//! so the step runs no detector and V7 has nothing to look for.

use chrono::{DateTime, Utc};
use loco_rs::{Error, Result};
use sea_orm::ActiveValue::Set;

use super::{
    row::{LegacyRow, source_rows},
    session::SourceRead,
    writer::{Decoded, EntityRow, EntityTable, TableWriter, TimesPlan},
};
use crate::{
    domain::import_mysql::{
        events::{DIGESTS, LEGACY_TABLE, LegacyEvent, TIME_COLUMNS},
        report::ReportParts,
        source_tables::SourceTable,
        times::ExpectedTimes,
    },
    models::events,
};

/// The columns of `events_data` that the step reads, all of them.
pub const COLUMNS: [&str; 8] = [
    "id",
    "date_from",
    "date_to",
    "title",
    "description",
    "color",
    "created_at",
    "updated_at",
];

/// Decodes the rows of `events_data`, in id order, with what the session read
/// of the table, which V1 and V2 compare `events` with.
///
/// - `read`: what the source session read.
///
/// # Errors
///
/// The first value that breaks a global rule (data-migration.md §5.3), naming
/// the row and the column; a zero `DATETIME` counts as NULL in a column that
/// is `NOT NULL`.
pub fn decode(read: &SourceRead) -> Result<Decoded<Vec<LegacyEvent>>> {
    let table = SourceTable::from_name(LEGACY_TABLE).map_err(Error::msg)?;
    let rows = read
        .events
        .iter()
        .map(|row| {
            let row = LegacyRow::new(table, row, &["id"])?;
            Ok(LegacyEvent {
                id: row.id("id")?,
                title: row.text("title")?,
                description: row.optional_text("description")?,
                color: row.text("color")?,
                date_from: row.wall_datetime("date_from")?,
                date_to: row.wall_datetime("date_to")?,
                created_at: row.utc_datetime("created_at")?,
                updated_at: row.utc_datetime("updated_at")?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(Decoded {
        read: source_rows(table, &read.events)?,
        rows,
    })
}

/// Writes the legacy events into `events` and checks their values (V4) and
/// their times (V11).
///
/// - `writer`: the run's table writer.
/// - `source`: the decoded source rows, with what the session read of the
///   table ([`decode`]).
/// - `parts`: the run's report, which gains the table report of `events`,
///   also when the step fails.
///
/// # Errors
///
/// Every error of [`TableWriter::write`]: in `apply`, the first row that a
/// rule of the target refuses; in both modes, a failed V1 to V4 or V11.
pub async fn import(
    writer: &TableWriter<'_>,
    source: &Decoded<Vec<LegacyEvent>>,
    parts: &mut ReportParts,
) -> Result<()> {
    let mut table = EntityTable::new(source.read.clone(), &DIGESTS);
    let mut expected = ExpectedTimes::new(&TIME_COLUMNS);
    for event in &source.rows {
        let (imported, exempted) = match event.import() {
            Ok(imported) => imported,
            Err(refused) => {
                table.refuse(event.id, refused);
                continue;
            }
        };
        table.exempted.extend(exempted);
        expected
            .insert(event.id.get().into(), event.expected_times().to_vec())
            .map_err(Error::msg)?;
        table.add(EntityRow {
            id: event.id,
            row: events::ActiveModel {
                id: Set(event.id.get().into()),
                title: Set(imported.title.clone()),
                description: Set(imported.description.clone()),
                color: Set(imported.color.clone()),
                starts_at: Set(imported.starts_at.fixed_offset()),
                ends_at: Set(imported.ends_at.fixed_offset()),
                created_at: Set(event.created_at.fixed_offset()),
                updated_at: Set(event.updated_at.fixed_offset()),
                created_by: Set(None),
                updated_by: Set(None),
                deleted_at: Set(None),
                deleted_by: Set(None),
            },
            expected: event.expected_cells(&imported).into(),
            snapshot: imported,
        });
    }
    let times: TimesPlan<events::Model> = TimesPlan {
        expected,
        found: stored_times,
    };
    writer.write(table, Some(times), &mut parts.tables).await
}

/// The id of a row read back from `events`, and its instants in the order of
/// `TIME_COLUMNS`, for V11.
fn stored_times(row: &events::Model) -> (i64, Vec<DateTime<Utc>>) {
    (
        row.id,
        vec![
            row.starts_at.to_utc(),
            row.ends_at.to_utc(),
            row.created_at.to_utc(),
            row.updated_at.to_utc(),
        ],
    )
}
