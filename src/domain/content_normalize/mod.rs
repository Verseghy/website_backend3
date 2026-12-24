//! The pure rules of the `content_normalize` task: its arguments, which
//! stored rows it selects and what it writes for each, the details of the
//! activity entries it writes, and what it prints and keeps in its report
//! (ADR 0013 §5, §6; editor.md §8.3; data-migration.md §7.3; ADR 0011 §2,
//! §4, §5; ADR 0016 §4).
//!
//! **Why the task exists.** Every body that backend3 stores carries an
//! integrity tag for its row under the current key and the current policy
//! (editor.md §8.1), and a body whose tag does not verify is served as the
//! sanitiser's copy instead of its bytes (§8.2). After a policy change, a
//! key rotation, a lost key, a backup restored into another environment or
//! a write outside the content write service, rows are left whose tag no
//! longer verifies, or whose bytes are no longer what the normaliser and the
//! sanitiser make of them. `content_normalize` brings them back: it is the
//! second task over the normaliser of data-migration.md §7, over backend3's
//! own `posts` and `pages` (§7.3).
//!
//! - **The arguments** ([`NormalizeOptions::from_arguments`]): `mode`,
//!   [`DRY_RUN`] by default (ADR 0017), or [`APPLY`]; and `report`, the
//!   directory of the run report, which is required, as the import's is
//!   (`domain::import_mysql::options`): the report is the only copy of the
//!   replaced bytes of a body that no revision holds, such as one written
//!   outside the write service by a manual SQL fix, or a page's whose newest
//!   revision is a version 1 snapshot, which reads as the empty body
//!   (research: DECISIONS R76 (D353)), so the operator names a place that
//!   outlives the pod rather than the run choosing one (research: DECISIONS
//!   R71 (D337), R76 (D356)). Every other argument, an argument given twice,
//!   an empty value, another mode, a missing `report` and a report path that
//!   is not absolute and plain are refused with a message that names the
//!   argument. The task checks the directory itself, and that it is not
//!   inside the published media root ([`check_report_outside_media_root`]).
//! - **The selection** ([`renormalise`], [`plan`]): every row with a body,
//!   live or in the trash, is read and its `c' = S(normalise(content))`
//!   made, where `normalise` is the importer's normaliser and `S` the
//!   deployment's sanitiser (ADR 0013 §6). A row is selected when its tag
//!   does not verify with the current key or its policy is not the current
//!   one (`Verdict::needs_retag`), or when `c'` differs from its bytes, the
//!   bodies off the fixed point (editor.md §8.3). A NULL body is never
//!   selected: it keeps NULL in its policy and its tag (§8.1).
//! - **What it writes** ([`Plan`]): for a selected row with `c' == content`
//!   only the policy and the tag ([`Plan::Retag`]), with no revision, and
//!   for one with `c' != content` the body, the policy, the tag and, for a
//!   post, the search text, with a revision of reason `update` by the
//!   system and its `update` entry ([`Plan::Rewrite`], [`rewrite_details`]).
//!   A body that the normaliser or the sanitiser refuses keeps its bytes and
//!   its tag, and the run reports it ([`Plan::Refuse`]; ADR 0013 §5, as
//!   corrected for D140). A body with an inline `data:` image is one of
//!   them: only the import turns such a picture into a file
//!   (data-migration.md §7.1, N4), the sanitiser lets none into a stored
//!   body, and this task writes nothing below the media root. So a row that
//!   something else wrote keeps its picture, and the refusal says what to
//!   do ([`InlineImages::Refused`]), where any other removal that no step
//!   planned is reported and the run goes on (editor.md §8.3, "Refused
//!   bodies" and reading 2). Each write is a compare-and-set on the row's
//!   `updated_at` and bytes as the task read them, so an admin save that
//!   comes in between wins ([`Step::Skipped`]).
//! - **The activity log** (ADR 0011 §5): a rewrite's entry holds the
//!   SHA-256 of the bytes it replaced and the rule counts of the normaliser
//!   ([`rewrite_details`]); one entry per table and run, about that table as
//!   the import's entries are, counts the rows of the table whose tag alone
//!   was rewritten ([`retag_details`]), so that the activity log's type
//!   filter finds it (research: DECISIONS R71 (D339)); a table without such
//!   a row gets none, and a run that changes nothing, and every dry run,
//!   writes none.
//! - **The report** ([`row_file_stem`], [`unified_diff`](diff::unified_diff),
//!   [`summary_json`]): for each body that the run rewrites or would
//!   rewrite, the replaced bytes and a readable diff go into the report
//!   directory, and nowhere else (editor.md §8.3: "the run report keeps the
//!   replaced bytes privately, like the import report"); a summary of every
//!   selected row is written last, with the findings that the importer
//!   records too (editor.md §7.6, data-migration.md §7.2): the images without
//!   alt text, which block the body's next admin save, and those wider than
//!   the bound. The lines on stdout ([`render_header`],
//!   [`render_row`], [`render_footer`]) name each selected row by its table
//!   and id, never by its title or its bytes.
//!
//! Like everything under `src/domain/`, the module is pure (ADR 0008): the
//! task reads the rows, the clock and the file system and passes the values
//! in.

pub mod diff;

use std::{
    collections::BTreeMap,
    fmt::Write as _,
    path::{Component, Path, PathBuf},
};

use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::{Map, Value, json};
use sha2::{Digest as _, Sha256};

use super::{
    normalise::{
        AltState, ImageWithoutAlt, InlineImage, InlineImages, NormaliseReport, WideImage,
        normalise_with_images,
    },
    rich_text::{
        POLICY_VERSION, SanitizedHtml, Sanitizer,
        integrity::{ContentEntity, Verdict},
        serve::ReadRefusal,
    },
    task_arguments::repeated_key,
};

/// The task's name, as `backend3-cli task content_normalize` calls it and
/// as it locks under (ADR 0016 §4). The read path's log line and metric help
/// name it too (`models::content_serve`).
pub const TASK_NAME: &str = "content_normalize";

/// The argument that chooses between a dry run and a writing run.
pub const MODE: &str = "mode";

/// The argument that names the report directory.
pub const REPORT: &str = "report";

/// The value of [`MODE`] for a dry run, the default: it reads, reports and
/// writes the report, and writes nothing to the database.
pub const DRY_RUN: &str = "dry-run";

/// The value of [`MODE`] for a run that writes.
pub const APPLY: &str = "apply";

/// The task's arguments, in the order of its usage line ([`USAGE`]).
pub const ARGUMENTS: [&str; 2] = [MODE, REPORT];

/// The usage line, which every refusal of an argument ends with. `report`
/// has no default (research: DECISIONS R71 (D337)).
pub const USAGE: &str = "backend3-cli task content_normalize [mode:dry-run|mode:apply] \
                         report:<absolute path of a new or empty directory>";

/// The name of the summary that a run writes last into its report
/// directory.
pub const SUMMARY_FILE: &str = "summary.json";

/// The end of the file name of a body's replaced bytes in the report
/// directory, after [`row_file_stem`].
pub const BEFORE_SUFFIX: &str = ".before.html";

/// The end of the file name of a body's diff in the report directory, after
/// [`row_file_stem`].
pub const DIFF_SUFFIX: &str = ".diff";

/// What a run does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Reads every row, reports what it would write and writes the report;
    /// writes nothing to the database. The default.
    DryRun,
    /// Writes the new tags and bodies, their revisions and entries.
    Apply,
}

impl Mode {
    /// The value of [`MODE`] that selects the mode.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DryRun => DRY_RUN,
            Self::Apply => APPLY,
        }
    }
}

/// The task's arguments, read and checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizeOptions {
    /// A dry run or an applying run.
    pub mode: Mode,
    /// The report directory: the [`REPORT`] argument, an absolute path. The
    /// task creates it when it is missing, and otherwise uses it only when
    /// it is an empty directory.
    pub report: PathBuf,
}

/// An argument that the task refuses. The `Display` text is the message the
/// operator sees; it repeats a key, a value or a path only in escaped form.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ArgumentError {
    /// A key other than [`MODE`] and [`REPORT`].
    #[error(
        "Refusing to run task `content_normalize`: it takes no argument {name:?}; its arguments \
         are `mode` and `report`. Usage: {USAGE}. Nothing was read or written."
    )]
    Unknown {
        /// The refused key.
        name: String,
    },
    /// [`MODE`] or [`REPORT`] given more than once.
    #[error(
        "Refusing to run task `content_normalize`: the argument `{name}` is given more than \
         once; give it once. Usage: {USAGE}. Nothing was read or written."
    )]
    Repeated {
        /// The repeated key.
        name: &'static str,
    },
    /// [`MODE`] or [`REPORT`] with an empty value. The usage line says which
    /// of them may be left out for its default.
    #[error(
        "Refusing to run task `content_normalize`: the argument `{name}` has no value; write its \
         value after the colon. Usage: {USAGE}. Nothing was read or written."
    )]
    Empty {
        /// The key without a value.
        name: &'static str,
    },
    /// A value of [`MODE`] other than [`DRY_RUN`] and [`APPLY`].
    #[error(
        "Refusing to run task `content_normalize`: the argument `mode` takes `dry-run` (the \
         default) or `apply`, not {value:?}. Usage: {USAGE}. Nothing was read or written."
    )]
    Mode {
        /// The refused value.
        value: String,
    },
    /// No [`REPORT`]: the operator names where the report goes, as for the
    /// import (research: DECISIONS R71 (D337)), because it is the only copy
    /// of the replaced bytes of a body that no revision holds.
    #[error(
        "Refusing to run task `content_normalize`: the argument `report` is missing; give a new or \
         an empty directory for the run report, as an absolute path outside settings.media.root \
         on a volume that outlives the pod, such as the uploads volume, as in \
         report:<directory>. The report keeps the replaced bytes of every body that the run \
         changes, so copy it off the pod afterwards (editor.md §8.3). Usage: {USAGE}. Nothing was \
         read or written."
    )]
    ReportMissing,
    /// A [`REPORT`] that is not an absolute path, or one with a `..`
    /// component, which would make the check that keeps the report out of
    /// the media root depend on where the command runs and on the links on
    /// the way.
    #[error(
        "Refusing to run task `content_normalize`: the argument `report` must be an absolute \
         path without `..` components, such as report:/data/backend3/content_normalize/run-1, \
         not {value:?}. Usage: {USAGE}. Nothing was read or written."
    )]
    ReportPath {
        /// The refused value.
        value: String,
    },
    /// A report directory that is the media root or lies below it.
    #[error(
        "Refusing to run task `content_normalize`: the argument `report` is {report:?}, inside \
         settings.media.root {root:?}, which the media server publishes at /storage; the report \
         holds the replaced bytes of the bodies, which stay private, so give a directory outside \
         it. Nothing was read or written."
    )]
    ReportInsideMediaRoot {
        /// The report directory, as compared.
        report: String,
        /// The media root, as compared.
        root: String,
    },
}

