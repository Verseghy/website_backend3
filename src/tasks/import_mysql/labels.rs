//! The labels step (docs/design/data-migration.md §6.2): `labels` from the
//! legacy `posts_labels`, with `created_at` and `updated_at` set to
//! `snapshot_at`, because the legacy table has no timestamps (§5.2).
//!
//! The step first runs D8 (§8.1): the labels whose names are equal under the
//! legacy collation become one, as the resolution file says. It returns the
//! merge map ([`LabelMerges`]) for the `post_labels` step (§6.3), and its
//! report names every merged label with the one that is kept.
//!
//! The rules of a label and of D8 are pure (`domain::import_mysql::labels`);
//! the writing is the shared [`TableWriter`]'s. The live-name index still
//! refuses a label whose name equals another's apart from case, should D8
//! have told the two apart.

use std::num::NonZeroU32;

use loco_rs::{Error, Result};
use sea_orm::ActiveValue::Set;
use sqlx::mysql::MySqlRow;

use super::{
    row::{LegacyRow, Unread, decoded, source_rows},
    session::SourceRead,
    writer::{Decoded, EntityRow, EntityTable, TableWriter},
};
use crate::{
    domain::import_mysql::{
        defects::{DefectDetector, DefectId},
        labels::{
            DuplicateNames, GroupedLabel, LABEL_DIGESTS, LEGACY_LINK_TABLE, LEGACY_TABLE,
            LabelMerges, LegacyLabel, LegacyPostLabel, grouped_labels,
        },
        report::ReportParts,
        source_session::NAME_GROUP,
        source_tables::SourceTable,
        tables::TargetRule,
    },
    models::labels,
};

/// The columns of `posts_labels` that the step reads, all of them.
pub const COLUMNS: [&str; 3] = ["id", "name", "color"];

/// The columns of `posts_pivot_labels_data`, which are its primary key.
pub const LINK_COLUMNS: [&str; 2] = ["labels_id", "posts_id"];

/// The decoded source rows of the labels step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceLabels {
    /// Every row of `posts_labels`, in id order.
    pub labels: Vec<LegacyLabel>,
    /// The same labels as the D8 rule reads them.
    pub grouped: Vec<GroupedLabel>,
}

/// Decodes the rows that the labels step reads, with what the session read of
/// `posts_labels`, which V1 and V2 compare `labels` with.
///
/// - `read`: what the source session read.
///
/// # Errors
///
/// Every row of `posts_labels` with a value that breaks a global rule
/// (data-migration.md §5.3), naming the row and its first such column
/// ([`decoded`]). When they can all be read, the errors of [`decode_links`],
/// which the run also calls by itself (`Legacy::decode`), so that bad links are
/// named beside bad labels.
pub fn decode(read: &SourceRead) -> Result<Decoded<SourceLabels>, Unread> {
    let table = SourceTable::from_name(LEGACY_TABLE).map_err(Error::msg)?;
    let labels = decoded(read.labels.iter().map(|row| {
        let row = LegacyRow::new(table, row, &["id"])?;
        Ok(LegacyLabel {
            id: row.id("id")?,
            name: row.text("name")?,
            color: row.text("color")?,
        })
    }))?;
    let groups = read
        .label_groups
        .iter()
        .map(|row| {
            let row = LegacyRow::new(table, row, &["id"])?;
            Ok((row.id("id")?, row.id(NAME_GROUP)?))
        })
        .collect::<Result<Vec<(NonZeroU32, NonZeroU32)>>>()?;
    Ok(Decoded {
        read: source_rows(table, &read.labels)?,
        rows: SourceLabels {
            labels,
            grouped: grouped_labels(&groups, &decode_links(&read.post_labels)?),
        },
    })
}

/// Decodes the rows of `posts_pivot_labels_data`.
///
/// - `rows`: the rows, with [`LINK_COLUMNS`].
///
/// # Errors
///
/// Every row with a column that is missing or of another type ([`decoded`]).
pub fn decode_links(rows: &[MySqlRow]) -> Result<Vec<LegacyPostLabel>, Unread> {
    let table = SourceTable::from_name(LEGACY_LINK_TABLE).map_err(Error::msg)?;
    decoded(rows.iter().map(|row| {
        let row = LegacyRow::new(table, row, &LINK_COLUMNS)?;
        Ok(LegacyPostLabel {
            label_id: row.reference("labels_id")?,
            post_id: row.reference("posts_id")?,
        })
    }))
}

/// Merges the legacy labels with equal names (D8), writes the labels that
/// are left into `labels`, and returns the merge map.
///
/// - `writer`: the run's table writer.
/// - `detector`: the run's defect detector.
/// - `source`: the decoded source rows, with what the session read of
///   `posts_labels` ([`decode`]).
/// - `parts`: the run's report, which gains the D8 records and the table
///   report of `labels`, also when the step fails.
///
/// # Errors
///
/// In `apply`, the first D8 problem (a group that no entry covers, or an
/// entry that does not match the source), before anything is written; and
/// every error of [`TableWriter::write`].
pub async fn import(
    writer: &TableWriter<'_>,
    detector: &DefectDetector<'_>,
    source: &Decoded<SourceLabels>,
    parts: &mut ReportParts,
) -> Result<LabelMerges> {
    let decisions = detector
        .run(&DuplicateNames, &source.rows.grouped, &mut parts.defects)
        .map_err(Error::msg)?;
    let merges = LabelMerges::from(&decisions);

    let mut table = EntityTable::new(source.read.clone(), &LABEL_DIGESTS);
    if !decisions.is_empty() {
        table.resolved.insert(DefectId::D8, merges.changed_ids());
    }
    let snapshot_at = writer.snapshot_at.fixed_offset();
    for label in &source.rows.labels {
        let id = label.id.get().into();
        let kept = merges.label_for(id);
        if kept != id {
            table.merge_row(label.id, kept);
            continue;
        }
        match label.check() {
            Ok(exempted) => {
                table.exempted.extend(exempted);
                table.add(EntityRow {
                    id: label.id,
                    row: labels::ActiveModel {
                        id: Set(id),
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
                    expected: label.expected_cells(writer.snapshot_at).into(),
                });
            }
            Err(refused) => table.refuse(label.id, TargetRule::Field(refused)),
        }
    }
    writer.write(table, None, &mut parts.tables).await?;
    Ok(merges)
}
