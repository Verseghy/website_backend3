//! The run report of the `import_mysql` task (docs/design/data-migration.md
//! §11.3): `summary.json`, the machine-readable part that the nightly
//! rehearsal saves (cutover.md §5.2), and `report.md`, the same run for
//! people to read.
//!
//! This module renders both from a [`RunSummary`]; the task writes them into
//! the run's `report` directory. The summary records the run's start, end
//! and duration (ADR 0003: the report carries the run time). Both instants
//! are readings of the app clock that the task took and passed in; nothing
//! here reads a clock (ADR 0008 rule 1, ADR 0010 point 7). The duration is
//! their difference, so it is consistent with them by construction, and it
//! is negative if the system clock was set back during the run.
//!
//! **What differs between two runs of the same dump.** ADR 0003 asks that
//! the same dump give the same rows and the same report. Rendering is
//! deterministic (equal summaries give equal bytes), but a few fields
//! describe the run rather than the data: `started_at`, `finished_at` and
//! `duration_ms` (in the Markdown: Started, Finished and Duration), and the
//! `report` argument, the directory of this one run, which a second run
//! cannot share. A comparison of two runs leaves exactly these out; every
//! other field is the same when the dump and the other arguments are.
//!
//! The report grows with the import: each step adds its part (defects, rule
//! hits, diffs, files, accounts, menu, row counts and checks), and until a step
//! fills a section, the Markdown says so instead of leaving it blank, so an
//! empty section is never read as "nothing found". [`REPORT_FORMAT`] changes
//! only when a field of `summary.json` is renamed or removed; new fields are
//! added without changing it.
//!
//! The first part is the source session's (data-migration.md §3.3): that the
//! schema fingerprint matched, the latest timestamp in the source, which
//! `snapshot_at` did not precede, and every table's `AUTO_INCREMENT`. A run
//! that stopped before the session ended has none of them, and the report
//! says so; its error says why.
//!
//! The second is the defect detectors' (data-migration.md §8, ADR 0047):
//! every instance of a defect whose detector ran, with its entry, its
//! precondition, the source value and the resolution the import proposes,
//! which a dry run applies, and every entry whose subject the rule does not
//! find ([`super::defects`]). The task also writes the editors' sign-off
//! sheet, [`SIGNOFF_FILE`], from the same part ([`RunSummary::to_signoff`],
//! [`super::signoff`]): the only extract of the report that leaves staging,
//! which holds ids, paths and proposed resolutions only, in Hungarian.
//!
//! The third is the table steps' (data-migration.md §10, §11.3): per target
//! table the row counts, the rows that a rule of the target refuses, the id
//! its sequence gives next and the outcome of the checks V1, V2 and V3
//! ([`super::tables`]), V4 with the digest of every column and row
//! ([`super::digests`]), and for a table whose rows name files the outcome of
//! V7 with every missing one ([`super::files`]). The rows exempted from a
//! save-time rule are in the Rule hits section.
//!
//! **The digests of the rows** (`row_digests`) are what two runs are compared
//! by, row by row ([`super::compare`]). They are in `summary.json` only,
//! because nobody reads them. A table whose rows could be guessed from their
//! digests, one of the accounts, has none, and no digest of a column either:
//! its outcome is there, and one digest over all three account tables is in
//! the accounts' part ([`super::digests`] says why).
//!
//! The fourth is the accounts step's (data-migration.md §6.12-§6.15): counts
//! of accounts, roles and grants, the skipped links of the retired permission,
//! the outcome of V10, V3 of the sequence of `roles` and that digest
//! ([`super::accounts`]), never a person.
//!
//! The fifth is the bodies' (data-migration.md §7.2), the posts' and then the
//! pages': how many the normaliser changed, N7's review, and per body the
//! rules that hit, the unplanned removals, the dead-host occurrences, the
//! images without alternative text and the wide ones ([`super::bodies`]). It
//! is in the Rule hits section with the exempted rows.
//!
//! The sixth, the Files section, is the bodies' too: every inline image that
//! became a file, with its path, size, SHA-256 and pixels, and V7 over these
//! files ([`super::inline_images`]). It is one part for the whole run, over
//! the posts and the pages together: a run that stops between the two says
//! which table it did not get to, and its V7 has not run.
//!
//! The seventh is the menu step's (data-migration.md §6.11): every item
//! without a legacy position with the one that it gets, the items whose
//! `page_id` became NULL, the NULL timestamps that became `snapshot_at`, and
//! V9 ([`super::menu_items`]). It holds ids and positions, and no name. An item
//! that a dry run leaves out gets no position, so it is not among the first;
//! the Tables part has it with its rule.
//!
//! The eighth is the data shapes' (ADR 0019 §2): how often each known shape
//! occurs in the source, the rows that took a fallback branch of a transform,
//! and those with a value of a form that data-migration.md §6 does not
//! describe ([`super::shapes`]).
//!
//! The ninth is V8's: how many rows break each invariant, and the first of
//! their ids ([`super::invariants`]), in the Tables section.
//!
//! The tenth is V5's and V6's, one per table with bodies: how many stored
//! bodies were checked and which were not, every failure by the row's id and
//! the kind of difference, the rows whose no-break spaces became fewer, and
//! the count of each form of legacy markup that is left
//! ([`super::body_checks`]). It is in the Tables section too, but for the
//! digests of the bodies, which nobody reads and which are in `summary.json`
//! only. It holds no text of a body, and neither does anything here say more
//! of the diffs than their files' names, counts and digests
//! ([`super::body_diffs`]): the diffs are files of their own.
//!
//! The eleventh is V15's: per column that names a file, how many addresses
//! backend2 made of the legacy rows, how many rows have others in the public
//! API, and the first of their ids ([`super::media_addresses`]), in the Tables
//! section after V8. It holds no address and no file name.
//!
//! **The result of every check, V1 to V12 and V15, is in the Summary section**
//! and in the list `checks` of `summary.json`, one line per check, summed up
//! from the parts above ([`super::checks`]).
//!
//! A run ends with [`ReportParts::conclude`], which fails a dry run that
//! collected a problem in any part (ADR 0047), and any run whose rows name
//! a missing file (V7, data-migration.md §10), break an invariant (V8) or get
//! another media address than backend2 gave them (V15). A body that fails V5 or
//! V6 stops `apply` right after its table and is collected by a dry run.
//!
//! The report is private: it holds draft content and account counts, and
//! the Markdown starts by saying so (data-migration.md §11.3).

use std::{
    collections::BTreeMap,
    fmt::{self, Write as _},
    num::NonZeroU32,
};

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Serialize, Serializer, ser::SerializeMap as _};
use serde_json::{Value, json};

use super::{
    accounts::AccountsPart,
    bodies::{BodiesPart, BodyFindings, tables_left},
    body_checks::{
        self, BodyChecksPart, BodyDifference, BodyDigests, BodyProblem, SpaceCounts, TextDifference,
    },
    body_diffs::BodyDiffsPart,
    checks::{self, CheckResult},
    defects::{
        DefectId, DefectOutcome, DefectProblems, DefectRecord, DefectsPart, EntryRef,
        SHOWN_PROBLEMS, id_list,
    },
    digests::{ColumnDigest, DIGEST_FORMAT, RowDetail, RowId, RunValue, TableDigests},
    files::{MissingFile, TableFiles},
    inline_images::{ExtractedImage, InlineImagesPart, v7_of_all},
    invariants::{InvariantResult, InvariantsPart},
    media_addresses::{ColumnAddresses, MediaAddressesPart},
    menu_items::MenuPart,
    n7_review::N7Summary,
    not_migrated::NOT_MIGRATED_TABLES,
    options::{ImportOptions, format_instant},
    resolutions::{BodyRow, FileDigest},
    shapes::{ShapeClass, ShapeCount, ShapesPart, UnknownShape},
    signoff::{self, BodyLists, DuplicateMenus},
    source_session::SourceFacts,
    source_tables::SOURCE_TABLES,
    tables::{CheckOutcome, ExemptedRow, RowRefusal, TableKind, TableReport, first_ids},
};
use crate::domain::{
    authz::Role,
    content_normalize::{alt_state_name, rule_counts, width_px},
    normalise::{NormaliseReport, Place},
    rich_text::integrity::ContentEntity,
};

/// The version of the `summary.json` layout.
pub const REPORT_FORMAT: u32 = 1;

/// The file name of the machine-readable summary in the report directory.
pub const SUMMARY_FILE: &str = "summary.json";

/// The file name of the Markdown report in the report directory.
pub const MARKDOWN_FILE: &str = "report.md";

/// The task whose runs these reports describe.
pub const TASK_NAME: &str = "import_mysql";

/// What the text of a section says while no import step reports there.
pub const NO_STEP_YET: &str = "No import step of this build reports here yet.";

/// The file name of the editors' sign-off sheet in the report directory
/// (data-migration.md §8.2, [`super::signoff`]).
pub const SIGNOFF_FILE: &str = "signoff.md";

/// What the Defects section holds (data-migration.md §11.3), which the
/// defect detector fills ([`super::defects`]).
pub const DEFECTS_HOLDS: &str = "Every detected instance of D1-D10 and N7, with its entry, the \
                                 entry's precondition, the source value and the resolution the \
                                 import proposes (the entry's or the defect's default), which a \
                                 dry run applies, and every entry whose row the rule no longer \
                                 finds; ids, calendar days, instants, SHA-256 digests, index \
                                 image paths and fixed words only. signoff.md beside this report \
                                 is the editors' sign-off sheet (data-migration.md §8.2).";

/// What the Tables section holds (data-migration.md §11.3), which the table
/// steps fill ([`super::tables`]).
pub const TABLES_HOLDS: &str = "Per target table: the rows of its legacy table, the rows the import \
                                wrote, the legacy rows that a resolution dropped, with the row \
                                that each merged one went into, the rows that a resolution \
                                created, the rows that a rule of the target \
                                refuses, the id its sequence gives next, and the checks V1 (row \
                                count), V2 (ids), V3 (sequence), V4 (every column of the \
                                rows read back holds what the import computed), V7 (the files \
                                that its rows name exist under storage_root; - for a table whose \
                                rows name none) and V11 (the stored times give back the \
                                source's; - for a table whose step compares none) of \
                                data-migration.md §10. A join table has no id, so it has - for the \
                                next id, V2 and V3, and its dropped rows are those that a rule of \
                                section 6 leaves out. A dry run goes on without a refused row; \
                                apply stops at the first. A row that an open defect leaves out \
                                is one of them, and its problem is the one in the Defects \
                                part. A missing file fails both at their end. The \
                                table after them is V8: the invariants of the imported data that \
                                queries ask the target after every table, how many rows break \
                                each, and the first of their ids; one such row fails both modes \
                                at their end. After it comes V15: per column that names a file, \
                                how many addresses backend2 made of the legacy rows, and the rows \
                                to which the public API gives another address, or none, which \
                                fail both modes at their end too. After it come V5 and V6 over \
                                every stored body, read back: the failures, with the row's id and \
                                the kind of difference and no text, and the rows whose no-break \
                                spaces became fewer with a hit of N1, N3 or N4. A body with a removal of N7 \
                                that no entry accepts is judged on V5 (a) and (d) and on V6 only. \
                                apply stops at the first table with a failure; a dry run fails at \
                                its end. summary.json also has three SHA-256 digests per body.";

/// The section of [`STEP_SECTIONS`] that also lists the rows exempted from a
/// save-time rule.
const RULE_HITS: &str = "Rule hits";

/// The section of [`STEP_SECTIONS`] that names the files with the diffs of the
/// changed bodies.
const DIFFS: &str = "Diffs";

/// The section of [`STEP_SECTIONS`] that lists the files of the bodies'
/// inline images.
const FILES: &str = "Files";

/// The section of [`STEP_SECTIONS`] that the accounts step fills.
const ACCOUNTS: &str = "Accounts";

/// The section of [`STEP_SECTIONS`] that the menu step fills.
const MENU: &str = "Menu";

/// The section of [`STEP_SECTIONS`] with the data shapes of the source.
const SHAPES: &str = "Shapes";

/// The sections that the import steps fill, each with what it will hold
/// (data-migration.md §11.3), in the order the Markdown report shows them,
/// after the Tables section.
pub const STEP_SECTIONS: [(&str, &str); 6] = [
    (
        RULE_HITS,
        "Per row, the hits of N1-N7 (N5b included), the unplanned removals of N7, the occurrences \
         of the dead host, the images without alt, the images wider than 2000 px, the bodies that \
         the normaliser refuses, the rows exempted from a save-time rule and the values over a \
         validation limit.",
    ),
    (
        DIFFS,
        "The files beside this report that hold, for each changed body, a unified diff of the \
         pretty-printed source and target. They hold the text of drafts, so they are private like \
         this report, nobody copies them out of the pod, and no line of them is in another file, \
         on stdout or in a log line. A line of a diff keeps the 1000 characters at each of its \
         ends, and the diff of one body ends at 1 MiB; the rows whose diff was shortened so are \
         named.",
    ),
    (
        FILES,
        "Every extracted image: target path, size, SHA-256 and pixel size.",
    ),
    (
        ACCOUNTS,
        "Counts only: users, roles per role, grants, users without a role, dropped orphans (role \
         assignments of a deleted user), NULL timestamps that became snapshot_at, V10 and V3 of \
         the roles' sequence, and one digest over all accounts together.",
    ),
    (
        MENU,
        "Every menu item without a legacy position with the position that it gets, less the \
         refused ones, which the Tables part lists, the items whose page_id became NULL because \
         they link no page, NULL timestamps that became snapshot_at, and V9.",
    ),
    (
        SHAPES,
        "How often each data shape of ADR 0019 section 2 occurs in the source: the legacy rows \
         that have it, and its occurrences in them (images, embeds, tables, dates or groups). \
         Then the rows that took a fallback branch of a transform, which a rule imports, and the \
         rows with a value of a form that data-migration.md section 6 does not describe, which \
         fail the run. Legacy ids, counts and fixed words only.",
    ),
];

/// How the run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Every step ran and every check passed: committed in `apply` mode,
    /// rolled back in `dry-run` mode.
    Completed,
    /// A step or a check refused the import; everything was rolled back.
    Failed {
        /// The refusal, which names what to fix (data-migration.md §4.2).
        message: String,
    },
}

impl Outcome {
    /// The outcome's name in `summary.json` and the Markdown report.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Failed { .. } => "failed",
        }
    }
}

/// One run, as the report shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunSummary {
    /// The run's validated arguments.
    pub options: ImportOptions,
    /// The app clock's reading when the run started.
    pub started_at: DateTime<Utc>,
    /// The app clock's reading when the run ended, just before the report
    /// was written.
    pub finished_at: DateTime<Utc>,
    /// The SHA-256 of the resolution file that the run validated and used.
    pub resolutions: FileDigest,
    /// How it ended.
    pub outcome: Outcome,
    /// What the import found, part by part.
    pub parts: ReportParts,
}

/// What the import steps found, for the report. A run that failed has the
/// parts of the steps that ended before it failed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReportParts {
    /// What the source session established, or `None` when the run stopped
    /// before the session ended.
    pub source: Option<SourceFacts>,
    /// What the defect detectors found (data-migration.md §8, ADR 0047):
    /// every instance and every entry whose subject the rule does not find,
    /// which `report.md`, `summary.json` and the sign-off sheet show.
    pub defects: DefectsPart,
    /// What the table steps wrote, in the order they ran (data-migration.md
    /// §4.3).
    pub tables: Vec<TableReport>,
    /// What the accounts step imported, as counts, or `None` when the run
    /// stopped before it had written the accounts.
    pub accounts: Option<AccountsPart>,
    /// What the menu step did with the values that it does not copy, or `None`
    /// when the run stopped before that step.
    pub menu: Option<MenuPart>,
    /// The menus of the canteen days that share a date, which the canteen
    /// step hands over before D6 runs: the sign-off sheet shows those of its
    /// D6 dates beside each other, and neither `report.md` nor
    /// `summary.json` shows them, because dish names are content (ADR 0047
    /// §3, [`signoff::DuplicateMenus`]).
    pub duplicate_menus: DuplicateMenus,
    /// What became of the bodies, one part per table that has any, in the
    /// order the steps ran: the posts', then the pages' ([`super::bodies`]).
    pub bodies: Vec<BodiesPart>,
    /// The files that the bodies' inline images become
    /// ([`super::inline_images`]), one part per table whose bodies the run
    /// normalised, in the same order; the report shows them as one.
    pub inline_images: Vec<InlineImagesPart>,
    /// The known data shapes of the source with their counts, the fallback
    /// branches and the unknown shapes ([`super::shapes`]), or `None` when the
    /// run stopped before it had decoded every row.
    pub shapes: Option<ShapesPart>,
    /// V8 ([`super::invariants`]), or `None` when the run stopped before it.
    pub invariants: Option<InvariantsPart>,
    /// V15 ([`super::media_addresses`]), or `None` when the run stopped before
    /// it.
    pub media_addresses: Option<MediaAddressesPart>,
    /// V5 and V6 ([`super::body_checks`]), one part per table whose stored
    /// bodies were all looked at, in the order the steps ran.
    pub body_checks: Vec<BodyChecksPart>,
}

impl ReportParts {
    /// Ends the run's checks, after its last step: marks the defect check
    /// complete and fails when the run collected a problem. Only a dry run
    /// collects defect problems, refused rows, unknown shapes and the problems
    /// of the stored bodies, at which `apply` stops (ADR 0047); V7's missing
    /// files, V8's broken invariants and V15's differing addresses are
    /// collected, and fail the run here, in both modes.
    ///
    /// # Errors
    ///
    /// [`RunProblems`], which counts the problems and names them: the defect
    /// problems, the rows that a rule of the target refuses (but for those
    /// that a defect among the first leaves out), the missing files, the rows
    /// with an unknown shape, the broken invariants, the columns with another
    /// media address and the failures of V5 and V6.
    pub fn conclude(&mut self) -> Result<(), Box<RunProblems>> {
        let defects = self.defects.conclude().err();
        // A row that an open defect leaves out is no second problem: the
        // defect's own line names it. Only while there is such a line, so that
        // no run ends well with a row left out.
        let refused: Vec<RowRefusal> = self
            .refused_rows()
            .filter(|refusal| defects.is_none() || !refusal.rule.is_open_defect())
            .cloned()
            .collect();
        let problems = RunProblems {
            defects,
            refused,
            missing: self.missing_files().cloned().collect(),
            unknown: self
                .shapes
                .as_ref()
                .map_or_else(Vec::new, |shapes| shapes.unknown().to_vec()),
            broken: self
                .invariants
                .iter()
                .flat_map(InvariantsPart::broken)
                .cloned()
                .collect(),
            addresses: self
                .media_addresses
                .iter()
                .flat_map(MediaAddressesPart::differing)
                .cloned()
                .collect(),
            bodies: self
                .body_checks
                .iter()
                .flat_map(BodyChecksPart::problems)
                .collect(),
        };
        if problems == RunProblems::default() {
            Ok(())
        } else {
            Err(Box::new(problems))
        }
    }

    /// Every row that a rule of the target refuses, table by table.
    fn refused_rows(&self) -> impl Iterator<Item = &RowRefusal> {
        self.tables.iter().flat_map(|table| &table.refused)
    }

    /// Every file that a written row names and that V7 did not find, table by
    /// table.
    fn missing_files(&self) -> impl Iterator<Item = &MissingFile> {
        self.tables
            .iter()
            .filter_map(|table| table.files.as_ref())
            .flat_map(|files| &files.missing)
    }
}

/// The problems a run collected, which fail it at its end: those of a dry run
/// (ADR 0047 §2), and the missing files, the broken invariants and the
/// differing media addresses of either mode. An `apply` that finds an unknown
/// shape stops with that part alone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunProblems {
    /// The defect problems, if any.
    pub defects: Option<DefectProblems>,
    /// The rows that a rule of the target refuses, which the run left out.
    pub refused: Vec<RowRefusal>,
    /// The files that the written rows name and that are not there (V7).
    pub missing: Vec<MissingFile>,
    /// The legacy rows with a value of a form that data-migration.md §6 does
    /// not describe ([`super::shapes`]).
    pub unknown: Vec<UnknownShape>,
    /// The invariants of V8 that do not hold.
    pub broken: Vec<InvariantResult>,
    /// The columns with a row whose media address differs (V15).
    pub addresses: Vec<ColumnAddresses>,
    /// The failures of V5 and V6.
    pub bodies: Vec<BodyProblem>,
}

impl fmt::Display for RunProblems {
    /// The defect problems as [`DefectProblems`] writes them, then the
    /// refused rows, the missing files, the unknown shapes, the broken
    /// invariants, the columns with another media address and the problems of
    /// the stored bodies, one line each.
    /// Together they name the first 50 problems (`SHOWN_PROBLEMS`), in that
    /// order; the rest are counted.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut shown = SHOWN_PROBLEMS;
        let mut is_first = true;
        // Every group but the first starts on a line of its own.
        let mut start = |f: &mut fmt::Formatter<'_>| {
            if std::mem::take(&mut is_first) {
                Ok(())
            } else {
                f.write_str("\n")
            }
        };
        if let Some(defects) = &self.defects {
            start(f)?;
            write!(f, "{defects}")?;
            shown = shown.saturating_sub(defects.lines.len());
        }
        let total = self.refused.len();
        if total > 0 {
            start(f)?;
            write!(
                f,
                "a rule of the target refuses {total} row{} (data-migration.md §4.2, §11.1). An \
                 apply run stops at the first; this dry run went on without {}, and the Tables \
                 part of the report lists every one:",
                if total == 1 { "" } else { "s" },
                if total == 1 { "it" } else { "them" },
            )?;
            write_lines(f, &self.refused, &mut shown)?;
        }
        let total = self.missing.len();
        if total > 0 {
            start(f)?;
            write!(
                f,
                "V7 failed: {total} file{} that the imported rows name {} not under storage_root \
                 (data-migration.md §10). Bring that copy of the uploads up to date with the \
                 source, or the editors fix the row in the current admin before the final dump. \
                 The Tables part of the report lists every one:",
                if total == 1 { "" } else { "s" },
                if total == 1 { "is" } else { "are" },
            )?;
            write_lines(f, &self.missing, &mut shown)?;
        }
        let total = self.unknown.len();
        if total > 0 {
            start(f)?;
            write!(
                f,
                "{total} legacy row{} a value of a form that data-migration.md §6 does not \
                 describe. An apply run stops here before its first table; a dry run goes on and \
                 fails at its end. The editors fix the row in the current admin before the final \
                 dump, or the form is a new shape, which gets a rule in §6 and a row and a fixture \
                 in ADR 0019 §2. The Shapes part of the report lists every one:",
                if total == 1 { " holds" } else { "s hold" },
            )?;
            write_lines(f, &self.unknown, &mut shown)?;
        }
        let total = self.broken.len();
        if total > 0 {
            start(f)?;
            write!(
                f,
                "V8 failed: {total} invariant{} of the imported data {} not hold \
                 (data-migration.md §10), although a constraint of the schema or a rule of the \
                 import should have kept every such row out: a defect of backend3 to fix before \
                 the next run. The Tables part of the report lists every one:",
                if total == 1 { "" } else { "s" },
                if total == 1 { "does" } else { "do" },
            )?;
            write_lines(f, &self.broken, &mut shown)?;
        }
        let total = self.addresses.len();
        if total > 0 {
            start(f)?;
            write!(
                f,
                "V15 failed: the public API gives the rows of {total} column{} another address of \
                 a picture or file than the old site did, or none (public-api.md §2.3). A row that \
                 V7 names too holds a value that names no file, which the editors fix in the \
                 current admin before the final dump; any other row is a defect of backend3 to fix \
                 before the next run. The Tables part of the report lists every column:",
                if total == 1 { "" } else { "s" },
            )?;
            write_lines(f, &self.addresses, &mut shown)?;
        }
        if !self.bodies.is_empty() {
            start(f)?;
            f.write_str(&body_checks::heading(&self.bodies))?;
            write_lines(f, &self.bodies, &mut shown)?;
        }
        Ok(())
    }
}

/// Writes one line for each of the first `shown` of `problems` and a count of
/// the rest, and takes the written ones off `shown`.
fn write_lines(
    f: &mut fmt::Formatter<'_>,
    problems: &[impl fmt::Display],
    shown: &mut usize,
) -> fmt::Result {
    let named = problems.len().min(*shown);
    for problem in &problems[..named] {
        write!(f, "\n- {problem}")?;
    }
    if problems.len() > named {
        write!(f, "\n- and {} more", problems.len() - named)?;
    }
    *shown -= named;
    Ok(())
}

impl std::error::Error for RunProblems {}

/// `summary.json`'s layout. The field order is the order of the file.
#[derive(Serialize)]
struct SummaryJson<'a> {
    report_format: u32,
    /// The recipe of every digest of a column, a row or the accounts
    /// ([`DIGEST_FORMAT`]).
    digest_format: u32,
    task: &'static str,
    outcome: &'static str,
    error: Option<&'a str>,
    started_at: String,
    finished_at: String,
    duration_ms: i64,
    arguments: BTreeMap<String, String>,
    resolutions_sha256: String,
    checks: Vec<CheckJson>,
    source: Option<SourceJson>,
    defects: DefectsJson,
    tables: Vec<TableJson>,
    invariants: Option<Vec<InvariantJson>>,
    media_addresses: Option<Vec<MediaAddressesJson>>,
    body_checks: Vec<BodyChecksJson>,
    accounts: Option<AccountsJson>,
    menu: Option<MenuJson>,
    bodies: Vec<BodiesJson>,
    inline_images: Option<InlineImagesJson>,
    shapes: Option<ShapesJson>,
    not_migrated: Vec<NotMigratedJson>,
}

/// The result of one check in `summary.json`'s `checks` list, which holds V1
/// to V12 and V15.
#[derive(Serialize)]
struct CheckJson {
    /// The check's id, `V1`.
    check: &'static str,
    /// `passed`, `failed` or `not_run`.
    outcome: &'static str,
    /// Where it failed or did not run, or why, `null` for one that passed.
    detail: Option<String>,
}

