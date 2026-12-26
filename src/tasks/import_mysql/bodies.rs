//! The bodies of the posts and the pages (docs/design/data-migration.md §7),
//! which both steps ([`super::posts`], [`super::pages`]) take through the
//! same four stages before a row of their table is written, and one after:
//!
//! 1. **Normalise** every body that is not NULL with the content write
//!    service ([`ContentSanitising::renormalise_legacy`]), as in
//!    `content_normalize`: the normaliser and the sanitiser on a blocking
//!    thread, then the body with its policy and its integrity tag (and, for
//!    a post, its search text). So an imported body is stored as an admin
//!    save stores one: it is served verbatim at once, and `content_normalize`
//!    finds nothing to do after an import (V13). The diff of each changed body
//!    goes into the table's file in the report directory as soon as the body
//!    is done ([`BodyDiffs`]).
//! 2. **Report** what became of each, before the review, so that a run which
//!    N7 stops still shows every body's rule hits and every planned file.
//! 3. **Review** them together ([`review`]: N7, and D4 for the posts), so
//!    that a dry run lists them all and `apply` stops with the table still
//!    empty.
//! 4. **Store the inline images** ([`StoredBodies::store_inline_images`]).
//!    Only an import may turn a `data:` image into a file, so this is where
//!    the service plans them (§7.1 N4), each in the folder of its row, whose
//!    id is the legacy one: `uploads/posts/<id>/` or `uploads/pages/<id>/`.
//!    The step calls it after every rule of the step has judged its rows and
//!    before the first row is written, so that a run which stops at a rule
//!    leaves no file behind, and a committed body never names a file that is
//!    not there. A dry run writes them into a temporary folder instead (§4.3,
//!    §11.1).
//! 5. **Check what was stored** ([`BodiesToCheck::check`]: V5 and V6), once the
//!    table is written: every body is read back and compared with its source.
//!
//! The report shows the files of both tables as one part, whose V7 passes
//! once both tables' files are checked
//! ([`v7_of_all`](crate::domain::import_mysql::inline_images::v7_of_all)):
//! the pages' files are written after the posts' rows, so a run that stops
//! between the two has not run V7 over all of them.
//!
//! What the outcomes mean for a row is `domain::import_mysql::bodies`'; the
//! rows, their revisions and their other rules stay with the two steps.

use std::{collections::BTreeMap, num::NonZeroU32};

use loco_rs::{Error, Result};

use super::{body_checks::BodiesToCheck, body_diffs::BodyDiffs, inline_images};
use crate::{
    domain::{
        import_mysql::{
            bodies::{BodiesPart, BodyOutcome, ImportedBody, LegacyBody, review},
            defects::{DefectDetector, PublicPath, Subject},
            inline_images::InlineImagesPart,
            options::{ImportOptions, Mode},
            report::ReportParts,
            resolutions::{BodyRow, FileDigest},
            shapes::{NormalisedBody, ShapesPart},
        },
        normalise::InlineImage,
        rich_text::{integrity::ContentEntity, policy::POLICY_VERSION},
    },
    models::content::{ContentSanitising, Renormalised, StoredContent},
};

/// What a step needs for the bodies of its rows.
#[derive(Debug, Clone, Copy)]
pub struct BodyImport<'a> {
    /// The content write service, which makes the columns of each body, its
    /// integrity tag included.
    pub content: &'a ContentSanitising,
    /// The run's validated arguments: the mode, `storage_root` and the report
    /// directory say where the files of the inline images are written
    /// ([`inline_images::store`]).
    pub options: &'a ImportOptions,
}

/// The body of one legacy row, as its step hands it over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceBody<'a> {
    /// The row's legacy id, which it keeps.
    pub id: NonZeroU32,
    /// Where the editors can see the row on the live site
    /// ([`LegacyBody::path`]).
    pub path: Option<PublicPath>,
    /// The source `content`, the bytes as stored; `None` for NULL.
    pub source: Option<&'a str>,
}

