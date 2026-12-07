//! The labels step (docs/design/data-migration.md §6.2): `labels` from the
//! legacy `posts_labels`, with `created_at` and `updated_at` set to
//! `snapshot_at`, because the legacy table has no timestamps (§5.2).
//!
//! The rules of a label are pure (`domain::import_mysql::labels`); the
//! writing is the shared [`TableWriter`]'s. D8, which merges the legacy
//! duplicate names, is not resolved yet. Until its rule comes, the live-name
//! index refuses a label whose name equals an earlier one's apart from case,
//! which stops `apply` and is listed by a dry run; labels of a D8 group whose
//! names differ in an accent are all imported, because the index tells them
//! apart (§8.1).

use loco_rs::{Error, Result};
use sea_orm::ActiveValue::Set;
use sqlx::mysql::MySqlRow;

use super::{
    row::LegacyRow,
    writer::{EntityRow, EntityTable, TableWriter},
};
use crate::{
    domain::import_mysql::{
        labels::{LEGACY_TABLE, LegacyLabel},
        source_tables::SourceTable,
        tables::{TableReport, TargetRule},
    },
    models::labels,
};

/// The columns of `posts_labels` that the step reads, all of them.
pub const COLUMNS: [&str; 3] = ["id", "name", "color"];

/// Decodes the rows of `posts_labels`.
///
/// - `rows`: the rows, with [`COLUMNS`].
///
/// # Errors
///
/// The first value that breaks a global rule (data-migration.md §5.3), naming
/// the row and the column.
pub fn decode(rows: &[MySqlRow]) -> Result<Vec<LegacyLabel>> {
    let table = SourceTable::from_name(LEGACY_TABLE).map_err(Error::msg)?;
    rows.iter()
        .map(|row| {
            let row = LegacyRow::new(table, row, &["id"])?;
            Ok(LegacyLabel {
                id: row.id("id")?,
                name: row.text("name")?,
                color: row.text("color")?,
            })
        })
        .collect()
}

/// Writes the legacy labels into `labels`.
///
/// - `writer`: the run's table writer.
/// - `legacy`: every row of `posts_labels`, in id order ([`decode`]).
/// - `reports`: the run's table reports, which gain the one of `labels`, also
///   when the step fails.
///
/// # Errors
///
/// Every error of [`TableWriter::write`].
pub async fn import(
    writer: &TableWriter<'_>,
    legacy: &[LegacyLabel],
    reports: &mut Vec<TableReport>,
) -> Result<()> {
    let source = SourceTable::from_name(LEGACY_TABLE).map_err(Error::msg)?;
    let mut table = EntityTable::new(source);
    let snapshot_at = writer.snapshot_at.fixed_offset();
    for label in legacy {
        match label.check() {
            Ok(exempted) => {
                table.exempted.extend(exempted);
                table.add(EntityRow {
                    id: label.id,
                    row: labels::ActiveModel {
                        id: Set(label.id.get().into()),
                        name: Set(label.name.clone()),
                        color: Set(label.color.clone()),
                        created_at: Set(snapshot_at),
                        updated_at: Set(snapshot_at),
                        created_by: Set(None),
                        updated_by: Set(None),
                        deleted_at: Set(None),
                        deleted_by: Set(None),
                    },
                    snapshot: label.revision_snapshot(),
                });
            }
            Err(refused) => table.refuse(label.id, TargetRule::Field(refused)),
        }
    }
    writer.write(table, reports).await
}
