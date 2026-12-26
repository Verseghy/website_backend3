//! The bodies of the legacy posts and pages (docs/design/data-migration.md
//! §6.1, §6.10, §7, parity POS-C06, POS-C07 and PAGE-02): what the import does
//! with the outcome of the normaliser, body by body, and what the run report
//! and the sign-off sheet say about it.
//!
//! The posts step and the pages step run every body that is not NULL through
//! the content write service
//! (`models::content::ContentSanitising::renormalise_legacy`), which
//! normalises and sanitises it and makes the columns to store: the body, a
//! post's search text, the policy and the integrity tag. This module takes the
//! outcome of each ([`LegacyBody`]) and decides about all of one table's
//! together, before the step builds a row:
//!
//! - **A NULL body stays NULL** (D4, [`NullBodies`], §8.1): no normaliser runs,
//!   and every such post is listed as imported unchanged. An empty body is
//!   a body, not a NULL. Only a post can have none: `pages.content` is
//!   `NOT NULL`, so D4 is not asked of the pages.
//! - **N7** ([`BodyRemovals`], [`review`]): a body from which the sanitiser
//!   removed what no normaliser step planned needs an `N7-accept` entry.
//!   Its instances go through the run's defect detector, for the Defects
//!   part and the sign-off sheet, and through [`N7Review`], whose messages
//!   name every removal with its rule, for the Rule hits part and for the
//!   error that stops `apply`. The two give the same verdicts (research:
//!   DECISIONS R38 (D161)). A dry run goes on past every one (ADR 0047), so
//!   one report shows all the bodies whose normaliser rules have not landed
//!   yet. It writes the normalised body into the row that it rolls back:
//!   the content column takes only what the sanitiser returned (ADR 0013
//!   §5), so an instance without an entry cannot keep its source value there.
//!   Each table judges the entries of its own rows, `post_id` or `page_id`.
//! - **A body that the normaliser refuses** (`Refusal`: over a limit, an
//!   invariant of the sanitiser, no fixed point) has nothing that may be
//!   stored. Its row is refused by [`TargetRule::Body`]: `apply` stops at
//!   the first, a dry run lists every one and leaves the row out (ADR 0047
//!   §2; research: DECISIONS R29 (D140)). Its `N7-accept` entry, if it has
//!   one, is not taken for one that is no longer needed; one that was
//!   signed for other bytes is a problem of its own beside the refusal.
//! - **Images without alternative text** are imported as they are and
//!   exempt the row from the save-time rule ([`LegacyBody::exemption`], §4.3).
//!
//! **What is reported** ([`BodiesPart`], one per table, §7.2, §11.3): how many
//! bodies there are, changed or not, and, for each body with something to
//! report, the rules that changed it, N7's unplanned removals, the occurrences
//! of the dead host that N6 leaves, the images without alternative text and
//! the images wider than content-v1's bound (editor.md §16 item 5), and the file
//! with the diffs of the changed ones ([`super::body_diffs`]). The report
//! is private, so it may quote the few characters around a dead host and an
//! image's `src`. The sign-off sheet leaves staging, so the rows of its two
//! lists ([`BodiesPart::sign_off_lists`]) hold ids, public paths and numbers
//! only (ADR 0114, ADR 0138).

use std::{collections::BTreeSet, fmt, num::NonZeroU32};

use super::{
    body_checks::Expected,
    body_diffs::BodyDiffsPart,
    defects::{
        DefectDetector, DefectId, DefectRefusal, DefectRule, DefectsPart, Instance, NoEntry,
        Proposal, PublicPath, Subject, Value, Word,
    },
    n7_review::{N7Refusal, N7Review, N7Summary},
    resolutions::{BodyRow, FileDigest, N7Accept},
    signoff::{DeadHostBody, ImagesBody, ListedBodies},
    tables::{ExemptedRow, Exemption, TargetRule},
    values::RowKey,
};
use crate::domain::{
    content_normalize::Refusal, normalise::NormaliseReport, posts::CONTENT_FIELD,
    rich_text::integrity::ContentEntity,
};

/// What became of one legacy body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BodyOutcome {
    /// The post has no body: the column is NULL (D4).
    NoBody,
    /// The normaliser brought the body to its fixed point.
    Normalised {
        /// Whether the stored bytes differ from the source's, so that the
        /// row gets an `import_original` revision (§5.4).
        changed: bool,
        /// What the normaliser changed and observed.
        report: NormaliseReport,
    },
    /// The normaliser or the sanitiser refused the body, so nothing may be
    /// stored for it.
    Refused(Refusal),
}

/// A legacy post's or page's body with what became of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyBody<'a> {
    /// The post or the page, by its id.
    pub row: BodyRow,
    /// Where the editors can see it on the live site: a published post's
    /// page and an information page's; `None` for a draft, which the live
    /// site shows only through its preview link (`super::post_dates`), and
    /// for a page whose slug is no address.
    pub path: Option<PublicPath>,
    /// The source `content`, `None` for NULL.
    pub source: Option<&'a str>,
    /// What became of it.
    pub outcome: BodyOutcome,
}