/// What became of the bodies of one legacy table.
pub struct NormalisedBodies<'a> {
    /// Every row, in the order of the source rows, with its body's outcome.
    pub bodies: Vec<LegacyBody<'a>>,
    /// What to store for them.
    pub stored: StoredBodies,
    /// What V5 and V6 look at once the table is written.
    pub to_check: BodiesToCheck<'a>,
}

/// What to store for the bodies of one legacy table.
pub struct StoredBodies {
    /// The table that the bodies are stored in.
    table: ContentEntity,
    /// What to store for each body that the normaliser did not refuse, by
    /// row.
    stored: BTreeMap<NonZeroU32, StoredContent>,
    /// The files that the inline images of these bodies become, in the order
    /// of the source rows. They hold the decoded pictures, which take no more
    /// room than their addresses in the source rows, three quarters of it in
    /// base64.
    inline_images: Vec<InlineImage>,
}

impl BodyImport<'_> {
    /// Normalises the bodies of one legacy table, puts what became of them
    /// into the report and reviews them (N7, and D4 for the posts): stages 1
    /// to 3 of the module documentation.
    ///
    /// - `table`: the table that the bodies are stored in.
    /// - `rows`: every row of the legacy table with its body, in the order of
    ///   the source rows.
    /// - `detector`: the run's defect detector.
    /// - `parts`: the run's report, which gains the table's bodies' part, its
    ///   inline images' part and its N7 (and D4) records.
    ///
    /// The report directory gains the file with the diffs of the table's
    /// changed bodies.
    ///
    /// # Errors
    ///
    /// No permit of the sanitiser was free in time, or its run panicked, or
    /// the file of the diffs cannot be written. A body that the normaliser
    /// refuses is an outcome, not an error. In `apply`, the first N7 problem.
    pub async fn normalise_and_review<'s>(
        &self,
        table: ContentEntity,
        rows: Vec<SourceBody<'s>>,
        detector: &DefectDetector<'_>,
        parts: &mut ReportParts,
    ) -> Result<NormalisedBodies<'s>> {
        let mut diffs = BodyDiffs::create(&self.options.report, table)?;
        let (bodies, stored) = self
            .normalise(table, rows, &mut diffs, parts.shapes.as_mut())
            .await?;
        // In the report before the review, so that a run which N7 stops still
        // shows every body's rule hits and every planned file.
        let mut reported = BodiesPart::new(table, &bodies, diffs.finish()?);
        parts
            .inline_images
            .push(InlineImagesPart::new(table, &stored.inline_images));
        let reviewed = review(detector, table, &bodies, &mut parts.defects);
        reported.n7 = reviewed.as_ref().ok().cloned();
        parts.bodies.push(reported);
        let summary = reviewed.map_err(Error::msg)?;
        let to_check =
            BodiesToCheck::new(table, &bodies, |row| stored.written(row), &summary.accepted);
        Ok(NormalisedBodies {
            bodies,
            stored,
            to_check,
        })
    }

    /// Brings the body of every row of `rows` to its fixed point, one after
    /// the other: each runs on a blocking thread under one of the sanitiser's
    /// permits, and the process that runs the import serves nothing else. The
    /// data shapes of each are counted in `shapes` right after, while its
    /// source and its result are at hand, so that the count holds no body and
    /// no tree longer than one body takes; and its diff goes into `diffs`,
    /// which holds none of them either.
    async fn normalise<'s>(
        &self,
        table: ContentEntity,
        rows: Vec<SourceBody<'s>>,
        diffs: &mut BodyDiffs,
        mut shapes: Option<&mut ShapesPart>,
    ) -> Result<(Vec<LegacyBody<'s>>, StoredBodies)> {
        let mut bodies = Vec::new();
        let mut stored = BTreeMap::new();
        let mut inline_images = Vec::new();
        for SourceBody { id, path, source } in rows {
            let row = BodyRow::new(table, id);
            let outcome = match source {
                None => BodyOutcome::NoBody,
                Some(source) => {
                    let normalised = self
                        .content
                        .renormalise_legacy(table, id.get().into(), source.to_owned())
                        .await?
                        .map_err(|busy| {
                            Error::Message(format!(
                                "the import stopped at the body of {}: {busy}",
                                Subject::from(row)
                            ))
                        })?;
                    if let Some(shapes) = shapes.as_deref_mut() {
                        let settled = match &normalised {
                            Renormalised::Refused(_) => None,
                            Renormalised::Settled(body) => Some(NormalisedBody {
                                report: &body.report,
                                html: body.stored.html(),
                            }),
                        };
                        shapes.count_body(source, settled);
                    }
                    match normalised {
                        Renormalised::Refused(refusal) => BodyOutcome::Refused(refusal),
                        Renormalised::Settled(body) => {
                            if let Some(diff) = &body.diff {
                                diffs.add(id.get().into(), diff)?;
                            }
                            let changed = body.stored.html() != source;
                            stored.insert(id, body.stored);
                            inline_images.extend(body.inline_images);
                            BodyOutcome::Normalised {
                                changed,
                                report: body.report,
                            }
                        }
                    }
                }
            };
            bodies.push(LegacyBody {
                row,
                path,
                source,
                outcome,
            });
        }
        if let Some(shapes) = shapes {
            shapes.end_bodies(table);
        }
        Ok((
            bodies,
            StoredBodies {
                table,
                stored,
                inline_images,
            },
        ))
    }
}

