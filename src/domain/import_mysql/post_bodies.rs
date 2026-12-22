//! The bodies of the legacy posts (docs/design/data-migration.md §6.1, §7,
//! parity POS-C06 and POS-C07): what the import does with the outcome of the
//! normaliser, body by body, and what the run report and the sign-off sheet
//! say about it.
//!
//! The posts step runs every body that is not NULL through the content
//! write service (`models::content::ContentSanitising::renormalise`), which
//! normalises and sanitises it and makes the columns to store: the body, its
//! search text, the policy and the integrity tag. This module takes the
//! outcome of each ([`PostBody`]) and decides about all of them together,
//! before the step builds a row:
//!
//! - **A NULL body stays NULL** (D4, [`NullBodies`], §8.1): no normaliser runs,
//!   and every such post is listed as imported unchanged. An empty body is
//!   a body, not a NULL.
//! - **N7** ([`PostRemovals`], [`review`]): a body from which the sanitiser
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
//! - **A body that the normaliser refuses** (`Refusal`: over a limit, an
//!   invariant of the sanitiser, no fixed point) has nothing that may be
//!   stored. Its row is refused by [`TargetRule::Body`]: `apply` stops at
//!   the first, a dry run lists every one and leaves the row out (ADR 0047
//!   §2; research: DECISIONS R29 (D140)). Its `N7-accept` entry, if it has
//!   one, is not taken for one that is no longer needed; one that was
//!   signed for other bytes is a problem of its own beside the refusal.
//! - **Images without alternative text** are imported as they are and
//!   exempt the row from the save-time rule ([`PostBody::exemption`], §4.3).
//!
//! **What is reported** ([`BodiesPart`], §7.2, §11.3): how many bodies there
//! are, changed or not, and, for each body with something to report, the
//! rules that changed it, N7's unplanned removals, the occurrences of the
//! dead host that N6 leaves, the images without alternative text and the
//! images wider than content-v1's bound (editor.md §16 item 5). The report
//! is private, so it may quote the few characters around a dead host and an
//! image's `src`. The sign-off sheet leaves staging, so its two lists
//! ([`BodiesPart::sign_off_lists`]) hold ids and numbers only (ADR 0114).

use std::{collections::BTreeSet, fmt, num::NonZeroU32};

use super::{
    defects::{
        DefectDetector, DefectId, DefectRefusal, DefectRule, DefectsPart, Instance, NoEntry,
        Proposal, PublicPath, Subject, Value, Word,
    },
    n7_review::{N7Refusal, N7Review, N7Summary},
    resolutions::{BodyRow, FileDigest, N7Accept},
    signoff::{BodyLists, DeadHostPost, ImagesPost},
    tables::{ExemptedRow, Exemption, TargetRule},
    values::RowKey,
};
use crate::domain::{content_normalize::Refusal, normalise::NormaliseReport, posts::CONTENT_FIELD};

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

/// A legacy post's body with what became of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostBody<'a> {
    /// The post's id.
    pub id: NonZeroU32,
    /// Whether the post is published, which decides whether the editors can
    /// open it on the live site.
    pub published: bool,
    /// The source `content`, `None` for NULL.
    pub source: Option<&'a str>,
    /// What became of it.
    pub outcome: BodyOutcome,
}

impl PostBody<'_> {
    /// The rule that refuses the post's row because of its body, or `None`
    /// for a body that is stored and for none.
    #[must_use]
    pub fn refusal(&self) -> Option<TargetRule> {
        match &self.outcome {
            BodyOutcome::Refused(refusal) => Some(TargetRule::Body(refusal.clone())),
            BodyOutcome::NoBody | BodyOutcome::Normalised { .. } => None,
        }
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
            key: RowKey::id(self.id.get().into()),
            field: CONTENT_FIELD,
            exemption: Exemption::ImageAltRequired { images },
        })
    }
}

/// What D4 and N7 read of a post's body: nothing of its text, so none can
/// reach the Defects part or the sign-off sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BodyFacts {
    /// The post's id.
    pub id: NonZeroU32,
    /// Whether the post is published.
    pub published: bool,
    /// The SHA-256 of the source `content`, `None` for NULL.
    pub source: Option<FileDigest>,
    /// Whether the sanitiser removed what no normaliser step planned.
    pub unplanned: bool,
}

