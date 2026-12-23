//! The authors step (docs/design/data-migration.md §6.4): `authors` from the
//! legacy `posts_authors`, with `created_at` and `updated_at` set to
//! `snapshot_at`, because the legacy table has no timestamps (§5.2).
//!
//! The rules of an author are pure (`domain::import_mysql::authors`); the
//! writing, and the check that every photo exists under `storage_root` (V7),
//! are the shared [`TableWriter`]'s. The generic author that D2 may add comes
//! with the posts whose author is missing.

use loco_rs::{Error, Result};
use sea_orm::ActiveValue::Set;

use super::{
    row::{LegacyRow, source_rows},
    session::SourceRead,
    writer::{Decoded, EntityRow, EntityTable, TableWriter},
};
use crate::{
    domain::import_mysql::{
        authors::{DIGESTS, LEGACY_TABLE, LegacyAuthor},
        report::ReportParts,
        source_tables::SourceTable,
        tables::TargetRule,
    },
    models::authors,
};

/// The columns of `posts_authors` that the step reads, all of them.
pub const COLUMNS: [&str; 4] = ["id", "name", "description", "image"];

/// Decodes the rows of `posts_authors`, in id order, with what the session
/// read of the table, which V1 and V2 compare `authors` with.
///
/// - `read`: what the source session read.
///
/// # Errors
///
/// The first value that breaks a global rule (data-migration.md §5.3), naming
/// the row and the column.
pub fn decode(read: &SourceRead) -> Result<Decoded<Vec<LegacyAuthor>>> {
    let table = SourceTable::from_name(LEGACY_TABLE).map_err(Error::msg)?;
    let rows = read
        .authors
        .iter()
        .map(|row| {
            let row = LegacyRow::new(table, row, &["id"])?;
            Ok(LegacyAuthor {
                id: row.id("id")?,
                name: row.text("name")?,
                description: row.optional_text("description")?,
                image: row.optional_text("image")?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(Decoded {
        read: source_rows(table, &read.authors)?,
        rows,
    })
}

/// Writes the legacy authors into `authors`.
///
/// - `writer`: the run's table writer.
/// - `source`: the decoded source rows, with what the session read of the
///   table ([`decode`]).
/// - `parts`: the run's report, which gains the table report of `authors`,
///   also when the step fails.
///
/// # Errors
///
/// Every error of [`TableWriter::write`]. A photo that is missing is only
/// recorded here, and fails the run at its end (`ReportParts::conclude`).
pub async fn import(
    writer: &TableWriter<'_>,
    source: &Decoded<Vec<LegacyAuthor>>,
    parts: &mut ReportParts,
) -> Result<()> {
    let mut table = EntityTable::new(source.read.clone(), &DIGESTS);
    let snapshot_at = writer.snapshot_at.fixed_offset();
    for author in &source.rows {
        match author.check() {
            Ok(exempted) => {
                table.exempted.extend(exempted);
                let snapshot = author.revision_snapshot();
                table.add(EntityRow {
                    id: author.id,
                    row: authors::ActiveModel {
                        id: Set(author.id.get().into()),
                        name: Set(snapshot.name.clone()),
                        description: Set(snapshot.description.clone()),
                        image: Set(snapshot.image.clone()),
                        created_at: Set(snapshot_at),
                        updated_at: Set(snapshot_at),
                        created_by: Set(None),
                        updated_by: Set(None),
                        deleted_at: Set(None),
                        deleted_by: Set(None),
                    },
                    snapshot,
                    expected: author.expected_cells(writer.snapshot_at).into(),
                });
            }
            Err(refused) => table.refuse(author.id, TargetRule::Field(refused)),
        }
    }
    writer.write(table, None, &mut parts.tables).await
}