impl CheckJson {
    fn new(result: CheckResult) -> Self {
        Self {
            check: result.check.id(),
            outcome: result.outcome.as_str(),
            detail: result.detail,
        }
    }
}

/// One invariant of V8 in `summary.json`'s `invariants` list.
#[derive(Serialize)]
struct InvariantJson {
    invariant: &'static str,
    /// The target table whose rows are counted.
    table: &'static str,
    /// How many rows break it.
    found: usize,
    /// The first of their ids.
    first: Vec<i64>,
}

impl InvariantJson {
    fn new(result: &InvariantResult) -> Self {
        Self {
            invariant: result.invariant.name(),
            table: result.invariant.table(),
            found: result.found,
            first: result.first.clone(),
        }
    }
}

/// One column of V15 in `summary.json`'s `media_addresses` list.
#[derive(Serialize)]
struct MediaAddressesJson {
    table: &'static str,
    column: &'static str,
    /// How many addresses backend2 made of the legacy values of the rows that
    /// the target holds.
    addresses: usize,
    /// How many rows have other addresses in the public API.
    differing: usize,
    /// The first of their ids.
    first: Vec<i64>,
}

impl MediaAddressesJson {
    fn new(result: &ColumnAddresses) -> Self {
        let owner = result.column.owner();
        Self {
            table: owner.entity,
            column: owner.column,
            addresses: result.addresses,
            differing: result.differing,
            first: result.first.clone(),
        }
    }
}

/// V5 and V6 over the bodies of one table, in `summary.json`'s `body_checks`
/// list.
#[derive(Serialize)]
struct BodyChecksJson {
    table: &'static str,
    /// `passed` or `failed`.
    v5: &'static str,
    v6: &'static str,
    /// How many stored bodies were checked, the empty ones included.
    checked: usize,
    empty: usize,
    /// The rows without a body in the source and in the target (D4).
    without_body: usize,
    /// The ids of the rows with an open removal of N7.
    not_judged: Vec<i64>,
    /// The ids of the rows with a body that a dry run left out.
    not_stored: Vec<i64>,
    failures: Vec<BodyFailureJson>,
    /// The rows whose no-break spaces became fewer.
    no_break_spaces: Vec<SpacesJson>,
    /// V6, by the name of the form.
    legacy_markup: BTreeMap<&'static str, LegacyJson>,
    /// The digests of every checked body by its row's id, `null` for a short
    /// draft.
    digests: BodyDigestsJson,
}

/// One failure of V5.
#[derive(Serialize)]
struct BodyFailureJson {
    id: i64,
    /// What differs, with the letter of the V5 row (`c_text`).
    difference: &'static str,
    /// The numbers of the difference, `null` for (a) and (b).
    detail: Option<Value>,
}

/// The no-break spaces of one row, before and after.
#[derive(Serialize)]
struct SpacesJson {
    id: i64,
    source: usize,
    target: usize,
}

/// One form of legacy markup in the stored bodies of a table.
#[derive(Serialize)]
struct LegacyJson {
    found: usize,
    rows: usize,
    /// The first of their ids.
    first: Vec<i64>,
}

/// The digests of the bodies of a table, in the order of the ids, as
/// [`RowDigestsJson`].
struct BodyDigestsJson(Vec<(i64, Option<BodyDigests>)>);

/// The three digests of one body.
#[derive(Serialize)]
struct DigestsJson {
    source: String,
    dom: String,
    target: String,
}

impl Serialize for BodyDigestsJson {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (id, digests) in &self.0 {
            let digests = digests.map(|digests| DigestsJson {
                source: digests.source.to_string(),
                dom: digests.dom.to_string(),
                target: digests.target.to_string(),
            });
            map.serialize_entry(&id.to_string(), &digests)?;
        }
        map.end()
    }
}

/// The numbers of a difference in `summary.json`.
fn difference_detail(difference: BodyDifference) -> Option<Value> {
    match difference {
        BodyDifference::StoredBytes | BodyDifference::Dom => None,
        BodyDifference::Text(TextDifference::Words {
            word,
            source,
            target,
        }) => Some(json!({
            "word": word,
            "source_words": source,
            "target_words": target,
        })),
        BodyDifference::Text(TextDifference::Links { expected, found }) => Some(json!({
            "links": expected,
            "links_in_place": found,
        })),
        BodyDifference::References(count) => Some(json!({ "found": count })),
        BodyDifference::NoBreakSpaces(SpaceCounts { source, target }) => {
            Some(json!({ "source": source, "target": target }))
        }
    }
}

impl BodyChecksJson {
    fn new(part: &BodyChecksPart) -> Self {
        Self {
            table: part.table.as_str(),
            v5: part.v5().as_str(),
            v6: part.v6().as_str(),
            checked: part.checked,
            empty: part.empty,
            without_body: part.without_body,
            not_judged: part.not_judged.clone(),
            not_stored: part.not_stored.clone(),
            failures: part
                .failures
                .iter()
                .map(|failure| BodyFailureJson {
                    id: failure.id,
                    difference: failure.difference.name(),
                    detail: difference_detail(failure.difference),
                })
                .collect(),
            no_break_spaces: part
                .no_break_spaces
                .iter()
                .map(|&(id, SpaceCounts { source, target })| SpacesJson { id, source, target })
                .collect(),
            legacy_markup: part
                .legacy
                .iter()
                .map(|form| {
                    let found = LegacyJson {
                        found: form.found,
                        rows: form.rows,
                        first: form.first.clone(),
                    };
                    (form.markup.name(), found)
                })
                .collect(),
            digests: BodyDigestsJson(
                part.digests
                    .iter()
                    .map(|(&id, &digests)| (id, digests))
                    .collect(),
            ),
        }
    }
}

/// `summary.json`'s `shapes` object.
#[derive(Serialize)]
struct ShapesJson {
    known: Vec<ShapeJson>,
    fallbacks: Vec<FallbackJson>,
    unknown: Vec<UnknownShapeJson>,
}

/// One known shape: a row of the table in ADR 0019 §2.
#[derive(Serialize)]
struct ShapeJson {
    /// The row's number.
    id: usize,
    shape: &'static str,
    /// The legacy rows that have it, `null` for a shape of the bodies when the
    /// run stopped before it had counted them all.
    rows: Option<usize>,
    /// How often it occurs in them, `null` as `rows`.
    occurrences: Option<usize>,
}

/// The rows that took one fallback branch of a transform.
#[derive(Serialize)]
struct FallbackJson {
    /// The legacy table.
    table: &'static str,
    rule: &'static str,
    rows: usize,
    /// The rows' legacy ids, `null` for the accounts, which are only counted.
    ids: Option<Vec<u32>>,
}

/// One row with an unknown shape.
#[derive(Serialize)]
struct UnknownShapeJson {
    /// The legacy table.
    table: &'static str,
    /// The row's legacy id.
    id: u32,
    column: &'static str,
    /// The form that the value has not.
    expected: &'static str,
}

impl ShapesJson {
    fn new(part: &ShapesPart) -> Self {
        Self {
            known: ShapeClass::ALL
                .into_iter()
                .map(|class| {
                    let count = part.count(class);
                    ShapeJson {
                        id: class.number(),
                        shape: class.shape(),
                        rows: count.map(|count| count.rows),
                        occurrences: count.map(|count| count.occurrences),
                    }
                })
                .collect(),
            fallbacks: part
                .fallbacks()
                .iter()
                .map(|taken| FallbackJson {
                    table: taken.fallback.table(),
                    rule: taken.fallback.rule(),
                    rows: taken.rows,
                    ids: taken
                        .ids
                        .as_ref()
                        .map(|ids| ids.iter().map(|id| id.get()).collect()),
                })
                .collect(),
            unknown: part
                .unknown()
                .iter()
                .map(|row| UnknownShapeJson {
                    table: row.table,
                    id: row.id.get(),
                    column: row.column,
                    expected: row.form,
                })
                .collect(),
        }
    }
}

/// `summary.json`'s `inline_images` object.
#[derive(Serialize)]
struct InlineImagesJson {
    v7: &'static str,
    files: Vec<InlineImageJson>,
}

/// One extracted image.
#[derive(Serialize)]
struct InlineImageJson {
    path: String,
    bytes: usize,
    sha256: String,
    width: u32,
    height: u32,
}

impl InlineImagesJson {
    /// The files of every table's part together, or `None` for a run that
    /// stopped before it had normalised a body.
    fn new(parts: &[InlineImagesPart]) -> Option<Self> {
        (!parts.is_empty()).then(|| Self {
            v7: v7_of_all(parts).as_str(),
            files: parts
                .iter()
                .flat_map(|part| &part.files)
                .map(|file| InlineImageJson {
                    path: file.path.clone(),
                    bytes: file.bytes,
                    sha256: file.sha256.to_string(),
                    width: file.dimensions.width(),
                    height: file.dimensions.height(),
                })
                .collect(),
        })
    }
}

/// One table's entry in `summary.json`'s `bodies` array.
#[derive(Serialize)]
struct BodiesJson {
    table: &'static str,
    /// The rows without a body (D4).
    without_body: usize,
    unchanged: usize,
    changed: usize,
    refused: usize,
    /// N7's review, or `null` when the run stopped in it.
    n7: Option<N7Json>,
    /// The file with the diffs of the changed bodies.
    diffs: BodyDiffsJson,
    /// Every body with something to report, by id.
    rows: Vec<BodyJson>,
}

/// The file with the diffs of one table's bodies.
#[derive(Serialize)]
struct BodyDiffsJson {
    file: &'static str,
    /// How many diffs it holds.
    bodies: usize,
    /// The ids of the rows whose diff was shortened.
    shortened: Vec<i64>,
    bytes: usize,
    sha256: String,
}

impl BodyDiffsJson {
    fn new(part: &BodyDiffsPart) -> Self {
        Self {
            file: part.file,
            bodies: part.bodies,
            shortened: part.shortened.clone(),
            bytes: part.bytes,
            sha256: part.sha256.to_string(),
        }
    }
}

/// N7's review of one table's bodies.
#[derive(Serialize)]
struct N7Json {
    /// N7's planned changes, by rule, over every body.
    planned: BTreeMap<&'static str, usize>,
    /// The ids of the rows whose unplanned removals an entry accepts.
    accepted: Vec<u32>,
    /// The ids of the rows whose entry is no longer needed.
    unused_entries: Vec<u32>,
    /// Every refusal of a dry run, as the messages name them.
    refusals: Vec<String>,
}

/// One body with something to report.
#[derive(Serialize)]
struct BodyJson {
    id: u32,
    /// The rules that changed the body, with their hits.
    rules: BTreeMap<&'static str, usize>,
    /// What N7 removed and no step planned, `rule element[attribute]`.
    unplanned: BTreeMap<String, usize>,
    dead_host: Vec<DeadHostJson>,
    images_without_alt: Vec<ImageWithoutAltJson>,
    wide_images: Vec<WideImageJson>,
    /// Why the normaliser refused the body, or `null`.
    refusal: Option<BodyRefusalJson>,
}

/// One occurrence of the dead host that N6 left.
#[derive(Serialize)]
struct DeadHostJson {
    place: String,
    count: usize,
    excerpt: String,
}

/// One image without usable alternative text.
#[derive(Serialize)]
struct ImageWithoutAltJson {
    position: usize,
    src: Option<String>,
    alt: &'static str,
}

/// One image wider than content-v1's bound.
#[derive(Serialize)]
struct WideImageJson {
    position: usize,
    src: String,
    width_px: Value,
}

/// Why the normaliser refused a body.
#[derive(Serialize)]
struct BodyRefusalJson {
    reason: &'static str,
    detail: String,
}

impl BodiesJson {
    fn new(part: &BodiesPart) -> Self {
        Self {
            table: part.table.as_str(),
            without_body: part.without_body,
            unchanged: part.unchanged,
            changed: part.changed,
            refused: part.refused,
            n7: part.n7.as_ref().map(N7Json::new),
            diffs: BodyDiffsJson::new(&part.diffs),
            rows: part.findings.iter().map(BodyJson::new).collect(),
        }
    }
}

impl N7Json {
    fn new(summary: &N7Summary) -> Self {
        let ids = |rows: &[BodyRow]| rows.iter().map(|row| row.id().get()).collect();
        Self {
            planned: summary
                .planned
                .iter()
                .map(|(rule, count)| (rule.as_str(), *count))
                .collect(),
            accepted: ids(&summary.accepted),
            unused_entries: ids(&summary.unused_entries),
            refusals: summary.refusals.iter().map(ToString::to_string).collect(),
        }
    }
}

impl BodyJson {
    fn new(body: &BodyFindings) -> Self {
        // A refused body was not normalised, so it has nothing but its
        // refusal.
        let nothing = NormaliseReport::default();
        let report = body.result.as_ref().unwrap_or(&nothing);
        Self {
            id: body.id.get(),
            rules: rule_counts(report),
            unplanned: report
                .unplanned_removals()
                .map(|(removal, count)| (removal.to_string(), count))
                .collect(),
            dead_host: report
                .dead_host_kept()
                .iter()
                .map(|seen| DeadHostJson {
                    place: place_text(&seen.place),
                    count: seen.count,
                    excerpt: seen.excerpt.clone(),
                })
                .collect(),
            images_without_alt: report
                .images_without_alt()
                .iter()
                .map(|image| ImageWithoutAltJson {
                    position: image.position,
                    src: image.src.clone(),
                    alt: alt_state_name(image.alt),
                })
                .collect(),
            wide_images: report
                .wide_images()
                .iter()
                .map(|image| WideImageJson {
                    position: image.position,
                    src: image.src.clone(),
                    width_px: width_px(image),
                })
                .collect(),
            refusal: body.result.as_ref().err().map(|refusal| BodyRefusalJson {
                reason: refusal.reason.as_str(),
                detail: refusal.detail.clone(),
            }),
        }
    }
}

/// Where the dead host stands in a body, for the report: `a[href]`, `text in
/// p`, or `text` at the top level.
fn place_text(place: &Place) -> String {
    match place {
        Place::Attribute { element, attribute } => format!("{element}[{attribute}]"),
        Place::Text {
            element: Some(element),
        } => format!("text in {element}"),
        Place::Text { element: None } => "text".to_owned(),
    }
}