impl LegacyBody<'_> {
    /// Whether the normaliser changed the body, so that the row gets an
    /// `import_original` revision with the legacy bytes before its `import`
    /// one (§5.4, decision 19: "original kept as a revision").
    #[must_use]
    pub const fn is_rewritten(&self) -> bool {
        matches!(self.outcome, BodyOutcome::Normalised { changed: true, .. })
    }

    /// The rule that refuses the row because of its body, or `None`
    /// for a body that is stored and for none.
    #[must_use]
    pub fn refusal(&self) -> Option<TargetRule> {
        match &self.outcome {
            BodyOutcome::Refused(refusal) => Some(TargetRule::Body(refusal.clone())),
            BodyOutcome::NoBody | BodyOutcome::Normalised { .. } => None,
        }
    }

    /// What V5 expects of the stored body, or `None` for a row without one
    /// and for a body that the normaliser refused.
    ///
    /// - `written`: the SHA-256 of what the content write service made of it.
    /// - `accepted`: the rows whose unplanned removals an entry accepts
    ///   ([`N7Summary::accepted`]).
    #[must_use]
    pub fn expected_check(&self, written: FileDigest, accepted: &[BodyRow]) -> Option<Expected> {
        let BodyOutcome::Normalised { report, .. } = &self.outcome else {
            return None;
        };
        Some(Expected {
            written,
            hits: report.into(),
            judged: !report.has_unplanned_removals() || accepted.contains(&self.row),
            public: self.path.is_some(),
        })
    }

    /// The exemption of a body with images that have no usable alternative
    /// text, or `None` for every other body (data-migration.md §4.3).
    #[must_use]
    pub fn exemption(&self) -> Option<ExemptedRow> {
        let BodyOutcome::Normalised { report, .. } = &self.outcome else {
            return None;
        };
        let images = report.images_without_alt().len();
        (images > 0).then(|| ExemptedRow {
            key: RowKey::id(self.row.id().get().into()),
            field: CONTENT_FIELD,
            exemption: Exemption::ImageAltRequired { images },
        })
    }
}

/// The columns of a body as the content write service made them from the
/// legacy one, for V4: a post's four, or a page's three, which has no search
/// text (ADR 0020 §2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedBody<'a> {
    /// `content`, the normaliser's and the sanitiser's output.
    pub html: &'a str,
    /// `content_text`, its plain-text copy, which only a post stores.
    pub text: &'a str,
    /// `content_policy`, the sanitiser's policy.
    pub policy: &'a str,
    /// `content_mac`, the integrity tag of `html` in its row. It is
    /// made with the deployment's key, so another deployment's import
    /// stores another one (§11.2).
    pub tag: String,
}

/// What D4 and N7 read of a body: nothing of its text, so none can reach the
/// Defects part or the sign-off sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodyFacts {
    /// The post or the page.
    pub row: BodyRow,
    /// Where the editors can see it on the live site, if they can
    /// ([`LegacyBody::path`]).
    pub path: Option<PublicPath>,
    /// The SHA-256 of the source `content`, `None` for NULL.
    pub source: Option<FileDigest>,
    /// Whether the sanitiser removed what no normaliser step planned.
    pub unplanned: bool,
}

impl From<&LegacyBody<'_>> for BodyFacts {
    /// The facts of `body` that the two rules read.
    fn from(body: &LegacyBody<'_>) -> Self {
        Self {
            row: body.row,
            path: body.path.clone(),
            source: body
                .source
                .map(|content| FileDigest::of(content.as_bytes())),
            unplanned: matches!(
                &body.outcome,
                BodyOutcome::Normalised { report, .. } if report.has_unplanned_removals()
            ),
        }
    }
}

impl BodyFacts {
    /// The paths of an instance about this body.
    fn paths(&self) -> Vec<PublicPath> {
        self.path.iter().cloned().collect()
    }

    /// The source body as an `N7-accept` entry's precondition compares it,
    /// `None` for a NULL body, which no entry can accept.
    fn digest(&self) -> Option<Value> {
        self.source.map(|digest| Value::Sha256(digest.0))
    }
}

/// The body of the post or the page that `subject` names, if any.
fn find<'a>(rows: &'a [BodyFacts], subject: &Subject) -> Option<&'a BodyFacts> {
    rows.iter().find(|row| Subject::from(row.row) == *subject)
}

/// The D4 rule (data-migration.md §8.1): a post whose body is NULL is
/// imported with NULL and listed. It takes no entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NullBodies;

impl DefectRule for NullBodies {
    type Row = BodyFacts;
    type Entry = NoEntry;
    type Resolution = ();
    const DEFECT: DefectId = DefectId::D4;

    /// Every post without a body, with its public page if it is published.
    fn detect(&self, rows: &[BodyFacts]) -> Vec<Instance<()>> {
        rows.iter()
            .filter(|row| row.source.is_none())
            .map(|row| Instance::new(row.row.into(), Value::Null).with_paths(row.paths()))
            .collect()
    }

    /// Never asked for, because D4 has no entries: the body's digest, or
    /// NULL, of the post, or `None` when it is gone.
    fn found(&self, rows: &[BodyFacts], subject: &Subject) -> Option<Value> {
        find(rows, subject).map(|row| row.digest().unwrap_or(Value::Null))
    }

    fn resolution(&self, entry: &NoEntry) -> Proposal<()> {
        match *entry {}
    }
}

/// N7's rule over the bodies of one table (data-migration.md §7.1, §8.2): a
/// body from which the sanitiser removed what no normaliser step planned,
/// found as the SHA-256 of its source. It has no default: an entry accepts
/// the body, or the editors change it.
///
/// The section's entries name posts and pages, whose steps each have their
/// own run of N7, and rows whose body the normaliser refused, whose refusal
/// the import reports on its own. The rule covers neither the other table's
/// rows nor these, so that their entries are not judged by a body it has not
/// seen. The precondition needs no normaliser, though: an entry signed for
/// other bytes than its row's body is a problem whatever became of the body,
/// so the rule covers a refused row whose entry is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodyRemovals {
    /// The table whose bodies the rule reads.
    pub table: ContentEntity,
    /// The rows whose body the normaliser refused, but for those whose
    /// entry was signed for other bytes.
    pub refused: BTreeSet<BodyRow>,
}