impl From<&PostBody<'_>> for BodyFacts {
    /// The facts of `body` that the two rules read.
    fn from(body: &PostBody<'_>) -> Self {
        Self {
            id: body.id,
            published: body.published,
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
    /// Where the editors can see the post on the live site: `/posts/<id>`
    /// for a published post, nothing for a draft, which the live site shows
    /// only through its preview link (`super::post_dates`).
    fn paths(&self) -> Vec<PublicPath> {
        if self.published {
            vec![PublicPath::Post(self.id)]
        } else {
            Vec::new()
        }
    }

    /// The source body as an `N7-accept` entry's precondition compares it,
    /// `None` for a NULL body, which no entry can accept.
    fn digest(&self) -> Option<Value> {
        self.source.map(|digest| Value::Sha256(digest.0))
    }
}

/// The row of the post that `subject` names, if any.
fn find<'a>(rows: &'a [BodyFacts], subject: &Subject) -> Option<&'a BodyFacts> {
    let Subject::Post(id) = subject else {
        return None;
    };
    rows.iter().find(|row| row.id == *id)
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
            .map(|row| Instance::new(Subject::Post(row.id), Value::Null).with_paths(row.paths()))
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

/// N7's rule over the posts (data-migration.md §7.1, §8.2): a body from
/// which the sanitiser removed what no normaliser step planned, found as the
/// SHA-256 of its source. It has no default: an entry accepts the body, or
/// the editors change it.
///
/// The section's entries may name pages too, whose bodies have their own
/// run of N7, and posts whose body the normaliser refused, whose refusal the
/// import reports on its own. The rule covers neither, so that their entries
/// are not judged by a body it has not seen. The precondition needs no
/// normaliser, though: an entry signed for other bytes than its post's body
/// is a problem whatever became of the body, so the rule covers a refused
/// post whose entry is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PostRemovals {
    /// The posts whose body the normaliser refused, but for those whose
    /// entry was signed for other bytes.
    pub refused: BTreeSet<NonZeroU32>,
}

impl PostRemovals {
    /// The rule over `bodies` with the entries of the resolution file.
    ///
    /// - `bodies`: every legacy post, each with what became of its body.
    /// - `accepts`: the file's `N7-accept` entries, of the posts at least.
    #[must_use]
    pub fn new(bodies: &[PostBody<'_>], accepts: &[N7Accept]) -> Self {
        let signed_for_others = |body: &PostBody<'_>| {
            let row = BodyRow::Post(body.id);
            accepts
                .iter()
                .find(|entry| entry.body == row)
                .zip(body.source)
                .is_some_and(|(entry, source)| {
                    entry.expect_content_sha256 != FileDigest::of(source.as_bytes()).0
                })
        };
        Self {
            refused: bodies
                .iter()
                .filter(|body| matches!(body.outcome, BodyOutcome::Refused(_)))
                .filter(|body| !signed_for_others(body))
                .map(|body| body.id)
                .collect(),
        }
    }
}

impl DefectRule for PostRemovals {
    type Row = BodyFacts;
    type Entry = N7Accept;
    type Resolution = ();
    const DEFECT: DefectId = DefectId::N7;

    /// Every body with an unplanned removal, with the post's public page if
    /// it is published.
    fn detect(&self, rows: &[BodyFacts]) -> Vec<Instance<()>> {
        rows.iter()
            .filter(|row| row.unplanned)
            .filter_map(|row| {
                let instance = Instance::new(Subject::Post(row.id), row.digest()?);
                Some(instance.with_paths(row.paths()))
            })
            .collect()
    }

    /// The SHA-256 of the post's source body, or `None` for a post that is
    /// gone or has none.
    fn found(&self, rows: &[BodyFacts], subject: &Subject) -> Option<Value> {
        find(rows, subject).and_then(BodyFacts::digest)
    }