impl NormalizeOptions {
    /// Reads the task's arguments.
    ///
    /// - `arguments`: the `key:value` arguments as Loco hands them over
    ///   (`Vars::cli`), in which only the last of two equal keys is kept.
    /// - `given`: the same arguments as they were typed (`Vars::args`), from
    ///   which an argument given twice is told.
    ///
    /// # Errors
    ///
    /// The first problem, in this order: a key other than [`MODE`] and
    /// [`REPORT`] (the first in key order), either of them given more than
    /// once ([`MODE`] named first when both are), either with an empty
    /// value, a mode other than [`DRY_RUN`] and [`APPLY`], a missing
    /// [`REPORT`], and a report path that is not absolute or has a `..`
    /// component.
    pub fn from_arguments(
        arguments: &BTreeMap<String, String>,
        given: &[String],
    ) -> Result<Self, ArgumentError> {
        if let Some(name) = arguments
            .keys()
            .find(|name| !ARGUMENTS.contains(&name.as_str()))
        {
            return Err(ArgumentError::Unknown { name: name.clone() });
        }
        // The rule that every task shares reads the keys as Loco reads them.
        // It is asked one key at a time, in the order of `ARGUMENTS`, so that
        // the refusal names `mode` when both keys are repeated, as it always
        // has, rather than the key whose second occurrence comes first.
        if let Some(name) = ARGUMENTS
            .into_iter()
            .find_map(|name| repeated_key(&[name], given))
        {
            return Err(ArgumentError::Repeated { name });
        }
        for name in ARGUMENTS {
            if arguments.get(name).is_some_and(String::is_empty) {
                return Err(ArgumentError::Empty { name });
            }
        }
        let mode = match arguments.get(MODE).map(String::as_str) {
            None | Some(DRY_RUN) => Mode::DryRun,
            Some(APPLY) => Mode::Apply,
            Some(value) => {
                return Err(ArgumentError::Mode {
                    value: value.to_owned(),
                });
            }
        };
        let value = arguments.get(REPORT).ok_or(ArgumentError::ReportMissing)?;
        let report = PathBuf::from(value);
        if !is_plain_absolute(&report) {
            return Err(ArgumentError::ReportPath {
                value: value.clone(),
            });
        }
        Ok(Self { mode, report })
    }
}

/// Whether `path` is absolute and made of its root and normal components
/// only: no `..` and, on Windows, no prefix. A `.` inside the path is no
/// component (`Path::components` leaves it out), so it changes nothing.
fn is_plain_absolute(path: &Path) -> bool {
    path.is_absolute()
        && path
            .components()
            .all(|component| matches!(component, Component::RootDir | Component::Normal(_)))
}

/// Refuses a report directory that is the media root or lies below it: the
/// media server publishes the root at `/storage`, and the report holds the
/// bytes that a run replaced, which stay private (editor.md §8.3).
///
/// - `report`: the report directory, absolute and with every symbolic link
///   resolved, as `std::fs::canonicalize` returns it.
/// - `root`: `settings.media.root` in the same form.
///
/// The comparison is by path component, so a sibling such as
/// `/data/app/public-reports` beside `/data/app/public` is accepted.
///
/// # Errors
///
/// [`ArgumentError::ReportInsideMediaRoot`] when `report` is `root` or lies
/// below it.
pub fn check_report_outside_media_root(report: &Path, root: &Path) -> Result<(), ArgumentError> {
    if report.starts_with(root) {
        return Err(ArgumentError::ReportInsideMediaRoot {
            report: report.to_string_lossy().into_owned(),
            root: root.to_string_lossy().into_owned(),
        });
    }
    Ok(())
}

/// A body as the normaliser and the sanitiser leave it: `S(normalise(c))`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settled {
    /// The body, in the type that the content write service takes.
    pub html: SanitizedHtml,
    /// What the normaliser changed and observed.
    pub report: NormaliseReport,
    /// The files that N4 planned for the body's inline images, which it now
    /// names; none unless [`renormalise_with_images`] was asked for them.
    pub inline_images: Vec<InlineImage>,
}

/// Why a stored body could not be brought to the fixed point: it keeps its
/// bytes and its tag, and the run reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// The reason, as the read path names it.
    pub reason: ReadRefusal,
    /// The normaliser's or the sanitiser's own message, which names limits
    /// and offsets and never quotes the body.
    pub detail: String,
}

/// `S(normalise(body))` of a body that backend3 stored:
/// [`renormalise_with_images`] with [`InlineImages::Refused`], so a body with
/// an inline `data:` image is refused and keeps its bytes.
///
/// - `body`, `sanitizer`: as for [`renormalise_with_images`].
///
/// # Errors
///
/// As [`renormalise_with_images`].
pub fn renormalise(body: &str, sanitizer: &Sanitizer) -> Result<Settled, Refusal> {
    renormalise_with_images(body, sanitizer, InlineImages::Refused)
}

/// `S(normalise(body))` (ADR 0013 §6, editor.md §8.3). It can keep a CPU
/// busy for seconds, so the caller runs it on a blocking thread under one of
/// the sanitiser's permits (`models::content::ContentSanitising`).
///
/// - `body`: the stored body.
/// - `sanitizer`: the deployment's sanitiser, the one every write path uses
///   (ADR 0013 §5), which the normaliser takes too.
/// - `images`: what the normaliser does with an inline `data:` image: the
///   import plans a file for each, and nothing else does.
///
/// The normaliser ends every run with N9, which has checked that the
/// sanitiser returns its output unchanged; the sanitiser runs once more
/// here because only it makes the [`SanitizedHtml`] that the write service
/// stores, so no other text can reach the column (ADR 0013 §5).
///
/// # Errors
///
/// A [`Refusal`] when the normaliser refuses the body
/// (`ReadRefusal::of_normalise`), when the sanitiser refuses its output, or
/// when the sanitiser changes that output after N9 accepted it, which would
/// be a bug (`ReadRefusal::ContentNotNormalisable`).
pub fn renormalise_with_images(
    body: &str,
    sanitizer: &Sanitizer,
    images: InlineImages,
) -> Result<Settled, Refusal> {
    let normalised = normalise_with_images(body, sanitizer, images).map_err(|error| Refusal {
        reason: ReadRefusal::of_normalise(&error),
        detail: error.to_string(),
    })?;
    let checked = sanitizer
        .sanitize(&normalised.html)
        .map_err(|error| Refusal {
            reason: ReadRefusal::of_sanitize(&error),
            detail: error.to_string(),
        })?;
    if checked.html.as_str() != normalised.html {
        return Err(Refusal {
            reason: ReadRefusal::ContentNotNormalisable,
            detail: "the sanitiser changed the normaliser's output, which N9 had accepted"
                .to_owned(),
        });
    }
    Ok(Settled {
        html: checked.html,
        report: normalised.report,
        inline_images: normalised.inline_images,
    })
}

/// What [`renormalise`] made of a stored body, compared with its bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// `c'` is the stored bytes: the body is at the fixed point.
    Unchanged,
    /// `c'` differs from the stored bytes.
    Changed,
    /// The body was refused ([`Refusal`]).
    Refused,
}

/// What a run does with one row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plan {
    /// Not selected: a NULL body, or a tag that verifies with the current
    /// key under the current policy over bytes at the fixed point.
    Leave,
    /// Only the policy and the tag are written; no revision.
    Retag,
    /// The body, the policy, the tag and the search text are written, with
    /// a revision and its entry.
    Rewrite,
    /// The body is refused; nothing is written, and the run reports it.
    Refuse,
}

impl Plan {
    /// The plan's name in the report: `retag`, `rewrite` or `refuse`, and
    /// `leave` for a row that is not selected.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Leave => "leave",
            Self::Retag => "retag",
            Self::Rewrite => "rewrite",
            Self::Refuse => "refuse",
        }
    }
}

/// What a run does with a row (editor.md §8.3): the row is selected when
/// `verdict` says that its tag needs rewriting, or when its body is not at
/// the fixed point; a selected body that is at the fixed point gets only a
/// new tag, one that is not gets the new body, and a refused one nothing.
///
/// - `verdict`: `integrity::verify` of the stored row.
/// - `outcome`: what [`renormalise`] made of its body. A row with
///   [`Verdict::NoBody`] has none, and its outcome is not read.
#[must_use]
pub const fn plan(verdict: Verdict, outcome: Outcome) -> Plan {
    if matches!(verdict, Verdict::NoBody) {
        return Plan::Leave;
    }
    match outcome {
        Outcome::Refused => Plan::Refuse,
        Outcome::Changed => Plan::Rewrite,
        Outcome::Unchanged if verdict.needs_retag() => Plan::Retag,
        Outcome::Unchanged => Plan::Leave,
    }
}

/// The verdict's name in the report and the entries: `current`,
/// `older_key`, `no_body`, or the reason of an unverified tag
/// (`Unverified::as_str`, such as `mismatch`).
///
/// - `verdict`: `integrity::verify` of a stored row.
#[must_use]
pub const fn verdict_name(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::NoBody => "no_body",
        Verdict::Current => "current",
        Verdict::OlderKey => "older_key",
        Verdict::Unverified(reason) => reason.as_str(),
    }
}

/// The SHA-256 of `bytes` in lowercase hex: how the entries and the report
/// name a body without holding it.
///
/// - `bytes`: a body.
#[must_use]
pub fn sha256_hex(bytes: &str) -> String {
    let mut hex = String::with_capacity(64);
    for byte in Sha256::digest(bytes.as_bytes()) {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// The rules of the normaliser that changed a body, each with its count,
/// by the rule's name (`Rule::as_str`).
///
/// - `report`: the normaliser's report of the body.
#[must_use]
pub fn rule_counts(report: &NormaliseReport) -> BTreeMap<&'static str, usize> {
    report
        .hits()
        .map(|(rule, count)| (rule.as_str(), count))
        .collect()
}

/// The removals of the sanitiser's pass in the normaliser that no step
/// planned (data-migration.md §7.1 N7), summed by the sanitiser's rule
/// (`RemovalRule::as_str`). The import stops on such a removal; this task
/// reports it and goes on (ADR 0013 §5), because the body it changes was
/// stored under a policy that is no longer the current one, or outside the
/// write service.
///
/// - `report`: the normaliser's report of the body.
#[must_use]
pub fn removal_counts(report: &NormaliseReport) -> BTreeMap<&'static str, usize> {
    let mut counts = BTreeMap::new();
    for (removal, count) in report.unplanned_removals() {
        *counts.entry(removal.rule.as_str()).or_insert(0) += count;
    }
    counts
}