impl BodyRemovals {
    /// The rule over `bodies` with the entries of the resolution file.
    ///
    /// - `table`: the table of the bodies.
    /// - `bodies`: every legacy row of it, each with what became of its body.
    /// - `accepts`: the file's `N7-accept` entries, of `table` at least.
    #[must_use]
    pub fn new(table: ContentEntity, bodies: &[LegacyBody<'_>], accepts: &[N7Accept]) -> Self {
        let signed_for_others = |body: &LegacyBody<'_>| {
            accepts
                .iter()
                .find(|entry| entry.body == body.row)
                .zip(body.source)
                .is_some_and(|(entry, source)| {
                    entry.expect_content_sha256 != FileDigest::of(source.as_bytes()).0
                })
        };
        Self {
            table,
            refused: bodies
                .iter()
                .filter(|body| matches!(body.outcome, BodyOutcome::Refused(_)))
                .filter(|body| !signed_for_others(body))
                .map(|body| body.row)
                .collect(),
        }
    }
}

impl DefectRule for BodyRemovals {
    type Row = BodyFacts;
    type Entry = N7Accept;
    type Resolution = ();
    const DEFECT: DefectId = DefectId::N7;

    /// Every body with an unplanned removal, with its public page if it has
    /// one.
    fn detect(&self, rows: &[BodyFacts]) -> Vec<Instance<()>> {
        rows.iter()
            .filter(|row| row.unplanned)
            .filter_map(|row| {
                let instance = Instance::new(row.row.into(), row.digest()?);
                Some(instance.with_paths(row.paths()))
            })
            .collect()
    }

    /// The SHA-256 of the row's source body, or `None` for a row that is gone
    /// or has none.
    fn found(&self, rows: &[BodyFacts], subject: &Subject) -> Option<Value> {
        find(rows, subject).and_then(BodyFacts::digest)
    }

    /// Every row of [`Self::table`] but those of [`Self::refused`].
    fn covers(&self, subject: &Subject) -> bool {
        let row = match subject {
            Subject::Post(id) => BodyRow::Post(*id),
            Subject::Page(id) => BodyRow::Page(*id),
            // N7 is about bodies alone.
            Subject::CanteenDay(_)
            | Subject::CanteenDate(_)
            | Subject::LabelGroup(_)
            | Subject::MenuLevel(_) => return false,
        };
        row.table() == self.table && !self.refused.contains(&row)
    }

    /// The body is accepted as the normaliser leaves it.
    fn resolution(&self, _entry: &N7Accept) -> Proposal<()> {
        Proposal {
            resolution: (),
            shown: Value::Choice(Word::Accepted),
        }
    }
}

/// Why the review of the bodies stops the import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BodiesRefusal {
    /// N7 refuses a body or an entry (`apply` only).
    N7(N7Refusal),
    /// The defect detector stopped on a problem that N7's review did not
    /// name, or on a rule that broke its contract.
    Defect(DefectRefusal),
}

impl fmt::Display for BodiesRefusal {
    /// `refusing to import: ` and the refusal.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::N7(refusal) => write!(
                f,
                "refusing to import: {refusal} (data-migration.md §7.1, §8.2)"
            ),
            Self::Defect(refusal) => refusal.fmt(f),
        }
    }
}

impl std::error::Error for BodiesRefusal {}

/// Judges the bodies of one legacy table: N7, and for the posts D4 before it,
/// through the run's detector, and N7 again through its own review, whose
/// summary names what N7 removed (the module documentation).
///
/// - `detector`: the run's defect detector, with its mode and resolution
///   file.
/// - `table`: the table of the bodies, whose `N7-accept` entries are judged;
///   the other table's are left to its own review.
/// - `bodies`: every legacy row of it, each with what became of its body.
/// - `defects`: the run's Defects part, which gains the D4 and N7 records,
///   also when the review stops the run.
///
/// # Errors
///
/// In `apply`, the first body with an unplanned removal that no entry
/// accepts, the first entry signed for other bytes, or the first entry
/// whose row has no body. A dry run lists them all in the summary's
/// `refusals` and in `defects`, which fails the run at its end; the two name
/// the same rows, also where the normaliser refused the body of an entry
/// that was signed for other bytes.
pub fn review(
    detector: &DefectDetector<'_>,
    table: ContentEntity,
    bodies: &[LegacyBody<'_>],
    defects: &mut DefectsPart,
) -> Result<N7Summary, BodiesRefusal> {
    let facts: Vec<BodyFacts> = bodies.iter().map(BodyFacts::from).collect();
    // `pages.content` is `NOT NULL`: only a post can be without a body.
    if table == ContentEntity::Posts {
        detector
            .run(&NullBodies, &facts, defects)
            .map_err(BodiesRefusal::Defect)?;
    }
    // The other table has its own bodies, so its entries are its own to meet.
    let accepts: Vec<N7Accept> = detector
        .file()
        .n7_accept
        .iter()
        .filter(|entry| entry.body.table() == table)
        .cloned()
        .collect();
    // Its error waits for the review's, which names the same problem with
    // the removals and their rules.
    let judged = detector.run(&BodyRemovals::new(table, bodies, &accepts), &facts, defects);
    let mut review = N7Review::new(detector.mode(), &accepts);
    for body in bodies {
        let row = body.row;
        match (&body.outcome, body.source) {
            (BodyOutcome::Normalised { report, .. }, Some(source)) => {
                review
                    .body(row, source, report)
                    .map_err(BodiesRefusal::N7)?;
            }
            (BodyOutcome::Refused(_), Some(source)) => {
                review.refused(row, source).map_err(BodiesRefusal::N7)?;
            }
            (BodyOutcome::NoBody, _) | (_, None) => {}
        }
    }
    let summary = review.finish().map_err(BodiesRefusal::N7)?;
    judged.map_err(BodiesRefusal::Defect)?;
    Ok(summary)
}

/// What the run report says of one body that has something to report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodyFindings {
    /// The post's or the page's id.
    pub id: NonZeroU32,
    /// Where the live site shows it ([`LegacyBody::path`]).
    pub path: Option<PublicPath>,
    /// What the normaliser changed and observed, or why it refused the body.
    pub result: Result<NormaliseReport, Refusal>,
}