/// `rule ×count`, joined with commas: the counts of one body in the
/// Markdown report.
fn counts_text<'a>(counts: impl IntoIterator<Item = (&'a str, usize)>) -> String {
    counts
        .into_iter()
        .map(|(name, count)| format!("{name} ×{count}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The rows of one body in the Markdown report, each what was seen and its
/// details: the rules that changed it, N7's unplanned removals, each
/// occurrence of the dead host, each image without alternative text, each
/// wide image, and the refusal.
fn body_findings(body: &BodyFindings) -> Vec<(&'static str, String)> {
    let json = BodyJson::new(body);
    let mut rows = Vec::new();
    if !json.rules.is_empty() {
        let rules = json.rules.iter().map(|(rule, count)| (*rule, *count));
        rows.push(("rules", counts_text(rules)));
    }
    if !json.unplanned.is_empty() {
        let removals = json
            .unplanned
            .iter()
            .map(|(removal, count)| (removal.as_str(), *count));
        rows.push(("unplanned removals", counts_text(removals)));
    }
    rows.extend(json.dead_host.iter().map(|seen| {
        (
            "dead host",
            format!("{} ×{}: {}", seen.place, seen.count, seen.excerpt),
        )
    }));
    rows.extend(json.images_without_alt.iter().map(|image| {
        (
            "image without alt",
            format!(
                "image {}, alt {}: {}",
                image.position,
                image.alt,
                image.src.as_deref().unwrap_or("no src")
            ),
        )
    }));
    rows.extend(json.wide_images.iter().map(|image| {
        (
            "wide image",
            format!(
                "image {}, {} px: {}",
                image.position, image.width_px, image.src
            ),
        )
    }));
    rows.extend(
        json.refusal
            .map(|refusal| ("refused", format!("{}: {}", refusal.reason, refusal.detail))),
    );
    rows
}

/// `summary.json`'s `defects` object: the defect detectors' part.
#[derive(Serialize)]
struct DefectsJson {
    /// Whether the run reached its end, so every detector of the build ran.
    complete: bool,
    /// The defects whose detector ran, in the order they first ran.
    checked: Vec<&'static str>,
    /// The instances that no entry covers where the defect needs one.
    uncovered: usize,
    /// The entries whose precondition does not hold.
    refused: usize,
    records: Vec<DefectRecordJson>,
}

/// One instance, or one entry whose subject the rule does not find.
#[derive(Serialize)]
struct DefectRecordJson {
    defect: &'static str,
    subject: String,
    outcome: &'static str,
    rows: Vec<u32>,
    paths: Vec<String>,
    /// The entry's name, `post_date_shift[2]`, or `null`.
    entry: Option<String>,
    /// The entry's precondition, or `null` without an entry.
    expected: Option<String>,
    /// The source value, or `null` when no row is the subject.
    found: Option<String>,
    /// The resolution the import proposes, which a dry run applies, or
    /// `null` where the source value is kept.
    proposed: Option<String>,
}

impl DefectsJson {
    fn new(part: &DefectsPart) -> Self {
        Self {
            complete: part.is_complete(),
            checked: part
                .checked()
                .iter()
                .map(|defect| defect.as_str())
                .collect(),
            uncovered: part.uncovered(),
            refused: part.refused(),
            records: part
                .records()
                .iter()
                .map(|record| DefectRecordJson {
                    defect: record.defect.as_str(),
                    subject: record.subject.to_string(),
                    outcome: record.outcome.as_str(),
                    rows: record.rows.iter().map(|row| row.get()).collect(),
                    paths: record.paths.iter().map(ToString::to_string).collect(),
                    entry: record.entry.as_ref().map(EntryRef::name),
                    expected: record
                        .entry
                        .as_ref()
                        .map(|entry| entry.expected.to_string()),
                    found: record.found.as_ref().map(ToString::to_string),
                    proposed: record.proposed.as_ref().map(ToString::to_string),
                })
                .collect(),
        }
    }
}

/// `summary.json`'s `source` object: the source session's part.
#[derive(Serialize)]
struct SourceJson {
    /// Always `matched`: a session that ends has checked the fingerprint.
    fingerprint: &'static str,
    latest_timestamp: Option<LatestTimestampJson>,
    /// Each allow-listed table's `AUTO_INCREMENT`, `null` for a table
    /// without one, by table name.
    auto_increment: BTreeMap<&'static str, Option<u64>>,
}

/// The latest timestamp in the source.
#[derive(Serialize)]
struct LatestTimestampJson {
    table: &'static str,
    column: &'static str,
    at: String,
}

impl SourceJson {
    fn new(facts: &SourceFacts) -> Self {
        Self {
            fingerprint: "matched",
            latest_timestamp: facts.latest_timestamp().map(|latest| LatestTimestampJson {
                table: latest.table,
                column: latest.column,
                at: format_instant(latest.at),
            }),
            auto_increment: facts
                .auto_increments()
                .iter()
                .map(|entry| (entry.table.name(), entry.next_id))
                .collect(),
        }
    }
}

/// One target table of `summary.json`'s `tables` list.
#[derive(Serialize)]
struct TableJson {
    table: &'static str,
    source_table: &'static str,
    source_rows: usize,
    rows: usize,
    /// The ids of the legacy rows that a resolution dropped.
    dropped: Vec<i64>,
    /// How many legacy rows were dropped: for a join table, which has no ids,
    /// the only record of them.
    dropped_rows: usize,
    /// The dropped rows that a resolution merged into another row.
    merged: Vec<MergedRowJson>,
    /// The rows that a resolution created; the member is there only for a
    /// table that got one, `authors` with D2's generic author.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    created: Vec<CreatedRowJson>,
    refused: Vec<RefusedRowJson>,
    exempted: Vec<ExemptedRowJson>,
    /// The id the table's sequence gives next, or `null` when the run
    /// stopped before it was set and for a join table.
    next_id: Option<i64>,
    /// `passed`, `failed` or `not_run`, by check id; `V2` and `V3` only for
    /// an entity table, `V7` only for a table whose rows name files, and `V11` only
    /// for a table whose step compares its stored times with the source.
    checks: BTreeMap<&'static str, &'static str>,
    /// What V7 looked up, or `null` for a table whose rows name no files.
    files: Option<FilesJson>,
    /// Whether the report leaves the digests of the table's rows and columns
    /// out ([`RowDetail::Sealed`]); `null` while V4 has not run.
    sealed: Option<bool>,
    /// The columns of the table's key, in the order in which `row_digests`
    /// and `differing` give a row's ids; empty while V4 has not run.
    key: &'static [&'static str],
    /// What V4 compared, column by column; empty while V4 has not run.
    digests: Vec<ColumnDigestJson>,
    /// The digest of every row by its key (`"5"`, `"3,12"` for a join
    /// table), in key order; `null` for a sealed table and unless V4 passed.
    row_digests: Option<RowDigestsJson>,
}

/// The digests of a table's rows, by key: written one after the other, in
/// the order of the ids, which a map of texts would not keep (`"10"` before
/// `"9"`).
struct RowDigestsJson(Vec<(String, FileDigest)>);

impl RowDigestsJson {
    fn new(rows: &BTreeMap<RowId, FileDigest>) -> Self {
        Self(
            rows.iter()
                .map(|(row, digest)| (row_key(row), *digest))
                .collect(),
        )
    }
}

impl Serialize for RowDigestsJson {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (row, digest) in &self.0 {
            map.serialize_entry(row, &digest.to_string())?;
        }
        map.end()
    }
}

/// A row's key as a member name of `row_digests`: its ids, joined by commas.
/// Every part is an id, because a table whose key holds another value is
/// sealed (`DigestRowError::KeyIsNoId`).
fn row_key(row: &RowId) -> String {
    let ids: Vec<String> = row.ids().flatten().map(|id| id.to_string()).collect();
    ids.join(",")
}

/// A row in the list `differing` of a column: `5` for a key of one id,
/// `[3, 12]` for a join table's, with `null` for a part that is no id.
#[derive(Serialize)]
#[serde(untagged)]
enum RowIdJson {
    One(i64),
    Several(Vec<Option<i64>>),
}

impl RowIdJson {
    fn new(row: &RowId) -> Self {
        let ids: Vec<Option<i64>> = row.ids().collect();
        match ids.as_slice() {
            [Some(id)] => Self::One(*id),
            _ => Self::Several(ids),
        }
    }
}

/// V4's outcome for one column.
#[derive(Serialize)]
struct ColumnDigestJson {
    column: &'static str,
    /// Where the expected values come from: `source` or `transform`.
    source: &'static str,
    /// How many rows the digests cover.
    rows: usize,
    /// How many values of the run the digests leave out (data-migration.md
    /// §11.2). V4 compared them all the same.
    generated: usize,
    /// What kind of value those are (`account_pid`), or `null` for none.
    run_value: Option<&'static str>,
    /// The SHA-256 of the expected values, 64 hex digits; `null` for a sealed
    /// table.
    expected: Option<String>,
    /// The SHA-256 of the values read back; `null` for a sealed table.
    found: Option<String>,
    /// `passed` or `failed`.
    outcome: &'static str,
    /// The first rows whose values differ.
    differing: Vec<RowIdJson>,
    /// How many rows differ in all.
    differing_rows: usize,
}

impl ColumnDigestJson {
    fn new(column: &ColumnDigest, detail: RowDetail) -> Self {
        let shown = |digest: FileDigest| match detail {
            RowDetail::Listed => Some(digest.to_string()),
            RowDetail::Sealed => None,
        };
        Self {
            column: column.column,
            source: column.source.as_str(),
            rows: column.rows,
            generated: column.generated,
            run_value: column.run_value.map(RunValue::as_str),
            expected: shown(column.expected),
            found: shown(column.found),
            outcome: column.outcome().as_str(),
            differing: column.differing.iter().map(RowIdJson::new).collect(),
            differing_rows: column.differing_rows,
        }
    }
}

/// The columns that V4 compared, for the table with `digests`.
fn column_digests(digests: &TableDigests) -> Vec<ColumnDigestJson> {
    digests
        .columns
        .iter()
        .map(|column| ColumnDigestJson::new(column, digests.detail))
        .collect()
}

/// What V7 looked up for one table.
#[derive(Serialize)]
struct FilesJson {
    /// How many files the written rows name.
    checked: usize,
    missing: Vec<MissingFileJson>,
}

/// A file that a written row names and that is not there.
#[derive(Serialize)]
struct MissingFileJson {
    /// The row's key, `id 5`.
    row: String,
    field: &'static str,
    /// `names a file that is not in authors_images/`.
    problem: String,
}

impl FilesJson {
    fn new(files: &TableFiles) -> Self {
        Self {
            checked: files.checked,
            missing: files
                .missing
                .iter()
                .map(|file| MissingFileJson {
                    row: file.key.to_string(),
                    field: file.owner.column,
                    problem: file.detail(),
                })
                .collect(),
        }
    }
}

/// A dropped row and the row that is kept instead.
#[derive(Serialize)]
struct MergedRowJson {
    id: i64,
    into: i64,
}

/// A row that has no legacy row, and the defect whose resolution created it.
#[derive(Serialize)]
struct CreatedRowJson {
    id: i64,
    by: &'static str,
}

/// A row that a rule of the target refuses.
#[derive(Serialize)]
struct RefusedRowJson {
    /// The row's key, `id 5`.
    row: String,
    /// The rule, `CHECK labels_color_format`.
    rule: String,
}

/// A row exempted from a save-time rule.
#[derive(Serialize)]
struct ExemptedRowJson {
    /// The row's key, `id 5`.
    row: String,
    field: &'static str,
    /// The exemption's name, `length_limit`.
    exemption: &'static str,
    /// `65 characters, over the limit of 64`.
    detail: String,
}

impl TableJson {
    fn new(report: &TableReport) -> Self {
        let mut checks = BTreeMap::from([
            ("V1", report.checks.v1.as_str()),
            ("V4", report.digests.outcome().as_str()),
        ]);
        if report.kind == TableKind::Entity {
            checks.insert("V2", report.checks.v2.as_str());
            checks.insert("V3", report.checks.v3.as_str());
        }
        if let Some(files) = &report.files {
            checks.insert("V7", files.outcome.as_str());
        }
        if let Some(times) = report.times {
            checks.insert("V11", times.as_str());
        }
        Self {
            table: report.table,
            source_table: report.source.name(),
            source_rows: report.source_rows,
            rows: report.rows,
            dropped: report.dropped.iter().copied().collect(),
            dropped_rows: report.dropped_rows(),
            merged: report
                .merged
                .iter()
                .map(|(&id, &into)| MergedRowJson { id, into })
                .collect(),
            created: report
                .created
                .iter()
                .map(|(&id, defect)| CreatedRowJson {
                    id,
                    by: defect.as_str(),
                })
                .collect(),
            refused: report
                .refused
                .iter()
                .map(|refusal| RefusedRowJson {
                    row: refusal.key.to_string(),
                    rule: refusal.rule.to_string(),
                })
                .collect(),
            exempted: report
                .exempted
                .iter()
                .map(|row| ExemptedRowJson {
                    row: row.key.to_string(),
                    field: row.field,
                    exemption: row.exemption.as_str(),
                    detail: row.exemption.to_string(),
                })
                .collect(),
            next_id: report.next_id,
            checks,
            files: report.files.as_ref().map(FilesJson::new),
            sealed: (report.digests.outcome() != CheckOutcome::NotRun)
                .then_some(report.digests.detail == RowDetail::Sealed),
            key: report.digests.key(),
            digests: column_digests(&report.digests),
            row_digests: report.digests.listed_rows().map(RowDigestsJson::new),
        }
    }
}

/// `summary.json`'s `accounts` object: counts, and the names of roles and
/// permissions.
#[derive(Serialize)]
struct AccountsJson {
    source_users: usize,
    users: usize,
    users_without_role: usize,
    null_timestamps: usize,
    /// One object per role, in id order.
    roles: Vec<RoleCountsJson>,
    source_grants: usize,
    grants: usize,
    skipped_role_permissions: Vec<RoleLinkJson>,
    /// `passed` or `failed`.
    v10: &'static str,
    roles_sequence: RolesSequenceJson,
    /// The SHA-256 over every row of the three account tables together, 64
    /// hex digits, or `null` unless V4 passed for all of them.
    digest: Option<String>,
}

/// V3 of the identity sequence of `roles`.
#[derive(Serialize)]
struct RolesSequenceJson {
    /// The id it gives next, or `null` when the check has not run.
    next_id: Option<i64>,
    /// `passed`, `failed` or `not_run`.
    v3: &'static str,
}

/// The assignments of one role.
#[derive(Serialize)]
struct RoleCountsJson {
    role: &'static str,
    source: usize,
    dropped_orphans: usize,
    imported: usize,
}

/// A legacy link that no code mapping has.
#[derive(Serialize)]
struct RoleLinkJson {
    role: &'static str,
    permission: &'static str,
}

impl AccountsJson {
    fn new(part: &AccountsPart) -> Self {
        Self {
            source_users: part.source_users,
            users: part.target.users,
            users_without_role: part.without_role,
            null_timestamps: part.null_instants,
            roles: Role::ALL
                .into_iter()
                .map(|role| {
                    let [source, dropped_orphans, imported] = role_counts(part, role);
                    RoleCountsJson {
                        role: role.name(),
                        source,
                        dropped_orphans,
                        imported,
                    }
                })
                .collect(),
            source_grants: part.source_grants,
            grants: part.target.grants,
            skipped_role_permissions: part
                .skipped_links
                .iter()
                .map(|&(role, permission)| RoleLinkJson {
                    role: role.name(),
                    permission,
                })
                .collect(),
            v10: part.v10.as_str(),
            roles_sequence: RolesSequenceJson {
                next_id: part.roles_sequence.next_id,
                v3: part.roles_sequence.v3.as_str(),
            },
            digest: part.digest.map(|digest| digest.to_string()),
        }
    }
}

/// The assignments of `role`: in the source, dropped as orphans, and
/// imported.
fn role_counts(part: &AccountsPart, role: Role) -> [usize; 3] {
    [&part.source_roles, &part.orphans, &part.target.roles]
        .map(|counts| counts.get(&role).copied().unwrap_or_default())
}

/// `summary.json`'s `menu` object: ids, positions and a count.
#[derive(Serialize)]
struct MenuJson {
    unpositioned: Vec<PlacedItemJson>,
    cleared_page_ids: Vec<u32>,
    null_timestamps: usize,
    /// `passed`, `failed` or `not_run`.
    v9: &'static str,
}

/// A menu item without a legacy position that no rule refuses, and the position
/// that it gets.
#[derive(Serialize)]
struct PlacedItemJson {
    id: u32,
    /// The item that it stands under, `null` on the top level.
    parent_id: Option<u32>,
    position: i32,
}

impl MenuJson {
    fn new(part: &MenuPart) -> Self {
        Self {
            unpositioned: part
                .unpositioned
                .iter()
                .map(|item| PlacedItemJson {
                    id: item.id.get(),
                    parent_id: item.parent.map(NonZeroU32::get),
                    position: item.position,
                })
                .collect(),
            cleared_page_ids: part.cleared_page_ids.iter().map(|id| id.get()).collect(),
            null_timestamps: part.null_instants,
            v9: part.v9.as_str(),
        }
    }
}

/// One row of `summary.json`'s `not_migrated` list.
#[derive(Serialize)]
struct NotMigratedJson {
    table: &'static str,
    reason: &'static str,
}

impl RunSummary {
    /// How long the run took: `finished_at - started_at`.
    #[must_use]
    pub fn duration(&self) -> TimeDelta {
        self.finished_at - self.started_at
    }

    /// The contents of `summary.json`: pretty-printed JSON with a final
    /// newline. Every instant is RFC 3339 in UTC ([`format_instant`]), the
    /// duration is in whole milliseconds (`duration_ms`, rounded towards
    /// zero), `arguments` spells out every argument of the run with its
    /// defaults ([`ImportOptions::to_arguments`]), `resolutions_sha256` is the
    /// digest of the resolution file, `error` is `null` unless the run failed,
    /// `checks` is the result of every check V1 to V12 and V15 (`check`,
    /// `outcome`: `passed`, `failed` or `not_run`, and `detail`, where it failed or did
    /// not run or why, `null` for one that passed), and `source` is the source
    /// session's part,
    /// `null` when the run stopped before the session ended: `fingerprint`
    /// (`matched`), `latest_timestamp` (`table`, `column` and `at`, or
    /// `null` for a source without one) and `auto_increment` by table.
    /// `defects` is the defect detectors' part: `complete` (the run reached
    /// its end), `checked` (the defects whose detector ran), the counts
    /// `uncovered` and `refused`, and `records`, one per instance and per
    /// entry whose subject the rule does not find (`defect`, `subject`,
    /// `outcome`, `rows`, `paths`, and `entry`, `expected`, `found` and
    /// `proposed`, each `null` where there is none, `found` when no row is
    /// the subject and `proposed` where the source value is kept).
    /// `tables` is the table steps' part, one object per target table in the
    /// order they ran: `table`, `source_table`, the counts `source_rows` and
    /// `rows`, `dropped` (ids), `dropped_rows` (their number, and all that a
    /// join table has of them), `merged` (the `id` of a dropped row and the
    /// one it went `into`), `created` (the `id` of a row without a legacy one
    /// and the defect it was created `by`; only for a table that got one),
    /// `refused` (`row` and `rule`), `exempted` (`row`,
    /// `field`, `exemption` and `detail`), `next_id`, `checks` (`V1` and `V4`,
    /// `V2` and `V3` for an entity table, `V7` for a table whose rows name
    /// files and `V11` for one whose times are compared with the source),
    /// `files` (`checked` and `missing`, each with its `row`, `field` and
    /// `problem`; `null` for the other tables), `sealed` (whether the digests
    /// of its rows and columns are left out), `key` (the columns of its key),
    /// `digests` (per column its `column`, `source`, `rows`, `generated` and
    /// `run_value`, the SHA-256 digests `expected` and `found`, `null` for a
    /// sealed table, `outcome`, `differing` and `differing_rows`) and
    /// `row_digests` (the SHA-256 of every row by its key, `null` for a sealed
    /// table and unless V4 passed). `digest_format` is the recipe of all these
    /// digests ([`DIGEST_FORMAT`]).
    /// `invariants` is V8, `null` when the run stopped before it: per
    /// `invariant` its `table`, the number of rows that break it, `found`, and
    /// the `first` of their ids.
    /// `media_addresses` is V15, `null` when the run stopped before it: per
    /// `table` and `column` that names a file, how many `addresses` backend2
    /// made of the legacy rows, how many rows are `differing` in the public
    /// API, and the `first` of their ids.
    /// `body_checks` is V5 and V6, one object per table whose stored bodies
    /// were looked at: `table`, the outcomes `v5` and `v6`, the counts
    /// `checked`, `empty` and `without_body`, the ids `not_judged` (a removal
    /// of N7 that no entry accepts) and `not_stored` (left out by a dry run),
    /// `failures` (`id`, `difference` and the numbers of its `detail`),
    /// `no_break_spaces` (`id`, `source` and `target`, for the rows where they
    /// became fewer), `legacy_markup` (per form `found`, `rows` and the `first`
    /// of their ids) and `digests` (per row the SHA-256 digests `source`,
    /// `dom` and `target`, `null` for a short draft).
    /// `accounts` is the accounts step's part, `null` when the run stopped
    /// before it: the counts `source_users`, `users`, `users_without_role`,
    /// `null_timestamps`, `source_grants` and `grants`, `roles` (per `role`
    /// the counts `source`, `dropped_orphans` and `imported`),
    /// `skipped_role_permissions` (`role` and `permission`), `v10`,
    /// `roles_sequence` (`next_id` and `v3`) and `digest`, over all accounts.
    /// `menu` is the menu step's part, `null` when the run stopped before it:
    /// `unpositioned`, one object per item without a legacy position that no
    /// rule refuses (`id`, `parent_id`, `null` on the top level, and the
    /// `position` that it gets),
    /// `cleared_page_ids`, the ids of the items whose `page_id` became NULL,
    /// `null_timestamps`, a count, and `v9`.
    /// `bodies` is the bodies' part, one object per table whose bodies the
    /// run normalised: `table`, the counts `without_body`, `unchanged`,
    /// `changed` and `refused`, `n7` (`planned`, by rule, `accepted` and
    /// `unused_entries`, as ids, and `refusals`, as messages; `null` when the
    /// run stopped in N7's review), `diffs` (the `file` with the diffs of the
    /// changed bodies, how many `bodies` it holds, the ids of the `shortened`
    /// ones, its size in `bytes` and its `sha256`) and `rows`, one per body
    /// with something to report: its `id`, `rules` and `unplanned` (counts by
    /// name),
    /// `dead_host` (`place`, `count` and `excerpt`), `images_without_alt`
    /// (`position`, `src` and `alt`), `wide_images` (`position`, `src` and
    /// `width_px`) and `refusal` (`reason` and `detail`, or `null`).
    /// `inline_images` is the files of the inline images of the posts' and
    /// then the pages' bodies, `null` when the run stopped before the bodies:
    /// `v7`, which is `not_run` for a run that stopped between the two tables
    /// ([`super::inline_images::v7_of_all`]), and `files`, each with its
    /// `path` below `storage_root`, `bytes`, `sha256`, `width` and `height`.
    /// `shapes` is the data shapes of the source, `null` when the run stopped
    /// before it had decoded every row: `known`, one object per row of the
    /// table in ADR 0019 §2 (`id`, its number, `shape`, and the counts `rows`
    /// and `occurrences`, `null` for a shape of the bodies when the run stopped
    /// before it had seen them all), `fallbacks`, one per branch (`table`,
    /// `rule`, `rows` and `ids`, `null` for the accounts), and `unknown`
    /// (`table`, `id`, `column` and the form that was `expected`).
    /// Equal summaries give equal bytes.
    ///
    /// # Panics
    ///
    /// Never: the layout holds only strings, numbers, maps with string keys
    /// and lists of them, which `serde_json` always writes.
    #[must_use]
    pub fn to_json(&self) -> String {
        let error = match &self.outcome {
            Outcome::Completed => None,
            Outcome::Failed { message } => Some(message.as_str()),
        };
        let summary = SummaryJson {
            report_format: REPORT_FORMAT,
            digest_format: DIGEST_FORMAT,
            task: TASK_NAME,
            outcome: self.outcome.as_str(),
            error,
            started_at: format_instant(self.started_at),
            finished_at: format_instant(self.finished_at),
            duration_ms: self.duration().num_milliseconds(),
            arguments: self.options.to_arguments(),
            resolutions_sha256: self.resolutions.to_string(),
            checks: checks::results(&self.parts)
                .into_iter()
                .map(CheckJson::new)
                .collect(),
            source: self.parts.source.as_ref().map(SourceJson::new),
            defects: DefectsJson::new(&self.parts.defects),
            tables: self.parts.tables.iter().map(TableJson::new).collect(),
            invariants: self
                .parts
                .invariants
                .as_ref()
                .map(|part| part.results().iter().map(InvariantJson::new).collect()),
            media_addresses: self
                .parts
                .media_addresses
                .as_ref()
                .map(|part| part.columns().iter().map(MediaAddressesJson::new).collect()),
            body_checks: self
                .parts
                .body_checks
                .iter()
                .map(BodyChecksJson::new)
                .collect(),
            accounts: self.parts.accounts.as_ref().map(AccountsJson::new),
            menu: self.parts.menu.as_ref().map(MenuJson::new),
            bodies: self.parts.bodies.iter().map(BodiesJson::new).collect(),
            inline_images: InlineImagesJson::new(&self.parts.inline_images),
            shapes: self.parts.shapes.as_ref().map(ShapesJson::new),
            not_migrated: NOT_MIGRATED_TABLES
                .iter()
                .map(|row| NotMigratedJson {
                    table: row.table,
                    reason: row.reason,
                })
                .collect(),
        };
        let mut json = serde_json::to_string_pretty(&summary)
            .expect("the summary layout always serialises to JSON");
        json.push('\n');
        json
    }

    /// The contents of `report.md`: the privacy note, the summary table,
    /// the error of a failed run, the source session's part (`## Source`),
    /// the defect detectors' part (`## Defects`), the table steps' part
    /// (`## Tables`), one section per entry of [`STEP_SECTIONS`] and the
    /// not-migrated tables (data-migration.md §9.1). Values from the
    /// arguments and the error are escaped, so no path or message can break
    /// the Markdown structure.
    #[must_use]
    pub fn to_markdown(&self) -> String {
        // The arguments are labelled with their names, so a reader can copy
        // them back into a command line.
        let mut rows = vec![
            ("Outcome".to_owned(), self.outcome.as_str().to_owned()),
            ("Started".to_owned(), format_instant(self.started_at)),
            ("Finished".to_owned(), format_instant(self.finished_at)),
            ("Duration".to_owned(), format_duration(self.duration())),
        ];
        rows.extend(self.options.to_arguments());
        rows.push((
            "SHA-256 of the resolution file".to_owned(),
            self.resolutions.to_string(),
        ));

        let mut markdown = String::from(
            "# import_mysql run report\n\n\
             This report can hold draft content and account counts. Keep it with the rehearsal \
             tooling, and never attach it to an issue, a pull request or a public CI run \
             (data-migration.md §11.3).\n\n\
             ## Summary\n\n\
             | Field | Value |\n\
             |---|---|\n",
        );
        for (label, value) in rows {
            markdown.push_str(&table_row(&label, &value));
        }
        markdown.push_str(&self.checks());
        if let Outcome::Failed { message } = &self.outcome {
            markdown.push_str("\n## Error\n\n");
            markdown.push_str(&fenced(message));
        }
        markdown.push_str(&self.source_section());
        markdown.push_str(&self.defects_section());
        markdown.push_str(&self.tables_section());
        for (title, holds) in STEP_SECTIONS {
            let reported = match title {
                RULE_HITS if !self.parts.tables.is_empty() || !self.parts.bodies.is_empty() => {
                    [self.exempted_rows(), self.bodies()].concat()
                }
                DIFFS => self.diffs(),
                FILES => self.inline_images(),
                ACCOUNTS => self.accounts(),
                MENU => self.menu(),
                SHAPES => self.shapes(),
                _ => [NO_STEP_YET, "\n"].concat(),
            };
            markdown.push_str(&["\n## ", title, "\n\n", holds, "\n\n", &reported].concat());
        }
        markdown.push_str(
            "\n## Not migrated\n\n\
             | Legacy table | Why it is not migrated |\n\
             |---|---|\n",
        );
        for row in NOT_MIGRATED_TABLES {
            markdown.push_str(&table_row(row.table, row.reason));
        }
        markdown
    }

    /// The second table of the Summary section: the result of every check V1
    /// to V12 and V15 ([`checks::results`]), with where or why for one that
    /// did not pass.
    fn checks(&self) -> String {
        let mut text =
            "\n| Check | What it checks | Result | Where or why |\n|---|---|---|---|\n".to_owned();
        for result in checks::results(&self.parts) {
            text.push_str(&cells_row(&[
                result.check.id(),
                result.check.title(),
                result.outcome.as_str(),
                result.detail.as_deref().unwrap_or("-"),
            ]));
        }
        text
    }

    /// V8 in the Tables section: a row per invariant with the number of rows
    /// that break it and the first of their ids, or nothing when V8 did not
    /// run, which the Summary says.
    fn invariants(&self) -> String {
        let Some(part) = &self.parts.invariants else {
            return String::new();
        };
        let mut text = "\n| Table | V8 counts | Rows | First ids |\n|---|---|---|---|\n".to_owned();
        for result in part.results() {
            text.push_str(&cells_row(&[
                result.invariant.table(),
                result.invariant.name(),
                &result.found.to_string(),
                &first_ids(&result.first),
            ]));
        }
        text
    }

    /// V15 in the Tables section: a row per column that names a file, with the
    /// number of its addresses, the number of rows whose address differs and
    /// the first of their ids, or nothing when V15 did not run, which the
    /// Summary says.
    fn media_addresses(&self) -> String {
        let Some(part) = &self.parts.media_addresses else {
            return String::new();
        };
        let mut text = "\n| Table | V15 compares | Addresses | Differing rows | First ids |\n\
                        |---|---|---|---|---|\n"
            .to_owned();
        for result in part.columns() {
            let owner = result.column.owner();
            text.push_str(&cells_row(&[
                owner.entity,
                owner.column,
                &result.addresses.to_string(),
                &result.differing.to_string(),
                &first_ids(&result.first),
            ]));
        }
        text
    }

    /// V5 and V6 in the Tables section: a row per table with bodies, the
    /// failures, and the rows whose no-break spaces became fewer; nothing when
    /// neither check ran, which the Summary says.
    fn body_checks(&self) -> String {
        let parts = &self.parts.body_checks;
        if parts.is_empty() {
            return String::new();
        }
        let mut text = "\n| Table | Bodies checked | Of them empty | NULL bodies | Judged in part \
                        | Not stored | V5 | V6 |\n|---|---|---|---|---|---|---|---|\n"
            .to_owned();
        let ids = |ids: &[i64]| first_ids(ids);
        for part in parts {
            text.push_str(&cells_row(&[
                part.table.as_str(),
                &part.checked.to_string(),
                &part.empty.to_string(),
                &part.without_body.to_string(),
                &ids(&part.not_judged),
                &ids(&part.not_stored),
                part.v5().as_str(),
                part.v6().as_str(),
            ]));
        }
        for problem in parts.iter().flat_map(BodyChecksPart::problems) {
            // Writing into a `String` cannot fail.
            let _ = write!(text, "\n- {}", escape_cell(&problem.to_string()));
        }
        if parts.iter().any(|part| part.problems().next().is_some()) {
            text.push('\n');
        }
        if parts.iter().any(|part| !part.no_break_spaces.is_empty()) {
            text.push_str(
                "\n| Table | Row | No-break spaces in the source | In the target |\n\
                 |---|---|---|---|\n",
            );
        }
        for part in parts {
            for (id, SpaceCounts { source, target }) in &part.no_break_spaces {
                text.push_str(&cells_row(&[
                    part.table.as_str(),
                    &format!("id {id}"),
                    &source.to_string(),
                    &target.to_string(),
                ]));
            }
        }
        text
    }

    /// The text of the Diffs section: each file with its counts and its
    /// digest, never a line of it, and the tables that the run did not get to.
    fn diffs(&self) -> String {
        let mut text = String::new();
        if !self.parts.bodies.is_empty() {
            text.push_str(
                "| File | Bodies | Bytes | SHA-256 | Shortened |\n|---|---|---|---|---|\n",
            );
        }
        for BodiesPart { diffs, .. } in &self.parts.bodies {
            text.push_str(&cells_row(&[
                diffs.file,
                &diffs.bodies.to_string(),
                &diffs.bytes.to_string(),
                &diffs.sha256.to_string(),
                &first_ids(&diffs.shortened),
            ]));
        }
        for table in tables_left(self.parts.bodies.iter().map(|part| part.table)) {
            let _ = writeln!(
                text,
                "\nThe run stopped before it had normalised the bodies of {table}, so their diffs \
                 are missing or not whole."
            );
        }
        text
    }

    /// The text of the Shapes section: the known shapes, the fallback branches
    /// and the rows with an unknown shape, or a line that says the run stopped
    /// before it had read every row.
    fn shapes(&self) -> String {
        let Some(part) = &self.parts.shapes else {
            return "The run stopped before it had decoded the legacy rows; the error above says \
                    why.\n"
                .to_owned();
        };
        let mut text =
            "| Row of ADR 0019 | Shape | Rows | Occurrences |\n|---|---|---|---|\n".to_owned();
        for class in ShapeClass::ALL {
            let count = part.count(class);
            let shown = |of: fn(ShapeCount) -> usize| {
                count.map_or_else(
                    || "not counted: the run stopped before every body was read".to_owned(),
                    |count| of(count).to_string(),
                )
            };
            text.push_str(&cells_row(&[
                &class.number().to_string(),
                class.shape(),
                &shown(|count| count.rows),
                &shown(|count| count.occurrences),
            ]));
        }
        text.push_str("\n| Legacy table | Fallback branch | Rows | Ids |\n|---|---|---|---|\n");
        for taken in part.fallbacks() {
            text.push_str(&cells_row(&[
                taken.fallback.table(),
                taken.fallback.rule(),
                &taken.rows.to_string(),
                &match &taken.ids {
                    None => "counted only".to_owned(),
                    Some(ids) if ids.is_empty() => "-".to_owned(),
                    Some(ids) => id_list(ids),
                },
            ]));
        }
        if part.unknown().is_empty() {
            text.push_str("\nRows with a value of a form that section 6 does not describe: 0.\n");
            return text;
        }
        text.push_str(
            "\n| Legacy table | Row with an unknown shape | Column | Expected |\n\
             |---|---|---|---|\n",
        );
        for row in part.unknown() {
            text.push_str(&cells_row(&[
                row.table,
                &format!("id {}", row.id),
                row.column,
                row.form,
            ]));
        }
        text
    }

    /// The files of the bodies' inline images, for the Files section: their
    /// number with V7's outcome, then a table of them, or a line that says
    /// that the run did not get to them, or not to those of one table.
    fn inline_images(&self) -> String {
        let parts = &self.parts.inline_images;
        if parts.is_empty() {
            return "The run stopped before it had taken the inline images out of the bodies.\n"
                .to_owned();
        }
        let files: Vec<&ExtractedImage> = parts.iter().flat_map(|part| &part.files).collect();
        let mut text = format!(
            "Inline images of the bodies that became files: {}. V7, each file is there with the \
             bytes of its data: address: {}. A dry run writes and checks them in a temporary \
             folder of the report directory, never below storage_root.\n",
            files.len(),
            v7_of_all(parts).as_str(),
        );
        for table in tables_left(parts.iter().map(|part| part.table)) {
            // Writing into a `String` cannot fail.
            let _ = writeln!(
                text,
                "The run stopped before it had taken the inline images out of the bodies of \
                 {table}, so V7 has not run over them."
            );
        }
        // The posts' part alone says so with V7's outcome; beside a table whose
        // files passed, the reader has to hear which files have not.
        for part in parts
            .iter()
            .filter(|part| parts.len() > 1 && part.v7 == CheckOutcome::NotRun)
        {
            let _ = writeln!(
                text,
                "The run stopped before it had written the files of the bodies of {}, so V7 has \
                 not run over them.",
                part.table.as_str()
            );
        }
        if files.is_empty() {
            return text;
        }
        text.push_str(
            "\n| File below storage_root | Bytes | SHA-256 | Pixels |\n|---|---|---|---|\n",
        );
        for file in files {
            text.push_str(&cells_row(&[
                file.path.clone(),
                file.bytes.to_string(),
                file.sha256.to_string(),
                file.dimensions.to_string(),
            ]));
        }
        text
    }

    /// The `## Source` section of `report.md`: what the source session
    /// established, with a table of every allow-listed table's
    /// `AUTO_INCREMENT`, or a line that says the session did not end.
    fn source_section(&self) -> String {
        let mut section = String::from("\n## Source\n\n");
        let Some(facts) = &self.parts.source else {
            section.push_str(
                "The run stopped before the source session ended, so nothing was read from the \
                 source; the error above says why.\n",
            );
            return section;
        };
        // The table and column names are the fixed identifiers of
        // `SOURCE_TABLES` and `SOURCE_TIMESTAMPS`, never input, so they go
        // into code spans unescaped. Writing into a `String` cannot fail, so
        // the results of `write!` are ignored.
        let tables = SOURCE_TABLES.len();
        let _ = write!(
            section,
            "The schema fingerprint of the {tables} legacy tables that the import reads matched \
             the expected legacy DDL, and they were read under one LOCK TABLES ... READ \
             (data-migration.md §3.3).\n\n"
        );
        match facts.latest_timestamp() {
            Some(latest) => {
                let _ = write!(
                    section,
                    "The latest timestamp in the source is `{}`.`{}` at {}, which snapshot\\_at \
                     does not precede.\n\n",
                    latest.table,
                    latest.column,
                    format_instant(latest.at)
                );
            }
            None => section.push_str("No timestamp column of the source holds a value.\n\n"),
        }
        section.push_str("| Legacy table | AUTO\\_INCREMENT |\n|---|---|\n");
        for entry in facts.auto_increments() {
            let next_id = entry
                .next_id
                .map_or_else(|| "none".to_owned(), |next_id| next_id.to_string());
            section.push_str(&table_row(entry.table.name(), &next_id));
        }
        section
    }

    /// The `## Defects` section of `report.md`: which defects were checked,
    /// the counts per outcome, and one table row per instance and per entry
    /// whose subject the rule does not find, or a line that says no
    /// detector ran and why.
    fn defects_section(&self) -> String {
        let defects = &self.parts.defects;
        let mut section = ["\n## Defects\n\n", DEFECTS_HOLDS, "\n\n"].concat();
        if defects.checked().is_empty() {
            section.push_str(if defects.is_complete() {
                "No defect detector ran: this build has none yet. They come with the import steps \
                 of the tables they check.\n"
            } else {
                "No defect detector ran before the run stopped; the error above says why.\n"
            });
            return section;
        }
        let checked: Vec<&str> = defects
            .checked()
            .iter()
            .map(|defect| defect.as_str())
            .collect();
        // Writing into a `String` cannot fail, so the result is ignored.
        let _ = write!(
            section,
            "Checked: {}. Instances: {} (covered by a valid entry: {}, imported unchanged: {}, \
             given the default without an optional entry: {}, not covered by the resolution file: \
             {}, the entry's precondition does not hold: {}). Entries for rows that the rules no \
             longer find: {} that hold for a row fixed in the source as signed, {} no longer \
             needed, {} stale.",
            checked.join(", "),
            defects.instances(),
            defects.count(DefectOutcome::Covered),
            defects.count(DefectOutcome::Unchanged),
            defects.count(DefectOutcome::Defaulted),
            defects.uncovered(),
            defects.count(DefectOutcome::Changed),
            defects.count(DefectOutcome::FixedInSource),
            defects.count(DefectOutcome::EntryUnused),
            defects.count(DefectOutcome::Stale),
        );
        if !defects.is_complete() {
            section.push_str(" The run stopped before it had checked every defect.");
        }
        section.push('\n');
        if defects.records().is_empty() {
            return section;
        }
        section.push_str(
            "\n| Defect | Subject | Outcome | Rows | Entry | Expected | Found | Proposed |\n\
             |---|---|---|---|---|---|---|---|\n",
        );
        for record in defects.records() {
            section.push_str(&defect_row(record));
        }
        section
    }

    /// The `## Tables` section of `report.md`: one row per target table, one
    /// per merged row, one per row that a resolution created, one per row that a
    /// rule of the target refuses, one per missing file and one per column whose
    /// V4 digests differ, or a line that says no table was written.
    fn tables_section(&self) -> String {
        let mut section = ["\n## Tables\n\n", TABLES_HOLDS, "\n\n"].concat();
        if self.parts.tables.is_empty() {
            section
                .push_str("The run stopped before it wrote a table; the error above says why.\n");
            return section;
        }
        section.push_str(
            "| Table | Legacy table | Source rows | Rows | Dropped | Refused | Next id | V1 | V2 | V3 \
             | V4 | V7 | V11 |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|\n",
        );
        for report in &self.parts.tables {
            // A join table has no id, so nothing that is about ids.
            let of_entity = |text: &str| match report.kind {
                TableKind::Entity => text.to_owned(),
                TableKind::Join(_) => "-".to_owned(),
            };
            let next_id = report
                .next_id
                .map_or_else(|| "not set".to_owned(), |next_id| next_id.to_string());
            section.push_str(&cells_row(&[
                report.table,
                report.source.name(),
                &report.source_rows.to_string(),
                &report.rows.to_string(),
                &report.dropped_rows().to_string(),
                &report.refused.len().to_string(),
                &of_entity(&next_id),
                report.checks.v1.as_str(),
                &of_entity(report.checks.v2.as_str()),
                &of_entity(report.checks.v3.as_str()),
                report.digests.outcome().as_str(),
                report
                    .files
                    .as_ref()
                    .map_or("-", |files| files.outcome.as_str()),
                report.times.map_or("-", CheckOutcome::as_str),
            ]));
        }
        if self
            .parts
            .tables
            .iter()
            .any(|table| !table.merged.is_empty())
        {
            section.push_str("\n| Table | Merged row | Kept row |\n|---|---|---|\n");
            for report in &self.parts.tables {
                for (id, into) in &report.merged {
                    section.push_str(&cells_row(&[
                        report.table,
                        &format!("id {id}"),
                        &format!("id {into}"),
                    ]));
                }
            }
        }
        if self
            .parts
            .tables
            .iter()
            .any(|table| !table.created.is_empty())
        {
            section.push_str("\n| Table | Created row | Created by |\n|---|---|---|\n");
            for report in &self.parts.tables {
                for (id, defect) in &report.created {
                    section.push_str(&cells_row(&[
                        report.table,
                        &format!("id {id}"),
                        defect.as_str(),
                    ]));
                }
            }
        }
        if self.parts.refused_rows().next().is_some() {
            section.push_str("\n| Table | Row | Refused by |\n|---|---|---|\n");
            for refusal in self.parts.refused_rows() {
                section.push_str(&cells_row(&[
                    refusal.table,
                    &refusal.key.to_string(),
                    &refusal.rule.to_string(),
                ]));
            }
        }
        if self.parts.missing_files().next().is_some() {
            section.push_str("\n| Table | Row | Field | Missing file |\n|---|---|---|---|\n");
            for file in self.parts.missing_files() {
                section.push_str(&cells_row(&[
                    file.owner.entity,
                    &file.key.to_string(),
                    file.owner.column,
                    &file.detail(),
                ]));
            }
        }
        section.push_str(&self.differing_columns());
        section.push_str(&self.invariants());
        section.push_str(&self.media_addresses());
        section.push_str(&self.body_checks());
        section
    }

    /// The sub-table of the Tables section with one row per column whose V4
    /// digests differ and its first differing rows, or nothing when no column
    /// differs.
    fn differing_columns(&self) -> String {
        let differing: Vec<(&str, &ColumnDigest)> = self
            .parts
            .tables
            .iter()
            .flat_map(|report| {
                report
                    .digests
                    .columns
                    .iter()
                    .filter(|column| column.outcome() == CheckOutcome::Failed)
                    .map(move |column| (report.table, column))
            })
            .collect();
        if differing.is_empty() {
            return String::new();
        }
        let mut text = "\n| Table | Column | V4 differs in |\n|---|---|---|\n".to_owned();
        for (table, column) in differing {
            text.push_str(&cells_row(&[
                table,
                column.column,
                &column.differing_text(),
            ]));
        }
        text
    }

    /// The rows exempted from a save-time rule, for the Rule hits section of
    /// a run that wrote a table.
    fn exempted_rows(&self) -> String {
        let exempted: Vec<(&str, &ExemptedRow)> = self
            .parts
            .tables
            .iter()
            .flat_map(|table| table.exempted.iter().map(|row| (table.table, row)))
            .collect();
        let mut text = format!("Rows exempted from a save-time rule: {}.\n", exempted.len());
        if !exempted.is_empty() {
            text.push_str("\n| Table | Row | Field | Exempted |\n|---|---|---|---|\n");
        }
        for (table, row) in exempted {
            text.push_str(&cells_row(&[
                table,
                &row.key.to_string(),
                row.field,
                &row.exemption.to_string(),
            ]));
        }
        text
    }

    /// The bodies of each table, for the Rule hits section: the counts, N7's
    /// planned changes and refusals, and one table row per finding of a body.
    /// A run without them, or without those of one table, says so, so that
    /// its silence is never read as "nothing found".
    fn bodies(&self) -> String {
        if self.parts.bodies.is_empty() {
            return "\nThe run stopped before it had normalised the bodies.\n".to_owned();
        }
        let mut text = String::new();
        for part in &self.parts.bodies {
            // Writing into a `String` cannot fail.
            let _ = write!(
                text,
                "\nBodies of {}: {} unchanged, {} changed, {} refused. Rows without a body: {}. ",
                escape_cell(part.table.as_str()),
                part.unchanged,
                part.changed,
                part.refused,
                part.without_body
            );
            let Some(n7) = &part.n7 else {
                text.push_str("The run stopped in N7's review; the error above names the body.\n");
                text.push_str(&findings_table(part));
                continue;
            };
            let planned = n7
                .planned
                .iter()
                .map(|(rule, count)| (rule.as_str(), *count));
            let _ = writeln!(
                text,
                "N7's planned changes: {}. Bodies whose unplanned removals an entry accepts: {}. \
                 Entries no longer needed: {}. N7 refusals: {}.",
                if n7.planned.is_empty() {
                    "none".to_owned()
                } else {
                    escape_cell(&counts_text(planned))
                },
                n7.accepted.len(),
                n7.unused_entries.len(),
                n7.refusals.len()
            );
            if !n7.refusals.is_empty() {
                text.push('\n');
            }
            for refusal in &n7.refusals {
                let _ = writeln!(text, "- {}", escape_cell(&refusal.to_string()));
            }
            text.push_str(&findings_table(part));
        }
        for table in tables_left(self.parts.bodies.iter().map(|part| part.table)) {
            let _ = writeln!(
                text,
                "\nThe run stopped before it had normalised the bodies of {table}."
            );
        }
        text
    }

    /// The text of the Accounts section: counts, and a table of the role
    /// assignments, or a line that says the run stopped before them.
    fn accounts(&self) -> String {
        let Some(part) = &self.parts.accounts else {
            return "The run stopped before it had imported the accounts; the error above says \
                    why.\n"
                .to_owned();
        };
        let skipped: Vec<String> = part
            .skipped_links
            .iter()
            .map(|(role, permission)| format!("`{permission}` of {role}"))
            .collect();
        let mut text = format!(
            "Users: {} in the source, {} imported, {} without a role. NULL timestamps that became \
             snapshot\\_at: {}. Direct grants: {} in the source, {} imported. Role permissions \
             skipped because backend3 does not have them: {}. V10: {}. The id that the sequence of \
             roles gives next: {} (V3: {}). Digest of all accounts: {}.\n\n\
             | Role | Source | Dropped orphans | Imported |\n|---|---|---|---|\n",
            part.source_users,
            part.target.users,
            part.without_role,
            part.null_instants,
            part.source_grants,
            part.target.grants,
            if skipped.is_empty() {
                "none".to_owned()
            } else {
                skipped.join(", ")
            },
            part.v10.as_str(),
            part.roles_sequence
                .next_id
                .map_or_else(|| "not read".to_owned(), |id| id.to_string()),
            part.roles_sequence.v3.as_str(),
            part.digest.map_or_else(
                || "none, because V4 did not pass for every account table".to_owned(),
                |digest| digest.to_string()
            ),
        );
        for role in Role::ALL {
            let counts = role_counts(part, role).map(|count| count.to_string());
            let [source, orphans, imported] = &counts;
            text.push_str(&cells_row(&[role.name(), source, orphans, imported]));
        }
        text
    }

    /// The text of the Menu section: the count, the cleared `page_id`s and V9,
    /// and a table of the items without a legacy position, or a line that says
    /// the run stopped before the menu. The count says that it leaves the
    /// refused items out, because the D9 records of the same report have them.
    fn menu(&self) -> String {
        let Some(part) = &self.parts.menu else {
            return "The run stopped before it had imported the menu; the error above says why.\n"
                .to_owned();
        };
        let cleared = if part.cleared_page_ids.is_empty() {
            "none".to_owned()
        } else {
            id_list(&part.cleared_page_ids)
        };
        let mut text = format!(
            "Items without a legacy position, less the refused ones: {}. Items whose page\\_id \
             became NULL: {cleared}. NULL timestamps that became snapshot\\_at: {}. V9, the stored \
             menu is in the served order: {}.\n",
            part.unpositioned.len(),
            part.null_instants,
            escape_cell(part.v9.as_str()),
        );
        if !part.unpositioned.is_empty() {
            text.push_str("\n| Item | Parent | Position |\n|---|---|---|\n");
        }
        for item in &part.unpositioned {
            text.push_str(&cells_row(&[
                &item.id.to_string(),
                &item
                    .parent
                    .map_or_else(|| "top level".to_owned(), |id| id.to_string()),
                &item.position.to_string(),
            ]));
        }
        text
    }

    /// The contents of `signoff.md`, the editors' sign-off sheet
    /// ([`signoff::render`]): the run's `snapshot_at`, every instance of its
    /// Defects part, the menus of its D6 dates and, for a run that
    /// normalised the posts' bodies, the two lists of the bodies, the pages'
    /// among them once the run has normalised those too, with nothing else.
    #[must_use]
    pub fn to_signoff(&self) -> String {
        let listed = |table| {
            self.parts
                .bodies
                .iter()
                .find(|part| part.table == table)
                .map(BodiesPart::sign_off_lists)
        };
        let bodies = listed(ContentEntity::Posts).map(|posts| BodyLists {
            posts,
            pages: listed(ContentEntity::Pages),
        });
        signoff::render(
            self.options.snapshot_at,
            &self.parts.defects,
            &self.parts.duplicate_menus,
            bodies.as_ref(),
        )
    }
}

/// The findings of the bodies of `part` as a Markdown table, one row each,
/// or nothing when no body has any.
fn findings_table(part: &BodiesPart) -> String {
    if part.findings.is_empty() {
        return String::new();
    }
    let mut text = "\n| Table | Row | Finding | Details |\n|---|---|---|---|\n".to_owned();
    for body in &part.findings {
        for (finding, details) in body_findings(body) {
            text.push_str(&cells_row(&[
                part.table.as_str(),
                &format!("id {}", body.id),
                finding,
                &details,
            ]));
        }
    }
    text
}

/// What the Defects table shows for an N7 record without a proposed
/// resolution. Every other defect keeps the source value then, but a body
/// column takes only what the sanitiser returned (ADR 0013 §5): a dry run
/// puts the normalised body into the row that it rolls back, and a refused
/// body or a stopped `apply` writes none (data-migration.md §7.4). The
/// wording holds for all of them, so the part never says that the run
/// applied anything.
const BODY_NEVER_AS_IS: &str = "none; a body is only ever stored normalised";

/// What a D3 record shows for a published post without an index image: there
/// is no default, and the target takes no such post, so a dry run leaves it
/// out ([`super::published_posts`]). It holds for a stopped `apply` too.
const NO_POST_WITHOUT_IMAGE: &str = "none; a published post is only imported with an index image";

/// One row of the Defects table of `report.md`, every cell escaped. A
/// missing entry shows as `-`, a found value without its row as `no such
/// row`, and no proposed resolution as `source value kept`, or as
/// [`BODY_NEVER_AS_IS`] for N7 and [`NO_POST_WITHOUT_IMAGE`] for a D3
/// instance.
fn defect_row(record: &DefectRecord) -> String {
    let rows = if record.rows.is_empty() {
        "-".to_owned()
    } else {
        id_list(&record.rows)
    };
    let unresolved = match record.defect {
        DefectId::N7 => BODY_NEVER_AS_IS,
        DefectId::D3 if record.outcome.is_instance() => NO_POST_WITHOUT_IMAGE,
        _ => "source value kept",
    };
    let cells = [
        record.defect.as_str().to_owned(),
        record.subject.to_string(),
        record.outcome.as_str().to_owned(),
        rows,
        record
            .entry
            .as_ref()
            .map_or_else(|| "-".to_owned(), EntryRef::name),
        record
            .entry
            .as_ref()
            .map_or_else(|| "-".to_owned(), |entry| entry.expected.to_string()),
        record
            .found
            .as_ref()
            .map_or_else(|| "no such row".to_owned(), ToString::to_string),
        record
            .proposed
            .as_ref()
            .map_or_else(|| unresolved.to_owned(), ToString::to_string),
    ];
    cells_row(&cells)
}

/// One row of a Markdown table, every cell escaped.
fn cells_row(cells: &[impl AsRef<str>]) -> String {
    let cells: Vec<String> = cells
        .iter()
        .map(|cell| escape_cell(cell.as_ref()))
        .collect();
    format!("| {} |\n", cells.join(" | "))
}

/// One row of a two-column Markdown table, both cells escaped.
fn table_row(left: &str, right: &str) -> String {
    format!("| {} | {} |\n", escape_cell(left), escape_cell(right))
}

/// Writes a duration as seconds with three decimals, for example `1.234 s`
/// or `-0.500 s`, rounded towards zero to the millisecond.
///
/// - `duration`: the duration to write.
#[must_use]
pub fn format_duration(duration: TimeDelta) -> String {
    let milliseconds = duration.num_milliseconds();
    let sign = if milliseconds < 0 { "-" } else { "" };
    let magnitude = milliseconds.unsigned_abs();
    format!("{sign}{}.{:03} s", magnitude / 1000, magnitude % 1000)
}

/// Makes `text` safe inside one cell of a Markdown table: backslashes,
/// pipes, backticks, `*`, `_`, `~`, `<`, `&`, `$`, `[` and `]` are escaped
/// with a backslash, and line breaks become spaces, so the text cannot end
/// the cell, the row or the table, and shows as written apart from its
/// control characters.
///
/// Those are the characters that start an inline construct inside a table
/// cell in Markdown, GitHub's dialect included: code spans, emphasis,
/// strikethrough (`~`), raw HTML and autolinks (`<`), entity references
/// (`&lt;` would show as `<`) and links, and `$`, which GitHub reads as the
/// start of inline math. Markdown accepts a backslash before any ASCII
/// punctuation, so each escape shows as the character alone. Other
/// punctuation is left as it is, so that paths stay readable in the
/// Markdown source.
///
/// A cell may quote a legacy body, and an operator reads the report with
/// `cat` or `less` in the copy on the server, so no control character
/// (`char::is_control`: C0, DEL and C1) reaches the terminal, as in the
/// diffs of `content_normalize`. One that is white space, such as a line
/// break or a tab, becomes a space, and every other one is written as
/// `\u{<hex>}`: an escape character shows as `\u{1b}`.
///
/// - `text`: the cell's text.
#[must_use]
pub fn escape_cell(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '\\' | '|' | '`' | '*' | '_' | '~' | '<' | '&' | '$' | '[' | ']' => {
                escaped.push('\\');
                escaped.push(character);
            }
            control if control.is_control() && control.is_whitespace() => escaped.push(' '),
            control if control.is_control() => {
                // The backslash of `\u{…}` is itself escaped for Markdown.
                escaped.push('\\');
                escaped.extend(control.escape_unicode());
            }
            other => escaped.push(other),
        }
    }
    escaped
}

