//! The authors step (docs/design/data-migration.md §6.4): `authors` from the
//! legacy `posts_authors`, with `created_at` and `updated_at` set to
//! `snapshot_at`, because the legacy table has no timestamps (§5.2).
//!
//! The rules of an author are pure (`domain::import_mysql::authors`); the
//! writing, and the check that every photo exists under `storage_root` (V7),
//! are the shared [`TableWriter`]'s.
//!
//! **The generic author.** D2, which the task runs over the posts before this
//! step (`domain::import_mysql::published_posts`), may give a post the author
//! called `Szerkesztőség`. The step then looks for an author of exactly that
//! name in the source and adds one only if there is none
//! ([`EntityTable::create`]): the one row of the import without a legacy row.
//! It is written with the table, so it has a revision, is counted in the
//! table's activity entry, which names it under D2, and is there before
//! `posts` refers to it.

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use loco_rs::{Error, Result};
use sea_orm::ActiveValue::Set;

use super::{
    row::{LegacyRow, source_rows},
    session::SourceRead,
    writer::{Decoded, EntityRow, EntityTable, TableWriter},
};
use crate::{
    domain::{
        authors::AuthorRevision,
        import_mysql::{
            authors::{DIGESTS, ImportedAuthors, LEGACY_TABLE, LegacyAuthor, generic_author},
            defects::DefectId,
            report::ReportParts,
            source_tables::SourceTable,
            tables::TargetRule,
            values::RowKey,
        },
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

/// The row of `author`, its revision snapshot and what V4 expects of it.
///
/// - `author`: a legacy author, or the generic one that the import adds.
/// - `snapshot_at`: the run's argument, which both timestamps get.
fn author_row(
    author: &LegacyAuthor,
    snapshot_at: DateTime<Utc>,
) -> EntityRow<authors::ActiveModel, AuthorRevision> {
    let snapshot = author.revision_snapshot();
    EntityRow {
        id: author.id,
        row: authors::ActiveModel {
            id: Set(author.id.get().into()),
            name: Set(snapshot.name.clone()),
            description: Set(snapshot.description.clone()),
            image: Set(snapshot.image.clone()),
            created_at: Set(snapshot_at.fixed_offset()),
            updated_at: Set(snapshot_at.fixed_offset()),
            created_by: Set(None),
            updated_by: Set(None),
            deleted_at: Set(None),
            deleted_by: Set(None),
        },
        snapshot,
        expected: author.expected_cells(snapshot_at).into(),
    }
}

/// Writes the legacy authors into `authors`, with the generic author if a
/// post needs one that the source does not have, and returns who is there,
/// for the posts.
///
/// - `writer`: the run's table writer.
/// - `source`: the decoded source rows, with what the session read of the
///   table ([`decode`]).
/// - `needs_generic`: whether D2 gives a post the generic author
///   (`ChosenAuthors::needs_generic`).
/// - `parts`: the run's report, which gains the table report of `authors`,
///   also when the step fails.
///
/// # Errors
///
/// Every error of [`TableWriter::write`] and [`TableWriter::new_row_id`]. A
/// photo that is missing is only recorded here, and fails the run at its end
/// (`ReportParts::conclude`).
pub async fn import(
    writer: &TableWriter<'_>,
    source: &Decoded<Vec<LegacyAuthor>>,
    needs_generic: bool,
    parts: &mut ReportParts,
) -> Result<ImportedAuthors> {
    let mut table = EntityTable::new(source.read.clone(), &DIGESTS);
    for author in &source.rows {
        match author.check() {
            Ok(exempted) => {
                table.exempted.extend(exempted);
                table.add(author_row(author, writer.snapshot_at));
            }
            Err(refused) => table.refuse(author.id, TargetRule::Field(refused)),
        }
    }
    let generic = if needs_generic {
        Some(if let Some(existing) = generic_author(&source.rows) {
            existing
        } else {
            let added = LegacyAuthor::generic(writer.new_row_id(&source.read, DIGESTS.table)?);
            table.create(author_row(&added, writer.snapshot_at), DefectId::D2);
            added.id
        })
    } else {
        None
    };
    let first = parts.tables.len();
    writer.write(table, None, &mut parts.tables).await?;

    // The rows that a dry run left out: `apply` stopped at the first.
    let left_out: BTreeSet<&RowKey> = parts.tables[first..]
        .iter()
        .flat_map(|report| &report.refused)
        .map(|row| &row.key)
        .collect();
    let is_left_out = |id: &i64| left_out.contains(&RowKey::id(*id));
    let generic = generic.map(|id| i64::from(id.get()));
    let (mut refused, legacy): (BTreeSet<i64>, BTreeSet<i64>) =
        source.read.ids().iter().copied().partition(is_left_out);
    refused.extend(generic.filter(is_left_out));
    Ok(ImportedAuthors {
        legacy,
        refused,
        generic,
    })
}