    /// Every post but those of [`Self::refused`].
    fn covers(&self, subject: &Subject) -> bool {
        matches!(subject, Subject::Post(id) if !self.refused.contains(id))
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

/// Judges the bodies of every legacy post: D4 and N7 through the run's
/// detector, and N7 again through its own review, whose summary names what
/// N7 removed (the module documentation).
///
/// - `detector`: the run's defect detector, with its mode and resolution
///   file.
/// - `bodies`: every legacy post, each with what became of its body.
/// - `defects`: the run's Defects part, which gains the D4 and N7 records,
///   also when the review stops the run.
///
/// # Errors
///
/// In `apply`, the first body with an unplanned removal that no entry
/// accepts, the first entry signed for other bytes, or the first entry
/// whose post has no body. A dry run lists them all in the summary's
/// `refusals` and in `defects`, which fails the run at its end; the two name
/// the same posts, also where the normaliser refused the body of an entry
/// that was signed for other bytes.
pub fn review(
    detector: &DefectDetector<'_>,
    bodies: &[PostBody<'_>],
    defects: &mut DefectsPart,
) -> Result<N7Summary, BodiesRefusal> {
    let facts: Vec<BodyFacts> = bodies.iter().map(BodyFacts::from).collect();
    detector
        .run(&NullBodies, &facts, defects)
        .map_err(BodiesRefusal::Defect)?;
    // The pages have their own bodies, so their entries are theirs to meet.
    let accepts: Vec<N7Accept> = detector
        .file()
        .n7_accept
        .iter()
        .filter(|entry| matches!(entry.body, BodyRow::Post(_)))
        .cloned()
        .collect();
    // Its error waits for the review's, which names the same problem with
    // the removals and their rules.
    let judged = detector.run(&PostRemovals::new(bodies, &accepts), &facts, defects);
    let mut review = N7Review::new(detector.mode(), &accepts);
    for body in bodies {
        let row = BodyRow::Post(body.id);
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
    /// The post's id.
    pub id: NonZeroU32,
    /// Whether the post is published.
    pub published: bool,
    /// What the normaliser changed and observed, or why it refused the body.
    pub result: Result<NormaliseReport, Refusal>,
}

/// The bodies of one table in the run report (data-migration.md §7.2,
/// §11.3), which its Rule hits section and `summary.json` show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodiesPart {
    /// The target table: `posts`.
    pub table: &'static str,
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
    #[must_use]
    pub fn new(table: &'static str, bodies: &[PostBody<'_>]) -> Self {
        let mut part = Self {
            table,
            without_body: 0,
            unchanged: 0,
            changed: 0,
            refused: 0,
            n7: None,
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
                id: body.id,
                published: body.published,
                result,
            });
        }
        part
    }

    /// The two lists of the bodies on the editors' sign-off sheet
    /// (data-migration.md §8.2): the posts whose body still names the dead
    /// host, with the number of occurrences (§13 item 4), and the posts with
    /// images that have no usable alternative text, with the images' places
    /// among those that the import keeps (§7.1): the normaliser lists them
    /// in its output, so an image that it removes does not count. Ids and
    /// numbers only (ADR 0114).
    #[must_use]
    pub fn sign_off_lists(&self) -> BodyLists {
        let mut lists = BodyLists::default();
        for body in &self.findings {
            let Ok(report) = &body.result else {
                continue;
            };
            let occurrences: usize = report.dead_host_kept().iter().map(|seen| seen.count).sum();
            if occurrences > 0 {
                lists.dead_host.push(DeadHostPost {
                    post: body.id,
                    published: body.published,
                    occurrences,
                });
            }
            let positions: Vec<usize> = report
                .images_without_alt()
                .iter()
                .map(|image| image.position)
                .collect();
            if !positions.is_empty() {
                lists.without_alt.push(ImagesPost {
                    post: body.id,
                    published: body.published,
                    positions,
                });
            }
        }
        lists
    }
}

#[cfg(test)]
mod tests {
    use std::{fmt::Write as _, sync::LazyLock};

    use proptest::prelude::*;