/// Puts `text` in a fenced code block whose fence is longer than any run of
/// backticks in `text`, so the text shows verbatim and cannot close the
/// block early. The block ends with a newline.
///
/// - `text`: the block's content, for example an error message.
#[must_use]
pub fn fenced(text: &str) -> String {
    let longest_run = text
        .split(|character| character != '`')
        .map(str::len)
        .max()
        .unwrap_or(0);
    let fence = "`".repeat(longest_run.max(2) + 1);
    let newline = if text.ends_with('\n') { "" } else { "\n" };
    format!("{fence}text\n{text}{newline}{fence}\n")
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::domain::import_mysql::{
        accounts::{
            AccountCounts, LegacyAccounts, RolesSequence, USER_PERMISSIONS, USERS, per_role,
            testing, verify_accounts,
        },
        body_checks::{BodyHits, Expected, check_body},
        body_diffs::testing::no_diffs,
        defects::{
            DefectDetector, IndexImage, Instance, NoEntry, PageSlug, Proposal, PublicPath, Subject,
            Value, Word,
            testing::{Given, N7Body, UnplannedRemovals, any_part},
        },
        digests::{
            DigestColumn, DigestValue, DigestedTable, ExpectedCell, ExpectedRows, FoundRows,
            verify_digests,
        },
        files::FileProblem,
        invariants::{self, Invariant},
        media_addresses::{self, AddressColumn},
        menu_items::PlacedItem,
        options::{CanteenAuditLocalBefore, Mode},
        published_posts::{INDEX_IMAGE_CHECK, MissingIndexImages, PostNeeds},
        resolutions::{N7Accept, PageHidden, PostDateShift, PostIndexImage, parse},
        shapes,
        source_session::{AutoIncrement, SOURCE_TIMESTAMPS, SourceTimestamp},
        source_tables::SourceTable,
        tables::{CheckOutcome, Exemption, JoinDrops, TargetRule},
        values::RowKey,
    };
    use crate::domain::{
        content_normalize::{Refusal, renormalise},
        image_optimise::Dimensions,
        import_mysql::{
            bodies::{BodyOutcome, LegacyBody, review},
            resolutions::{BodyRow, ResolutionFile},
        },
        normalise::InlineImage,
        owned_files::FILE_OWNERS,
        rich_text::{SanitizePolicy, Sanitizer, serve::ReadRefusal},
    };
    use proptest::prelude::*;
    use std::num::NonZeroU32;

    fn instant(rfc3339: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(rfc3339)
            .expect("RFC 3339")
            .with_timezone(&Utc)
    }

    /// `summary.json` of `run`, parsed.
    fn parsed(run: &RunSummary) -> serde_json::Value {
        serde_json::from_str(&run.to_json()).expect("JSON")
    }

    fn options() -> ImportOptions {
        ImportOptions {
            mode: Mode::DryRun,
            snapshot_at: instant("2026-10-23T17:01:02Z"),
            resolutions: PathBuf::from("/app/data/import/resolutions.toml"),
            storage_root: PathBuf::from("/storage"),
            report: PathBuf::from("/reports/run-1"),
            canteen_audit_local_before: CanteenAuditLocalBefore::default_cutoff(),
        }
    }

    /// The digest of the resolution file of these runs.
    const LIST: FileDigest = FileDigest([0xab; 32]);

    fn summary(outcome: Outcome) -> RunSummary {
        RunSummary {
            options: options(),
            started_at: instant("2026-10-31T18:00:00Z"),
            finished_at: instant("2026-10-31T18:00:04.25Z"),
            resolutions: LIST,
            outcome,
            parts: ReportParts::default(),
        }
    }

    #[test]
    fn the_summary_records_the_run_time_and_the_arguments() {
        let json: serde_json::Value =
            serde_json::from_str(&summary(Outcome::Completed).to_json()).expect("JSON");
        assert_eq!(json["report_format"], 1);
        assert_eq!(json["task"], "import_mysql");
        assert_eq!(json["outcome"], "completed");
        assert_eq!(json["error"], serde_json::Value::Null);
        assert_eq!(json["started_at"], "2026-10-31T18:00:00Z");
        assert_eq!(json["finished_at"], "2026-10-31T18:00:04.250Z");
        assert_eq!(json["duration_ms"], 4250);
        assert_eq!(
            json["arguments"],
            serde_json::json!({
                "canteen_audit_local_before": "2022-01-21T00:00:00Z",
                "mode": "dry-run",
                "report": "/reports/run-1",
                "resolutions": "/app/data/import/resolutions.toml",
                "snapshot_at": "2026-10-23T17:01:02Z",
                "storage_root": "/storage",
            })
        );
        let not_migrated = json["not_migrated"].as_array().expect("a list");
        assert_eq!(not_migrated.len(), NOT_MIGRATED_TABLES.len());
        for (row, expected) in not_migrated.iter().zip(NOT_MIGRATED_TABLES) {
            assert_eq!(row["table"], expected.table);
            assert_eq!(row["reason"], expected.reason);
        }
    }

    #[test]
    fn the_summary_fields_come_in_a_fixed_order_and_end_with_a_newline() {
        let text = summary(Outcome::Completed).to_json();
        assert!(text.ends_with("}\n"), "{text}");
        let positions: Vec<usize> = [
            "\"report_format\"",
            "\"task\"",
            "\"outcome\"",
            "\"error\"",
            "\"started_at\"",
            "\"finished_at\"",
            "\"duration_ms\"",
            "\"arguments\"",
            "\"resolutions_sha256\"",
            "\"checks\"",
            "\"source\"",
            "\"defects\"",
            "\"tables\"",
            "\"invariants\"",
            "\"media_addresses\"",
            "\"body_checks\"",
            "\"accounts\"",
            "\"menu\"",
            "\"bodies\"",
            "\"inline_images\"",
            "\"shapes\"",
            "\"not_migrated\"",
        ]
        .iter()
        .map(|key| text.find(key).unwrap_or_else(|| panic!("{key} in {text}")))
        .collect();
        assert!(positions.is_sorted(), "{text}");
    }

    /// Every check has a line in both files, one that did not run included,
    /// with the reason: a reader never takes a missing line for a pass.
    #[test]
    fn the_summary_has_the_result_of_every_check() {
        let mut run = summary(Outcome::Completed);
        run.parts = checks::testing::passed_parts();
        let json = parsed(&run);
        let listed = json["checks"].as_array().expect("a list");
        assert_eq!(listed.len(), 13);
        for (entry, check) in listed.iter().zip((1..=12).chain([15])) {
            assert_eq!(entry["check"], format!("V{check}"));
            let expected = match check {
                12 => serde_json::json!({
                    "check": "V12",
                    "outcome": "not_run",
                    "detail": "checked by compare_import_reports, over the reports of two runs",
                }),
                _ => serde_json::json!({
                    "check": format!("V{check}"), "outcome": "passed", "detail": null,
                }),
            };
            assert_eq!(*entry, expected);
        }
        let markdown = run.to_markdown();
        for row in [
            "| Check | What it checks | Result | Where or why |\n|---|---|---|---|\n\
             | V1 | Row counts | passed | - |\n",
            "| V5 | Body checks | passed | - |\n",
            "| V12 | Determinism | not\\_run | checked by compare\\_import\\_reports, over the \
             reports of two runs |\n\
             | V15 | Media addresses | passed | - |\n",
        ] {
            assert!(markdown.contains(row), "{row} in {markdown}");
        }

        // A run that stopped before the pages.
        run.parts.tables.truncate(12);
        run.parts.invariants = None;
        run.parts.media_addresses = None;
        let json = parsed(&run);
        assert_eq!(
            json["checks"][0],
            serde_json::json!({
                "check": "V1",
                "outcome": "not_run",
                "detail": "the run stopped before it had checked: pages, menu_items",
            })
        );
        assert_eq!(json["checks"][7]["outcome"], "not_run");
        assert_eq!(json["invariants"], serde_json::Value::Null);
        assert_eq!(json["checks"][12]["outcome"], "not_run");
        assert_eq!(json["media_addresses"], serde_json::Value::Null);
        assert!(!run.to_markdown().contains("V15 compares"));
    }

    #[test]
    fn the_invariants_are_in_the_tables_part_with_their_first_ids() {
        let mut run = summary(Outcome::Completed);
        run.parts = checks::testing::passed_parts();
        run.parts.invariants = Some(invariants::testing::part(Some((
            Invariant::LiveLabelNames,
            &[3, 7],
        ))));
        let json = parsed(&run);
        let listed = json["invariants"].as_array().expect("a list");
        assert_eq!(listed.len(), Invariant::ALL.len());
        assert_eq!(
            listed[3],
            serde_json::json!({
                "invariant": "duplicate_live_label_name", "table": "labels", "found": 2,
                "first": [3, 7],
            })
        );
        assert_eq!(listed[0]["found"], 0);
        let markdown = run.to_markdown();
        let table = concat!(
            "\n| Table | V8 counts | Rows | First ids |\n|---|---|---|---|\n",
            "| posts | published\\_post\\_without\\_author\\_or\\_date | 0 | none |\n",
        );
        let row = "| labels | duplicate\\_live\\_label\\_name | 2 | 3, 7 |\n";
        assert!(markdown.contains(table), "{markdown}");
        assert!(markdown.contains(row), "{markdown}");

        let problems = run.parts.conclude().expect_err("a broken invariant");
        let text = problems.to_string();
        assert!(
            text.starts_with("V8 failed: 1 invariant of the imported data does not hold"),
            "{text}"
        );
        assert!(
            text.ends_with("\n- labels: duplicate_live_label_name: 2 rows: id 3, 7"),
            "{text}"
        );
    }

    #[test]
    fn the_media_addresses_are_in_the_tables_part_with_their_first_ids() {
        let mut run = summary(Outcome::Completed);
        run.parts = checks::testing::passed_parts();
        run.parts.media_addresses = Some(media_addresses::testing::part(Some((
            AddressColumn::PostIndexImage,
            &[3, 7],
        ))));
        let column = |table: &str, column: &str, first: &[i64]| {
            serde_json::json!({
                "table": table, "column": column, "addresses": 3, "differing": first.len(),
                "first": first,
            })
        };
        let json = parsed(&run);
        assert_eq!(
            json["media_addresses"],
            serde_json::json!([
                column("authors", "image", &[]),
                column("colleagues", "image", &[]),
                column("posts", "index_image", &[3, 7]),
                column("posts", "images", &[]),
            ])
        );
        let markdown = run.to_markdown();
        let table = concat!(
            "\n| Table | V15 compares | Addresses | Differing rows | First ids |\n",
            "|---|---|---|---|---|\n",
            "| authors | image | 3 | 0 | none |\n",
            "| colleagues | image | 3 | 0 | none |\n",
            "| posts | index\\_image | 3 | 2 | 3, 7 |\n",
            "| posts | images | 3 | 0 | none |\n",
        );
        assert!(markdown.contains(table), "{markdown}");

        let text = run.parts.conclude().expect_err("two rows").to_string();
        assert!(
            text.starts_with(
                "V15 failed: the public API gives the rows of 1 column another address of a \
                 picture or file than the old site did, or none (public-api.md §2.3)."
            ),
            "{text}"
        );
        assert!(
            text.ends_with("\n- posts: index_image: 2 rows: id 3, 7"),
            "{text}"
        );
    }

    /// The checks of the posts' bodies: 11 passed, a short draft 12, 13 lost a
    /// word and keeps a `center`, 14 lost a no-break space that N1 may take, and
    /// 15 has a removal that nobody accepted; 16 was left out.
    fn failed_bodies() -> BodyChecksPart {
        let mut part = BodyChecksPart::new(ContentEntity::Posts);
        part.without_body = 1;
        for (id, source, stored) in [
            (11, "<p>zebu</p>", "<p>zebu</p>"),
            (12, "<p>zebu</p>", "<p>zebu</p>"),
            (13, "<p>zebu okapi</p>", "<center>zebu</center>"),
            (14, "<p>zebu&nbsp; okapi</p>", "<p>zebu okapi</p>"),
            (15, "<p>zebu okapi</p>", "<p>zebu</p>"),
        ] {
            let judged = id != 15;
            let expected = Expected {
                written: FileDigest::of(stored.as_bytes()),
                hits: BodyHits {
                    changed: id > 12,
                    may_lose_spaces: id == 14,
                    ..BodyHits::default()
                },
                judged,
                public: id != 12,
            };
            part.add(id, false, judged, check_body(source, stored, &expected));
        }
        part.not_stored.push(16);
        part
    }

    #[test]
    fn the_body_checks_show_ids_numbers_and_digests_and_no_word_of_a_body() {
        let mut run = summary(Outcome::Completed);
        run.parts.tables = vec![labels_report()];
        assert_eq!(parsed(&run)["body_checks"], serde_json::json!([]));
        run.parts.body_checks = vec![failed_bodies()];
        let json = parsed(&run);
        let part = &json["body_checks"][0];
        let digest = |text: &str| FileDigest::of(text.as_bytes()).to_string();
        assert_eq!(
            [
                &part["table"],
                &part["v5"],
                &part["v6"],
                &part["checked"],
                &part["empty"],
                &part["without_body"],
                &part["not_judged"],
                &part["not_stored"],
                &part["failures"],
                &part["no_break_spaces"],
                &part["legacy_markup"]["center"],
                &part["legacy_markup"]["script"],
                &part["digests"]["11"],
                &part["digests"]["12"],
                &part["digests"]["14"],
            ],
            [
                &serde_json::json!("posts"),
                &serde_json::json!("failed"),
                &serde_json::json!("failed"),
                &serde_json::json!(5),
                &serde_json::json!(0),
                &serde_json::json!(1),
                &serde_json::json!([15]),
                &serde_json::json!([16]),
                &serde_json::json!([{
                    "id": 13,
                    "difference": "c_text",
                    "detail": { "word": 2, "source_words": 2, "target_words": 1 },
                }]),
                &serde_json::json!([{ "id": 14, "source": 1, "target": 0 }]),
                &serde_json::json!({ "found": 1, "rows": 1, "first": [13] }),
                &serde_json::json!({ "found": 0, "rows": 0, "first": [] }),
                &serde_json::json!({
                    "source": digest("<p>zebu</p>"),
                    "dom": digest("<p>zebu</p>"),
                    "target": digest("<p>zebu</p>"),
                }),
                &serde_json::Value::Null,
                &serde_json::json!({
                    "source": digest("<p>zebu&nbsp; okapi</p>"),
                    "dom": digest("<p>zebu&nbsp; okapi</p>"),
                    "target": digest("<p>zebu okapi</p>"),
                }),
            ]
        );
        assert_eq!(
            part["legacy_markup"].as_object().expect("an object").len(),
            12
        );

        let markdown = run.to_markdown();
        for shown in [
            "| posts | 5 | 0 | 1 | 15 | 16 | failed | failed |\n",
            "\n- V5: posts 13: (c) the text differs from the source's at word 2 (the source has 2 \
             words, the target 1)\n",
            "\n- V6: posts: center: 1 in 1 body: id 13\n",
            "\n| posts | id 14 | 1 | 0 |\n",
        ] {
            assert!(markdown.contains(shown), "{shown} in {markdown}");
        }

        // A dry run ends with them, and names no word of a body anywhere.
        run.parts.tables.clear();
        let problems = run.parts.conclude().expect_err("two problems").to_string();
        assert!(
            problems.starts_with("V5 and V6 failed: 2 problems of the stored bodies"),
            "{problems}"
        );
        assert_eq!(problems.lines().count(), 3, "{problems}");
        run.outcome = Outcome::Failed { message: problems };
        for text in [run.to_json(), run.to_markdown(), run.to_signoff()] {
            assert!(!text.contains("zebu"), "{text}");
            assert!(!text.contains("okapi"), "{text}");
        }
    }

    #[test]
    fn the_diffs_part_names_the_files_and_shows_no_line_of_them() {
        let mut run = summary(Outcome::Completed);
        run.parts.bodies = vec![bodies_part()];
        run.parts.bodies[0].diffs = BodyDiffsPart {
            file: "posts.diff",
            bodies: 2,
            shortened: vec![12],
            bytes: 4096,
            sha256: LIST,
        };
        assert_eq!(
            parsed(&run)["bodies"][0]["diffs"],
            serde_json::json!({
                "file": "posts.diff",
                "bodies": 2,
                "shortened": [12],
                "bytes": 4096,
                "sha256": LIST.to_string(),
            })
        );
        let markdown = run.to_markdown();
        let row = format!(
            "| File | Bodies | Bytes | SHA-256 | Shortened |\n|---|---|---|---|---|\n\
             | posts.diff | 2 | 4096 | {LIST} | 12 |\n"
        );
        assert!(markdown.contains(&row), "{markdown}");
        assert!(
            markdown.contains("\nThe run stopped before it had normalised the bodies of pages, so"),
            "{markdown}"
        );
    }

    #[test]
    fn the_shapes_part_has_every_class_and_branch_and_the_unknown_rows() {
        let mut run = summary(Outcome::Completed);
        run.parts.shapes = Some(shapes::testing::part(&[12]));
        let json = parsed(&run);
        let shapes = &json["shapes"];
        let known = shapes["known"].as_array().expect("a list");
        assert_eq!(known.len(), ShapeClass::ALL.len());
        assert_eq!(
            known[4],
            serde_json::json!({
                "id": 5, "shape": "Gallery stored as a JSON object, not an array", "rows": 5,
                "occurrences": 10,
            })
        );
        let fallbacks = shapes["fallbacks"].as_array().expect("a list");
        assert_eq!(
            fallbacks[0],
            serde_json::json!({
                "table": "posts_data", "rule": "blank description became NULL", "rows": 2,
                "ids": [20, 21],
            })
        );
        // The accounts are counted, and nothing says which.
        assert_eq!(
            fallbacks[fallbacks.len() - 1],
            serde_json::json!({
                "table": "users", "rule": "NULL created_at or updated_at became snapshot_at",
                "rows": 2, "ids": null,
            })
        );
        assert_eq!(
            shapes["unknown"],
            serde_json::json!([{
                "table": "posts_data", "id": 12, "column": "index_image",
                "expected": "a path index/<32 lower-case hexadecimal digits>.<extension>",
            }])
        );
        let markdown = run.to_markdown();
        for row in [
            "| 5 | Gallery stored as a JSON object, not an array | 5 | 10 |\n",
            "| posts\\_data | blank description became NULL | 2 | 20, 21 |\n",
            "| posts\\_data | NULL previewToken became a new token | 0 | - |\n",
            "| users | NULL created\\_at or updated\\_at became snapshot\\_at | 2 | counted only \
             |\n",
            "| posts\\_data | id 12 | index\\_image | a path index/\\<32 lower-case hexadecimal \
             digits>.\\<extension> |\n",
        ] {
            assert!(markdown.contains(row), "{row} in {markdown}");
        }

        run.parts.shapes = Some(shapes::testing::part(&[]));
        let markdown = run.to_markdown();
        assert!(
            markdown
                .contains("\nRows with a value of a form that section 6 does not describe: 0.\n"),
            "{markdown}"
        );
        assert!(!markdown.contains("unknown shape"), "{markdown}");
    }

    /// The counts of the bodies are missing, not 0, in a run that stopped
    /// before it had read them all.
    #[test]
    fn a_shape_of_the_bodies_has_no_count_until_they_are_all_read() {
        let mut run = summary(Outcome::Completed);
        run.parts.shapes = Some(ShapesPart::default());
        let known = &parsed(&run)["shapes"]["known"];
        assert_eq!(known[0]["rows"], serde_json::Value::Null);
        assert_eq!(known[0]["occurrences"], serde_json::Value::Null);
        assert_eq!(known[1]["rows"], 0);
        assert!(run.to_markdown().contains(
            "| 21 | Base64 images inside bodies | not counted: the run stopped before every body \
             was read |"
        ));
    }

    /// An unknown shape is a problem of its own kind, which a dry run names
    /// with the others.
    #[test]
    fn a_dry_run_ends_with_the_rows_of_an_unknown_shape() {
        let mut parts = ReportParts {
            shapes: Some(shapes::testing::part(&[12, 14])),
            ..ReportParts::default()
        };
        let text = parts
            .conclude()
            .expect_err("two unknown shapes")
            .to_string();
        assert!(
            text.starts_with(
                "2 legacy rows hold a value of a form that data-migration.md §6 does not describe."
            ),
            "{text}"
        );
        assert!(
            text.ends_with(
                "\n- posts_data id 12: index_image is not a path index/<32 lower-case hexadecimal \
                 digits>.<extension>\n\
                 - posts_data id 14: index_image is not a path index/<32 lower-case hexadecimal \
                 digits>.<extension>"
            ),
            "{text}"
        );
        // Every kind together, in one order and once each.
        parts.defects = dry_run_defects();
        parts.tables = vec![authors_report(&[5]), labels_report()];
        parts.invariants = Some(invariants::testing::part(Some((
            Invariant::MenuDepth,
            &[9],
        ))));
        parts.media_addresses = Some(media_addresses::testing::part(Some((
            AddressColumn::PostImages,
            &[9],
        ))));
        let all = parts.conclude().expect_err("every kind").to_string();
        let places: Vec<usize> = [
            "a rule of the target refuses 2 rows",
            "V7 failed: 1 file",
            "2 legacy rows hold",
            "V8 failed: 1 invariant",
            "V15 failed: the public API gives the rows of 1 column",
        ]
        .iter()
        .map(|group| {
            assert_eq!(
                all.matches(&format!("\n{group}")).count(),
                1,
                "{group} in {all}"
            );
            all.find(group).expect("found above")
        })
        .collect();
        assert!(places.is_sorted(), "{all}");
    }

    #[test]
    fn a_failed_run_records_its_error() {
        let failed = summary(Outcome::Failed {
            message: "V8 failed: duplicate live canteen dates".to_owned(),
        });
        let json: serde_json::Value = serde_json::from_str(&failed.to_json()).expect("JSON");
        assert_eq!(json["outcome"], "failed");
        assert_eq!(json["error"], "V8 failed: duplicate live canteen dates");
        let markdown = failed.to_markdown();
        assert!(markdown.contains("| Outcome | failed |"), "{markdown}");
        assert!(
            markdown
                .contains("\n## Error\n\n```text\nV8 failed: duplicate live canteen dates\n```\n"),
            "{markdown}"
        );
        assert!(
            !summary(Outcome::Completed)
                .to_markdown()
                .contains("## Error")
        );
    }

    /// Facts of a source whose first table has an `AUTO_INCREMENT` of 621
    /// and whose pivot tables report none.
    fn source_facts(latest: Option<SourceTimestamp>) -> SourceFacts {
        let auto_increments = SOURCE_TABLES
            .iter()
            .enumerate()
            .map(|(index, table)| AutoIncrement {
                table: *table,
                next_id: (!table.name().contains("pivot"))
                    .then(|| 621 + u64::try_from(index).expect("small")),
            })
            .collect();
        // The latest instant chrono has: no timestamp lies after it.
        SourceFacts::checked(auto_increments, latest, DateTime::<Utc>::MAX_UTC)
            .expect("snapshot_at after every timestamp")
    }

    #[test]
    fn the_source_part_shows_the_fingerprint_the_latest_timestamp_and_auto_increment() {
        let mut run = summary(Outcome::Completed);
        run.parts.source = Some(source_facts(Some(SourceTimestamp {
            table: "posts_data",
            column: "updated_at",
            at: instant("2026-10-23T17:00:59Z"),
        })));
        let json: serde_json::Value = serde_json::from_str(&run.to_json()).expect("JSON");
        assert_eq!(json["source"]["fingerprint"], "matched");
        assert_eq!(
            json["source"]["latest_timestamp"],
            serde_json::json!({
                "table": "posts_data",
                "column": "updated_at",
                "at": "2026-10-23T17:00:59Z",
            })
        );
        let auto_increment = json["source"]["auto_increment"]
            .as_object()
            .expect("an object");
        assert_eq!(auto_increment.len(), SOURCE_TABLES.len());
        assert_eq!(auto_increment["posts_data"], 621);
        assert_eq!(
            auto_increment["posts_pivot_labels_data"],
            serde_json::Value::Null
        );
        assert!(!auto_increment.contains_key("newsletter"));

        let markdown = run.to_markdown();
        assert!(
            markdown.contains(
                "\n## Source\n\nThe schema fingerprint of the 17 legacy tables that the import \
                 reads matched the expected legacy DDL, and they were read under one LOCK TABLES \
                 ... READ (data-migration.md §3.3).\n\nThe latest timestamp in the source is \
                 `posts_data`.`updated_at` at 2026-10-23T17:00:59Z, which snapshot\\_at does not \
                 precede.\n\n| Legacy table | AUTO\\_INCREMENT |\n|---|---|\n| posts\\_data | \
                 621 |\n"
            ),
            "{markdown}"
        );
        assert!(
            markdown.contains("| posts\\_pivot\\_labels\\_data | none |\n"),
            "{markdown}"
        );
        // The source part lists only the tables the import reads; the
        // newsletter appears only in the not-migrated table at the end.
        let source_part = markdown
            .split_once("\n## Source\n")
            .and_then(|(_, rest)| rest.split_once("\n## Defects\n"))
            .expect("a Source section before Defects")
            .0;
        assert!(!source_part.contains("newsletter"), "{source_part}");
        assert_eq!(
            source_part.matches("\n| ").count(),
            1 + SOURCE_TABLES.len(),
            "{source_part}"
        );

        // A source without a timestamp, and a run that stopped before the
        // session ended.
        run.parts.source = Some(source_facts(None));
        let json: serde_json::Value = serde_json::from_str(&run.to_json()).expect("JSON");
        assert_eq!(json["source"]["latest_timestamp"], serde_json::Value::Null);
        assert!(
            run.to_markdown()
                .contains("No timestamp column of the source holds a value.\n"),
        );
        let stopped = summary(Outcome::Failed {
            message: "refusing to import: the target table `users` already holds a row".to_owned(),
        });
        let json: serde_json::Value = serde_json::from_str(&stopped.to_json()).expect("JSON");
        assert_eq!(json["source"], serde_json::Value::Null);
        assert!(stopped.to_markdown().contains(
            "\n## Source\n\nThe run stopped before the source session ended, so nothing was \
                 read from the source; the error above says why.\n"
        ));
    }

    #[test]
    fn the_markdown_report_has_every_part_of_section_11_3() {
        let markdown = summary(Outcome::Completed).to_markdown();
        assert!(
            markdown.starts_with("# import_mysql run report\n\n"),
            "{markdown}"
        );
        assert!(
            markdown.contains("never attach it to an issue"),
            "{markdown}"
        );
        for row in [
            "| Outcome | completed |",
            "| Started | 2026-10-31T18:00:00Z |",
            "| Finished | 2026-10-31T18:00:04.250Z |",
            "| Duration | 4.250 s |",
            "| mode | dry-run |",
            "| snapshot\\_at | 2026-10-23T17:01:02Z |",
            "| canteen\\_audit\\_local\\_before | 2022-01-21T00:00:00Z |",
            "| storage\\_root | /storage |",
            &format!("| SHA-256 of the resolution file | {LIST} |"),
        ] {
            assert!(markdown.contains(row), "{row} in {markdown}");
        }
        let mut last = 0;
        for title in [
            "Summary",
            "Source",
            "Defects",
            "Tables",
            "Rule hits",
            "Diffs",
            "Files",
            "Accounts",
            "Menu",
            "Shapes",
            "Not migrated",
        ] {
            let at = markdown
                .find(&format!("\n## {title}\n"))
                .unwrap_or_else(|| panic!("section {title} in {markdown}"));
            assert!(at > last, "{title} out of order");
            last = at;
        }
        // The Diffs, Files, Accounts, Menu and Shapes sections say themselves
        // that the run did not reach them.
        assert_eq!(
            markdown.matches(NO_STEP_YET).count(),
            STEP_SECTIONS.len() - 5
        );
        for table in ["posts", "pages"] {
            assert!(
                markdown.contains(&format!(
                    "\nThe run stopped before it had normalised the bodies of {table}, so their \
                     diffs are missing or not whole.\n"
                )),
                "{markdown}"
            );
        }
        assert!(
            markdown.contains("\nThe run stopped before it had decoded the legacy rows;"),
            "{markdown}"
        );
        assert!(
            markdown.contains(
                "\nThe run stopped before it had taken the inline images out of the bodies.\n"
            ),
            "{markdown}"
        );
        for row in NOT_MIGRATED_TABLES {
            let line = format!(
                "| {} | {} |",
                escape_cell(row.table),
                escape_cell(row.reason)
            );
            assert!(markdown.contains(&line), "{line} in {markdown}");
        }
    }

    /// The report of `labels`: two rows refused, one over the length limit,
    /// one merged into another and therefore dropped.
    fn labels_report() -> TableReport {
        let source = SourceTable::from_name("posts_labels").expect("allow-listed");
        let mut report = TableReport::new("labels", source, 93);
        report.rows = 90;
        report.dropped.insert(8);
        report.merged.insert(8, 4);
        report.refused = [5, 7]
            .map(|id| RowRefusal {
                table: "labels",
                key: RowKey::id(id),
                rule: TargetRule::Check {
                    constraint: "labels_color_format".to_owned(),
                },
            })
            .to_vec();
        report.exempted = vec![ExemptedRow {
            key: RowKey::id(9),
            field: "name",
            exemption: Exemption::LengthLimit { chars: 65, max: 64 },
        }];
        report.next_id = Some(101);
        report.checks.v1 = CheckOutcome::Passed;
        report.checks.v2 = CheckOutcome::Failed;
        report
    }

    #[test]
    fn the_tables_part_shows_counts_refusals_exemptions_and_checks() {
        let mut run = summary(Outcome::Completed);
        let json: serde_json::Value = serde_json::from_str(&run.to_json()).expect("JSON");
        assert_eq!(json["tables"], serde_json::json!([]));
        assert!(
            run.to_markdown()
                .contains("\nThe run stopped before it wrote a table; the error above says why.\n")
        );

        run.parts.tables = vec![labels_report()];
        let json: serde_json::Value = serde_json::from_str(&run.to_json()).expect("JSON");
        assert_eq!(
            json["tables"],
            serde_json::json!([{
                "table": "labels",
                "source_table": "posts_labels",
                "source_rows": 93,
                "rows": 90,
                "dropped": [8],
                "dropped_rows": 1,
                "merged": [{ "id": 8, "into": 4 }],
                "refused": [
                    { "row": "id 5", "rule": "CHECK labels_color_format" },
                    { "row": "id 7", "rule": "CHECK labels_color_format" },
                ],
                "exempted": [{
                    "row": "id 9",
                    "field": "name",
                    "exemption": "length_limit",
                    "detail": "65 characters, over the limit of 64",
                }],
                "next_id": 101,
                "checks": {
                    "V1": "passed", "V2": "failed", "V3": "not_run", "V4": "not_run",
                },
                "files": null,
                "sealed": null,
                "key": [],
                "digests": [],
                "row_digests": null,
            }])
        );
        let markdown = run.to_markdown();
        for part in [
            "| labels | posts\\_labels | 93 | 90 | 1 | 2 | 101 | passed | failed | not\\_run | not\\_run | - | - |\n",
            "\n\n| Table | Merged row | Kept row |\n|---|---|---|\n| labels | id 8 | id 4 |\n\
             \n| Table | Row | Refused by |\n|---|---|---|\n\
             | labels | id 5 | CHECK labels\\_color\\_format |\n",
            "\nRows exempted from a save-time rule: 1.\n",
            "| labels | id 9 | name | 65 characters, over the limit of 64 |\n",
        ] {
            assert!(markdown.contains(part), "{part} in {markdown}");
        }
        assert_eq!(markdown.matches(NO_STEP_YET).count(), 0, "{markdown}");
    }

    #[test]
    fn a_created_row_is_listed_with_its_defect_and_only_where_there_is_one() {
        let mut run = summary(Outcome::Completed);
        run.parts.tables = vec![authors_report(&[]), labels_report()];
        run.parts.tables[0].created.insert(58, DefectId::D2);
        let json = parsed(&run);
        assert_eq!(
            json["tables"][0]["created"],
            serde_json::json!([{ "id": 58, "by": "D2" }])
        );
        assert_eq!(json["tables"][1].get("created"), None);
        let list =
            "\n\n| Table | Created row | Created by |\n|---|---|---|\n| authors | id 58 | D2 |\n";
        let markdown = run.to_markdown();
        assert!(markdown.contains(list), "{markdown}");
        run.parts.tables.remove(0);
        assert!(!run.to_markdown().contains("| Created row |"));
    }

    /// The Menu part of a run over items 50 and 42 without a position, the
    /// first on the top level and the second under 41, and two that lose a
    /// `page_id`.
    fn menu_part(v9: CheckOutcome) -> MenuPart {
        let id = |number: u32| NonZeroU32::new(number).expect("a row id");
        MenuPart {
            unpositioned: vec![
                PlacedItem {
                    id: id(50),
                    parent: None,
                    position: 0,
                },
                PlacedItem {
                    id: id(42),
                    parent: Some(id(41)),
                    position: 0,
                },
            ],
            cleared_page_ids: vec![id(43), id(44)],
            null_instants: 3,
            v9,
        }
    }

    #[test]
    fn the_menu_part_shows_ids_and_positions_and_v9() {
        let mut run = summary(Outcome::Completed);
        assert_eq!(parsed(&run)["menu"], serde_json::Value::Null);
        assert!(run.to_markdown().contains(
            "\nThe run stopped before it had imported the menu; the error above says why.\n"
        ));

        run.parts.menu = Some(menu_part(CheckOutcome::Passed));
        assert_eq!(
            parsed(&run)["menu"],
            serde_json::json!({
                "unpositioned": [
                    { "id": 50, "parent_id": null, "position": 0 },
                    { "id": 42, "parent_id": 41, "position": 0 },
                ],
                "cleared_page_ids": [43, 44],
                "null_timestamps": 3,
                "v9": "passed",
            })
        );
        let markdown = run.to_markdown();
        assert!(
            markdown.contains(
                "\nItems without a legacy position, less the refused ones: 2. Items whose page\\_id \
                 became NULL: 43, 44. NULL timestamps that became snapshot\\_at: 3. V9, the stored \
                 menu is in the served order: passed.\n\n| Item | Parent | Position \
                 |\n|---|---|---|\n| 50 | top level | 0 |\n| 42 | 41 | 0 |\n"
            ),
            "{markdown}"
        );

        // A menu that has none of them says so, and shows no empty table.
        run.parts.menu = Some(MenuPart {
            unpositioned: Vec::new(),
            cleared_page_ids: Vec::new(),
            null_instants: 0,
            v9: CheckOutcome::NotRun,
        });
        let markdown = run.to_markdown();
        assert!(
            markdown.contains(
                "\nItems without a legacy position, less the refused ones: 0. Items whose page\\_id \
                 became NULL: none. NULL timestamps that became snapshot\\_at: 0. V9, the stored \
                 menu is in the served order: not\\_run.\n\n## Shapes\n"
            ),
            "{markdown}"
        );
    }

    /// Two files of post 91, read back by V7.
    fn inline_images_part() -> InlineImagesPart {
        let file = |number: u32, bytes: &[u8]| ExtractedImage {
            path: format!("uploads/posts/91/inline-{number}.png"),
            bytes: bytes.len(),
            sha256: FileDigest::of(bytes),
            dimensions: Dimensions::new(300, number).expect("a size"),
        };
        InlineImagesPart {
            table: ContentEntity::Posts,
            files: vec![file(1, b""), file(2, b"abc")],
            v7: CheckOutcome::Passed,
        }
    }

    /// The pages' part of a run that has written and checked their files.
    fn page_images_part(images: &[InlineImage]) -> InlineImagesPart {
        InlineImagesPart {
            v7: CheckOutcome::Passed,
            ..InlineImagesPart::new(ContentEntity::Pages, images)
        }
    }

    #[test]
    fn the_files_part_lists_every_extracted_image() {
        let mut run = summary(Outcome::Completed);
        assert_eq!(parsed(&run)["inline_images"], serde_json::Value::Null);
        run.parts.inline_images = vec![inline_images_part(), page_images_part(&[])];
        assert_eq!(
            parsed(&run)["inline_images"],
            serde_json::json!({
                "v7": "passed",
                "files": [
                    {
                        "path": "uploads/posts/91/inline-1.png",
                        "bytes": 0,
                        "sha256": "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
                        "width": 300,
                        "height": 1,
                    },
                    {
                        "path": "uploads/posts/91/inline-2.png",
                        "bytes": 3,
                        "sha256": "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
                        "width": 300,
                        "height": 2,
                    },
                ],
            })
        );
        let markdown = run.to_markdown();
        for part in [
            "\nInline images of the bodies that became files: 2. V7, each file is there with the \
             bytes of its data: address: passed. ",
            "\n\n| File below storage_root | Bytes | SHA-256 | Pixels |\n|---|---|---|---|\n\
             | uploads/posts/91/inline-1.png | 0 | \
             e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855 | 300x1 |\n",
        ] {
            assert!(markdown.contains(part), "{part} in {markdown}");
        }
        assert!(!markdown.contains("The run stopped before it had taken"));
        // Bodies without an inline image have an empty part, not a missing
        // one.
        run.parts.inline_images = vec![
            InlineImagesPart::new(ContentEntity::Posts, &[]),
            InlineImagesPart::new(ContentEntity::Pages, &[]),
        ];
        let markdown = run.to_markdown();
        assert!(
            markdown.contains("\nInline images of the bodies that became files: 0. V7,"),
            "{markdown}"
        );
        assert!(!markdown.contains("| File below storage_root |"));
        assert!(!markdown.contains("The run stopped before it had taken"));
    }

    #[test]
    fn the_files_part_is_one_for_the_posts_and_the_pages() {
        // The posts' files come first, then the pages', under one V7.
        let page_image = InlineImage {
            path: "uploads/pages/7/inline-1.png".to_owned(),
            bytes: b"abc".to_vec(),
            sha256: FileDigest::of(b"abc").0,
            dimensions: Dimensions::new(4, 3).expect("a size"),
        };
        let mut run = summary(Outcome::Completed);
        run.parts.inline_images = vec![inline_images_part(), page_images_part(&[page_image])];
        let json = parsed(&run);
        assert_eq!(json["inline_images"]["v7"], "passed");
        let paths: Vec<&str> = json["inline_images"]["files"]
            .as_array()
            .expect("a list")
            .iter()
            .filter_map(|file| file["path"].as_str())
            .collect();
        assert_eq!(
            paths,
            [
                "uploads/posts/91/inline-1.png",
                "uploads/posts/91/inline-2.png",
                "uploads/pages/7/inline-1.png",
            ]
        );
        let markdown = run.to_markdown();
        assert!(
            markdown.contains("\nInline images of the bodies that became files: 3. V7,"),
            "{markdown}"
        );
        assert!(
            markdown.contains("| uploads/pages/7/inline-1.png | 3 | "),
            "{markdown}"
        );
    }

    #[test]
    fn a_run_that_stops_between_the_posts_and_the_pages_says_so() {
        // The posts' files are written and checked, the pages' bodies were
        // never read by the normaliser: V7 has not run for the whole part.
        let mut run = summary(Outcome::Failed {
            message: "stopped".to_owned(),
        });
        run.parts.inline_images = vec![inline_images_part()];
        run.parts.bodies = vec![bodies_part()];
        let json = parsed(&run);
        assert_eq!(json["inline_images"]["v7"], "not_run");
        assert_eq!(
            json["inline_images"]["files"].as_array().map(Vec::len),
            Some(2)
        );
        let markdown = run.to_markdown();
        for part in [
            "files: 2. V7, each file is there with the bytes of its data: address: not_run. ",
            "\nThe run stopped before it had taken the inline images out of the bodies of pages, \
             so V7 has not run over them.\n\n| File below storage_root |",
            "\nThe run stopped before it had normalised the bodies of pages.\n",
        ] {
            assert!(markdown.contains(part), "{part} in {markdown}");
        }
        assert!(!markdown.contains("the bodies of posts."), "{markdown}");

        // The pages' files are planned, but a rule stopped the run before
        // they were written.
        run.parts.inline_images.push(InlineImagesPart {
            v7: CheckOutcome::NotRun,
            ..page_images_part(&[])
        });
        assert_eq!(parsed(&run)["inline_images"]["v7"], "not_run");
        let markdown = run.to_markdown();
        assert!(
            markdown.contains(
                "\nThe run stopped before it had written the files of the bodies of pages, so V7 \
                 has not run over them.\n\n| File below storage_root |"
            ),
            "{markdown}"
        );
        assert!(!markdown.contains("out of the bodies of"), "{markdown}");
        assert!(
            !markdown.contains("files of the bodies of posts"),
            "{markdown}"
        );
    }

    /// The body of the published post `id`.
    fn legacy_body(id: u32, source: Option<&str>, outcome: BodyOutcome) -> LegacyBody<'_> {
        let id = NonZeroU32::new(id).expect("a row id");
        LegacyBody {
            row: BodyRow::Post(id),
            path: Some(PublicPath::Post(id)),
            source,
            outcome,
        }
    }

    /// The posts' bodies: 11 with N7's unplanned removal of a `div` and an
    /// image without alt whose `src` holds a pipe, 12 with the dead host and
    /// an image whose width over 2000 px N7 drops, unplanned too, 13 refused,
    /// 14 clean and 15 without a body.
    fn bodies_part() -> BodiesPart {
        let sanitizer = Sanitizer::new(SanitizePolicy::content_v1()).expect("a valid policy");
        let normalised = |source: &'static str| {
            let settled = renormalise(source, &sanitizer).expect("a small body settles");
            (
                Some(source),
                BodyOutcome::Normalised {
                    changed: settled.html.as_str() != source,
                    report: settled.report,
                },
            )
        };
        let refused = (
            Some("<p>mély</p>"),
            BodyOutcome::Refused(Refusal {
                reason: ReadRefusal::ContentTooDeep,
                detail: "nested 301 deep".to_owned(),
            }),
        );
        let rows = [
            normalised(r#"<p><img src="/storage/uploads/a|b.jpg"></p><div><p>Szöveg</p></div>"#),
            normalised(
                r#"<p><a href="https://backend.verseghy-gimnazium.net/admin">belépés</a></p><p><img src="/storage/uploads/c.jpg" alt="Kép" width="2400"></p>"#,
            ),
            refused,
            normalised("<p>Szöveg</p>"),
            (None, BodyOutcome::NoBody),
        ];
        let bodies: Vec<LegacyBody<'_>> = (11..)
            .zip(rows)
            .map(|(id, (source, outcome))| legacy_body(id, source, outcome))
            .collect();
        let mut part = BodiesPart::new(
            ContentEntity::Posts,
            &bodies,
            no_diffs(ContentEntity::Posts),
        );
        part.n7 = review(
            &DefectDetector::new(Mode::DryRun, &ResolutionFile::default()),
            ContentEntity::Posts,
            &bodies,
            &mut DefectsPart::default(),
        )
        .ok();
        part
    }

    /// [`bodies_part`] as the pages' part, each page at its own address.
    fn pages_part() -> BodiesPart {
        let mut part = bodies_part();
        part.table = ContentEntity::Pages;
        for body in &mut part.findings {
            body.path = PageSlug::new(&format!("oldal-{}", body.id)).map(PublicPath::Page);
        }
        part
    }

    #[test]
    fn a_control_character_of_a_body_never_reaches_the_markdown_report() {
        // An operator reads the report in a terminal, and the text around a
        // dead host, a wide image's `src` and an attribute's name are the
        // legacy body's own. (The `src` of an image without alt comes from
        // the sanitised body, where it is percent-encoded.)
        let sanitizer = Sanitizer::new(SanitizePolicy::content_v1()).expect("a valid policy");
        let source = "<p \u{1b}c=\"\">\u{1b}[2J\u{9b}31m backend.verseghy-gimnazium.net</p>\
                      <p><img src=\"/storage/uploads/a\u{9b}\u{7f}.jpg\" width=\"2400\"></p>";
        let settled = renormalise(source, &sanitizer).expect("a small body settles");
        let outcome = BodyOutcome::Normalised {
            changed: settled.html.as_str() != source,
            report: settled.report,
        };
        let bodies = [legacy_body(5, Some(source), outcome)];
        let mut run = summary(Outcome::Completed);
        let mut part = BodiesPart::new(
            ContentEntity::Posts,
            &bodies,
            no_diffs(ContentEntity::Posts),
        );
        part.n7 = review(
            &DefectDetector::new(Mode::DryRun, &ResolutionFile::default()),
            ContentEntity::Posts,
            &bodies,
            &mut run.parts.defects,
        )
        .ok();
        run.parts.bodies = vec![part];
        // The refusal of N7 is also the text of the error that stops
        // `apply`, which the report quotes verbatim and the log shows.
        let refusal = run.parts.bodies[0]
            .n7
            .as_ref()
            .and_then(|n7| n7.refusals.first())
            .expect("the attribute is an unplanned removal")
            .to_string();
        assert!(
            refusal.contains(r"attribute_not_allowed p[\u{1b}c]"),
            "{refusal}"
        );
        run.outcome = Outcome::Failed { message: refusal };
        let markdown = run.to_markdown();
        for shown in [
            "| posts | id 5 | dead host | text in p ×1: \\\\u{1b}\\[2J\\\\u{9b}31m \
             backend.verseghy-gimnazium.net |\n",
            "| posts | id 5 | image without alt | image 1, alt missing: \
             /storage/uploads/a%C2%9B%7F.jpg |\n",
            "| posts | id 5 | wide image | image 1, 2400 px: \
             /storage/uploads/a\\\\u{9b}\\\\u{7f}.jpg |\n",
            "| posts | id 5 | unplanned removals | attribute\\_not\\_allowed \
             p\\[\\\\u{1b}c\\] ×1, ",
        ] {
            assert!(markdown.contains(shown), "{shown} in {markdown}");
        }
        assert!(
            !markdown.contains(|character: char| character.is_control() && character != '\n'),
            "{markdown:?}"
        );
    }

    #[test]
    fn an_n7_record_without_a_resolution_does_not_say_that_the_source_is_kept() {
        // The body of an uncovered instance is written normalised and
        // rolled back, or not at all; an entry that is no longer needed
        // leaves its body to the normaliser too.
        let list = parse(&format!(
            "version = 1\n[[N7-accept]]\npost_id = 8\nexpect_content_sha256 = \"{}\"\n",
            FileDigest::of(b"<p>x</p>")
        ))
        .expect("a valid file");
        let mut run = summary(Outcome::Completed);
        DefectDetector::new(Mode::DryRun, &list)
            .run(
                &UnplannedRemovals,
                &[
                    N7Body {
                        row: BodyRow::Post(NonZeroU32::new(7).expect("a row id")),
                        source: "<div>x</div>",
                        unplanned: true,
                    },
                    N7Body {
                        row: BodyRow::Post(NonZeroU32::new(8).expect("a row id")),
                        source: "<p>x</p>",
                        unplanned: false,
                    },
                ],
                &mut run.parts.defects,
            )
            .expect("a dry run goes on");
        let markdown = run.to_markdown();
        for start in [
            "| N7 | post 7 | uncovered | 7 | - | - | ",
            "| N7 | post 8 | entry\\_unused | 8 | N7-accept\\[1\\] | ",
        ] {
            let row = markdown
                .lines()
                .find(|line| line.starts_with(start))
                .unwrap_or_else(|| panic!("{start} in {markdown}"));
            assert!(
                row.ends_with(" | none; a body is only ever stored normalised |"),
                "{row}"
            );
        }
        assert!(!markdown.contains("source value kept"), "{markdown}");
    }

    #[test]
    fn the_bodies_part_lists_each_body_s_rules_removals_images_and_refusal() {
        let mut run = summary(Outcome::Completed);
        run.parts.tables = vec![labels_report()];
        let json: serde_json::Value = serde_json::from_str(&run.to_json()).expect("JSON");
        assert_eq!(json["bodies"], serde_json::json!([]));
        assert!(
            run.to_markdown()
                .contains("\nThe run stopped before it had normalised the bodies.\n")
        );
        assert!(!run.to_signoff().contains(signoff::DEAD_HOST_HEADING));

        run.parts.bodies = vec![bodies_part()];
        let json: serde_json::Value = serde_json::from_str(&run.to_json()).expect("JSON");
        let part = &json["bodies"][0];
        assert_eq!(
            (
                &part["table"],
                &part["without_body"],
                &part["unchanged"],
                &part["changed"],
                &part["refused"]
            ),
            (
                &serde_json::json!("posts"),
                &serde_json::json!(1),
                &serde_json::json!(1),
                &serde_json::json!(2),
                &serde_json::json!(1)
            )
        );
        assert_eq!(part["n7"]["accepted"], serde_json::json!([]));
        assert_eq!(part["n7"]["unused_entries"], serde_json::json!([]));
        let refusals = part["n7"]["refusals"].as_array().expect("a list");
        assert_eq!(refusals.len(), 2);
        for (refusal, start) in refusals.iter().zip(["N7, post 11: ", "N7, post 12: "]) {
            assert!(
                refusal.as_str().is_some_and(|text| text.starts_with(start)),
                "{refusals:?}"
            );
        }
        let rows = part["rows"].as_array().expect("a list");
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0]["id"], 11);
        assert_eq!(
            rows[0]["unplanned"],
            serde_json::json!({ "element_unwrapped div": 1 })
        );
        assert_eq!(
            rows[0]["images_without_alt"],
            serde_json::json!([{ "position": 1, "src": "/storage/uploads/a|b.jpg", "alt": "missing" }])
        );
        assert_eq!(rows[0]["refusal"], serde_json::Value::Null);
        assert_eq!(
            rows[1]["wide_images"],
            serde_json::json!([{ "position": 1, "src": "/storage/uploads/c.jpg", "width_px": 2400 }])
        );
        assert_eq!(rows[1]["dead_host"][0]["place"], "a[href]");
        assert_eq!(rows[1]["dead_host"][0]["count"], 1);
        assert_eq!(
            rows[2],
            serde_json::json!({
                "id": 13,
                "rules": {},
                "unplanned": {},
                "dead_host": [],
                "images_without_alt": [],
                "wide_images": [],
                "refusal": { "reason": "content_too_deep", "detail": "nested 301 deep" },
            })
        );

        let markdown = run.to_markdown();
        for part in [
            "\nBodies of posts: 1 unchanged, 2 changed, 1 refused. Rows without a body: 1. ",
            "\n\n- N7, post 11: ",
            "\n| Table | Row | Finding | Details |\n|---|---|---|---|\n| posts | id 11 | ",
            "| posts | id 11 | unplanned removals | element\\_unwrapped div ×1 |\n",
            "| posts | id 11 | image without alt | image 1, alt missing: /storage/uploads/a\\|b.jpg |\n",
            "| posts | id 12 | wide image | image 1, 2400 px: /storage/uploads/c.jpg |\n",
            "| posts | id 13 | refused | content\\_too\\_deep: nested 301 deep |\n",
        ] {
            assert!(markdown.contains(part), "{part} in {markdown}");
        }
        // The sheet leaves staging: ids and numbers, no address and no text.
        let sheet = run.to_signoff();
        assert!(sheet.contains("| 12 | /posts/12 | 1 |\n"), "{sheet}");
        assert!(sheet.contains("| 11 | /posts/11 | 1 |\n"), "{sheet}");
        for private in ["uploads", "belépés", "Szöveg"] {
            assert!(!sheet.contains(private), "{private} in {sheet}");
        }

        // Stopped in N7's review: its counts are missing, the findings stay.
        run.parts.bodies[0].n7 = None;
        let json: serde_json::Value = serde_json::from_str(&run.to_json()).expect("JSON");
        assert_eq!(json["bodies"][0]["n7"], serde_json::Value::Null);
        let markdown = run.to_markdown();
        assert!(
            markdown.contains("The run stopped in N7's review; the error above names the body.\n"),
            "{markdown}"
        );
        assert!(markdown.contains("| posts | id 13 | refused | "));
    }

    #[test]
    fn the_sheet_has_the_pages_tables_once_their_bodies_are_read() {
        // The run stopped before the pages' bodies: no table of the pages
        // that would say there is none (ADR 0138).
        let mut run = summary(Outcome::Completed);
        run.parts.bodies = vec![bodies_part()];
        let sheet = run.to_signoff();
        assert_eq!(sheet.matches("\n### Bejegyzések\n").count(), 2, "{sheet}");
        assert!(!sheet.contains("### Oldalak"), "{sheet}");

        run.parts.bodies.push(pages_part());
        let sheet = run.to_signoff();
        assert_eq!(sheet.matches("\n### Oldalak\n").count(), 2, "{sheet}");
        for row in [
            "| 12 | /posts/12 | 1 |",
            "| 12 | /information/oldal-12 | 1 |",
            "| 11 | /posts/11 | 1 |",
            "| 11 | /information/oldal-11 | 1 |",
        ] {
            let found = sheet.lines().filter(|line| *line == row).count();
            assert_eq!(found, 1, "{row} in {sheet}");
        }
    }

    /// The report of `user_roles`, a join table: one row refused, 2 dropped.
    fn user_roles_report() -> TableReport {
        let source = SourceTable::from_name("model_has_roles").expect("allow-listed");
        let dropped = JoinDrops {
            left_out: 2,
            ..JoinDrops::default()
        };
        let mut report = TableReport::join("user_roles", source, 44, dropped);
        report.rows = 41;
        report.refused = vec![RowRefusal {
            table: "user_roles",
            key: RowKey::new(vec![("role_id", 1), ("model_id", 5)]),
            rule: TargetRule::ForeignKey {
                constraint: "user_roles_user_id_fkey".to_owned(),
            },
        }];
        report.checks.v1 = CheckOutcome::Passed;
        report
    }

    #[test]
    fn a_join_table_has_no_ids_and_counts_its_dropped_rows() {
        let mut run = summary(Outcome::Completed);
        run.parts.tables = vec![user_roles_report()];
        let json: serde_json::Value = serde_json::from_str(&run.to_json()).expect("JSON");
        assert_eq!(
            json["tables"],
            serde_json::json!([{
                "table": "user_roles",
                "source_table": "model_has_roles",
                "source_rows": 44,
                "rows": 41,
                "dropped": [],
                "dropped_rows": 2,
                "merged": [],
                "refused": [{
                    "row": "role_id 1, model_id 5",
                    "rule": "FOREIGN KEY user_roles_user_id_fkey",
                }],
                "exempted": [],
                "next_id": null,
                "checks": { "V1": "passed", "V4": "not_run" },
                "files": null,
                "sealed": null,
                "key": [],
                "digests": [],
                "row_digests": null,
            }])
        );
        let markdown = run.to_markdown();
        for part in [
            "| user\\_roles | model\\_has\\_roles | 44 | 41 | 2 | 1 | - | passed | - | - | not\\_run | - | - |\n",
            "| user\\_roles | role\\_id 1, model\\_id 5 | FOREIGN KEY user\\_roles\\_user\\_id\\_fkey |\n",
        ] {
            assert!(markdown.contains(part), "{part} in {markdown}");
        }
    }

    /// The Accounts part of a dry run over three accounts: 5 is a writer and
    /// a supervisor with a direct grant, 6 has no role and is refused, 7 is a
    /// writer whose direct grant is refused, and the writer assignment of the
    /// deleted account 9 is left. The counts differ wherever the report puts
    /// two side by side (the writer's 3 in the source, 1 dropped and 2
    /// imported; 3 accounts and 2 imported; 2 grants and 1 imported), so a
    /// column or a number in the wrong place shows.
    fn accounts_part() -> AccountsPart {
        let mut source = LegacyAccounts {
            users: vec![
                testing::user(5, "egy@example.test"),
                testing::user(6, "ketto@example.test"),
                testing::user(7, "harom@example.test"),
            ],
            user_roles: vec![
                testing::given(1, 5),
                testing::given(1, 7),
                testing::given(1, 9),
                testing::given(3, 5),
            ],
            user_permissions: vec![testing::given(2, 5), testing::given(3, 7)],
            ..testing::no_accounts()
        };
        source.users[0].created_at = Some(instant("2021-07-01T10:00:00Z"));
        let checked = source.check().expect("no rule is broken");
        let rule = TargetRule::Check {
            constraint: "a rule".to_owned(),
        };
        let refused = [
            RowRefusal {
                table: USERS,
                key: RowKey::id(6),
                rule: rule.clone(),
            },
            RowRefusal {
                table: USER_PERMISSIONS,
                key: checked.permissions[1].key.clone(),
                rule,
            },
        ];
        let target = AccountCounts {
            users: 2,
            other_hashes: 0,
            roles: per_role([Role::Writer, Role::Writer, Role::Supervisor]),
            grants: 1,
        };
        let refused: Vec<&RowRefusal> = refused.iter().collect();
        let (part, verified) = verify_accounts(&source, &checked, &refused, target);
        verified.expect("V10");
        part
    }

    #[test]
    fn the_accounts_part_shows_counts_only() {
        let mut run = summary(Outcome::Completed);
        let json: serde_json::Value = serde_json::from_str(&run.to_json()).expect("JSON");
        assert_eq!(json["accounts"], serde_json::Value::Null);
        assert!(run.to_markdown().contains(
            "\nThe run stopped before it had imported the accounts; the error above says why.\n"
        ));

        run.parts.accounts = Some(accounts_part());
        let json: serde_json::Value = serde_json::from_str(&run.to_json()).expect("JSON");
        let role = |role: &str, source: usize, dropped: usize, imported: usize| {
            serde_json::json!({
                "role": role, "source": source, "dropped_orphans": dropped, "imported": imported,
            })
        };
        assert_eq!(
            json["accounts"],
            serde_json::json!({
                "source_users": 3,
                "users": 2,
                "users_without_role": 1,
                "null_timestamps": 5,
                "roles": [
                    role("writer", 3, 1, 2),
                    role("secretary", 0, 0, 0),
                    role("supervisor", 1, 0, 1),
                    role("admin", 0, 0, 0),
                ],
                "source_grants": 2,
                "grants": 1,
                "skipped_role_permissions": [
                    { "role": "secretary", "permission": "edit newsletter" },
                    { "role": "admin", "permission": "edit newsletter" },
                ],
                "v10": "passed",
                "roles_sequence": { "next_id": null, "v3": "not_run" },
                "digest": null,
            })
        );
        let markdown = run.to_markdown();
        assert!(
            markdown.contains(
                "\n\nUsers: 3 in the source, 2 imported, 1 without a role. NULL timestamps that \
                 became snapshot\\_at: 5. Direct grants: 2 in the source, 1 imported. Role \
                 permissions skipped because backend3 does not have them: `edit newsletter` of \
                 secretary, `edit newsletter` of admin. V10: passed. The id that the sequence of \
                 roles gives next: not read (V3: not_run). Digest of all accounts: none, because \
                 V4 did not pass for every account table.\n\n\
                 | Role | Source | Dropped orphans | Imported |\n|---|---|---|---|\n\
                 | writer | 3 | 1 | 2 |\n| secretary | 0 | 0 | 0 |\n| supervisor | 1 | 0 | 1 \
                 |\n| admin | 0 | 0 | 0 |\n"
            ),
            "{markdown}"
        );
        for text in [run.to_json(), markdown] {
            for value in ["example.test", "Elek", "$2y$10"] {
                assert!(!text.contains(value), "{value} in {text}");
            }
        }
    }

    #[test]
    fn the_accounts_part_shows_the_roles_sequence_and_one_digest() {
        let mut run = summary(Outcome::Completed);
        let mut part = accounts_part();
        part.roles_sequence = RolesSequence {
            next_id: Some(5),
            v3: CheckOutcome::Passed,
        };
        part.digest = Some(FileDigest([7; 32]));
        run.parts.accounts = Some(part);
        let json: serde_json::Value = serde_json::from_str(&run.to_json()).expect("JSON");
        assert_eq!(
            json["accounts"]["roles_sequence"],
            serde_json::json!({ "next_id": 5, "v3": "passed" })
        );
        let digest = "07".repeat(32);
        assert_eq!(json["accounts"]["digest"], digest);
        let markdown = run.to_markdown();
        assert!(
            markdown.contains(&format!(
                " V10: passed. The id that the sequence of roles gives next: 5 (V3: passed). \
                 Digest of all accounts: {digest}.\n"
            )),
            "{markdown}"
        );
    }

    /// The photo of author `id`, which is not there.
    fn missing_photo(id: i64) -> MissingFile {
        MissingFile {
            key: RowKey::id(id),
            owner: *FILE_OWNERS
                .iter()
                .find(|owner| owner.entity == "authors")
                .expect("the author's image"),
            problem: FileProblem::Missing,
        }
    }

    /// The report of `authors`: the photos of `missing` are not there.
    fn authors_report(missing: &[i64]) -> TableReport {
        let source = SourceTable::from_name("posts_authors").expect("allow-listed");
        let mut report = TableReport::new("authors", source, 49);
        let missing = missing.iter().copied().map(missing_photo).collect();
        report.files = Some(TableFiles::new(40, missing));
        report
    }

    #[test]
    fn the_tables_part_shows_v7_and_every_missing_file() {
        let mut run = summary(Outcome::Completed);
        run.parts.tables = vec![authors_report(&[5, 12]), labels_report()];
        let json: serde_json::Value = serde_json::from_str(&run.to_json()).expect("JSON");
        let problem = "names a file that is not in authors_images/";
        assert_eq!(json["tables"][0]["checks"]["V7"], "failed");
        assert_eq!(
            json["tables"][0]["files"],
            serde_json::json!({
                "checked": 40,
                "missing": [
                    { "row": "id 5", "field": "image", "problem": problem },
                    { "row": "id 12", "field": "image", "problem": problem },
                ],
            })
        );
        let markdown = run.to_markdown();
        for part in [
            "| authors | posts\\_authors | 49 | 0 | 0 | 0 | not set | not\\_run | not\\_run | \
             not\\_run | not\\_run | failed | - |\n",
            "\n| Table | Row | Field | Missing file |\n|---|---|---|---|\n\
             | authors | id 5 | image | names a file that is not in authors\\_images/ |\n\
             | authors | id 12 | image | names a file that is not in authors\\_images/ |\n",
        ] {
            assert!(markdown.contains(part), "{part} in {markdown}");
        }

        run.parts.tables = vec![authors_report(&[])];
        let json: serde_json::Value = serde_json::from_str(&run.to_json()).expect("JSON");
        assert_eq!(json["tables"][0]["checks"]["V7"], "passed");
        assert!(!run.to_markdown().contains("Missing file"));
        assert_eq!(run.parts.conclude(), Ok(()));
    }

    /// How V4 compares a table with two columns, one of which may hold a
    /// value of the run (data-migration.md §11.2).
    const TOKENS: DigestedTable = DigestedTable {
        table: "posts",
        key: &["id"],
        columns: &[
            DigestColumn::source("id"),
            DigestColumn::transform("preview_token"),
        ],
        detail: RowDetail::Listed,
    };

    /// [`TOKENS`], sealed.
    const SEALED: DigestedTable = DigestedTable {
        detail: RowDetail::Sealed,
        ..TOKENS
    };

    /// How V4 compares a join table.
    const LINKS: DigestedTable = DigestedTable {
        table: "post_labels",
        key: &["post_id", "label_id"],
        columns: &[
            DigestColumn::source("post_id"),
            DigestColumn::source("label_id"),
        ],
        detail: RowDetail::Listed,
    };

    /// V4 over the posts 9, 10 and 101 of `table`, the last with a new token,
    /// of which the rows `tampered` do not hold what was expected.
    fn token_digests(table: &'static DigestedTable, tampered: &[i64]) -> TableDigests {
        let mut expected = ExpectedRows::new(table);
        let mut found = FoundRows::new(table);
        for id in [9, 10, 101] {
            let token = DigestValue::text("a token");
            let cell = if id == 101 {
                ExpectedCell::Run(RunValue::NewPreviewToken, token.clone())
            } else {
                token.clone().into()
            };
            expected
                .insert(vec![DigestValue::Integer(id).into(), cell].into())
                .expect("a row");
            let stored = if tampered.contains(&id) {
                DigestValue::text("titok")
            } else {
                token
            };
            found
                .insert(&[DigestValue::Integer(id), stored])
                .expect("a row");
        }
        verify_digests(&expected, &found).unwrap_or_else(|failure| failure.digests)
    }

    /// V4 over the links of post 10 with label 4 and of post 9 with label 40.
    fn link_digests() -> TableDigests {
        let mut expected = ExpectedRows::new(&LINKS);
        let mut found = FoundRows::new(&LINKS);
        for ids in [[10, 4], [9, 40]] {
            let cells = ids.map(DigestValue::Integer);
            let row: Vec<ExpectedCell> = cells.iter().cloned().map(Into::into).collect();
            expected.insert(row.into()).expect("a link");
            found.insert(&cells).expect("a link");
        }
        verify_digests(&expected, &found).expect("equal")
    }

    #[test]
    fn the_tables_part_shows_v11_only_for_a_table_that_compares_its_times() {
        let mut run = summary(Outcome::Completed);
        let source = SourceTable::from_name("events_data").expect("allow-listed");
        let mut passed = TableReport::new("events", source, 293);
        passed.times = Some(CheckOutcome::Passed);
        let mut failed = TableReport::new("events", source, 293);
        failed.times = Some(CheckOutcome::Failed);
        let mut not_run = TableReport::new("events", source, 293);
        not_run.times = Some(CheckOutcome::NotRun);
        run.parts.tables = vec![passed, failed, not_run, labels_report()];
        let json: serde_json::Value = serde_json::from_str(&run.to_json()).expect("JSON");
        for (index, outcome) in ["passed", "failed", "not_run"].into_iter().enumerate() {
            assert_eq!(json["tables"][index]["checks"]["V11"], outcome);
        }
        assert_eq!(
            json["tables"][3]["checks"],
            serde_json::json!({
                "V1": "passed", "V2": "failed", "V3": "not_run", "V4": "not_run",
            })
        );
        let markdown = run.to_markdown();
        for outcome in ["passed", "failed", "not\\_run"] {
            let row = format!(
                "| events | events\\_data | 293 | 0 | 0 | 0 | not set | not\\_run | not\\_run \
                 | not\\_run | not\\_run | - | {outcome} |\n"
            );
            assert!(markdown.contains(&row), "{row} in {markdown}");
        }
        assert!(
            markdown.contains(
                "| labels | posts\\_labels | 93 | 90 | 1 | 2 | 101 | passed | failed | \
                 not\\_run | not\\_run | - | - |\n"
            ),
            "{markdown}"
        );
    }

    #[test]
    fn the_tables_part_shows_v4_and_every_differing_column() {
        let mut run = summary(Outcome::Completed);
        let source = SourceTable::from_name("posts_data").expect("allow-listed");
        let mut posts = TableReport::new("posts", source, 3);
        posts.digests = token_digests(&TOKENS, &[9, 101]);
        run.parts.tables = vec![posts];
        let json: serde_json::Value = serde_json::from_str(&run.to_json()).expect("JSON");
        let table = &json["tables"][0];
        assert_eq!(json["digest_format"], DIGEST_FORMAT);
        assert_eq!(table["checks"]["V4"], "failed");
        assert_eq!(
            (&table["sealed"], &table["key"]),
            (&serde_json::json!(false), &serde_json::json!(["id"]))
        );
        // A table that failed lists no row: its digests describe no import.
        assert_eq!(table["row_digests"], serde_json::Value::Null);
        let [id, token] = table["digests"].as_array().expect("a list").as_slice() else {
            panic!("two columns in {table}");
        };
        assert_eq!(id["expected"], id["found"]);
        assert_eq!(
            serde_json::json!({ "column": "id", "source": "source", "rows": 3, "generated": 0,
                "run_value": null, "expected": id["found"], "found": id["found"],
                "outcome": "passed", "differing": [], "differing_rows": 0 }),
            *id
        );
        assert_ne!(token["expected"], token["found"]);
        assert_eq!(
            serde_json::json!({ "column": "preview_token", "source": "transform", "rows": 2,
                "generated": 1, "run_value": "new_preview_token", "expected": token["expected"],
                "found": token["found"], "outcome": "failed", "differing": [9, 101],
                "differing_rows": 2 }),
            *token
        );
        let markdown = run.to_markdown();
        for part in [
            "| posts | posts\\_data | 3 | 0 | 0 | 0 | not set | not\\_run | not\\_run | not\\_run \
             | failed | - | - |\n",
            "\n| Table | Column | V4 differs in |\n|---|---|---|\n\
             | posts | preview\\_token | id 9; id 101 |\n",
        ] {
            assert!(markdown.contains(part), "{part} in {markdown}");
        }
        for text in [run.to_json(), markdown] {
            assert!(!text.contains("titok"), "{text}");
        }
    }

    #[test]
    fn the_tables_part_lists_the_digest_of_every_row_by_its_ids() {
        let mut run = summary(Outcome::Completed);
        let posts = SourceTable::from_name("posts_data").expect("allow-listed");
        let links = SourceTable::from_name("posts_pivot_labels_data").expect("allow-listed");
        let mut listed = TableReport::new("posts", posts, 3);
        listed.digests = token_digests(&TOKENS, &[]);
        let mut joined = TableReport::join("post_labels", links, 2, JoinDrops::default());
        joined.digests = link_digests();
        run.parts.tables = vec![listed, joined];
        let text = run.to_json();
        let json: serde_json::Value = serde_json::from_str(&text).expect("JSON");
        for (index, rows) in [&["9", "10", "101"][..], &["9,40", "10,4"]]
            .into_iter()
            .enumerate()
        {
            let table = &json["tables"][index];
            assert_eq!(table["checks"]["V4"], "passed");
            let digests = table["row_digests"].as_object().expect("the rows");
            assert_eq!(digests.len(), rows.len());
            // In the order of the ids, as numbers.
            let places: Vec<Option<usize>> = rows
                .iter()
                .map(|row| text.find(&format!("\n        \"{row}\": \"")))
                .collect();
            assert!(places.iter().all(Option::is_some), "{text}");
            assert!(places.is_sorted(), "{text}");
            for row in rows {
                let digest = digests[*row].as_str().expect("a digest");
                assert_eq!(digest.len(), 64, "{row}");
            }
        }
        assert!(!run.to_markdown().contains("V4 differs in"));
    }

    #[test]
    fn a_sealed_table_shows_its_outcome_and_no_digest() {
        let mut run = summary(Outcome::Completed);
        let source = SourceTable::from_name("posts_data").expect("allow-listed");
        let [passed, failed] = [&[][..], &[10]].map(|tampered| {
            let mut report = TableReport::new("posts", source, 3);
            report.digests = token_digests(&SEALED, tampered);
            report
        });
        let digests: Vec<String> = passed
            .digests
            .columns
            .iter()
            .chain(&failed.digests.columns)
            .flat_map(|column| [column.expected, column.found])
            .map(|digest| digest.to_string())
            .collect();
        run.parts.tables = vec![passed, failed];
        let text = run.to_json();
        let json: serde_json::Value = serde_json::from_str(&text).expect("JSON");
        for (index, outcome) in ["passed", "failed"].into_iter().enumerate() {
            let table = &json["tables"][index];
            assert_eq!(table["checks"]["V4"], outcome);
            assert_eq!(table["sealed"], true);
            assert_eq!(table["row_digests"], serde_json::Value::Null);
            for column in table["digests"].as_array().expect("a list") {
                assert_eq!(column["expected"], serde_json::Value::Null);
                assert_eq!(column["found"], serde_json::Value::Null);
            }
        }
        assert_eq!(
            json["tables"][1]["digests"][1]["differing"],
            serde_json::json!([10])
        );
        for text in [text, run.to_markdown()] {
            for digest in &digests {
                assert!(!text.contains(digest), "{digest} in {text}");
            }
        }
    }

    #[test]
    fn a_missing_file_fails_the_run_at_its_end() {
        // What an `apply` run can end with: nothing else was collected.
        let mut missing = ReportParts {
            tables: vec![authors_report(&[5])],
            ..ReportParts::default()
        };
        let alone = missing.conclude().expect_err("a missing file").to_string();
        assert_eq!(
            alone,
            "V7 failed: 1 file that the imported rows name is not under storage_root \
             (data-migration.md §10). Bring that copy of the uploads up to date with the source, \
             or the editors fix the row in the current admin before the final dump. The Tables \
             part of the report lists every one:\n\
             - `authors` id 5: `image` names a file that is not in authors_images/"
        );
        assert!(missing.defects.is_complete());

        // After the other problems of a dry run.
        let mut other = ReportParts {
            defects: dry_run_defects(),
            tables: vec![labels_report()],
            ..ReportParts::default()
        };
        let mut all = other.clone();
        all.tables.insert(0, authors_report(&[5]));
        let other = other.conclude().expect_err("defects, rows").to_string();
        let all = all.conclude().expect_err("all three kinds").to_string();
        assert_eq!(all, format!("{other}\n{alone}"));
    }

    #[test]
    fn a_run_concludes_with_its_defect_problems_and_its_refused_rows() {
        let mut clean = ReportParts::default();
        assert_eq!(clean.conclude(), Ok(()));
        assert!(clean.defects.is_complete());

        let mut refused = ReportParts {
            tables: vec![labels_report()],
            ..ReportParts::default()
        };
        let text = refused
            .conclude()
            .expect_err("two refused rows")
            .to_string();
        assert_eq!(
            text,
            "a rule of the target refuses 2 rows (data-migration.md §4.2, §11.1). An apply run \
             stops at the first; this dry run went on without them, and the Tables part of the \
             report lists every one:\n\
             - `labels` id 5 is refused by CHECK labels_color_format\n\
             - `labels` id 7 is refused by CHECK labels_color_format"
        );
        assert!(refused.defects.is_complete());

        // Both kinds: the defects as they are without refused rows, then the
        // rows.
        let mut both = ReportParts {
            defects: dry_run_defects(),
            tables: vec![labels_report()],
            ..ReportParts::default()
        };
        both.tables[0].refused.truncate(1);
        let defects = dry_run_defects()
            .conclude()
            .expect_err("defect problems")
            .to_string();
        let text = both.conclude().expect_err("both kinds").to_string();
        assert_eq!(
            text.strip_prefix(&defects),
            Some(
                "\na rule of the target refuses 1 row (data-migration.md §4.2, §11.1). An apply \
                 run stops at the first; this dry run went on without it, and the Tables part of \
                 the report lists every one:\n\
                 - `labels` id 5 is refused by CHECK labels_color_format"
            )
        );
    }

    /// D3 has no default, so a dry run leaves its post out: the Defects part
    /// has the problem, and the Tables part accounts for the row, which the
    /// error does not name a second time.
    #[test]
    fn a_row_that_an_open_defect_leaves_out_is_one_problem_and_not_two() {
        let post = PostNeeds {
            id: id(70),
            published: true,
            author: Value::Id(id(4)),
            index_image: Value::Null,
        };
        let mut defects = DefectsPart::default();
        DefectDetector::new(Mode::DryRun, &ResolutionFile::default())
            .run(&MissingIndexImages, &[post], &mut defects)
            .expect("a dry run goes on");
        let source = SourceTable::from_name("posts_data").expect("allow-listed");
        let mut posts = TableReport::new("posts", source, 1);
        posts.refused.push(RowRefusal {
            table: "posts",
            key: RowKey::id(70),
            rule: TargetRule::OpenDefect {
                defect: DefectId::D3,
                constraint: INDEX_IMAGE_CHECK,
            },
        });
        let mut parts = ReportParts {
            defects,
            tables: vec![posts],
            ..ReportParts::default()
        };
        let problems = parts.conclude().expect_err("an open defect");
        assert_eq!(problems.refused, Vec::new());
        let text = problems.to_string();
        assert_eq!(text.matches("post 70").count(), 1, "{text}");
        assert!(!text.contains("`posts` id 70"), "{text}");

        let mut run = summary(Outcome::Failed { message: text });
        run.parts = parts;
        let table = parsed(&run)["tables"][0].clone();
        assert_eq!(
            table["refused"],
            serde_json::json!([{
                "row": "id 70",
                "rule": "CHECK posts_published_has_index_image: D3 is open (see Defects)",
            }])
        );
        let markdown = run.to_markdown();
        for row in [
            "| D3 | post 70 | uncovered | 70 | - | - | none | none; a published post is only \
             imported with an index image |\n",
            "| posts | id 70 | CHECK posts\\_published\\_has\\_index\\_image: D3 is open (see \
             Defects) |\n",
        ] {
            assert!(markdown.contains(row), "{row} in {markdown}");
        }

        // Without the defect's own problem the row is one, so that no run
        // with a row left out ends well.
        run.parts.defects = DefectsPart::default();
        let problems = run.parts.conclude().expect_err("a row left out");
        assert_eq!(problems.refused.len(), 1);
    }

    #[test]
    fn a_run_names_fifty_problems_in_all_and_counts_the_rest() {
        let refusal = labels_report().refused.remove(0);
        for (defect_lines, refused, missing, shown, more) in [
            (0, 50, 0, (50, 0), None),
            (0, 53, 0, (50, 0), Some(3)),
            (48, 5, 0, (2, 0), Some(3)),
            (60, 5, 0, (0, 0), Some(5)),
            (0, 0, 50, (0, 50), None),
            (40, 7, 5, (7, 3), Some(2)),
            (50, 0, 4, (0, 0), Some(4)),
        ] {
            let problems = RunProblems {
                defects: (defect_lines > 0).then(|| DefectProblems {
                    uncovered: defect_lines,
                    refused: 0,
                    lines: vec!["D1 post 12".to_owned(); defect_lines],
                }),
                refused: vec![refusal.clone(); refused],
                missing: vec![missing_photo(5); missing],
                ..RunProblems::default()
            };
            let text = problems.to_string();
            let named = |table: &str| text.matches(&format!("\n- `{table}` id 5")).count();
            assert_eq!((named("labels"), named("authors")), shown, "{text}");
            match more {
                Some(more) => assert!(text.ends_with(&format!("\n- and {more} more")), "{text}"),
                None => assert!(!text.contains(" more"), "{text}"),
            }
        }
    }

    /// Any table report, with no, one or several merged rows and rule names
    /// that hold Markdown.
    fn any_table() -> impl Strategy<Value = TableReport> {
        (
            proptest::collection::btree_map(any::<i64>(), any::<i64>(), 0..3),
            proptest::collection::vec(any_text(), 0..3),
            0..3usize,
            proptest::option::of(any::<i64>()),
            proptest::option::of(proptest::collection::vec(any_text(), 0..3)),
            any::<bool>(),
            proptest::option::of(proptest::sample::subsequence(vec![9, 10, 101], 0..=3)),
            proptest::collection::btree_map(
                any::<i64>(),
                proptest::sample::select(DefectId::ALL.as_slice()),
                0..3,
            ),
        )
            .prop_map(
                |(merged, constraints, exempted, next_id, unreadable, join, digests, created)| {
                    let mut report = labels_report();
                    report.created = created;
                    if join {
                        report.kind = TableKind::Join(JoinDrops {
                            left_out: 3,
                            ..JoinDrops::default()
                        });
                    }
                    // A merged row is a dropped one, as the table writer counts it.
                    report.dropped = merged.keys().copied().collect();
                    report.merged = merged;
                    report.refused = constraints
                        .into_iter()
                        .map(|constraint| RowRefusal {
                            table: "labels",
                            key: RowKey::id(5),
                            rule: TargetRule::Unique { constraint },
                        })
                        .collect();
                    report.exempted = vec![report.exempted[0].clone(); exempted];
                    report.next_id = next_id;
                    report.files = unreadable.map(|reasons| {
                        let missing = reasons
                            .into_iter()
                            .map(|reason| MissingFile {
                                problem: FileProblem::Unreadable(reason),
                                ..missing_photo(5)
                            })
                            .collect();
                        TableFiles::new(7, missing)
                    });
                    if let Some(tampered) = digests {
                        report.digests = token_digests(&TOKENS, &tampered);
                    }
                    report
                },
            )
    }

    fn id(number: u32) -> NonZeroU32 {
        NonZeroU32::new(number).expect("a row id")
    }

    fn day(text: &str) -> chrono::NaiveDate {
        chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").expect("a date")
    }

    /// The index image of the synthetic D3 post 70.
    const IMAGE: &str = "index/0123456789abcdef0123456789abcdef.jpg";

    /// A dry run's Defects part with one record of each outcome: post 12
    /// covered, post 14 changed, post 16 stale (its row gone), post 30
    /// uncovered (D1); post 70 fixed in the source as its entry pins (D3);
    /// a D4 post imported unchanged; and a D10 page that no entry lists,
    /// which takes the default.
    fn dry_run_defects() -> DefectsPart {
        let signed = parse(&format!(
            "version = 1\n\n[[post_date_shift]]\npost_id = 12\nexpect_date = \
             2019-05-02\n\n[[post_date_shift]]\npost_id = 14\nexpect_date = \
             2020-02-29\n\n[[post_date_shift]]\npost_id = 16\nexpect_date = \
             2020-03-01\n\n[[post_index_image]]\npost_id = 70\nexpect_index_image = \
             \"{IMAGE}\"\n"
        ))
        .expect("a valid synthetic file");
        let early = |post: u32, found: &str, next: &str| {
            Instance::new(Subject::Post(id(post)), Value::Date(day(found))).with_proposed(
                Proposal {
                    resolution: Value::Date(day(next)),
                    shown: Value::Date(day(next)),
                },
            )
        };
        let dates = Given::<PostDateShift>::new(
            vec![
                early(12, "2019-05-02", "2019-05-03"),
                early(14, "2020-03-02", "2020-03-03"),
                early(30, "2021-06-01", "2021-06-02"),
            ],
            None,
        );
        let images = Given::<PostIndexImage>::new(
            Vec::new(),
            Some(Value::IndexImage(IndexImage::new(IMAGE).expect("a path"))),
        );
        let listed = Given::<NoEntry>::new(
            vec![Instance::new(Subject::Post(id(40)), Value::Null)],
            None,
        );
        let published = Proposal {
            resolution: Value::Choice(Word::Published),
            shown: Value::Choice(Word::Published),
        };
        let pages = Given::<PageHidden>::new(
            vec![
                Instance::new(
                    Subject::Page(id(5)),
                    Value::Instant(instant("2023-11-14T22:13:20Z")),
                )
                .with_proposed(published),
            ],
            None,
        );
        let detector = DefectDetector::new(Mode::DryRun, &signed);
        let mut part = DefectsPart::default();
        detector
            .run(&dates, &[], &mut part)
            .expect("a dry run goes on");
        detector
            .run(&images, &[], &mut part)
            .expect("post 70 was fixed as signed");
        detector
            .run(&listed, &[], &mut part)
            .expect("nothing to refuse");
        detector
            .run(&pages, &[], &mut part)
            .expect("D10's entries are optional");
        part
    }

    #[test]
    fn an_n7_entry_no_longer_needed_is_counted_and_listed_without_a_problem() {
        // N7's own entry policy (research: DECISIONS R38 (D161)): the body
        // is the one signed, and N7 no longer removes anything unplanned
        // from it, so the entry is listed and the run has no problem.
        let digest = [7_u8; 32];
        let signed = parse(&format!(
            "version = 1\n\n[[N7-accept]]\npage_id = 9\nexpect_content_sha256 = \"{}\"\n",
            FileDigest(digest)
        ))
        .expect("a valid synthetic file");
        let bodies = Given::<N7Accept>::new(Vec::new(), Some(Value::Sha256(digest)));
        let mut part = DefectsPart::default();
        DefectDetector::new(Mode::Apply, &signed)
            .run(&bodies, &[], &mut part)
            .expect("an entry no longer needed stops nothing");
        part.conclude().expect("no problem");
        let mut run = summary(Outcome::Completed);
        run.parts.defects = part;
        let markdown = run.to_markdown();
        assert!(
            markdown.contains(
                "Entries for rows that the rules no longer find: 0 that hold for a row fixed in \
                 the source as signed, 1 no longer needed, 0 stale.\n"
            ),
            "{markdown}"
        );
        assert!(
            markdown.contains(&format!(
                "| N7 | page 9 | entry\\_unused | 9 | N7-accept\\[1\\] | {} | {} | none; a body \
                 is only ever stored normalised |\n",
                FileDigest(digest),
                FileDigest(digest)
            )),
            "{markdown}"
        );
        let json: serde_json::Value = serde_json::from_str(&run.to_json()).expect("JSON");
        assert_eq!(json["defects"]["records"][0]["outcome"], "entry_unused");
        assert_eq!(
            (
                json["defects"]["uncovered"].clone(),
                json["defects"]["refused"].clone()
            ),
            (serde_json::json!(0), serde_json::json!(0))
        );
    }

    #[test]
    fn the_defects_part_lists_every_instance_and_every_entry_without_one() {
        let run = concluded_dry_run();
        let json: serde_json::Value = serde_json::from_str(&run.to_json()).expect("JSON");
        let defects = &json["defects"];
        assert_eq!(defects["complete"], true);
        assert_eq!(
            defects["checked"],
            serde_json::json!(["D1", "D3", "D4", "D10"])
        );
        assert_eq!(
            (defects["uncovered"].clone(), defects["refused"].clone()),
            (1.into(), 2.into())
        );
        assert_eq!(
            defects["records"],
            serde_json::json!([
                {
                    "defect": "D1", "subject": "post 12", "outcome": "covered", "rows": [12],
                    "paths": ["/posts/12"], "entry": "post_date_shift[1]",
                    "expected": "2019-05-02", "found": "2019-05-02", "proposed": "2019-05-02",
                },
                {
                    "defect": "D1", "subject": "post 14", "outcome": "changed", "rows": [14],
                    "paths": ["/posts/14"], "entry": "post_date_shift[2]",
                    "expected": "2020-02-29", "found": "2020-03-02", "proposed": "2020-03-03",
                },
                {
                    "defect": "D1", "subject": "post 16", "outcome": "stale", "rows": [],
                    "paths": [], "entry": "post_date_shift[3]", "expected": "2020-03-01",
                    "found": null, "proposed": null,
                },
                {
                    "defect": "D1", "subject": "post 30", "outcome": "uncovered", "rows": [30],
                    "paths": ["/posts/30"], "entry": null, "expected": null,
                    "found": "2021-06-01", "proposed": "2021-06-02",
                },
                {
                    "defect": "D3", "subject": "post 70", "outcome": "fixed_in_source",
                    "rows": [70], "paths": ["/posts/70"], "entry": "post_index_image[1]",
                    "expected": IMAGE, "found": IMAGE, "proposed": null,
                },
                {
                    "defect": "D4", "subject": "post 40", "outcome": "unchanged", "rows": [40],
                    "paths": ["/posts/40"], "entry": null, "expected": null, "found": "none",
                    "proposed": null,
                },
                {
                    "defect": "D10", "subject": "page 5", "outcome": "defaulted", "rows": [5],
                    "paths": [], "entry": null, "expected": null,
                    "found": "2023-11-14T22:13:20Z", "proposed": "published",
                },
            ])
        );
    }

    /// The run of [`dry_run_defects`], concluded: a failed dry run.
    fn concluded_dry_run() -> RunSummary {
        let mut run = summary(Outcome::Completed);
        run.parts.defects = dry_run_defects();
        let failure = run.parts.defects.conclude().expect_err("three problems");
        run.outcome = Outcome::Failed {
            message: failure.to_string(),
        };
        run
    }

    #[test]
    fn the_defects_section_and_the_sheet_show_every_record() {
        let run = concluded_dry_run();
        let markdown = run.to_markdown();
        let section = markdown
            .split_once("\n## Defects\n\n")
            .and_then(|(_, rest)| rest.split_once("\n## Tables\n"))
            .expect("a Defects section before Tables")
            .0;
        assert_eq!(
            section,
            [
                DEFECTS_HOLDS,
                "\n\nChecked: D1, D3, D4, D10. Instances: 5 (covered by a valid entry: 1, imported \
                 unchanged: 1, given the default without an optional entry: 1, not covered by the \
                 resolution file: 1, the entry's precondition does not hold: 1). Entries for rows \
                 that the rules no longer find: 1 that hold for a row fixed in the source as \
                 signed, 0 no longer needed, 1 stale.\n\n| Defect | Subject | Outcome | Rows | \
                 Entry | Expected | Found | Proposed |\n\
                 |---|---|---|---|---|---|---|---|\n\
                 | D1 | post 12 | covered | 12 | post\\_date\\_shift\\[1\\] | 2019-05-02 | \
                 2019-05-02 | 2019-05-02 |\n\
                 | D1 | post 14 | changed | 14 | post\\_date\\_shift\\[2\\] | 2020-02-29 | \
                 2020-03-02 | 2020-03-03 |\n\
                 | D1 | post 16 | stale | - | post\\_date\\_shift\\[3\\] | 2020-03-01 | no such \
                 row | source value kept |\n\
                 | D1 | post 30 | uncovered | 30 | - | - | 2021-06-01 | 2021-06-02 |\n\
                 | D3 | post 70 | fixed\\_in\\_source | 70 | post\\_index\\_image\\[1\\] | \
                 index/0123456789abcdef0123456789abcdef.jpg | \
                 index/0123456789abcdef0123456789abcdef.jpg | source value kept |\n\
                 | D4 | post 40 | unchanged | 40 | - | - | none | source value kept |\n\
                 | D10 | page 5 | defaulted | 5 | - | - | 2023-11-14T22:13:20Z | published |\n",
            ]
            .concat()
        );
        // The error names every problem.
        assert!(
            markdown.contains("- D1 post 30 is not covered"),
            "{markdown}"
        );

        // The sign-off sheet lists the five instances and the row fixed in
        // the source, not the stale entry.
        let sheet = run.to_signoff();
        assert!(
            sheet.contains("adatbázisának 2026-10-23T17:01:02Z időpontú pillanatképében"),
            "{sheet}"
        );
        for row in [
            // D1 shows the post's date in the current database beside the
            // proposed one.
            "| 14 | /posts/14 | 2020-03-02 | 2020-03-03 |\n",
            "| 70 | /posts/70 | a jelenlegi adatbázisban már javítva, a jóváhagyott módon |\n",
            "| 40 | /posts/40 | változatlanul átvéve |\n",
            "| 5 | - | közzétéve |\n",
        ] {
            assert!(sheet.contains(row), "{row} in {sheet}");
        }
        assert!(!sheet.contains("| 16 |"), "{sheet}");
    }

    #[test]
    fn a_run_without_a_detector_says_why() {
        let mut run = summary(Outcome::Failed {
            message: "refusing to import: the target table `users` already holds a row".to_owned(),
        });
        assert!(run.to_markdown().contains(&format!(
            "\n## Defects\n\n{DEFECTS_HOLDS}\n\nNo defect detector ran before the run stopped; \
             the error above says why.\n"
        )));
        let json: serde_json::Value = serde_json::from_str(&run.to_json()).expect("JSON");
        assert_eq!(
            json["defects"],
            serde_json::json!({
                "complete": false, "checked": [], "uncovered": 0, "refused": 0, "records": [],
            })
        );
        run.outcome = Outcome::Completed;
        run.parts.defects.conclude().expect("nothing found");
        assert!(run.to_markdown().contains(
            "\nNo defect detector ran: this build has none yet. They come with the import steps \
             of the tables they check.\n"
        ));
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&run.to_json()).expect("JSON")["defects"]["complete"],
            true
        );
        // A run that stopped after a detector says so after the counts.
        let mut run = summary(Outcome::Completed);
        run.parts.defects = dry_run_defects();
        assert!(run.to_markdown().contains(
            "fixed in the source as signed, 0 no longer needed, 1 stale. The run stopped before \
             it had checked every defect.\n"
        ),);
    }

    #[test]
    fn the_duration_is_the_difference_of_the_two_readings() {
        let mut run = summary(Outcome::Completed);
        assert_eq!(run.duration(), TimeDelta::milliseconds(4250));
        run.finished_at = run.started_at;
        assert_eq!(run.duration(), TimeDelta::zero());
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&run.to_json()).unwrap()["duration_ms"],
            0
        );
        // The system clock set back during the run.
        run.finished_at = run.started_at - TimeDelta::milliseconds(500);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&run.to_json()).unwrap()["duration_ms"],
            -500
        );
        assert!(run.to_markdown().contains("| Duration | -0.500 s |"));
    }

    #[test]
    fn durations_are_written_in_seconds_to_the_millisecond() {
        for (duration, written) in [
            (TimeDelta::zero(), "0.000 s"),
            (TimeDelta::milliseconds(7), "0.007 s"),
            (TimeDelta::milliseconds(61_250), "61.250 s"),
            (TimeDelta::microseconds(1_999), "0.001 s"),
            (TimeDelta::milliseconds(-1_005), "-1.005 s"),
        ] {
            assert_eq!(format_duration(duration), written, "{duration}");
        }
    }

    #[test]
    fn cells_and_fences_keep_the_markdown_intact() {
        assert_eq!(escape_cell("a|b"), "a\\|b");
        assert_eq!(escape_cell("C:\\x"), "C:\\\\x");
        assert_eq!(escape_cell("/srv/my_dir\nnext"), "/srv/my\\_dir next");
        assert_eq!(
            escape_cell("`code` *em* <b> [l]"),
            "\\`code\\` \\*em\\* \\<b> \\[l\\]"
        );
        // An entity reference, strikethrough and GitHub's inline math would
        // otherwise show something other than the text.
        assert_eq!(
            escape_cell("&lt; ~~x~~ $y$"),
            "\\&lt; \\~\\~x\\~\\~ \\$y\\$"
        );
        // Other punctuation stays readable.
        assert_eq!(escape_cell("/srv/run-1/a.toml#x!"), "/srv/run-1/a.toml#x!");
        // No control character reaches a terminal: ESC, DEL and the C1
        // characters CSI and NEL, the last of which is white space.
        assert_eq!(
            escape_cell("\u{1b}[2J\u{1b}c\tx\u{7f}\u{9b}31m\u{85}é"),
            "\\\\u{1b}\\[2J\\\\u{1b}c x\\\\u{7f}\\\\u{9b}31m é"
        );
        assert_eq!(fenced("plain"), "```text\nplain\n```\n");
        assert_eq!(fenced("ends\n"), "```text\nends\n```\n");
        assert_eq!(fenced("has ``` inside"), "````text\nhas ``` inside\n````\n");
        assert_eq!(fenced("``````"), "```````text\n``````\n```````\n");
    }

    fn any_instant() -> impl Strategy<Value = DateTime<Utc>> {
        (0_i64..253_402_300_800, 0_u32..1_000_000_000).prop_map(|(seconds, nanos)| {
            DateTime::from_timestamp(seconds, nanos).expect("inside chrono's range")
        })
    }

    /// Text for paths and error messages. Besides arbitrary text it makes,
    /// often, the characters and lines that Markdown reads as structure:
    /// pipes, backticks, emphasis, entities, line breaks of both kinds, and
    /// lines that would start a heading or a fenced block.
    fn any_text() -> impl Strategy<Value = String> {
        prop_oneof![
            "[^\u{0}]{0,40}",
            "[a-z /|`*_~<>&$#\\[\\]\\\\\r\n-]{0,40}",
            "(\n## [A-Za-z ]{0,10}|\n`{3,7}[a-z]{0,4}|\r# x|\n\\| a \\| b \\||[a-z]{0,5}){0,6}",
        ]
    }

    /// Runs with any arguments, instants and outcome.
    fn any_run() -> impl Strategy<Value = RunSummary> {
        (
            prop_oneof![Just(Mode::DryRun), Just(Mode::Apply)],
            any_instant(),
            (any_text(), any_text(), any_text()),
            prop_oneof![
                Just(CanteenAuditLocalBefore::All),
                any_instant().prop_map(CanteenAuditLocalBefore::Before),
            ],
            (any_instant(), any_instant()),
            proptest::option::of(any_text()),
            (
                proptest::option::of(any_source()),
                any_part(),
                proptest::collection::vec(any_table(), 0..3),
                proptest::option::of(Just(accounts_part())),
                proptest::option::of(Just(menu_part(CheckOutcome::Failed))),
                proptest::option::of(Just(bodies_part())),
                proptest::option::of(Just(inline_images_part())),
                proptest::option::of(prop_oneof![
                    Just(shapes::testing::part(&[])),
                    Just(shapes::testing::part(&[12, 14])),
                ]),
                (
                    proptest::option::of(Just(invariants::testing::part(Some((
                        Invariant::LiveLabelNames,
                        &[3, 7],
                    ))))),
                    proptest::option::of(Just(media_addresses::testing::part(Some((
                        AddressColumn::PostImages,
                        &[3, 7],
                    ))))),
                    prop_oneof![Just(Vec::new()), Just(vec![failed_bodies()])],
                ),
            ),
        )
            .prop_map(
                |(
                    mode,
                    snapshot_at,
                    (resolutions, storage_root, report),
                    cutoff,
                    (started_at, finished_at),
                    message,
                    (
                        source,
                        defects,
                        tables,
                        accounts,
                        menu,
                        bodies,
                        inline_images,
                        shapes,
                        (invariants, media_addresses, body_checks),
                    ),
                )| {
                    RunSummary {
                        options: ImportOptions {
                            mode,
                            snapshot_at,
                            resolutions: PathBuf::from(resolutions),
                            storage_root: PathBuf::from(storage_root),
                            report: PathBuf::from(report),
                            canteen_audit_local_before: cutoff,
                        },
                        started_at,
                        finished_at,
                        resolutions: LIST,
                        outcome: message
                            .map_or(Outcome::Completed, |message| Outcome::Failed { message }),
                        parts: ReportParts {
                            source,
                            defects,
                            tables,
                            accounts,
                            menu,
                            duplicate_menus: DuplicateMenus::default(),
                            bodies: bodies.into_iter().collect(),
                            inline_images: inline_images.into_iter().collect(),
                            shapes,
                            invariants,
                            media_addresses,
                            body_checks,
                        },
                    }
                },
            )
    }

    /// What any source session could establish.
    fn any_source() -> impl Strategy<Value = SourceFacts> {
        (
            proptest::collection::vec(proptest::option::of(any::<u64>()), SOURCE_TABLES.len()),
            proptest::option::of((
                proptest::sample::select(SOURCE_TIMESTAMPS.to_vec()),
                any_instant(),
            )),
        )
            .prop_map(|(next_ids, latest)| {
                let auto_increments = SOURCE_TABLES
                    .iter()
                    .zip(next_ids)
                    .map(|(table, next_id)| AutoIncrement {
                        table: *table,
                        next_id,
                    })
                    .collect();
                let latest = latest.map(|(columns, at)| SourceTimestamp {
                    table: columns.table,
                    column: columns.columns[0],
                    at,
                });
                SourceFacts::checked(auto_increments, latest, DateTime::<Utc>::MAX_UTC)
                    .expect("snapshot_at after every timestamp")
            })
    }

    /// Splits `markdown` into the lines outside fenced code blocks and the
    /// content of each fenced block. A block opens with a line of three or
    /// more backticks; the report closes it with a line that is exactly the
    /// same fence. Panics if the report could close a block earlier by
    /// the Markdown rule (a line, ended by `\n` or `\r`, that starts, after
    /// spaces, with at least as many backticks as the fence), or leaves one
    /// open, or has a `\r` outside one.
    fn outside_fences(markdown: &str) -> (Vec<&str>, Vec<String>) {
        let mut lines = Vec::new();
        let mut blocks = Vec::new();
        let mut open: Option<(&str, Vec<&str>)> = None;
        for line in markdown.split('\n') {
            match &mut open {
                Some((fence, content)) if line == *fence => {
                    blocks.push(content.join("\n"));
                    open = None;
                }
                Some((fence, content)) => {
                    for piece in line.split('\r') {
                        let run = piece
                            .trim_start_matches(' ')
                            .chars()
                            .take_while(|c| *c == '`')
                            .count();
                        assert!(run < fence.len(), "{line:?} closes {fence} early");
                    }
                    content.push(line);
                }
                None if line.starts_with("```") => {
                    let fence_length = line.chars().take_while(|c| *c == '`').count();
                    open = Some((&line[..fence_length], Vec::new()));
                }
                None => {
                    assert!(!line.contains('\r'), "a line break inside {line:?}");
                    lines.push(line);
                }
            }
        }
        assert!(open.is_none(), "a fenced block is never closed: {markdown}");
        (lines, blocks)
    }

    /// How many pipes of `line` are not escaped, that is, are preceded by
    /// an even number of backslashes.
    fn unescaped_pipes(line: &str) -> usize {
        let characters: Vec<char> = line.chars().collect();
        characters
            .iter()
            .enumerate()
            .filter(|(at, character)| {
                **character == '|'
                    && characters[..*at]
                        .iter()
                        .rev()
                        .take_while(|c| **c == '\\')
                        .count()
                        % 2
                        == 0
            })
            .count()
    }

    proptest! {
        #[test]
        fn the_summary_parses_back_to_the_run_it_describes(
            started_at in any_instant(),
            finished_at in any_instant(),
            message in proptest::option::of(".{0,80}"),
        ) {
            let outcome = message.clone().map_or(Outcome::Completed, |message| Outcome::Failed { message });
            let run = RunSummary { options: options(), started_at, finished_at, resolutions: LIST, outcome, parts: ReportParts::default() };
            let json: serde_json::Value = serde_json::from_str(&run.to_json()).expect("JSON");
            let (started, finished) = (format_instant(started_at), format_instant(finished_at));
            prop_assert_eq!(json["started_at"].as_str(), Some(started.as_str()));
            prop_assert_eq!(json["finished_at"].as_str(), Some(finished.as_str()));
            prop_assert_eq!(json["duration_ms"].as_i64(), Some((finished_at - started_at).num_milliseconds()));
            prop_assert_eq!(json["error"].as_str(), message.as_deref());
            prop_assert_eq!(json["outcome"].as_str(), Some(run.outcome.as_str()));
            let expected_outcome = if message.is_some() { "failed" } else { "completed" };
            prop_assert_eq!(run.outcome.as_str(), expected_outcome);
            prop_assert_eq!(run.to_json(), run.clone().to_json());
        }

        #[test]
        fn no_argument_or_error_breaks_the_markdown_structure(run in any_run()) {
            let markdown = run.to_markdown();
            prop_assert_eq!(&markdown, &run.clone().to_markdown());
            let (lines, blocks) = outside_fences(&markdown);

            // One title, first, and the sections in their order; Error only
            // for a failed run.
            prop_assert_eq!(lines[0], "# import_mysql run report");
            prop_assert_eq!(lines.iter().filter(|line| line.starts_with("# ")).count(), 1);
            let headings: Vec<&str> = lines.iter().filter_map(|line| line.strip_prefix("## ")).collect();
            let mut expected = vec!["Summary"];
            if matches!(run.outcome, Outcome::Failed { .. }) {
                expected.push("Error");
            }
            expected.push("Source");
            expected.push("Defects");
            expected.push("Tables");
            expected.extend(STEP_SECTIONS.iter().map(|(title, _)| *title));
            expected.push("Not migrated");
            prop_assert_eq!(headings, expected);
            prop_assert_eq!(
                lines.iter().filter(|line| **line == NO_STEP_YET).count(),
                usize::from(run.parts.tables.is_empty() && run.parts.bodies.is_empty())
            );

            // The error, verbatim, in the only fenced block.
            match &run.outcome {
                Outcome::Failed { message } => {
                    prop_assert_eq!(blocks.len(), 1);
                    prop_assert_eq!(blocks[0].as_str(), message.strip_suffix('\n').unwrap_or(message));
                }
                Outcome::Completed => prop_assert!(blocks.is_empty()),
            }

            // Both tables: every row one line of exactly two cells.
            let tables: Vec<&[&str]> = lines
                .split(|line| line.is_empty())
                .filter(|paragraph| paragraph.get(1) == Some(&"|---|---|"))
                .collect();
            let source_tables = usize::from(run.parts.source.is_some());
            prop_assert_eq!(tables.len(), 2 + source_tables);
            // The outcome, the three times, the arguments and the digest of
            // the resolution file.
            prop_assert_eq!(tables[0].len(), 2 + 5 + run.options.to_arguments().len());
            if source_tables == 1 {
                prop_assert_eq!(tables[1].len(), 2 + SOURCE_TABLES.len());
            }
            prop_assert_eq!(tables[1 + source_tables].len(), 2 + NOT_MIGRATED_TABLES.len());
            for row in tables.iter().flat_map(|table| table.iter()) {
                prop_assert!(row.starts_with("| ") || *row == "|---|---|", "{}", row);
                prop_assert!(row.ends_with(" |") || *row == "|---|---|", "{}", row);
                prop_assert_eq!(unescaped_pipes(row), 3, "{}", row);
            }

            // The wider tables, each there only when it has a row: the
            // Defects table, the target tables, the merged rows, the created
            // rows, the refused rows, the missing files, the exempted rows, the findings of the
            // bodies, the inline images, the roles, the menu items, the
            // checks, V8 and the three of the shapes. Every row is one line
            // with all of its cells.
            let tables = &run.parts.tables;
            for (head, rows) in [
                (
                    "| Defect | Subject | Outcome | Rows | Entry | Expected | Found | Proposed |",
                    run.parts.defects.records().len(),
                ),
                (
                    "| Table | Legacy table | Source rows | Rows | Dropped | Refused | Next id \
                     | V1 | V2 | V3 | V4 | V7 | V11 |",
                    tables.len(),
                ),
                (
                    "| Table | Merged row | Kept row |",
                    tables.iter().map(|table| table.merged.len()).sum(),
                ),
                (
                    "| Table | Created row | Created by |",
                    tables.iter().map(|table| table.created.len()).sum(),
                ),
                (
                    "| Table | Row | Refused by |",
                    tables.iter().map(|table| table.refused.len()).sum(),
                ),
                (
                    "| Table | Row | Field | Missing file |",
                    run.parts.missing_files().count(),
                ),
                (
                    "| Table | Column | V4 differs in |",
                    tables
                        .iter()
                        .flat_map(|table| &table.digests.columns)
                        .filter(|column| column.outcome() == CheckOutcome::Failed)
                        .count(),
                ),
                (
                    "| Table | Row | Field | Exempted |",
                    tables.iter().map(|table| table.exempted.len()).sum(),
                ),
                (
                    "| Table | Row | Finding | Details |",
                    run.parts
                        .bodies
                        .iter()
                        .flat_map(|part| &part.findings)
                        .map(|body| body_findings(body).len())
                        .sum(),
                ),
                (
                    "| File below storage_root | Bytes | SHA-256 | Pixels |",
                    run.parts
                        .inline_images
                        .iter()
                        .map(|part| part.files.len())
                        .sum(),
                ),
                (
                    "| Role | Source | Dropped orphans | Imported |",
                    run.parts.accounts.iter().map(|_| Role::ALL.len()).sum(),
                ),
                (
                    "| Item | Parent | Position |",
                    run.parts.menu.iter().map(|part| part.unpositioned.len()).sum(),
                ),
                ("| Check | What it checks | Result | Where or why |", 13),
                (
                    "| Table | V8 counts | Rows | First ids |",
                    run.parts
                        .invariants
                        .iter()
                        .filter(|_| !tables.is_empty())
                        .map(|_| Invariant::ALL.len())
                        .sum(),
                ),
                (
                    "| Table | V15 compares | Addresses | Differing rows | First ids |",
                    run.parts
                        .media_addresses
                        .iter()
                        .filter(|_| !tables.is_empty())
                        .map(|_| AddressColumn::ALL.len())
                        .sum(),
                ),
                (
                    "| Row of ADR 0019 | Shape | Rows | Occurrences |",
                    run.parts.shapes.iter().map(|_| ShapeClass::ALL.len()).sum(),
                ),
                (
                    "| Legacy table | Fallback branch | Rows | Ids |",
                    run.parts.shapes.iter().map(|part| part.fallbacks().len()).sum(),
                ),
                (
                    "| Legacy table | Row with an unknown shape | Column | Expected |",
                    run.parts.shapes.iter().map(|part| part.unknown().len()).sum(),
                ),
            ] {
                let cells = unescaped_pipes(head) - 1;
                let separator = format!("|{}", "---|".repeat(cells));
                let found: Vec<&[&str]> = lines
                    .split(|line| line.is_empty())
                    .filter(|paragraph| paragraph.first() == Some(&head))
                    .collect();
                prop_assert_eq!(found.len(), usize::from(rows > 0), "{}", head);
                for table in found {
                    prop_assert_eq!(table.len(), 2 + rows);
                    prop_assert_eq!(table[1], separator.as_str());
                    for row in table {
                        prop_assert!(row.starts_with("| ") || *row == separator, "{}", row);
                        prop_assert!(row.ends_with(" |") || *row == separator, "{}", row);
                        prop_assert_eq!(unescaped_pipes(row), cells + 1, "{}", row);
                    }
                }
            }
        }

        #[test]
        fn an_escaped_cell_never_ends_its_cell_or_row(text in "(?s)[.\\x00-\\x1f\\x7f-\\u{9f}|]{0,60}|.{0,60}") {
            let cell = escape_cell(&text);
            // No line break, and nothing that a terminal acts on.
            prop_assert!(!cell.chars().any(char::is_control), "{:?}", cell);
            // Every pipe is preceded by an odd number of backslashes, so it
            // is a literal pipe.
            let characters: Vec<char> = cell.chars().collect();
            for (at, character) in characters.iter().enumerate() {
                if *character == '|' {
                    let backslashes = characters[..at].iter().rev().take_while(|c| **c == '\\').count();
                    prop_assert_eq!(backslashes % 2, 1, "{}", cell);
                }
            }
        }

        #[test]
        fn a_fenced_block_is_closed_only_by_its_last_line(text in "[a-z`\n]{0,40}") {
            let block = fenced(&text);
            let fence: String = block.chars().take_while(|c| *c == '`').collect();
            prop_assert!(fence.len() >= 3);
            let closing = format!("\n{fence}\n");
            prop_assert!(block.ends_with(&closing));
            let body = &block[fence.len() + "text\n".len()..block.len() - fence.len() - 1];
            prop_assert!(!body.contains(&fence), "{}", block);
        }

        #[test]
        fn a_duration_is_written_as_its_milliseconds(milliseconds in -10_000_000_000_i64..10_000_000_000) {
            let written = format_duration(TimeDelta::milliseconds(milliseconds));
            let number = written.strip_suffix(" s").expect("unit");
            let (whole, fraction) = number.split_once('.').expect("decimals");
            prop_assert_eq!(fraction.len(), 3);
            let negative = whole.starts_with('-');
            let magnitude = whole.trim_start_matches('-').parse::<i64>().unwrap() * 1000
                + fraction.parse::<i64>().unwrap();
            prop_assert_eq!(if negative { -magnitude } else { magnitude }, milliseconds);
        }
    }
}
