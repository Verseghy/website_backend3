//! The `post_labels` step (docs/design/data-migration.md §6.3): the labels
//! on the posts, from the legacy `posts_pivot_labels_data`.
//!
//! The links are pure ([`PostLinks`]): each legacy link with a label that D8
//! merged goes to the label that is kept, and the pairs which become equal
//! collapse into one row. The step runs after the labels and the posts,
//! whose rows it links, and writes the same links that the posts step put
//! into the revision snapshots ([`super::posts`]).
//!
//! The collapsed pairs are D8's drops, which data-migration.md §10 documents
//! for the table (`DOCUMENTED_LINK_DROPS`): V1 takes them off, and the
//! report shows how many there are. A link to a label or a post that does
//! not exist, or that a dry run left out, is refused by its foreign key
//! (§4.2).

use loco_rs::{Error, Result};
use sea_orm::ActiveValue::Set;

use super::{
    labels::LINK_COLUMNS,
    writer::{JoinRow, JoinTable, TableWriter},
};
use crate::{
    domain::import_mysql::{
        defects::DefectId,
        labels::{LEGACY_LINK_TABLE, POST_LABEL_DIGESTS, PostLinks},
        report::ReportParts,
        source_tables::SourceTable,
        values::RowKey,
    },
    models::post_labels,
};

/// Writes `links` into `post_labels` (V1, V4).
///
/// - `writer`: the run's table writer.
/// - `links`: every legacy link after D8's merges, with the number of legacy
///   rows and of the pairs that collapsed.
/// - `parts`: the run's report, which gains the table report of
///   `post_labels`, also when the step fails.
///
/// # Errors
///
/// Those of [`TableWriter::write_links`].
pub async fn import(
    writer: &TableWriter<'_>,
    links: &PostLinks,
    parts: &mut ReportParts,
) -> Result<()> {
    let source = SourceTable::from_name(LEGACY_LINK_TABLE).map_err(Error::msg)?;
    let mut table = JoinTable::new(source, links.source_rows(), &POST_LABEL_DIGESTS);
    table.drop_rows(links.collapsed(), DefectId::D8);
    for link in links.iter() {
        table.add(JoinRow {
            // The link as it is written: of the legacy pairs that one row
            // stands for, none is more its source than the others.
            key: RowKey::new(vec![
                (LINK_COLUMNS[0], link.label_id),
                (LINK_COLUMNS[1], link.post_id),
            ]),
            row: post_labels::ActiveModel {
                post_id: Set(link.post_id),
                label_id: Set(link.label_id),
            },
            expected: link.expected_cells().into(),
        });
    }
    writer.write_links(table, &mut parts.tables).await
}