/// The name of an image's alt text state in the report: `missing` for an
/// `img` without `alt`, `blank` for one whose `alt` is empty or holds only
/// white space, which the editor treats alike (editor.md §7.6,
/// `image_alt_missing`).
///
/// - `alt`: the state, as the normaliser recorded it.
#[must_use]
pub const fn alt_state_name(alt: AltState) -> &'static str {
    match alt {
        AltState::Missing => "missing",
        AltState::Blank => "blank",
    }
}

/// The `details` that a rewrite's `update` entry holds beside its changed
/// field names (ADR 0011 §5, editor.md §8.3): the task, the SHA-256 of the
/// replaced bytes, the verdict on the replaced row's tag, the policy that
/// the new body is stored under, the counts per rule of the normaliser and
/// of the unplanned removals, and how many images of the new body have no
/// alt text and how many were wider than the bound (data-migration.md
/// §7.2), which the summary lists one by one. Never a byte of either body.
///
/// - `replaced`: the bytes that the rewrite replaced.
/// - `verdict`: the verdict on the row as it was read.
/// - `report`: the normaliser's report of the body.
#[must_use]
pub fn rewrite_details(
    replaced: &str,
    verdict: Verdict,
    report: &NormaliseReport,
) -> Map<String, Value> {
    let mut details = Map::new();
    details.insert("task".to_owned(), TASK_NAME.into());
    details.insert("replaced_sha256".to_owned(), sha256_hex(replaced).into());
    details.insert("replaced_tag".to_owned(), verdict_name(verdict).into());
    details.insert("policy".to_owned(), POLICY_VERSION.into());
    details.insert("rules".to_owned(), json!(rule_counts(report)));
    details.insert("removals".to_owned(), json!(removal_counts(report)));
    details.insert(
        "images_without_alt".to_owned(),
        report.images_without_alt().len().into(),
    );
    details.insert("wide_images".to_owned(), report.wide_images().len().into());
    details
}

/// What a run did with the rows of one table.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// The rows with a body that it read, those in the trash included.
    pub read: u64,
    /// Those that it left alone ([`Plan::Leave`]).
    pub left: u64,
    /// Those whose tag alone it rewrote, or, in a dry run, would rewrite.
    pub retag: u64,
    /// Those whose body it rewrote, or, in a dry run, would rewrite.
    pub rewrite: u64,
    /// Those whose body was refused ([`Plan::Refuse`]).
    pub refused: u64,
    /// Those that changed after it read them, which it left as the change
    /// left them ([`Step::Skipped`]).
    pub skipped: u64,
}

/// What a run did with one selected row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// A dry run: nothing was written.
    Planned,
    /// The row was written; a rewrite gives the number of its revision.
    Written {
        /// The rewrite's revision number, `None` for a retag.
        revision_no: Option<i32>,
    },
    /// The row changed after the run read it, so the compare-and-set wrote
    /// nothing.
    Skipped,
    /// The body was refused; nothing was written.
    Refused,
}

/// What a run did with the rows of both tables.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Totals {
    /// The posts.
    pub posts: Counts,
    /// The pages.
    pub pages: Counts,
}

impl Totals {
    /// The counts of `entity`.
    ///
    /// - `entity`: the table.
    #[must_use]
    pub const fn of(&self, entity: ContentEntity) -> &Counts {
        match entity {
            ContentEntity::Posts => &self.posts,
            ContentEntity::Pages => &self.pages,
        }
    }

    /// Counts one row of `entity` that the run read.
    ///
    /// - `entity`: its table.
    /// - `plan`: what the run planned for it.
    /// - `step`: what it did; not read for [`Plan::Leave`].
    pub const fn count(&mut self, entity: ContentEntity, plan: Plan, step: Step) {
        let counts = match entity {
            ContentEntity::Posts => &mut self.posts,
            ContentEntity::Pages => &mut self.pages,
        };
        counts.read += 1;
        match (plan, step) {
            (Plan::Leave, _) => counts.left += 1,
            (Plan::Refuse, _) | (_, Step::Refused) => counts.refused += 1,
            (_, Step::Skipped) => counts.skipped += 1,
            (Plan::Retag, Step::Planned | Step::Written { .. }) => counts.retag += 1,
            (Plan::Rewrite, Step::Planned | Step::Written { .. }) => counts.rewrite += 1,
        }
    }

    /// Whether the run finished every row it selected: no body was refused.
    /// A row that changed after it was read is done: the change that came in
    /// between stored a body of its own, tagged by the write service.
    ///
    /// - `report`: the report directory, which the error names.
    ///
    /// # Errors
    ///
    /// [`Incomplete`] when a body was refused.
    pub fn finished(&self, report: &Path) -> Result<(), Incomplete> {
        let refused = self.posts.refused + self.pages.refused;
        if refused == 0 {
            return Ok(());
        }
        Err(Incomplete {
            refused,
            summary: report.join(SUMMARY_FILE).to_string_lossy().into_owned(),
        })
    }
}

/// A run that left refused bodies as they were: the task fails at its end,
/// after every other row, so that the operator sees it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "content_normalize: bodies refused: {refused}. They could not be brought to the fixed point \
     and were left as they are, bytes and tags; {summary:?} names each with the normaliser's or \
     the sanitiser's reason (editor.md §7.6). The other rows are done."
)]
pub struct Incomplete {
    /// How many bodies were refused.
    pub refused: u64,
    /// The summary file that lists them.
    pub summary: String,
}

/// What became of an applying run's entry for the rows of one table whose
/// tag alone it rewrote ([`retag_details`]), for the last lines of the output
/// and the summary.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RetagEntry {
    /// It was written.
    Written,
    /// None was needed: a dry run, or an applying run that rewrote no tag
    /// alone in the table.
    #[default]
    NotNeeded,
    /// It was needed, but its write failed: the table's new tags stand
    /// without it, and the run fails, naming the error.
    Failed,
}

impl RetagEntry {
    /// The state's name in the summary: `written`, `not_needed` or
    /// `failed`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Written => "written",
            Self::NotNeeded => "not_needed",
            Self::Failed => "failed",
        }
    }
}

/// What became of an applying run's entries for the rows whose tag alone it
/// rewrote, one per table (research: DECISIONS R71 (D339)); each starts as
/// [`RetagEntry::NotNeeded`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RetagEntries {
    /// The entry of the posts.
    pub posts: RetagEntry,
    /// The entry of the pages.
    pub pages: RetagEntry,
}

impl RetagEntries {
    /// What became of the entry of `entity`.
    ///
    /// - `entity`: the table.
    #[must_use]
    pub const fn of(&self, entity: ContentEntity) -> RetagEntry {
        match entity {
            ContentEntity::Posts => self.posts,
            ContentEntity::Pages => self.pages,
        }
    }

    /// Records what became of the entry of `entity`.
    ///
    /// - `entity`: the table.
    /// - `entry`: what became of its entry.
    pub const fn set(&mut self, entity: ContentEntity, entry: RetagEntry) {
        match entity {
            ContentEntity::Posts => self.posts = entry,
            ContentEntity::Pages => self.pages = entry,
        }
    }
}

/// The `details` of an applying run's entry for the rows of `entity` whose
/// tag alone it rewrote, an `update` about that table (editor.md §8.3, as
/// the maintainer answered D339, "One entry per table": research: DECISIONS
/// R71): the task, the count of the table's new tags and their policy. The
/// table is the entry's `entity_type`, as an import entry names its table
/// (data-migration.md §5.4), so the activity log's type filter finds it.
/// `None` when the run rewrote no tag alone in the table, so that a table
/// that the run did not change gets no entry and a run that changes nothing
/// writes none.
///
/// - `totals`: what the run did.
/// - `entity`: the table.
#[must_use]
pub fn retag_details(totals: &Totals, entity: ContentEntity) -> Option<Map<String, Value>> {
    let retagged = totals.of(entity).retag;
    if retagged == 0 {
        return None;
    }
    let mut details = Map::new();
    details.insert("task".to_owned(), TASK_NAME.into());
    details.insert("retagged".to_owned(), retagged.into());
    details.insert("policy".to_owned(), POLICY_VERSION.into());
    Some(details)
}

/// The start of the file names of a row's replaced bytes and diff in the
/// report directory: the table and the id, such as `posts-12`.
///
/// - `entity`: the row's table.
/// - `id`: its id.
#[must_use]
pub fn row_file_stem(entity: ContentEntity, id: i64) -> String {
    format!("{}-{id}", entity.as_str())
}

/// The two labels of a row's diff ([`diff::unified_diff`]): `posts/12
/// stored` and `posts/12 normalised`.
///
/// - `entity`: the row's table.
/// - `id`: its id.
#[must_use]
pub fn diff_labels(entity: ContentEntity, id: i64) -> (String, String) {
    let row = format!("{}/{id}", entity.as_str());
    (format!("{row} stored"), format!("{row} normalised"))
}

/// One selected row in the report: what was read, planned and done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowReport {
    /// The row's table.
    pub entity: ContentEntity,
    /// Its id.
    pub id: i64,
    /// The verdict on its tag as it was read.
    pub verdict: Verdict,
    /// What the run planned: never [`Plan::Leave`], which is not reported.
    pub plan: Plan,
    /// What it did.
    pub step: Step,
    /// The SHA-256 of the bytes it read.
    pub before_sha256: String,
    /// The SHA-256 of `c'`, `None` for a refused body.
    pub after_sha256: Option<String>,
    /// The normaliser's counts per rule ([`rule_counts`]).
    pub rules: BTreeMap<&'static str, usize>,
    /// The unplanned removals per rule ([`removal_counts`]).
    pub removals: BTreeMap<&'static str, usize>,
    /// The images of `c'` without alt text, or with a blank one, in
    /// document order, which block the body's next admin save until an
    /// editor gives them one (editor.md §7.6, `image_alt_missing`;
    /// data-migration.md §7.2). Empty for a refused body.
    pub images_without_alt: Vec<ImageWithoutAlt>,
    /// The images whose width over the bound of an image's `width` N7
    /// dropped, in document order (data-migration.md §7.2, editor.md §16
    /// item 5). Empty for a refused body.
    pub wide_images: Vec<WideImage>,
    /// Why the body was refused, for [`Plan::Refuse`].
    pub refusal: Option<Refusal>,
}

