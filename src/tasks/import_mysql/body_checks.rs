//! V5 and V6 (docs/design/data-migration.md §10) over the stored bodies of
//! the posts and the pages: reads each body back inside the import's
//! transaction, after its table is written, and has
//! `domain::import_mysql::body_checks` judge it against its source.
//!
//! **One body at a time.** The rows are streamed in the order of their ids,
//! and each is checked before the next is fetched, on a thread that may block:
//! two parses and the walks of their trees take a large body some tenths of a
//! second, which the executor must not spend. So the memory of the check is
//! one body's: its source and its stored bytes, the two trees and what is read
//! from them. The sources are the decoded legacy rows, which the run holds
//! anyway.
//!
//! The part of the report is added whole, once the last row was seen, so a run
//! that stops in the middle has no part of the table, and its V5 and V6 have
//! not run.

use std::collections::BTreeMap;

use futures_util::TryStreamExt as _;
use loco_rs::{Error, Result};
use sea_orm::{ColumnTrait, DatabaseTransaction, EntityTrait, QueryOrder as _, QuerySelect as _};

use crate::{
    domain::{
        import_mysql::{
            bodies::LegacyBody,
            body_checks::{BodyChecksFailure, BodyChecksPart, Expected, check_body},
            options::Mode,
            report::ReportParts,
            resolutions::{BodyRow, FileDigest},
        },
        rich_text::integrity::ContentEntity,
    },
    models::_entities::{pages, posts},
};

/// The bodies of one table as V5 expects them in the target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodiesToCheck<'a> {
    /// The table that the bodies are stored in.
    table: ContentEntity,
    /// Every legacy row, by its id.
    rows: BTreeMap<i64, BodyToCheck<'a>>,
}

/// The body of one legacy row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BodyToCheck<'a> {
    /// The source `content`, `None` for NULL.
    source: Option<&'a str>,
    /// What V5 expects, `None` for a row without a body and for one whose body
    /// the normaliser refused.
    expected: Option<Expected>,
}

impl<'a> BodiesToCheck<'a> {
    /// What is expected of the bodies of `table`, once N7 is reviewed.
    ///
    /// - `table`: the table that the bodies are stored in.
    /// - `bodies`: every legacy row, with what became of its body.
    /// - `written`: the SHA-256 of what the content write service made of the
    ///   body of a row, `None` for a row without one.
    /// - `accepted`: the rows whose unplanned removals an entry accepts.
    #[must_use]
    pub fn new(
        table: ContentEntity,
        bodies: &[LegacyBody<'a>],
        written: impl Fn(BodyRow) -> Option<FileDigest>,
        accepted: &[BodyRow],
    ) -> Self {
        let rows = bodies
            .iter()
            .map(|body| {
                let expected =
                    written(body.row).and_then(|written| body.expected_check(written, accepted));
                let to_check = BodyToCheck {
                    source: body.source,
                    expected,
                };
                (body.row.id().get().into(), to_check)
            })
            .collect();
        Self { table, rows }
    }

    /// Reads the stored bodies back and runs V5 and V6 on them.
    ///
    /// - `txn`: the import's transaction, in which the table is written.
    /// - `mode`: the run's mode: `apply` stops at a table with a failure, and a
    ///   dry run goes on and fails at its end ([`ReportParts::conclude`]).
    /// - `parts`: the run's report, which gains the table's part, also when
    ///   the check stops the run.
    ///
    /// # Errors
    ///
    /// A failed read, a check that panicked, and, in `apply`, every failure of
    /// V5 and V6 in the table ([`BodyChecksFailure`]).
    pub async fn check(
        self,
        txn: &DatabaseTransaction,
        mode: Mode,
        parts: &mut ReportParts,
    ) -> Result<()> {
        let part = match self.table {
            ContentEntity::Posts => {
                self.read_back::<posts::Entity>(txn, posts::Column::Id, posts::Column::Content)
                    .await?
            }
            ContentEntity::Pages => {
                self.read_back::<pages::Entity>(txn, pages::Column::Id, pages::Column::Content)
                    .await?
            }
        };
        let failure = BodyChecksFailure::of(&part);
        parts.body_checks.push(part);
        match failure {
            Some(failure) if mode == Mode::Apply => Err(Error::msg(failure)),
            _ => Ok(()),
        }
    }

    /// Checks every row of the table of `E`, whose id and body are in the
    /// columns `id` and `content`.
    async fn read_back<E: EntityTrait>(
        mut self,
        txn: &DatabaseTransaction,
        id: impl ColumnTrait,
        content: impl ColumnTrait,
    ) -> Result<BodyChecksPart> {
        let mut part = BodyChecksPart::new(self.table);
        // `Option` also reads `pages.content`, which is `NOT NULL`.
        let mut rows = std::pin::pin!(
            E::find()
                .select_only()
                .column(id)
                .column(content)
                .order_by_asc(id)
                .into_tuple::<(i64, Option<String>)>()
                .stream(txn)
                .await?
        );
        while let Some((id, stored)) = rows.try_next().await? {
            match (self.rows.remove(&id), stored) {
                (
                    Some(BodyToCheck {
                        source: Some(source),
                        expected: Some(expected),
                    }),
                    Some(stored),
                ) => {
                    let source = source.to_owned();
                    let is_empty = stored.is_empty();
                    let findings = tokio::task::spawn_blocking(move || {
                        check_body(&source, &stored, &expected)
                    })
                    .await
                    // The error's own words are the panic's, which may quote a
                    // piece of the body, so they stay out of the report.
                    .map_err(|_| {
                        Error::Message(format!(
                            "V5 and V6 stopped at {} {id}: the check panicked",
                            self.table.as_str()
                        ))
                    })?;
                    part.add(id, is_empty, expected.judged, findings);
                }
                (Some(BodyToCheck { source: None, .. }), None) => part.without_body += 1,
                // A NULL for a body, a body for a NULL, or one that nobody
                // wrote.
                _ => part.add_mismatch(id),
            }
        }
        // V1 and V2 say whether a row may be missing; here it is only not
        // among the checked ones.
        part.not_stored = self
            .rows
            .into_iter()
            .filter(|(_, row)| row.source.is_some())
            .map(|(id, _)| id)
            .collect();
        Ok(part)
    }
}