    use super::*;
    use crate::domain::{
        content_normalize::renormalise,
        import_mysql::{
            defects::{DefectOutcome, DefectRecord},
            options::Mode,
            resolutions::{ResolutionFile, parse},
            signoff::bodies_block,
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
    fn body(number: u32, source: Option<&'static str>) -> PostBody<'static> {
        let outcome = source.map_or(BodyOutcome::NoBody, |source| {
            let settled = renormalise(source, &SANITIZER).expect("a small body settles");
            BodyOutcome::Normalised {
                changed: settled.html.as_str() != source,
                report: settled.report,
            }
        });
        PostBody {
            id: id(number),
            published: true,
            source,
            outcome,
        }
    }

    fn draft(body: PostBody<'static>) -> PostBody<'static> {
        PostBody {
            published: false,
            ..body
        }
    }

    fn refused(number: u32, source: &'static str) -> PostBody<'static> {
        PostBody {
            id: id(number),
            published: true,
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
            let summary = review(&DefectDetector::new(mode, &empty), &bodies, &mut part)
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
    fn an_entry_whose_post_has_no_body_is_a_problem() {
        let signed = file(&[("post_id", 7, UNPLANNED)]);
        for bodies in [vec![], vec![body(7, None)]] {
            let mut part = DefectsPart::default();
            let stopped = review(
                &DefectDetector::new(Mode::Apply, &signed),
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
            let summary = review(&DefectDetector::new(mode, &signed), &bodies, &mut part)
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
    fn the_report_counts_every_body_and_lists_those_with_findings() {
        let bodies = [
            body(1, None),
            body(2, Some(CLEAN)),
            body(3, Some(ENTITIES)),
            body(4, Some(UNPLANNED)),
            draft(body(5, Some(LISTED))),
            refused(6, "<p>mély</p>"),
        ];
        let part = BodiesPart::new("posts", &bodies);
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
            BodyLists {
                dead_host: vec![DeadHostPost {
                    post: id(5),
                    published: false,
                    occurrences: 3,
                }],
                without_alt: vec![ImagesPost {
                    post: id(5),
                    published: false,
                    positions: vec![1, 3],
                }],
            }
        );
    }

    #[test]
    fn an_image_that_the_import_drops_does_not_count_in_a_place_on_the_sheet() {
        // The sanitiser refuses a picture from another host, so the image
        // without alternative text is the first of those that are kept and
        // the second of the legacy body: the sheet's text says so.
        const DROPPED: &str = r#"<p><img src="https://example.com/a.jpg" alt="Kép"></p><p><img src="/storage/uploads/b.jpg"></p>"#;
        let part = BodiesPart::new("posts", &[body(5, Some(DROPPED))]);
        let lists = part.sign_off_lists();
        assert_eq!(
            lists.without_alt,
            [ImagesPost {
                post: id(5),
                published: true,
                positions: vec![1],
            }]
        );
        let sheet = bodies_block(&lists);
        assert!(sheet.contains("azok közül, amelyeket az import megtart"));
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
        // those of posts without a body; the review and the Defects part
        // name the same posts; and apply stops if and only if there is one.
        #[test]
        fn every_body_is_counted_and_both_modes_agree(
            kinds in prop::collection::vec(any_body(), 0..12),
        ) {
            let bodies: Vec<PostBody<'static>> = (1_u32..)
                .zip(&kinds)
                .map(|(number, &(kind, published, _))| PostBody {
                    published,
                    ..match KINDS[kind] {
                        Some(source) if kind == REFUSED_KIND => refused(number, source),
                        source => body(number, source),
                    }
                })
                .collect();
            let part = BodiesPart::new("posts", &bodies);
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
                    Some(("post_id", number, signed))
                })
                .collect();
            let expected: BTreeSet<NonZeroU32> = (1_u32..)
                .zip(&kinds)
                .filter(|(_, (kind, _, entry))| match entry {
                    Some(signed_for_these) => !signed_for_these || KINDS[*kind].is_none(),
                    None => *kind == UNPLANNED_KIND,
                })
                .map(|(number, _)| id(number))
                .collect();
            let signed = file(&entries);
            let mut defects = DefectsPart::default();
            let summary = review(&DefectDetector::new(Mode::DryRun, &signed), &bodies, &mut defects)
                .expect("a dry run goes on");
            let refused: BTreeSet<NonZeroU32> = summary
                .refusals
                .iter()
                .filter_map(|refusal| match refusal {
                    N7Refusal::Unplanned { row, .. }
                    | N7Refusal::PreconditionMismatch { row, .. }
                    | N7Refusal::NoSuchBody { row, .. } => match row {
                        BodyRow::Post(post) => Some(*post),
                        BodyRow::Page(_) => None,
                    },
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
                expected.iter().copied().map(Subject::Post).collect::<Vec<_>>()
            );
            prop_assert_eq!(defects.conclude().is_ok(), summary.passed());
            let applied = review(
                &DefectDetector::new(Mode::Apply, &signed),
                &bodies,
                &mut DefectsPart::default(),
            );
            prop_assert_eq!(applied.is_ok(), summary.passed());
        }
    }
}