/// The first lines of a run's output: the task, the mode, the policy and
/// the report directory, and for a dry run that nothing is written to the
/// database.
///
/// - `mode`: the run's mode.
/// - `report`: its report directory.
#[must_use]
pub fn render_header(mode: Mode, report: &Path) -> String {
    let mut out = format!(
        "{TASK_NAME} {}: policy {POLICY_VERSION}; report directory {:?}\n",
        mode.as_str(),
        report.to_string_lossy()
    );
    if mode == Mode::DryRun {
        out.push_str(
            "dry run: nothing is written to the database; run it again with mode:apply to \
             write\n",
        );
    }
    out
}

/// The line of one selected row: the table and the id, the verdict on its
/// tag, and what the run did, with the diff's file for a rewrite and the
/// reason for a refused body, such as
/// `posts 12 (tag mismatch): rewritten as revision 4; diff posts-12.diff`,
/// and how many of its images have no alt text or were too wide, when any
/// (`; images without alt text: 2`), which the summary lists by position
/// and `src`: a line names no part of the body.
///
/// - `row`: the row.
#[must_use]
pub fn render_row(row: &RowReport) -> String {
    let stem = row_file_stem(row.entity, row.id);
    let what = match (row.plan, row.step) {
        (Plan::Refuse, _) | (_, Step::Refused) => {
            let (reason, detail) = row.refusal.as_ref().map_or(("unknown", ""), |refusal| {
                (refusal.reason.as_str(), refusal.detail.as_str())
            });
            format!("refused, {reason}: {detail:?}; left as it is")
        }
        (_, Step::Skipped) => {
            "skipped: it changed after it was read, and the change stands".to_owned()
        }
        (Plan::Retag, Step::Planned) => {
            "would get a new tag; its bytes are at the fixed point".to_owned()
        }
        (Plan::Retag, Step::Written { .. }) => "new tag written".to_owned(),
        (Plan::Rewrite, Step::Planned) => {
            format!("would be rewritten; diff {stem}{DIFF_SUFFIX}")
        }
        (Plan::Rewrite, Step::Written { revision_no }) => match revision_no {
            Some(number) => format!("rewritten as revision {number}; diff {stem}{DIFF_SUFFIX}"),
            None => format!("rewritten; diff {stem}{DIFF_SUFFIX}"),
        },
        (Plan::Leave, _) => "left alone".to_owned(),
    };
    let mut line = format!(
        "{} {} (tag {}): {what}",
        row.entity.as_str(),
        row.id,
        verdict_name(row.verdict)
    );
    if !row.images_without_alt.is_empty() {
        let _ = write!(
            line,
            "; images without alt text: {}",
            row.images_without_alt.len()
        );
    }
    if !row.wide_images.is_empty() {
        let _ = write!(
            line,
            "; images over the width bound: {}",
            row.wide_images.len()
        );
    }
    line.push('\n');
    line
}

/// The last lines of a run's output: the counts of each table, and what
/// became of the run's entries for the new tags, one per table.
///
/// - `mode`: the run's mode.
/// - `totals`: what it did.
/// - `entries`: what became of the entries of [`retag_details`]; in a dry
///   run, which writes none, they are not read.
#[must_use]
pub fn render_footer(mode: Mode, totals: &Totals, entries: RetagEntries) -> String {
    let mut out = String::new();
    let (retag, rewrite) = match mode {
        Mode::DryRun => ("would get a new tag", "would be rewritten"),
        Mode::Apply => ("got a new tag", "were rewritten"),
    };
    for entity in ContentEntity::ALL {
        let counts = totals.of(entity);
        let _ = writeln!(
            out,
            "{}: {} read, {} left alone, {} {retag}, {} {rewrite}, {} refused, {} skipped",
            entity.as_str(),
            counts.read,
            counts.left,
            counts.retag,
            counts.rewrite,
            counts.refused,
            counts.skipped,
        );
    }
    if mode == Mode::DryRun {
        out.push_str("nothing was written to the database\n");
        return out;
    }
    if entries == RetagEntries::default() {
        out.push_str("no tag alone was rewritten, so no entry counts them\n");
        return out;
    }
    // One line for both tables, each with what became of its entry, so that
    // the footer is three lines whatever happened.
    let states: Vec<String> = ContentEntity::ALL
        .into_iter()
        .map(|entity| {
            let state = match entries.of(entity) {
                RetagEntry::Written => "written",
                RetagEntry::NotNeeded => "none needed",
                RetagEntry::Failed => "could not be written, the error below says why",
            };
            format!("{} {state}", entity.as_str())
        })
        .collect();
    let _ = writeln!(
        out,
        "the activity entries that count the new tags, one per table: {}",
        states.join("; ")
    );
    out
}

/// The summary that a run writes last into its report directory, as
/// pretty-printed JSON with a final line feed: the task, the mode, the
/// policy, the start, whether the run went through every row, the counts per
/// table, what became of its entry for the new tags of each table
/// ([`RetagEntry::as_str`]), and every selected row with its verdict, plan,
/// step, hashes, counts,
/// images without alt text and wide images (data-migration.md §7.2), and
/// refusal.
///
/// - `run`: what the run was and did.
#[must_use]
pub fn summary_json(run: &RunSummary<'_>) -> String {
    let counts = |counts: &Counts| {
        json!({
            "read": counts.read,
            "left": counts.left,
            "retag": counts.retag,
            "rewrite": counts.rewrite,
            "refused": counts.refused,
            "skipped": counts.skipped,
        })
    };
    let rows: Vec<Value> = run.rows.iter().map(row_json).collect();
    let summary = json!({
        "task": TASK_NAME,
        "mode": run.mode.as_str(),
        "policy": POLICY_VERSION,
        "started_at": run.started_at.to_rfc3339_opts(SecondsFormat::AutoSi, true),
        "complete": run.complete,
        "totals": {
            ContentEntity::Posts.as_str(): counts(&run.totals.posts),
            ContentEntity::Pages.as_str(): counts(&run.totals.pages),
        },
        "retag_entries": {
            ContentEntity::Posts.as_str(): run.retag_entries.posts.as_str(),
            ContentEntity::Pages.as_str(): run.retag_entries.pages.as_str(),
        },
        "rows": rows,
    });
    let mut text = serde_json::to_string_pretty(&summary).unwrap_or_default();
    text.push('\n');
    text
}

/// A run for [`summary_json`].
#[derive(Debug, Clone, Copy)]
pub struct RunSummary<'a> {
    /// The run's mode.
    pub mode: Mode,
    /// Its start on the app clock.
    pub started_at: DateTime<Utc>,
    /// Whether it went through every row: `false` after an error stopped it.
    pub complete: bool,
    /// What it did.
    pub totals: &'a Totals,
    /// What became of its entries for the new tags, one per table.
    pub retag_entries: RetagEntries,
    /// Every selected row, in the order it read them.
    pub rows: &'a [RowReport],
}

/// One row of [`summary_json`].
///
/// - `row`: the row.
fn row_json(row: &RowReport) -> Value {
    let (step, revision_no) = match row.step {
        Step::Planned => ("planned", None),
        Step::Written { revision_no } => ("written", revision_no),
        Step::Skipped => ("skipped", None),
        Step::Refused => ("refused", None),
    };
    let file_stem = row_file_stem(row.entity, row.id);
    let files = (row.plan == Plan::Rewrite).then(|| {
        json!({
            "before": format!("{file_stem}{BEFORE_SUFFIX}"),
            "diff": format!("{file_stem}{DIFF_SUFFIX}"),
        })
    });
    // Each image by its place among the body's images, from 1, as the
    // editor counts them, and its `src` as the normaliser shows it (a
    // `data:` URL cut after its header): what an editor needs to find it.
    let images_without_alt: Vec<Value> = row
        .images_without_alt
        .iter()
        .map(|image| {
            json!({
                "position": image.position,
                "src": image.src,
                "alt": alt_state_name(image.alt),
            })
        })
        .collect();
    let wide_images: Vec<Value> = row
        .wide_images
        .iter()
        .map(|image| {
            json!({
                "position": image.position,
                "src": image.src,
                "width_px": width_px(image),
            })
        })
        .collect();
    json!({
        "entity": row.entity.as_str(),
        "id": row.id,
        "tag": verdict_name(row.verdict),
        "plan": row.plan.as_str(),
        "step": step,
        "revision_no": revision_no,
        "before_sha256": row.before_sha256,
        "after_sha256": row.after_sha256,
        "rules": row.rules,
        "removals": row.removals,
        "images_without_alt": images_without_alt,
        "wide_images": wide_images,
        "refusal": row.refusal.as_ref().map(|refusal| json!({
            "reason": refusal.reason.as_str(),
            "detail": refusal.detail,
        })),
        "files": files,
    })
}

/// The width of a wide image in px as a JSON number, with the two decimals
/// at most that N5b read: `2400` or `2400.5`.
///
/// - `image`: the image.
#[must_use]
pub fn width_px(image: &WideImage) -> Value {
    let hundredths = image.width.hundredths();
    if hundredths.is_multiple_of(100) {
        json!(hundredths / 100)
    } else {
        // Exact enough: a `u32` of hundredths fits an `f64`, and serde_json
        // writes the shortest form that reads back as the same number.
        json!(f64::from(hundredths) / 100.0)
    }
}

/// The line that a run prints when another run holds the task lock.
pub const SKIPPED_RUN: &str =
    "content_normalize: skipped: another run holds the task lock; nothing was read or written\n";

#[cfg(test)]
mod tests {
    use std::sync::LazyLock;

    use chrono::TimeZone as _;
    use proptest::prelude::*;

    use super::*;
    use crate::domain::{
        normalise::{InlineImageFolder, normalise},
        rich_text::{
            SanitizePolicy,
            css::values::Hundredths,
            integrity::{ContentEntity, Unverified},
        },
    };

    /// The sanitiser of content-v1, built once for the tests.
    static SANITIZER: LazyLock<Sanitizer> =
        LazyLock::new(|| Sanitizer::new(SanitizePolicy::content_v1()).expect("a valid policy"));