/// The bodies of one table in the run report (data-migration.md §7.2,
/// §11.3), which its Rule hits section and `summary.json` show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodiesPart {
    /// The target table.
    pub table: ContentEntity,
    /// How many rows have no body (D4).
    pub without_body: usize,
    /// How many bodies the normaliser left byte for byte.
    pub unchanged: usize,
    /// How many bodies it changed, if only their encoding: those rows get an
    /// `import_original` revision.
    pub changed: usize,
    /// How many bodies it refused.
    pub refused: usize,
    /// N7's review, or `None` when the run stopped before its end.
    pub n7: Option<N7Summary>,
    /// The file with the diffs of the changed bodies.
    pub diffs: BodyDiffsPart,
    /// Every body with a rule hit, an unplanned removal, an occurrence of
    /// the dead host, an image without alternative text or a wide one, and
    /// every refused body, by id. The other bodies are only counted.
    pub findings: Vec<BodyFindings>,
}

impl BodiesPart {
    /// The part of `bodies`, before N7's review.
    ///
    /// - `table`: the target table.
    /// - `bodies`: every row of its legacy table, in id order, each with
    ///   what became of its body.
    /// - `diffs`: the file with the diffs of those that changed.
    #[must_use]
    pub fn new(table: ContentEntity, bodies: &[LegacyBody<'_>], diffs: BodyDiffsPart) -> Self {
        let mut part = Self {
            table,
            without_body: 0,
            unchanged: 0,
            changed: 0,
            refused: 0,
            n7: None,
            diffs,
            findings: Vec::new(),
        };
        for body in bodies {
            let result = match &body.outcome {
                BodyOutcome::NoBody => {
                    part.without_body += 1;
                    continue;
                }
                BodyOutcome::Normalised { changed, report } => {
                    if *changed {
                        part.changed += 1;
                    } else {
                        part.unchanged += 1;
                    }
                    // Nothing hit and nothing seen: a body whose encoding
                    // alone changed, or none at all.
                    if *report == NormaliseReport::default() {
                        continue;
                    }
                    Ok(report.clone())
                }
                BodyOutcome::Refused(refusal) => {
                    part.refused += 1;
                    Err(refusal.clone())
                }
            };
            part.findings.push(BodyFindings {
                id: body.row.id(),
                path: body.path.clone(),
                result,
            });
        }
        part
    }

    /// The table's rows of the two lists on the editors' sign-off sheet
    /// (data-migration.md §8.2; ADR 0114, ADR 0138): the bodies that still
    /// name the dead host, with the number of occurrences (§13 item 4), and
    /// the bodies with images that have no usable alternative text, with the
    /// images' places among those that the import keeps (§7.1): the
    /// normaliser lists them in its output, so an image that it removes does
    /// not count. Ids, public paths and numbers only. A page that a D10 entry
    /// hides has its path like any other, because the live site shows it
    /// until the cut-over.
    #[must_use]
    pub fn sign_off_lists(&self) -> ListedBodies {
        let mut lists = ListedBodies::default();
        for body in &self.findings {
            let Ok(report) = &body.result else {
                continue;
            };
            let occurrences: usize = report.dead_host_kept().iter().map(|seen| seen.count).sum();
            if occurrences > 0 {
                lists.dead_host.push(DeadHostBody {
                    id: body.id,
                    path: body.path.clone(),
                    occurrences,
                });
            }
            let positions: Vec<usize> = report
                .images_without_alt()
                .iter()
                .map(|image| image.position)
                .collect();
            if !positions.is_empty() {
                lists.without_alt.push(ImagesBody {
                    id: body.id,
                    path: body.path.clone(),
                    positions,
                });
            }
        }
        lists
    }
}

/// The tables with bodies that a run did not get to: those of `done` are the
/// ones it did. The report names them, so that a run which stopped between
/// the posts and the pages is not read as one that found nothing in the
/// pages.
///
/// - `done`: the tables that the report has a part of.
#[must_use]
pub fn tables_left(done: impl IntoIterator<Item = ContentEntity>) -> Vec<&'static str> {
    let done: Vec<ContentEntity> = done.into_iter().collect();
    ContentEntity::ALL
        .into_iter()
        .filter(|table| !done.contains(table))
        .map(ContentEntity::as_str)
        .collect()
}

#[cfg(test)]
mod tests {
    use std::{fmt::Write as _, sync::LazyLock};

    use proptest::prelude::*;

    use super::*;
    use crate::domain::{
        content_normalize::renormalise,
        import_mysql::{
            body_diffs::testing::no_diffs,
            defects::{DefectOutcome, DefectRecord, PageSlug},
            options::Mode,
            resolutions::{ResolutionFile, parse},
            signoff::{BodyLists, bodies_block},
        },
        rich_text::{SanitizePolicy, Sanitizer, serve::ReadRefusal},
    };

    static SANITIZER: LazyLock<Sanitizer> = LazyLock::new(|| {
        Sanitizer::new(SanitizePolicy::content_v1()).expect("content-v1 is a valid policy")
    });

    /// At the fixed point, with nothing to report.
    const CLEAN: &str = "<p>Szöveg</p>";
    /// Only the encoding changes.
    const ENTITIES: &str = "<p>Sz&ouml;veg</p>";
    /// N7 unwraps the `div`, which no step planned.
    const UNPLANNED: &str = r#"<div class="doboz"><p>Szöveg</p></div>"#;
    /// One occurrence of the dead host in a link and two in its text, and
    /// two images without alternative text around one that has it.
    const LISTED: &str = r#"<p><a href="https://backend.verseghy-gimnazium.net/admin">backend.verseghy-gimnazium.net backend.verseghy-gimnazium.net</a></p><p><img src="/storage/uploads/a.jpg"></p><p><img src="/storage/uploads/b.jpg" alt="Kép"></p><p><img src="/storage/uploads/c.jpg" alt=" "></p>"#;