impl StoredBodies {
    /// The SHA-256 of what to store as the body of `row`, for V5; `None` for a
    /// row without a body, for one whose body the normaliser refused and for
    /// one whose body is taken already.
    fn written(&self, row: BodyRow) -> Option<FileDigest> {
        let content = self.stored.get(&row.id())?;
        Some(FileDigest::of(content.html().as_bytes()))
    }

    /// Takes what to store as the body of row `id`; `None` for a row without
    /// a body and for one whose body the normaliser refused.
    ///
    /// - `id`: the row's legacy id.
    pub fn take(&mut self, id: NonZeroU32) -> Option<StoredContent> {
        self.stored.remove(&id)
    }

    /// The columns of `stored` in row `id`, as V4 expects them.
    ///
    /// - `id`: the row's legacy id, which it keeps.
    /// - `stored`: its body ([`Self::take`]).
    #[must_use]
    pub fn expected_body<'b>(&self, id: NonZeroU32, stored: &'b StoredContent) -> ImportedBody<'b> {
        ImportedBody {
            html: stored.html(),
            text: stored.text(),
            policy: POLICY_VERSION,
            tag: stored.tag(self.table, id.get().into()),
        }
    }

    /// Writes the files of the bodies' inline images and runs V7 on them
    /// ([`inline_images::store`]), with V7's outcome in the report, also when
    /// it fails: stage 4 of the module documentation. The decoded pictures
    /// are freed afterwards.
    ///
    /// - `options`: the run's validated arguments, which say where.
    /// - `any_refused`: whether a rule refused a row of the table. The writer
    ///   stops `apply` at such a row, so that run writes no file, and none is
    ///   left behind. Of the rules, only the table's constraints come later.
    /// - `parts`: the run's report.
    ///
    /// # Errors
    ///
    /// Those of [`inline_images::store`].
    pub fn store_inline_images(
        &mut self,
        options: &ImportOptions,
        any_refused: bool,
        parts: &mut ReportParts,
    ) -> Result<()> {
        let images = std::mem::take(&mut self.inline_images);
        if options.mode == Mode::Apply && any_refused {
            return Ok(());
        }
        let part = parts
            .inline_images
            .iter_mut()
            .find(|part| part.table == self.table)
            .ok_or_else(|| {
                // `normalise_and_review` added it.
                Error::Message(format!(
                    "the report has no inline images' part for `{}`",
                    self.table.as_str()
                ))
            })?;
        inline_images::store(
            options.mode,
            &options.storage_root,
            &options.report,
            &images,
            part,
        )
    }
}