    /// A fixed start of a run.
    fn start() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 20, 21, 5, 3)
            .single()
            .expect("a valid instant")
            + chrono::TimeDelta::milliseconds(123)
    }

    /// The arguments `tokens`, as Loco reads them (the last of two equal keys
    /// kept) and as they were typed.
    fn arguments(tokens: &[&str]) -> (BTreeMap<String, String>, Vec<String>) {
        let given: Vec<String> = tokens.iter().map(|token| (*token).to_owned()).collect();
        let map = given
            .iter()
            .filter_map(|token| token.split_once(':'))
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .collect();
        (map, given)
    }

    /// [`NormalizeOptions::from_arguments`] of `tokens`.
    fn read(tokens: &[&str]) -> Result<NormalizeOptions, ArgumentError> {
        let (map, given) = arguments(tokens);
        NormalizeOptions::from_arguments(&map, &given)
    }

    /// Every verdict that `verify` can give.
    fn verdicts() -> Vec<Verdict> {
        let mut all = vec![Verdict::NoBody, Verdict::Current, Verdict::OlderKey];
        all.extend(Unverified::ALL.map(Verdict::Unverified));
        all
    }

    fn any_verdict() -> impl Strategy<Value = Verdict> {
        proptest::sample::select(verdicts())
    }

    fn any_entity() -> impl Strategy<Value = ContentEntity> {
        proptest::sample::select(ContentEntity::ALL.to_vec())
    }

    fn any_counts() -> impl Strategy<Value = Counts> {
        (
            0..1000_u64,
            0..1000_u64,
            0..1000_u64,
            0..1000_u64,
            0..1000_u64,
            0..1000_u64,
        )
            .prop_map(|(read, left, retag, rewrite, refused, skipped)| Counts {
                read,
                left,
                retag,
                rewrite,
                refused,
                skipped,
            })
    }

    fn any_totals() -> impl Strategy<Value = Totals> {
        (any_counts(), any_counts()).prop_map(|(posts, pages)| Totals { posts, pages })
    }

    fn any_step() -> impl Strategy<Value = Step> {
        prop_oneof![
            Just(Step::Planned),
            proptest::option::of(1..100_i32).prop_map(|revision_no| Step::Written { revision_no }),
            Just(Step::Skipped),
            Just(Step::Refused),
        ]
    }

    fn any_image_without_alt() -> impl Strategy<Value = ImageWithoutAlt> {
        (
            1..50_usize,
            proptest::option::of("\\PC{0,20}"),
            proptest::sample::select(vec![AltState::Missing, AltState::Blank]),
        )
            .prop_map(|(position, src, alt)| ImageWithoutAlt { position, src, alt })
    }

    fn any_wide_image() -> impl Strategy<Value = WideImage> {
        (1..50_usize, "\\PC{0,20}", 200_001..1_000_000_u32).prop_map(|(position, src, width)| {
            WideImage {
                position,
                src,
                width: Hundredths::from_hundredths(width),
            }
        })
    }

    fn any_row() -> impl Strategy<Value = RowReport> {
        (
            any_entity(),
            any::<i64>(),
            any_verdict(),
            proptest::sample::select(vec![Plan::Retag, Plan::Rewrite, Plan::Refuse]),
            any_step(),
            "\\PC{0,40}",
            proptest::collection::vec(any_image_without_alt(), 0..3),
            proptest::collection::vec(any_wide_image(), 0..3),
        )
            .prop_map(
                |(entity, id, verdict, plan, step, detail, images_without_alt, wide_images)| {
                    let refused = plan == Plan::Refuse;
                    RowReport {
                        entity,
                        id,
                        verdict,
                        plan,
                        step,
                        before_sha256: sha256_hex("before"),
                        after_sha256: (!refused).then(|| sha256_hex("after")),
                        rules: BTreeMap::from([("b_to_strong", 1)]),
                        removals: BTreeMap::new(),
                        images_without_alt: if refused {
                            Vec::new()
                        } else {
                            images_without_alt
                        },
                        wide_images: if refused { Vec::new() } else { wide_images },
                        refusal: refused.then_some(Refusal {
                            reason: ReadRefusal::ContentTooDeep,
                            detail,
                        }),
                    }
                },
            )
    }

    fn any_retag_entry() -> impl Strategy<Value = RetagEntry> {
        proptest::sample::select(vec![
            RetagEntry::Written,
            RetagEntry::NotNeeded,
            RetagEntry::Failed,
        ])
    }

    fn any_retag_entries() -> impl Strategy<Value = RetagEntries> {
        (any_retag_entry(), any_retag_entry())
            .prop_map(|(posts, pages)| RetagEntries { posts, pages })
    }

    /// A row of [`Plan::Rewrite`] written as revision 2, with no finding.
    fn rewritten_row(entity: ContentEntity, id: i64) -> RowReport {
        RowReport {
            entity,
            id,
            verdict: Verdict::OlderKey,
            plan: Plan::Rewrite,
            step: Step::Written {
                revision_no: Some(2),
            },
            before_sha256: sha256_hex("a"),
            after_sha256: Some(sha256_hex("b")),
            rules: BTreeMap::from([("b_to_strong", 1)]),
            removals: BTreeMap::new(),
            images_without_alt: Vec::new(),
            wide_images: Vec::new(),
            refusal: None,
        }
    }

    #[test]
    fn the_modes_are_named_as_their_argument_values() {
        assert_eq!(Mode::DryRun.as_str(), "dry-run");
        assert_eq!(Mode::Apply.as_str(), "apply");
    }

    #[test]
    fn a_run_is_a_dry_run_by_default_and_always_names_its_report() {
        assert_eq!(
            read(&["report:/srv/reports/run-1"]),
            Ok(NormalizeOptions {
                mode: Mode::DryRun,
                report: PathBuf::from("/srv/reports/run-1"),
            })
        );
        assert_eq!(
            read(&[
                "mode:apply",
                "report:/data/backend3/content_normalize/run-2"
            ]),
            Ok(NormalizeOptions {
                mode: Mode::Apply,
                report: PathBuf::from("/data/backend3/content_normalize/run-2"),
            })
        );
        // No report directory of its own: the operator names it (research:
        // DECISIONS R71 (D337)), whatever the mode.
        for tokens in [&[][..], &["mode:dry-run"], &["mode:apply"]] {
            assert_eq!(
                read(tokens),
                Err(ArgumentError::ReportMissing),
                "{tokens:?}"
            );
        }
        assert_eq!(ARGUMENTS, [MODE, REPORT]);
    }

    #[test]
    fn every_refusal_names_its_argument_and_says_that_nothing_was_done() {
        let cases: [(&[&str], ArgumentError, &str); 9] = [
            (
                &["mode:apply", "apply:yes"],
                ArgumentError::Unknown {
                    name: "apply".to_owned(),
                },
                "\"apply\"",
            ),
            (
                &["mode:dry-run", "mode:apply"],
                ArgumentError::Repeated { name: MODE },
                "`mode` is given more than once",
            ),
            (
                &["report:/a", "report:/b"],
                ArgumentError::Repeated { name: REPORT },
                "`report` is given more than once",
            ),
            // Both repeated, `report` first: `mode` is named, the first key
            // of the usage line.
            (
                &["report:/a", "report:/b", "mode:apply", "mode:apply"],
                ArgumentError::Repeated { name: MODE },
                "`mode` is given more than once",
            ),
            (
                &["mode:", "report:/a"],
                ArgumentError::Empty { name: MODE },
                "`mode` has no value",
            ),
            (
                &["report:"],
                ArgumentError::Empty { name: REPORT },
                "`report` has no value",
            ),
            (
                &["mode:Apply"],
                ArgumentError::Mode {
                    value: "Apply".to_owned(),
                },
                "not \"Apply\"",
            ),
            (
                &["mode:apply"],
                ArgumentError::ReportMissing,
                "the argument `report` is missing",
            ),
            (
                &["report:reports/run-1"],
                ArgumentError::ReportPath {
                    value: "reports/run-1".to_owned(),
                },
                "must be an absolute path",
            ),
        ];
        for (tokens, error, words) in cases {
            assert_eq!(read(tokens), Err(error.clone()), "{tokens:?}");
            let message = error.to_string();
            assert!(message.contains(words), "{message}");
            assert!(message.contains(USAGE), "{message}");
            assert!(
                message.ends_with("Nothing was read or written."),
                "{message}"
            );
        }
        for path in ["/srv/../data/app/public", "/srv/reports/.."] {
            assert!(
                matches!(
                    read(&[&format!("report:{path}")]),
                    Err(ArgumentError::ReportPath { .. })
                ),
                "{path}"
            );
        }
    }

    #[test]
    fn a_report_inside_the_media_root_is_refused_and_a_sibling_is_not() {
        let root = Path::new("/data/app/public");
        assert!(check_report_outside_media_root(Path::new("/srv/reports/x"), root).is_ok());
        assert!(
            check_report_outside_media_root(Path::new("/data/app/public-reports"), root).is_ok()
        );
        assert!(check_report_outside_media_root(Path::new("/data/app"), root).is_ok());
        for inside in ["/data/app/public", "/data/app/public/uploads/run-1"] {
            let error = check_report_outside_media_root(Path::new(inside), root)
                .expect_err("inside the root");
            let message = error.to_string();
            assert!(message.contains("settings.media.root"), "{message}");
            assert!(message.contains("/storage"), "{message}");
            assert!(
                message.ends_with("Nothing was read or written."),
                "{message}"
            );
        }
    }

    #[test]
    fn a_body_at_the_fixed_point_comes_back_as_it_is() {
        let settled = renormalise("<p>Árvíztűrő <strong>tükörfúrógép</strong></p>", &SANITIZER)
            .expect("a small body");
        assert_eq!(
            settled.html.as_str(),
            "<p>Árvíztűrő <strong>tükörfúrógép</strong></p>"
        );
        assert!(rule_counts(&settled.report).is_empty());
        let empty = renormalise("", &SANITIZER).expect("the empty body");
        assert_eq!(empty.html.as_str(), "");
    }

    #[test]
    fn a_body_off_the_fixed_point_comes_back_normalised_with_its_rules() {
        let settled = renormalise("<p><b>vastag</b></p>", &SANITIZER).expect("a small body");
        assert_eq!(settled.html.as_str(), "<p><strong>vastag</strong></p>");
        assert_eq!(
            rule_counts(&settled.report),
            BTreeMap::from([("b_to_strong", 1)])
        );
    }

    #[test]
    fn an_unplanned_removal_is_counted_by_the_sanitiser_s_rule() {
        let settled =
            renormalise(r#"<p class="régi">szöveg</p>"#, &SANITIZER).expect("a small body");
        assert_eq!(settled.html.as_str(), "<p>szöveg</p>");
        assert_eq!(
            removal_counts(&settled.report),
            BTreeMap::from([("attribute_not_allowed", 1)])
        );
    }

    #[test]
    fn a_body_that_nests_too_deep_is_refused_with_the_read_path_s_reason() {
        let body = format!(
            "{}x{}",
            "<blockquote>".repeat(300),
            "</blockquote>".repeat(300)
        );
        let refusal = renormalise(&body, &SANITIZER).expect_err("too deep");
        assert_eq!(refusal.reason, ReadRefusal::ContentTooDeep);
        assert!(
            !refusal.detail.contains("<blockquote>"),
            "{}",
            refusal.detail
        );
    }

    #[test]
    fn only_a_body_with_a_folder_gives_its_inline_images_to_the_caller() {
        // The header of a GIF of 2×1 px, which is all that N4 reads.
        let body = r#"<p><img src="data:image/gif;base64,R0lGODlhAgABAAAAAA=="></p>"#;
        // The task that maintains stored bodies writes no files, so it says
        // what to do instead of planning one.
        let refusal = renormalise(body, &SANITIZER).expect_err("no folder");
        assert_eq!(refusal.reason, ReadRefusal::ContentNotNormalisable);
        assert!(refusal.detail.contains("`data:` address"), "{refusal:?}");
        assert!(!refusal.detail.contains("R0lGOD"), "{refusal:?}");

        let folder = InlineImageFolder::new(ContentEntity::Pages, 50);
        let settled = renormalise_with_images(body, &SANITIZER, InlineImages::PlannedIn(folder))
            .expect("a folder");
        assert_eq!(settled.inline_images.len(), 1);
        assert_eq!(
            settled.inline_images[0].path,
            "uploads/pages/50/inline-1.gif"
        );
        assert!(
            settled
                .html
                .as_str()
                .contains(r#"src="/storage/uploads/pages/50/inline-1.gif""#),
            "{}",
            settled.html.as_str()
        );
    }

    #[test]
    fn the_plan_follows_editor_md_8_3_for_every_verdict_and_outcome() {
        for verdict in verdicts() {
            for outcome in [Outcome::Unchanged, Outcome::Changed, Outcome::Refused] {
                let expected = match (verdict, outcome) {
                    (Verdict::NoBody, _) | (Verdict::Current, Outcome::Unchanged) => Plan::Leave,
                    (_, Outcome::Refused) => Plan::Refuse,
                    (_, Outcome::Changed) => Plan::Rewrite,
                    (Verdict::OlderKey | Verdict::Unverified(_), Outcome::Unchanged) => Plan::Retag,
                };
                assert_eq!(plan(verdict, outcome), expected, "{verdict:?} {outcome:?}");
            }
        }
    }

    #[test]
    fn the_plans_and_verdicts_have_their_names() {
        assert_eq!(
            [Plan::Leave, Plan::Retag, Plan::Rewrite, Plan::Refuse].map(Plan::as_str),
            ["leave", "retag", "rewrite", "refuse"]
        );
        assert_eq!(
            verdicts().into_iter().map(verdict_name).collect::<Vec<_>>(),
            [
                "no_body",
                "current",
                "older_key",
                "missing_tag",
                "missing_policy",
                "malformed_tag",
                "unknown_key",
                "mismatch",
                "older_policy"
            ]
        );
    }

    #[test]
    fn the_hash_is_the_sha_256_in_lowercase_hex() {
        assert_eq!(
            sha256_hex(""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn a_rewrite_s_details_hold_the_hash_and_the_counts_but_no_body() {
        let replaced = r#"<p class="régi"><b>titkos</b></p>"#;
        let settled = renormalise(replaced, &SANITIZER).expect("a small body");
        let details = rewrite_details(
            replaced,
            Verdict::Unverified(Unverified::Mismatch),
            &settled.report,
        );
        assert_eq!(
            Value::Object(details.clone()),
            json!({
                "task": "content_normalize",
                "replaced_sha256": sha256_hex(replaced),
                "replaced_tag": "mismatch",
                "policy": POLICY_VERSION,
                "rules": {"b_to_strong": 1},
                "removals": {"attribute_not_allowed": 1},
                "images_without_alt": 0,
                "wide_images": 0,
            })
        );
        let text = Value::Object(details).to_string();
        assert!(!text.contains("titkos"), "{text}");
        assert!(!text.contains("régi"), "{text}");
    }

    #[test]
    fn the_alt_states_have_their_names() {
        assert_eq!(
            [AltState::Missing, AltState::Blank].map(alt_state_name),
            ["missing", "blank"]
        );
    }

    #[test]
    fn the_images_without_alt_and_the_wide_ones_are_counted_and_listed() {
        // An image without alt, one with a blank alt and one wider than the
        // bound (tests/fixtures/normalise's alt-missing-and-blank and
        // n5b-image-width-over-bound), invented paths.
        let body = concat!(
            r#"<p><img src="/storage/uploads/posts/12/a.jpg"></p>"#,
            r#"<p><img src="/storage/uploads/posts/12/b.jpg" alt=" "></p>"#,
            r#"<p><img alt="Panoráma" src="/storage/uploads/posts/31/panorama.jpg" "#,
            r#"style="height:600px; width:2400.5px" /></p>"#,
        );
        let settled = renormalise(body, &SANITIZER).expect("a small body");
        let details = rewrite_details(body, Verdict::Current, &settled.report);
        assert_eq!(details["images_without_alt"], 2);
        assert_eq!(details["wide_images"], 1);
        let row = RowReport {
            images_without_alt: settled.report.images_without_alt().to_vec(),
            wide_images: settled.report.wide_images().to_vec(),
            ..rewritten_row(ContentEntity::Posts, 31)
        };
        let line = render_row(&row);
        assert!(
            line.ends_with("; images without alt text: 2; images over the width bound: 1\n"),
            "{line}"
        );
        assert!(!line.contains("/storage"), "{line}");
        let summary: Value = serde_json::from_str(&summary_json(&RunSummary {
            mode: Mode::DryRun,
            started_at: start(),
            complete: true,
            totals: &Totals::default(),
            retag_entries: RetagEntries::default(),
            rows: std::slice::from_ref(&row),
        }))
        .expect("JSON");
        assert_eq!(
            summary["rows"][0]["images_without_alt"],
            json!([
                {"position": 1, "src": "/storage/uploads/posts/12/a.jpg", "alt": "missing"},
                {"position": 2, "src": "/storage/uploads/posts/12/b.jpg", "alt": "blank"},
            ])
        );
        assert_eq!(
            summary["rows"][0]["wide_images"],
            json!([{
                "position": 3,
                "src": "/storage/uploads/posts/31/panorama.jpg",
                "width_px": 2400.5,
            }])
        );
    }

    #[test]
    fn a_whole_width_is_a_json_integer() {
        let image = |hundredths| WideImage {
            position: 1,
            src: "/storage/uploads/a.jpg".to_owned(),
            width: Hundredths::from_hundredths(hundredths),
        };
        assert_eq!(width_px(&image(240_000)), json!(2400));
        assert_eq!(width_px(&image(240_050)), json!(2400.5));
        assert_eq!(width_px(&image(200_001)), json!(2000.01));
    }

    #[test]
    fn the_retag_entry_states_have_their_names() {
        assert_eq!(
            [
                RetagEntry::Written,
                RetagEntry::NotNeeded,
                RetagEntry::Failed
            ]
            .map(RetagEntry::as_str),
            ["written", "not_needed", "failed"]
        );
        // Each table's entry starts as not needed and is set on its own.
        let mut entries = RetagEntries::default();
        assert_eq!(
            ContentEntity::ALL.map(|entity| entries.of(entity)),
            [RetagEntry::NotNeeded; 2]
        );
        entries.set(ContentEntity::Pages, RetagEntry::Failed);
        assert_eq!(entries.of(ContentEntity::Pages), RetagEntry::Failed);
        assert_eq!(entries.of(ContentEntity::Posts), RetagEntry::NotNeeded);
        entries.set(ContentEntity::Posts, RetagEntry::Written);
        assert_eq!(
            entries,
            RetagEntries {
                posts: RetagEntry::Written,
                pages: RetagEntry::Failed,
            }
        );
    }

    #[test]
    fn every_row_is_counted_once_by_its_plan_and_step() {
        let cases = [
            (
                Plan::Leave,
                Step::Planned,
                Counts {
                    left: 1,
                    ..Counts::default()
                },
            ),
            (
                Plan::Retag,
                Step::Planned,
                Counts {
                    retag: 1,
                    ..Counts::default()
                },
            ),
            (
                Plan::Retag,
                Step::Written { revision_no: None },
                Counts {
                    retag: 1,
                    ..Counts::default()
                },
            ),
            (
                Plan::Retag,
                Step::Skipped,
                Counts {
                    skipped: 1,
                    ..Counts::default()
                },
            ),
            (
                Plan::Rewrite,
                Step::Planned,
                Counts {
                    rewrite: 1,
                    ..Counts::default()
                },
            ),
            (
                Plan::Rewrite,
                Step::Written {
                    revision_no: Some(3),
                },
                Counts {
                    rewrite: 1,
                    ..Counts::default()
                },
            ),
            (
                Plan::Rewrite,
                Step::Skipped,
                Counts {
                    skipped: 1,
                    ..Counts::default()
                },
            ),
            (
                Plan::Refuse,
                Step::Refused,
                Counts {
                    refused: 1,
                    ..Counts::default()
                },
            ),
            (
                Plan::Rewrite,
                Step::Refused,
                Counts {
                    refused: 1,
                    ..Counts::default()
                },
            ),
        ];
        for entity in ContentEntity::ALL {
            for (plan, step, expected) in cases {
                let mut totals = Totals::default();
                totals.count(entity, plan, step);
                let expected = Counts {
                    read: 1,
                    ..expected
                };
                assert_eq!(*totals.of(entity), expected, "{entity:?} {plan:?} {step:?}");
                let other = ContentEntity::ALL
                    .into_iter()
                    .find(|other| *other != entity)
                    .expect("two tables");
                assert_eq!(*totals.of(other), Counts::default());
            }
        }
    }

    #[test]
    fn only_a_table_with_new_tags_alone_has_details_for_its_entry() {
        for entity in ContentEntity::ALL {
            assert_eq!(retag_details(&Totals::default(), entity), None);
        }
        let rewrites_only = Totals {
            posts: Counts {
                read: 3,
                rewrite: 2,
                ..Counts::default()
            },
            ..Totals::default()
        };
        assert_eq!(retag_details(&rewrites_only, ContentEntity::Posts), None);
        let totals = Totals {
            posts: Counts {
                read: 5,
                retag: 2,
                ..Counts::default()
            },
            pages: Counts {
                read: 1,
                retag: 1,
                ..Counts::default()
            },
        };
        // One entry per table, each with its own count (research: DECISIONS
        // R71 (D339)); the table is the entry's type, not a member here.
        assert_eq!(
            retag_details(&totals, ContentEntity::Posts).map(Value::Object),
            Some(json!({
                "task": "content_normalize",
                "retagged": 2,
                "policy": POLICY_VERSION,
            }))
        );
        assert_eq!(
            retag_details(&totals, ContentEntity::Pages).map(Value::Object),
            Some(json!({
                "task": "content_normalize",
                "retagged": 1,
                "policy": POLICY_VERSION,
            }))
        );
        // A table without a new tag alone gets no entry beside one that has.
        let posts_only = Totals {
            pages: Counts::default(),
            ..totals
        };
        assert!(retag_details(&posts_only, ContentEntity::Posts).is_some());
        assert_eq!(retag_details(&posts_only, ContentEntity::Pages), None);
    }

    #[test]
    fn a_run_with_a_refused_body_is_incomplete_and_names_its_summary() {
        let report = Path::new("/srv/reports/run-1");
        assert_eq!(Totals::default().finished(report), Ok(()));
        let skipped = Totals {
            pages: Counts {
                read: 1,
                skipped: 1,
                ..Counts::default()
            },
            ..Totals::default()
        };
        assert_eq!(skipped.finished(report), Ok(()));
        let refused = Totals {
            posts: Counts {
                read: 2,
                refused: 1,
                ..Counts::default()
            },
            pages: Counts {
                read: 1,
                refused: 1,
                ..Counts::default()
            },
        };
        let error = refused.finished(report).expect_err("two refused bodies");
        assert_eq!(error.refused, 2);
        let message = error.to_string();
        assert!(message.contains("bodies refused: 2"), "{message}");
        assert!(
            message.contains("\"/srv/reports/run-1/summary.json\""),
            "{message}"
        );
    }

    #[test]
    fn a_row_s_files_and_diff_name_its_table_and_id() {
        assert_eq!(row_file_stem(ContentEntity::Posts, 12), "posts-12");
        assert_eq!(row_file_stem(ContentEntity::Pages, 3), "pages-3");
        assert_eq!(
            diff_labels(ContentEntity::Posts, 12),
            (
                "posts/12 stored".to_owned(),
                "posts/12 normalised".to_owned()
            )
        );
    }

    #[test]
    fn the_output_names_the_mode_the_rows_and_the_counts() {
        let report = Path::new("/srv/reports/run-1");
        assert_eq!(
            render_header(Mode::Apply, report),
            format!(
                "content_normalize apply: policy {POLICY_VERSION}; report directory \
                 \"/srv/reports/run-1\"\n"
            )
        );
        assert!(render_header(Mode::DryRun, report).contains("dry run: nothing is written"));
        let row = |plan, step| RowReport {
            entity: ContentEntity::Posts,
            id: 12,
            verdict: Verdict::Unverified(Unverified::Mismatch),
            plan,
            step,
            before_sha256: sha256_hex("a"),
            after_sha256: Some(sha256_hex("b")),
            rules: BTreeMap::new(),
            removals: BTreeMap::new(),
            images_without_alt: Vec::new(),
            wide_images: Vec::new(),
            refusal: None,
        };
        let lines = [
            (Plan::Retag, Step::Planned, "would get a new tag"),
            (
                Plan::Retag,
                Step::Written { revision_no: None },
                "new tag written",
            ),
            (
                Plan::Rewrite,
                Step::Planned,
                "would be rewritten; diff posts-12.diff",
            ),
            (
                Plan::Rewrite,
                Step::Written {
                    revision_no: Some(4),
                },
                "rewritten as revision 4; diff posts-12.diff",
            ),
            (
                Plan::Rewrite,
                Step::Skipped,
                "skipped: it changed after it was read",
            ),
        ];
        for (plan, step, words) in lines {
            let line = render_row(&row(plan, step));
            assert!(line.starts_with("posts 12 (tag mismatch): "), "{line}");
            assert!(line.contains(words), "{line}");
            assert!(line.ends_with('\n'), "{line}");
        }
        let refused = RowReport {
            plan: Plan::Refuse,
            step: Step::Refused,
            after_sha256: None,
            refusal: Some(Refusal {
                reason: ReadRefusal::ContentTooDeep,
                detail: "too deep\u{1b}[2J".to_owned(),
            }),
            ..row(Plan::Refuse, Step::Refused)
        };
        let line = render_row(&refused);
        assert!(
            line.contains("refused, content_too_deep: \"too deep\\u{1b}[2J\""),
            "{line}"
        );
        assert!(SKIPPED_RUN.starts_with("content_normalize: skipped: "));
        assert!(SKIPPED_RUN.ends_with('\n'));
    }

    #[test]
    fn the_footer_counts_the_rows_and_says_what_became_of_each_entry() {
        let totals = Totals {
            posts: Counts {
                read: 4,
                left: 1,
                retag: 1,
                rewrite: 1,
                refused: 0,
                skipped: 1,
            },
            ..Totals::default()
        };
        let posts_written = RetagEntries {
            posts: RetagEntry::Written,
            pages: RetagEntry::NotNeeded,
        };
        assert_eq!(
            render_footer(Mode::Apply, &totals, posts_written),
            "posts: 4 read, 1 left alone, 1 got a new tag, 1 were rewritten, 0 refused, 1 \
             skipped\npages: 0 read, 0 left alone, 0 got a new tag, 0 were rewritten, 0 refused, \
             0 skipped\nthe activity entries that count the new tags, one per table: posts \
             written; pages none needed\n"
        );
        assert!(
            render_footer(Mode::Apply, &Totals::default(), RetagEntries::default())
                .ends_with("no tag alone was rewritten, so no entry counts them\n")
        );
        // The tags written stand without their entry: the footer never says
        // that none was rewritten, and names the table whose entry failed.
        let failed = render_footer(
            Mode::Apply,
            &totals,
            RetagEntries {
                posts: RetagEntry::Written,
                pages: RetagEntry::Failed,
            },
        );
        assert!(
            failed.ends_with(
                "one per table: posts written; pages could not be written, the error below says \
                 why\n"
            ),
            "{failed}"
        );
        assert!(failed.contains("1 got a new tag"), "{failed}");
        assert!(!failed.contains("no tag alone"), "{failed}");
        for posts in [
            RetagEntry::Written,
            RetagEntry::NotNeeded,
            RetagEntry::Failed,
        ] {
            let entries = RetagEntries {
                posts,
                pages: RetagEntry::NotNeeded,
            };
            assert!(
                render_footer(Mode::DryRun, &totals, entries)
                    .ends_with("nothing was written to the database\n")
            );
        }
    }

    #[test]
    fn the_summary_lists_the_run_and_every_selected_row() {
        let rows = [rewritten_row(ContentEntity::Pages, 3)];
        let totals = Totals {
            pages: Counts {
                read: 1,
                rewrite: 1,
                ..Counts::default()
            },
            ..Totals::default()
        };
        let text = summary_json(&RunSummary {
            mode: Mode::Apply,
            started_at: start(),
            complete: true,
            totals: &totals,
            retag_entries: RetagEntries {
                posts: RetagEntry::NotNeeded,
                pages: RetagEntry::Written,
            },
            rows: &rows,
        });
        assert!(text.ends_with("}\n"));
        let summary: Value = serde_json::from_str(&text).expect("JSON");
        assert_eq!(
            summary,
            json!({
                "task": "content_normalize",
                "mode": "apply",
                "policy": POLICY_VERSION,
                "started_at": "2026-12-20T21:05:03.123Z",
                "complete": true,
                "totals": {
                    "posts": {"read": 0, "left": 0, "retag": 0, "rewrite": 0, "refused": 0, "skipped": 0},
                    "pages": {"read": 1, "left": 0, "retag": 0, "rewrite": 1, "refused": 0, "skipped": 0},
                },
                "retag_entries": {"posts": "not_needed", "pages": "written"},
                "rows": [{
                    "entity": "pages",
                    "id": 3,
                    "tag": "older_key",
                    "plan": "rewrite",
                    "step": "written",
                    "revision_no": 2,
                    "before_sha256": sha256_hex("a"),
                    "after_sha256": sha256_hex("b"),
                    "rules": {"b_to_strong": 1},
                    "removals": {},
                    "images_without_alt": [],
                    "wide_images": [],
                    "refusal": null,
                    "files": {"before": "pages-3.before.html", "diff": "pages-3.diff"},
                }],
            })
        );
    }

    proptest! {
        #[test]
        fn any_other_key_is_refused_by_name(name in "[a-z_]{1,12}", value in "[a-z0-9/]{0,12}") {
            prop_assume!(name != MODE && name != REPORT);
            let token = format!("{name}:{value}");
            prop_assert_eq!(read(&[&token]), Err(ArgumentError::Unknown { name }));
        }

        #[test]
        fn a_plain_absolute_report_is_taken_as_it_is(
            parts in proptest::collection::vec("[a-zA-Z0-9_-]{1,8}", 1..5),
            apply in any::<bool>(),
        ) {
            let path = format!("/{}", parts.join("/"));
            let mode = if apply { "mode:apply" } else { "mode:dry-run" };
            let options = read(&[mode, &format!("report:{path}")]).expect("valid arguments");
            prop_assert_eq!(options.report, PathBuf::from(&path));
            prop_assert_eq!(options.mode, if apply { Mode::Apply } else { Mode::DryRun });
        }

        #[test]
        fn any_other_mode_is_refused_with_its_value(value in "\\PC{1,12}") {
            prop_assume!(value != DRY_RUN && value != APPLY);
            let token = format!("mode:{value}");
            prop_assert_eq!(read(&[&token]), Err(ArgumentError::Mode { value }));
        }

        #[test]
        fn a_run_without_a_report_is_refused_whatever_its_mode(
            mode in proptest::option::of(proptest::sample::select(vec![DRY_RUN, APPLY])),
        ) {
            let token = mode.map(|mode| format!("mode:{mode}"));
            let tokens: Vec<&str> = token.iter().map(String::as_str).collect();
            prop_assert_eq!(read(&tokens), Err(ArgumentError::ReportMissing));
            let message = ArgumentError::ReportMissing.to_string();
            prop_assert!(message.contains("`report` is missing"), "{}", message);
            prop_assert!(message.contains("settings.media.root"), "{}", message);
        }

        #[test]
        fn a_repeated_key_is_named_mode_first_wherever_it_comes(
            order in Just(vec!["mode:apply", "mode:dry-run", "report:/a", "report:/b"])
                .prop_shuffle(),
            repeat_mode in any::<bool>(),
        ) {
            // Every order of the four tokens, or of the three without the
            // second `mode`: the refusal names `mode` whenever it is
            // repeated, and otherwise `report`.
            let tokens: Vec<&str> = if repeat_mode {
                order
            } else {
                let mut seen_mode = false;
                order
                    .into_iter()
                    .filter(|token| {
                        !token.starts_with("mode:") || !std::mem::replace(&mut seen_mode, true)
                    })
                    .collect()
            };
            let name = if repeat_mode { MODE } else { REPORT };
            prop_assert_eq!(read(&tokens), Err(ArgumentError::Repeated { name }));
        }

        #[test]
        fn a_report_is_refused_exactly_when_it_lies_below_the_root(
            root in proptest::collection::vec("[a-c]{1,2}", 1..3),
            report in proptest::collection::vec("[a-c]{1,2}", 1..5),
        ) {
            let root_path = PathBuf::from(format!("/{}", root.join("/")));
            let report_path = PathBuf::from(format!("/{}", report.join("/")));
            let inside = report.len() >= root.len() && report[..root.len()] == root[..];
            prop_assert_eq!(
                check_report_outside_media_root(&report_path, &root_path).is_err(),
                inside
            );
        }

        #[test]
        fn renormalise_is_s_of_the_normaliser_s_output(
            body in "(<p>|</p>|<b>|</b>|<div>|</div>|<br>|<center>|&amp;|x| ){0,24}",
        ) {
            match (renormalise(&body, &SANITIZER), normalise(&body, &SANITIZER)) {
                (Ok(settled), Ok(normalised)) => {
                    prop_assert_eq!(settled.html.as_str(), normalised.html.as_str());
                    prop_assert_eq!(settled.report, normalised.report);
                    let again = SANITIZER.sanitize(settled.html.as_str()).expect("a fixed point");
                    prop_assert_eq!(again.html, settled.html);
                }
                (Err(refusal), Err(error)) => {
                    prop_assert_eq!(refusal.reason, ReadRefusal::of_normalise(&error));
                }
                (left, right) => prop_assert!(false, "{left:?} against {right:?}"),
            }
        }

        #[test]
        fn the_hash_is_64_hex_digits_that_tell_bodies_apart(a in "\\PC{0,40}", b in "\\PC{0,40}") {
            let hash = sha256_hex(&a);
            prop_assert_eq!(hash.len(), 64);
            prop_assert!(hash.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')));
            prop_assert_eq!(hash == sha256_hex(&b), a == b);
        }

        #[test]
        fn the_counts_and_details_never_hold_a_byte_of_the_body(
            words in proptest::collection::vec("[a-z]{6,10}", 1..4),
            verdict in any_verdict(),
        ) {
            let body: String = words
                .iter()
                .flat_map(|word| [r#"<p class=""#, word.as_str(), r#""><b>"#, word.as_str(), "</b></p>"])
                .collect();
            let settled = renormalise(&body, &SANITIZER).expect("a small body");
            let rules = rule_counts(&settled.report);
            prop_assert_eq!(rules.get("b_to_strong").copied(), Some(words.len()));
            let removals = removal_counts(&settled.report);
            prop_assert_eq!(removals.values().sum::<usize>(), words.len());
            let details = rewrite_details(&body, verdict, &settled.report);
            prop_assert_eq!(&details["images_without_alt"], &json!(0));
            prop_assert_eq!(&details["wide_images"], &json!(0));
            let text = Value::Object(details).to_string();
            for word in &words {
                prop_assert!(!text.contains(word.as_str()), "{}", text);
            }
            prop_assert!(text.contains(&sha256_hex(&body)));
        }

        #[test]
        fn the_details_count_the_images_without_alt_and_never_name_them(
            names in proptest::collection::vec("[a-z]{6,10}", 1..4),
            with_alt in proptest::collection::vec(any::<bool>(), 4),
        ) {
            // Images of invented paths, some with alt text and some without.
            let body = names.iter().zip(&with_alt).fold(String::new(), |mut body, (name, alt)| {
                let alt = if *alt { r#" alt="Kép""# } else { "" };
                let _ = write!(body, r#"<p><img src="/storage/uploads/posts/1/{name}.jpg"{alt}></p>"#);
                body
            });
            let settled = renormalise(&body, &SANITIZER).expect("a small body");
            let missing = with_alt.iter().take(names.len()).filter(|alt| !**alt).count();
            prop_assert_eq!(settled.report.images_without_alt().len(), missing);
            let details = rewrite_details(&body, Verdict::Current, &settled.report);
            prop_assert_eq!(&details["images_without_alt"], &json!(missing));
            let text = Value::Object(details).to_string();
            for name in &names {
                prop_assert!(!text.contains(name.as_str()), "{}", text);
            }
        }

        #[test]
        fn each_table_s_entry_counts_exactly_its_new_tags(totals in any_totals()) {
            for entity in ContentEntity::ALL {
                let retagged = totals.of(entity).retag;
                match retag_details(&totals, entity) {
                    None => prop_assert_eq!(retagged, 0),
                    Some(details) => {
                        prop_assert_eq!(&details["retagged"], &json!(retagged));
                        prop_assert_eq!(&details["task"], &json!(TASK_NAME));
                        prop_assert_eq!(details.len(), 3);
                    }
                }
            }
        }

        #[test]
        fn a_run_is_incomplete_exactly_when_a_body_was_refused(
            totals in any_totals(),
            dir in "/[a-z]{1,8}",
        ) {
            let finished = totals.finished(Path::new(&dir));
            let refused = totals.posts.refused + totals.pages.refused;
            prop_assert_eq!(finished.is_ok(), refused == 0);
            if let Err(error) = finished {
                prop_assert_eq!(error.refused, refused);
                prop_assert!(error.summary.ends_with("/summary.json"));
            }
        }

        #[test]
        fn a_row_s_names_hold_its_table_and_id(entity in any_entity(), id in any::<i64>()) {
            let stem = row_file_stem(entity, id);
            prop_assert_eq!(&stem, &format!("{}-{id}", entity.as_str()));
            let (before, after) = diff_labels(entity, id);
            let row = format!("{}/{id}", entity.as_str());
            prop_assert!(before.starts_with(&row));
            prop_assert!(after.starts_with(&row));
            prop_assert_ne!(before, after);
        }

        #[test]
        fn every_output_line_is_one_line_with_the_row_and_no_control_character(
            row in any_row(),
            dir in "/\\PC{1,20}",
            totals in any_totals(),
            entries in any_retag_entries(),
        ) {
            let line = render_row(&row);
            let start = format!("{} {} (tag ", row.entity.as_str(), row.id);
            prop_assert!(line.starts_with(&start), "{:?}", line);
            prop_assert_eq!(line.matches('\n').count(), 1);
            prop_assert!(!line.trim_end().chars().any(char::is_control), "{:?}", line);
            // The images are counted, never named: no `src` reaches stdout.
            prop_assert_eq!(
                line.contains("; images without alt text: "),
                !row.images_without_alt.is_empty()
            );
            prop_assert_eq!(
                line.contains("; images over the width bound: "),
                !row.wide_images.is_empty()
            );
            for mode in [Mode::DryRun, Mode::Apply] {
                let header = render_header(mode, Path::new(&dir));
                prop_assert!(!header.lines().any(|line| line.chars().any(char::is_control)));
                let footer = render_footer(mode, &totals, entries);
                prop_assert_eq!(footer.lines().count(), 3);
                // An applying run names each table whose entry failed, and
                // says that none was needed only when no table needed one.
                let last = footer.lines().last().unwrap_or_default();
                for entity in ContentEntity::ALL {
                    let failed = format!("{} could not be written", entity.as_str());
                    prop_assert_eq!(
                        last.contains(&failed),
                        mode == Mode::Apply && entries.of(entity) == RetagEntry::Failed
                    );
                }
                prop_assert_eq!(
                    last.starts_with("no tag alone was rewritten"),
                    mode == Mode::Apply && entries == RetagEntries::default()
                );
            }
        }

        #[test]
        fn the_summary_is_json_with_every_row(
            rows in proptest::collection::vec(any_row(), 0..5),
            totals in any_totals(),
            complete in any::<bool>(),
            entries in any_retag_entries(),
        ) {
            let text = summary_json(&RunSummary {
                mode: Mode::DryRun,
                started_at: start(),
                complete,
                totals: &totals,
                retag_entries: entries,
                rows: &rows,
            });
            let summary: Value = serde_json::from_str(&text).expect("JSON");
            prop_assert_eq!(&summary["complete"], &json!(complete));
            prop_assert_eq!(&summary["retag_entries"]["posts"], &json!(entries.posts.as_str()));
            prop_assert_eq!(&summary["retag_entries"]["pages"], &json!(entries.pages.as_str()));
            let listed = summary["rows"].as_array().expect("an array");
            prop_assert_eq!(listed.len(), rows.len());
            for (listed, row) in listed.iter().zip(&rows) {
                prop_assert_eq!(&listed["id"], &json!(row.id));
                prop_assert_eq!(&listed["plan"], &json!(row.plan.as_str()));
                prop_assert_eq!(listed["files"].is_null(), row.plan != Plan::Rewrite);
                let without_alt = listed["images_without_alt"].as_array().expect("an array");
                prop_assert_eq!(without_alt.len(), row.images_without_alt.len());
                for (listed, image) in without_alt.iter().zip(&row.images_without_alt) {
                    prop_assert_eq!(&listed["position"], &json!(image.position));
                    prop_assert_eq!(&listed["src"], &json!(image.src));
                    prop_assert_eq!(&listed["alt"], &json!(alt_state_name(image.alt)));
                }
                let wide = listed["wide_images"].as_array().expect("an array");
                prop_assert_eq!(wide.len(), row.wide_images.len());
                for (listed, image) in wide.iter().zip(&row.wide_images) {
                    prop_assert_eq!(&listed["src"], &json!(image.src));
                    let width = listed["width_px"].as_f64().expect("a number");
                    let expected = f64::from(image.width.hundredths()) / 100.0;
                    prop_assert!((width - expected).abs() < 1e-9, "{} against {}", width, expected);
                }
            }
        }
    }
}