    const POSTS: ContentEntity = ContentEntity::Posts;
    const PAGES: ContentEntity = ContentEntity::Pages;

    fn id(number: u32) -> NonZeroU32 {
        NonZeroU32::new(number).expect("a row id")
    }

    fn refusal() -> Refusal {
        Refusal {
            reason: ReadRefusal::ContentTooDeep,
            detail: "nested 101 deep, over the limit of 100".to_owned(),
        }
    }

    /// The published post `number` with `source` as its body, normalised as
    /// the content service does it.
    fn body(number: u32, source: Option<&'static str>) -> LegacyBody<'static> {
        let outcome = source.map_or(BodyOutcome::NoBody, |source| {
            let settled = renormalise(source, &SANITIZER).expect("a small body settles");
            BodyOutcome::Normalised {
                changed: settled.html.as_str() != source,
                report: settled.report,
            }
        });
        LegacyBody {
            row: BodyRow::Post(id(number)),
            path: Some(PublicPath::Post(id(number))),
            source,
            outcome,
        }
    }

    fn draft(body: LegacyBody<'static>) -> LegacyBody<'static> {
        LegacyBody { path: None, ..body }
    }

    /// `body` as the body of the page with its id, at `/information/oldal`.
    fn page(body: LegacyBody<'static>) -> LegacyBody<'static> {
        LegacyBody {
            row: BodyRow::Page(body.row.id()),
            path: PageSlug::new("oldal").map(PublicPath::Page),
            ..body
        }
    }

    fn refused(number: u32, source: &'static str) -> LegacyBody<'static> {
        LegacyBody {
            row: BodyRow::Post(id(number)),
            path: Some(PublicPath::Post(id(number))),
            source: Some(source),
            outcome: BodyOutcome::Refused(refusal()),
        }
    }

    /// A resolution file with an `N7-accept` entry for each `(field, id,
    /// signed body)`.
    fn file(entries: &[(&str, u32, &str)]) -> ResolutionFile {
        let mut text = "version = 1\n".to_owned();
        for (field, id, signed) in entries {
            // Writing into a `String` cannot fail.
            let _ = write!(
                text,
                "[[N7-accept]]\n{field} = {id}\nexpect_content_sha256 = \"{}\"\n",
                FileDigest::of(signed.as_bytes())
            );
        }
        parse(&text).expect("a valid file")
    }

    /// The outcomes that the detector recorded for `defect`, by subject.
    fn outcomes(part: &DefectsPart, defect: DefectId) -> Vec<(Subject, DefectOutcome)> {
        part.records()
            .iter()
            .filter(|record| record.defect == defect)
            .map(|record| (record.subject.clone(), record.outcome))
            .collect()
    }

    fn record(part: &DefectsPart, defect: DefectId, post: u32) -> &DefectRecord {
        part.records()
            .iter()
            .find(|record| record.defect == defect && record.subject == Subject::Post(id(post)))
            .unwrap_or_else(|| panic!("no {defect} record of post {post}"))
    }

    #[test]
    fn null_bodies_are_listed_unchanged_and_an_empty_body_is_none() {
        let bodies = [
            body(1, None),
            draft(body(2, None)),
            body(3, Some("")),
            body(4, Some(CLEAN)),
        ];
        for mode in [Mode::DryRun, Mode::Apply] {
            let mut part = DefectsPart::default();
            let empty = ResolutionFile::default();
            let summary = review(
                &DefectDetector::new(mode, &empty),
                POSTS,
                &bodies,
                &mut part,
            )
            .expect("a NULL body stops nothing");
            assert_eq!(summary, N7Summary::default(), "{mode:?}");
            assert_eq!(part.checked(), [DefectId::D4, DefectId::N7]);
            assert_eq!(
                outcomes(&part, DefectId::D4),
                [
                    (Subject::Post(id(1)), DefectOutcome::Unchanged),
                    (Subject::Post(id(2)), DefectOutcome::Unchanged),
                ]
            );
            // A draft has no page that the editors could open.
            assert_eq!(
                record(&part, DefectId::D4, 1).paths,
                [PublicPath::Post(id(1))]
            );
            assert_eq!(record(&part, DefectId::D4, 2).paths, []);
            assert_eq!(record(&part, DefectId::D4, 2).found, Some(Value::Null));
            assert_eq!(part.conclude(), Ok(()));
        }
    }

    #[test]
    fn a_stored_body_is_judged_whole_unless_its_removal_is_open() {
        let written = FileDigest::of(CLEAN.as_bytes());
        let expected = |body: LegacyBody<'static>, accepted: &[BodyRow]| {
            body.expected_check(written, accepted)
                .map(|expected| (expected.written, expected.judged, expected.public))
        };
        // Nothing is stored for the first two.
        assert_eq!(expected(body(1, None), &[]), None);
        assert_eq!(expected(refused(2, CLEAN), &[]), None);
        assert_eq!(
            expected(body(3, Some(CLEAN)), &[]),
            Some((written, true, true))
        );
        assert_eq!(
            expected(draft(body(3, Some(""))), &[]),
            Some((written, true, false))
        );
        for (accepted, judged) in [(vec![], false), (vec![BodyRow::Post(id(4))], true)] {
            assert_eq!(
                expected(body(4, Some(UNPLANNED)), &accepted),
                Some((written, judged, true))
            );
        }
        // An entry for the page 4 says nothing about the post 4.
        assert_eq!(
            expected(body(4, Some(UNPLANNED)), &[BodyRow::Page(id(4))]),
            Some((written, false, true))
        );
    }

    #[test]
    fn a_dry_run_lists_every_unplanned_removal_and_apply_stops_naming_the_rules() {
        let bodies = [
            body(5, Some(CLEAN)),
            body(91, Some(UNPLANNED)),
            draft(body(92, Some(UNPLANNED))),
        ];
        let empty = ResolutionFile::default();
        let mut part = DefectsPart::default();
        let summary = review(
            &DefectDetector::new(Mode::DryRun, &empty),
            POSTS,
            &bodies,
            &mut part,
        )
        .expect("a dry run goes on");
        assert_eq!(
            outcomes(&part, DefectId::N7),
            [
                (Subject::Post(id(91)), DefectOutcome::Uncovered),
                (Subject::Post(id(92)), DefectOutcome::Uncovered),
            ]
        );
        assert_eq!(
            record(&part, DefectId::N7, 91).paths,
            [PublicPath::Post(id(91))]
        );
        assert_eq!(record(&part, DefectId::N7, 92).paths, []);
        assert_eq!(summary.refusals.len(), 2);
        assert!(part.conclude().is_err(), "the dry run fails at its end");

        let mut part = DefectsPart::default();
        let stopped = review(
            &DefectDetector::new(Mode::Apply, &empty),
            POSTS,
            &bodies,
            &mut part,
        )
        .expect_err("apply stops");
        assert_eq!(BodiesRefusal::N7(summary.refusals[0].clone()), stopped);
        let message = stopped.to_string();
        assert!(
            message.starts_with(
                "refusing to import: N7, post 91: the sanitiser removed what no normaliser step \
                 planned: "
            ),
            "{message}"
        );
        assert!(message.contains("element_unwrapped div ×1"), "{message}");
        assert!(!message.contains("Szöveg"), "{message}");
        // The Defects part still names the row.
        assert_eq!(outcomes(&part, DefectId::N7).len(), 1);
    }

    #[test]
    fn an_entry_accepts_its_post_and_a_page_s_entry_is_left_to_the_pages() {
        let signed = file(&[("post_id", 91, UNPLANNED), ("page_id", 9, UNPLANNED)]);
        for mode in [Mode::DryRun, Mode::Apply] {
            let mut part = DefectsPart::default();
            let summary = review(
                &DefectDetector::new(mode, &signed),
                POSTS,
                &[body(91, Some(UNPLANNED))],
                &mut part,
            )
            .expect("the entry accepts the body");
            assert_eq!(summary.accepted, [BodyRow::Post(id(91))]);
            assert!(summary.passed());
            assert_eq!(
                outcomes(&part, DefectId::N7),
                [(Subject::Post(id(91)), DefectOutcome::Covered)]
            );
            assert_eq!(part.conclude(), Ok(()));
        }
    }

    #[test]
    fn the_pages_have_n7_and_no_d4_with_their_own_entries_and_paths() {
        // Post 91's entry is met by the posts' review, and page 7's body is
        // the one that its own was signed for.
        let signed = file(&[("post_id", 91, UNPLANNED), ("page_id", 7, UNPLANNED)]);
        let bodies = [
            page(body(5, Some(CLEAN))),
            page(body(7, Some(UNPLANNED))),
            page(body(91, Some(UNPLANNED))),
        ];
        let mut part = DefectsPart::default();
        let detector = DefectDetector::new(Mode::DryRun, &signed);
        let summary = review(&detector, PAGES, &bodies, &mut part).expect("a dry run goes on");
        assert_eq!(part.checked(), [DefectId::N7]);
        assert_eq!(
            outcomes(&part, DefectId::N7),
            [
                (Subject::Page(id(7)), DefectOutcome::Covered),
                (Subject::Page(id(91)), DefectOutcome::Uncovered),
            ]
        );
        let paths = &part.records()[0].paths;
        assert_eq!(
            paths,
            &[PublicPath::Page(PageSlug::new("oldal").expect("a slug"))]
        );
        assert_eq!(summary.accepted, [BodyRow::Page(id(7))]);
        assert!(
            matches!(
                summary.refusals.as_slice(),
                [N7Refusal::Unplanned { row, .. }] if *row == BodyRow::Page(id(91))
            ),
            "{summary:?}"
        );

        let detector = DefectDetector::new(Mode::Apply, &signed);
        let stopped = review(&detector, PAGES, &bodies, &mut DefectsPart::default())
            .expect_err("apply stops")
            .to_string();
        assert!(
            stopped.starts_with("refusing to import: N7, page 91: the sanitiser removed "),
            "{stopped}"
        );
    }

    #[test]
    fn an_entry_whose_page_is_gone_is_a_problem_of_the_pages_alone() {
        let signed = file(&[("page_id", 9, UNPLANNED)]);
        let detector = DefectDetector::new(Mode::Apply, &signed);
        review(&detector, POSTS, &[], &mut DefectsPart::default())
            .expect("the posts leave it to the pages");
        let stopped =
            review(&detector, PAGES, &[], &mut DefectsPart::default()).expect_err("no such page");
        assert!(
            matches!(
                stopped,
                BodiesRefusal::N7(N7Refusal::NoSuchBody { row, .. }) if row == BodyRow::Page(id(9))
            ),
            "{stopped:?}"
        );
    }

    #[test]
    fn a_refused_page_keeps_its_entry() {
        let signed = file(&[("page_id", 8, UNPLANNED)]);
        let bodies = [page(refused(8, UNPLANNED))];
        let mut part = DefectsPart::default();
        let detector = DefectDetector::new(Mode::Apply, &signed);
        let summary = review(&detector, PAGES, &bodies, &mut part)
            .expect("the row's refusal is the writer's");
        assert_eq!(summary, N7Summary::default());
        assert_eq!(outcomes(&part, DefectId::N7), []);
        assert_eq!(bodies[0].refusal(), Some(TargetRule::Body(refusal())));
    }

    #[test]
    fn an_entry_whose_post_has_no_body_is_a_problem() {
        let signed = file(&[("post_id", 7, UNPLANNED)]);
        for bodies in [vec![], vec![body(7, None)]] {
            let mut part = DefectsPart::default();
            let stopped = review(
                &DefectDetector::new(Mode::Apply, &signed),
                POSTS,
                &bodies,
                &mut part,
            )
            .expect_err("apply stops");
            assert!(
                matches!(
                    stopped,
                    BodiesRefusal::N7(N7Refusal::NoSuchBody { row, .. })
                        if row == BodyRow::Post(id(7))
                ),
                "{stopped:?}"
            );
            assert_eq!(
                outcomes(&part, DefectId::N7),
                [(Subject::Post(id(7)), DefectOutcome::Stale)]
            );
        }
    }

    #[test]
    fn a_refused_body_is_the_row_s_refusal_and_keeps_its_entry() {
        // The entry was signed for these bytes; it is neither unused nor
        // stale, because N7 never ran on the body.
        let signed = file(&[("post_id", 8, UNPLANNED)]);
        let bodies = [refused(8, UNPLANNED)];
        for mode in [Mode::DryRun, Mode::Apply] {
            let mut part = DefectsPart::default();
            let summary = review(
                &DefectDetector::new(mode, &signed),
                POSTS,
                &bodies,
                &mut part,
            )
            .expect("the row's refusal is the table writer's");
            assert_eq!(summary, N7Summary::default());
            assert_eq!(outcomes(&part, DefectId::N7), []);
        }
        assert_eq!(bodies[0].refusal(), Some(TargetRule::Body(refusal())));
        assert_eq!(bodies[0].exemption(), None);
    }

    #[test]
    fn a_refused_body_whose_entry_was_signed_for_other_bytes_is_a_problem_of_its_own() {
        let other = file(&[("post_id", 8, "<p>Régi</p>")]);
        let bodies = [refused(8, UNPLANNED)];
        let mut part = DefectsPart::default();
        let summary = review(
            &DefectDetector::new(Mode::DryRun, &other),
            POSTS,
            &bodies,
            &mut part,
        )
        .expect("a dry run goes on");
        assert!(
            matches!(
                summary.refusals.as_slice(),
                [N7Refusal::PreconditionMismatch { removals: None, .. }]
            ),
            "{summary:?}"
        );
        // The Defects part and the dry run's error name it too, with what to
        // do (ADR 0047 §2).
        assert_eq!(
            outcomes(&part, DefectId::N7),
            [(Subject::Post(id(8)), DefectOutcome::Stale)]
        );
        let problems = part.conclude().expect_err("the dry run fails at its end");
        let [problem] = problems.lines.as_slice() else {
            panic!("{problems:?}");
        };
        assert!(
            problem.starts_with(
                "N7 post 8: the precondition of N7-accept[1] does not hold: expect_content_sha256 \
                 is "
            ) && problem.contains(
                "if the normaliser refuses the body now, fix the body and sign the entry again"
            ),
            "{problem}"
        );

        let stopped = review(
            &DefectDetector::new(Mode::Apply, &other),
            POSTS,
            &bodies,
            &mut DefectsPart::default(),
        )
        .expect_err("apply stops at the entry");
        assert_eq!(BodiesRefusal::N7(summary.refusals[0].clone()), stopped);
    }

    #[test]
    fn a_body_with_images_without_alt_text_is_exempted_once() {
        assert_eq!(body(1, Some(CLEAN)).exemption(), None);
        assert_eq!(body(1, None).exemption(), None);
        assert_eq!(
            body(12, Some(LISTED)).exemption(),
            Some(ExemptedRow {
                key: RowKey::id(12),
                field: "content",
                exemption: Exemption::ImageAltRequired { images: 2 },
            })
        );
    }

    #[test]
    fn the_tables_that_a_run_did_not_get_to_are_named() {
        assert_eq!(tables_left([]), ["posts", "pages"]);
        assert_eq!(tables_left([POSTS]), ["pages"]);
        assert_eq!(tables_left([POSTS, PAGES]), Vec::<&str>::new());
    }

    #[test]
    fn the_report_counts_every_body_and_lists_those_with_findings() {
        let bodies = [
            body(1, None),
            body(2, Some(CLEAN)),
            body(3, Some(ENTITIES)),
            body(4, Some(UNPLANNED)),
            draft(body(5, Some(LISTED))),
            refused(6, "<p>mély</p>"),
        ];
        let part = BodiesPart::new(POSTS, &bodies, no_diffs(POSTS));
        assert_eq!(
            (
                part.without_body,
                part.unchanged,
                part.changed,
                part.refused
            ),
            (1, 1, 3, 1)
        );
        assert_eq!(part.n7, None);
        assert_eq!(
            part.findings.iter().map(|row| row.id).collect::<Vec<_>>(),
            [id(4), id(5), id(6)]
        );
        assert_eq!(part.findings[2].result, Err(refusal()));
        assert_eq!(
            part.sign_off_lists(),
            listed(5, None),
            "a draft has no page to open"
        );
    }

    /// What the body [`LISTED`] of the row `number` at `path` gives the two
    /// lists of the sheet.
    fn listed(number: u32, path: Option<PublicPath>) -> ListedBodies {
        ListedBodies {
            dead_host: vec![DeadHostBody {
                id: id(number),
                path: path.clone(),
                occurrences: 3,
            }],
            without_alt: vec![ImagesBody {
                id: id(number),
                path,
                positions: vec![1, 3],
            }],
        }
    }

    #[test]
    fn a_page_is_listed_by_the_rule_of_the_posts_with_a_path_of_its_own() {
        let no_address = LegacyBody {
            path: None,
            ..page(body(7, Some(LISTED)))
        };
        for (row, path) in [
            (body(5, Some(LISTED)), Some(PublicPath::Post(id(5)))),
            (
                page(body(5, Some(LISTED))),
                PageSlug::new("oldal").map(PublicPath::Page),
            ),
            (no_address, None),
        ] {
            let (table, number) = (row.row.table(), row.row.id().get());
            // A body with nothing to report is on no list.
            let clean = LegacyBody {
                row: BodyRow::new(table, id(90)),
                ..body(90, Some(CLEAN))
            };
            let part = BodiesPart::new(table, &[row, clean], no_diffs(table));
            assert_eq!(part.sign_off_lists(), listed(number, path));
        }
    }

    #[test]
    fn an_image_that_the_import_drops_does_not_count_in_a_place_on_the_sheet() {
        // The sanitiser refuses a picture from another host, so the image
        // without alternative text is the first of those that are kept and
        // the second of the legacy body: the sheet's text says so.
        const DROPPED: &str = r#"<p><img src="https://example.com/a.jpg" alt="Kép"></p><p><img src="/storage/uploads/b.jpg"></p>"#;
        let lists = |table, row| BodiesPart::new(table, &[row], no_diffs(table)).sign_off_lists();
        let sheet = bodies_block(&BodyLists {
            posts: lists(POSTS, body(5, Some(DROPPED))),
            pages: Some(lists(PAGES, page(body(6, Some(DROPPED))))),
        });
        assert!(sheet.contains("azok közül, amelyeket az import megtart"));
        for row in ["| 5 | /posts/5 | 1 |", "| 6 | /information/oldal | 1 |"] {
            assert!(sheet.lines().any(|line| line == row), "{row} in {sheet}");
        }
    }

    /// The source body of each kind that a generated run may have; the last
    /// one is a body that the normaliser refuses.
    const KINDS: [Option<&str>; 7] = [
        None,
        Some(""),
        Some(CLEAN),
        Some(ENTITIES),
        Some(UNPLANNED),
        Some(LISTED),
        Some(UNPLANNED),
    ];

    /// The place in [`KINDS`] of the body with an unplanned removal, and of
    /// the refused one.
    const UNPLANNED_KIND: usize = 4;
    const REFUSED_KIND: usize = 6;

    /// A body of one of [`KINDS`], published or not, and whether an entry
    /// names it, signed for its bytes or for others.
    fn any_body() -> impl Strategy<Value = (usize, bool, Option<bool>)> {
        (0..KINDS.len(), any::<bool>(), any::<Option<bool>>())
    }

    proptest! {
        // Whatever the bodies and the entries, every body is counted once; a
        // dry run collects exactly the unplanned removals without an entry,
        // the entries signed for other bytes, of refused bodies too, and
        // those of rows without a body; the review and the Defects part
        // name the same rows; and apply stops if and only if there is one.
        // The other table's entries for the same ids change nothing.
        #[test]
        fn every_body_is_counted_and_both_modes_agree(
            table in prop::sample::select(ContentEntity::ALL.to_vec()),
            kinds in prop::collection::vec(any_body(), 0..12),
        ) {
            let (field, other) = match table {
                ContentEntity::Posts => ("post_id", "page_id"),
                ContentEntity::Pages => ("page_id", "post_id"),
            };
            let bodies: Vec<LegacyBody<'static>> = (1_u32..)
                .zip(&kinds)
                .map(|(number, &(kind, published, _))| {
                    let body = match KINDS[kind] {
                        Some(source) if kind == REFUSED_KIND => refused(number, source),
                        source => body(number, source),
                    };
                    match table {
                        ContentEntity::Pages => page(body),
                        ContentEntity::Posts if published => body,
                        ContentEntity::Posts => draft(body),
                    }
                })
                .collect();
            let part = BodiesPart::new(table, &bodies, no_diffs(table));
            prop_assert_eq!(
                part.without_body + part.unchanged + part.changed + part.refused,
                bodies.len()
            );
            let entries: Vec<(&str, u32, &str)> = (1_u32..)
                .zip(&kinds)
                .filter_map(|(number, &(kind, _, entry))| {
                    let signed = match (entry?, KINDS[kind]) {
                        (true, Some(source)) => source,
                        (true, None) | (false, _) => "<p>Régi</p>",
                    };
                    Some([(field, number, signed), (other, number, "<p>Másik</p>")])
                })
                .flatten()
                .collect();
            let expected: BTreeSet<BodyRow> = (1_u32..)
                .zip(&kinds)
                .filter(|(_, (kind, _, entry))| match entry {
                    Some(signed_for_these) => !signed_for_these || KINDS[*kind].is_none(),
                    None => *kind == UNPLANNED_KIND,
                })
                .map(|(number, _)| BodyRow::new(table, id(number)))
                .collect();
            let signed = file(&entries);
            let mut defects = DefectsPart::default();
            let summary = review(&DefectDetector::new(Mode::DryRun, &signed), table, &bodies, &mut defects)
                .expect("a dry run goes on");
            let refused: BTreeSet<BodyRow> = summary
                .refusals
                .iter()
                .map(|refusal| match refusal {
                    N7Refusal::Unplanned { row, .. }
                    | N7Refusal::PreconditionMismatch { row, .. }
                    | N7Refusal::NoSuchBody { row, .. } => *row,
                })
                .collect();
            prop_assert_eq!(&refused, &expected);
            prop_assert_eq!(summary.refusals.len(), expected.len());
            let problems: Vec<Subject> = outcomes(&defects, DefectId::N7)
                .into_iter()
                .filter(|(_, outcome)| outcome.is_problem())
                .map(|(subject, _)| subject)
                .collect();
            prop_assert_eq!(
                problems,
                expected.iter().copied().map(Subject::from).collect::<Vec<_>>()
            );
            prop_assert_eq!(defects.conclude().is_ok(), summary.passed());
            let applied = review(
                &DefectDetector::new(Mode::Apply, &signed),
                table,
                &bodies,
                &mut DefectsPart::default(),
            );
            prop_assert_eq!(applied.is_ok(), summary.passed());
        }
    }
}
