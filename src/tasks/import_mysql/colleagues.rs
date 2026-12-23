//! The colleagues step (docs/design/data-migration.md §6.5): `colleagues`
//! from the legacy `colleagues_data`, with `created_at` and `updated_at` set
//! to `snapshot_at`, because the legacy table has no timestamps (§5.2).
//!
//! The rules of a colleague are pure (`domain::import_mysql::colleagues`);
//! the writing, and the check that every photo exists under `storage_root`
//! (V7), are the shared [`TableWriter`]'s, which looks up the files of every
//! column of the file-owner registry, the colleagues' `image` among them. No
//! defect of data-migration.md §8 touches the table.

use loco_rs::{Error, Result};
use sea_orm::ActiveValue::Set;

use super::{
    row::{LegacyRow, source_rows},
    session::SourceRead,
    writer::{Decoded, EntityRow, EntityTable, TableWriter},
};
use crate::{
    domain::import_mysql::{
        colleagues::{DIGESTS, LEGACY_TABLE, LegacyColleague},
        report::ReportParts,
        source_tables::SourceTable,
    },
    models::colleagues,
};

/// The columns of `colleagues_data` that the step reads, all of them.
pub const COLUMNS: [&str; 8] = [
    "id", "name", "jobs", "subjects", "roles", "awards", "image", "category",
];

/// Decodes the rows of `colleagues_data`, in id order, with what the session
/// read of the table, which V1 and V2 compare `colleagues` with.
///
/// - `read`: what the source session read.
///
/// Every column but `id` admits NULL in the legacy schema, so each is read
/// with an `optional_` method; a NULL name or category refuses only its row
/// ([`import`]).
///
/// # Errors
///
/// The first value that breaks a global rule (data-migration.md §5.3), naming
/// the row and the column.
pub fn decode(read: &SourceRead) -> Result<Decoded<Vec<LegacyColleague>>> {
    let table = SourceTable::from_name(LEGACY_TABLE).map_err(Error::msg)?;
    let rows = read
        .colleagues
        .iter()
        .map(|row| {
            let row = LegacyRow::new(table, row, &["id"])?;
            Ok(LegacyColleague {
                id: row.id("id")?,
                name: row.optional_text("name")?,
                jobs: row.optional_text("jobs")?,
                subjects: row.optional_text("subjects")?,
                roles: row.optional_text("roles")?,
                awards: row.optional_text("awards")?,
                image: row.optional_text("image")?,
                category: row.optional_code("category")?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(Decoded {
        read: source_rows(table, &read.colleagues)?,
        rows,
    })
}

/// Writes the legacy colleagues into `colleagues`.
///
/// - `writer`: the run's table writer.
/// - `source`: the decoded source rows, with what the session read of the
///   table ([`decode`]).
/// - `parts`: the run's report, which gains the table report of
///   `colleagues`, also when the step fails.
///
/// A row that a rule of the target refuses (`LegacyColleague::import`) is
/// handed to the writer as refused, which stops `apply` there and leaves it
/// out of a dry run (ADR 0047 §2).
///
/// # Errors
///
/// Every error of [`TableWriter::write`]. A photo that is missing is only
/// recorded here, and fails the run at its end (`ReportParts::conclude`).
pub async fn import(
    writer: &TableWriter<'_>,
    source: &Decoded<Vec<LegacyColleague>>,
    parts: &mut ReportParts,
) -> Result<()> {
    let mut table = EntityTable::new(source.read.clone(), &DIGESTS);
    let snapshot_at = writer.snapshot_at.fixed_offset();
    for colleague in &source.rows {
        match colleague.import() {
            Ok((snapshot, exempted)) => {
                table.exempted.extend(exempted);
                let expected = colleague
                    .expected_cells(&snapshot, writer.snapshot_at)
                    .into();
                table.add(EntityRow {
                    id: colleague.id,
                    row: colleagues::ActiveModel {
                        id: Set(colleague.id.get().into()),
                        name: Set(snapshot.name.clone()),
                        jobs: Set(snapshot.jobs.clone()),
                        subjects: Set(snapshot.subjects.clone()),
                        roles: Set(snapshot.roles.clone()),
                        awards: Set(snapshot.awards.clone()),
                        image: Set(snapshot.image.clone()),
                        category: Set(snapshot.category.code()),
                        created_at: Set(snapshot_at),
                        updated_at: Set(snapshot_at),
                        created_by: Set(None),
                        updated_by: Set(None),
                        deleted_at: Set(None),
                        deleted_by: Set(None),
                    },
                    snapshot,
                    expected,
                });
            }
            Err(refused) => table.refuse(colleague.id, refused),
        }
    }
    writer.write(table, None, &mut parts.tables).await
}
