//! The comparison of two reports of the legacy import (data-migration.md §10
//! V12), for the task `compare_import_reports`: whether two runs over the
//! same source gave the same data, and otherwise which rows differ.
//!
//! The nightly rehearsal compares its dry run with its `apply` run, and gate
//! G3 of the cut-over compares the final import with the same-day rehearsal
//! (cutover.md §5.2, §7). The comparison reads the `summary.json` of both
//! runs ([`super::report`]) and nothing else.
//!
//! **Everything is compared but what is named here.** The comparison walks
//! both documents member by member, so a part that a later step adds to the
//! report is compared without a change here. It leaves out:
//!
//! - what describes the run and not the data, [`LEFT_OUT`]
//!   (data-migration.md §11.3);
//! - nothing else. The values of the run of §11.2 (a random public id, a new
//!   preview token, ...) are in no digest of the report in the first place
//!   ([`super::digests::RUN_COLUMNS`]). A report that leaves out a value
//!   which that list does not have is refused ([`ReportError::UnlistedRunValue`]).
//!
//! **A changed row is named by its id**, from the digests of the rows
//! (`row_digests`), with the columns that differ when both runs have the same
//! rows. The accounts' tables have no digests of rows (they are sealed,
//! [`super::digests::RowDetail::Sealed`]): there, only the counts and the one
//! digest over all of them can differ.
//!
//! **Never a value.** The two documents hold draft content and counts, and
//! this module may be handed a file that is no report at all. So its texts
//! hold the names of members and tables, and ids, but nothing else of either
//! file: a name that does not have the form of one is not shown
//! (`shown_name`), and a file that is no JSON is refused with the line and
//! the column where it breaks off.
//!
//! **Two reports that say nothing are not equal.** A failed run, a check that
//! did not pass, of a table or in the run's list of V1 to V12 and V15, a report
//! without that list, with one from before a check was added to it, or without
//! digests of its rows, and the report of one run given twice are each refused,
//! because "no difference" would mean nothing there. The task fails on each, as
//! it does on a difference and when another run keeps it from comparing at all
//! ([`SKIPPED`]), so only an equal pair exits with 0 and prints a line that
//! starts with [`EQUAL`].

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::{self, Write as _},
    path::PathBuf,
};

use serde_json::{Map, Value};

use super::{
    checks::Check,
    digests::{RUN_COLUMNS, RunColumn},
    report,
    tables::CheckOutcome,
};
use crate::domain::task_arguments::repeated_key;

/// The name of the task, for its registration, its lock and its messages.
pub const TASK_NAME: &str = "compare_import_reports";

/// The argument that names the first report directory.
pub const A: &str = "a";

/// The argument that names the second report directory.
pub const B: &str = "b";

/// How the task is called.
pub const USAGE: &str = "backend3-cli task compare_import_reports a:<report directory> \
                         b:<report directory>";

/// How the line of an equal pair starts. Only an equal pair has such a line, and
/// only an equal pair exits with 0 (ADR 0123), so a script that checks the exit
/// code may look for the line too, but need not.
pub const EQUAL: &str = "EQUAL";

/// How the line of a pair that differs starts.
pub const DIFFERENT: &str = "DIFFERENT";

/// What a run prints when another run of the task holds its lock, and what its
/// error then says: it has compared nothing, so it fails, unlike every other
/// task (ADR 0123, which amends ADR 0016 §4 for this one).
pub const SKIPPED: &str = "SKIPPED: nothing was compared, because another run of \
                           compare_import_reports holds the task lock; run the task again once \
                           that run has ended\n";

/// The digest over the sealed tables of the accounts, which can say no more
/// than that something in them differs.
const ACCOUNTS_DIGEST: &str = "accounts.digest";

/// How many differing members outside the rows a text names. The rows are
/// all named, because gate G3 needs each of them.
pub const SHOWN_FIELDS: usize = 50;

/// What a text shows in the place of a name that does not have the form of
/// one.
const HIDDEN_NAME: &str = "(a name that is not shown)";

/// A member of `summary.json` that describes the run and not the data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeftOut {
    /// Where the member is, `arguments.report`.
    pub path: &'static str,
    /// Why two runs over the same data may differ in it.
    pub reason: &'static str,
}

/// Every member that the comparison leaves out (data-migration.md §11.3).
pub const LEFT_OUT: [LeftOut; 6] = [
    LeftOut {
        path: "started_at",
        reason: "when the run started",
    },
    LeftOut {
        path: "finished_at",
        reason: "when it ended",
    },
    LeftOut {
        path: "duration_ms",
        reason: "how long it took",
    },
    LeftOut {
        path: "arguments.report",
        reason: "the directory of this one run",
    },
    LeftOut {
        path: "arguments.mode",
        reason: "the nightly rehearsal compares a dry run with an apply run",
    },
    LeftOut {
        path: "arguments.snapshot_at",
        reason: "the instant of the dump, which gate G3 compares with a later one",
    },
];

/// The task's arguments, read and checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompareOptions {
    /// The first report directory.
    pub a: PathBuf,
    /// The second report directory.
    pub b: PathBuf,
}

/// An argument that the task refuses. The text says what to fix.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ArgumentError {
    /// A key other than [`A`] and [`B`].
    #[error(
        "Refusing to run task `compare_import_reports`: it takes no argument {name:?}; its \
         arguments are `a` and `b`. Usage: {USAGE}. Nothing was compared."
    )]
    Unknown {
        /// The refused key.
        name: String,
    },
    /// [`A`] or [`B`] given more than once.
    #[error(
        "Refusing to run task `compare_import_reports`: the argument `{name}` is given more than \
         once; give it once. Usage: {USAGE}. Nothing was compared."
    )]
    Repeated {
        /// The repeated key.
        name: &'static str,
    },
    /// [`A`] or [`B`] missing or empty.
    #[error(
        "Refusing to run task `compare_import_reports`: the argument `{name}` is missing; it \
         names a report directory of the import. Usage: {USAGE}. Nothing was compared."
    )]
    Missing {
        /// The missing key.
        name: &'static str,
    },
}

impl CompareOptions {
    /// Reads the task's arguments.
    ///
    /// - `given`: the arguments by key, as Loco reads them (`Vars::cli`).
    /// - `typed`: the arguments as they were typed (`Vars::args`), which show
    ///   a key that was given twice.
    ///
    /// # Errors
    ///
    /// An [`ArgumentError`] for the first problem, in the order: an unknown
    /// key, a repeated one, a missing or empty one.
    pub fn from_arguments(
        given: &BTreeMap<String, String>,
        typed: &[String],
    ) -> Result<Self, ArgumentError> {
        if let Some(name) = given.keys().find(|key| *key != A && *key != B) {
            return Err(ArgumentError::Unknown { name: name.clone() });
        }
        if let Some(name) = repeated_key(&[A, B], typed) {
            return Err(ArgumentError::Repeated { name });
        }
        let directory = |name: &'static str| match given.get(name) {
            Some(path) if !path.is_empty() => Ok(PathBuf::from(path)),
            _ => Err(ArgumentError::Missing { name }),
        };
        Ok(Self {
            a: directory(A)?,
            b: directory(B)?,
        })
    }
}

/// Why a file is no report that can be compared. No text shows a value of
/// the file.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReportError {
    /// The JSON breaks off.
    #[error(
        "it breaks off in the middle (line {line}): the file was cut off or only half copied; \
         copy the report again"
    )]
    Truncated {
        /// The last line.
        line: usize,
    },
    /// Not JSON.
    #[error("it is not JSON (line {line}, column {column}), so it is no summary of an import run")]
    NotJson {
        /// The line where reading stopped.
        line: usize,
        /// The column there.
        column: usize,
    },
    /// JSON, but not of a report of a backend3 task.
    #[error("it is no summary of an import run: it has no `report_format` and `task`")]
    NotAReport,
    /// The report of another task.
    #[error("it is the report of another task than import_mysql")]
    OtherTask,
    /// A layout that this build does not know.
    #[error(
        "its layout is report_format {found}, and this build compares only report_format {}: \
         compare the two with the image that wrote them",
        report::REPORT_FORMAT
    )]
    OtherFormat {
        /// The file's `report_format`.
        found: u64,
    },
    /// The report of an importer without the digests of the rows.
    #[error(
        "it has no `digest_format`: an importer older than the digests of the rows wrote it, so \
         no row can be compared; run the import again with this image"
    )]
    NoDigests,
    /// The run failed.
    #[error(
        "its run did not complete (`outcome` is not `completed`), so it does not say what the \
         import writes: read its error, fix that and run the import again"
    )]
    NotCompleted,
    /// A check of a table did not pass.
    #[error(
        "the check {check} of the table {table} did not pass in its run: read its report, fix \
         that and run the import again"
    )]
    CheckNotPassed {
        /// The table.
        table: String,
        /// The check, `V4`.
        check: String,
    },
    /// The report of an importer without the list of the checks.
    #[error(
        "it has no `checks`: an importer older than the list of the results of the checks wrote \
         it, so nothing says that its run passed them; run the import again with this image"
    )]
    NoChecks,
    /// The list of the checks ends before one that this build has: the report
    /// of an importer from before that check.
    #[error(
        "its list `checks` ends before {check}: an importer without that check wrote it, so \
         nothing says that its run would pass it; run the import again with this image"
    )]
    CheckMissing {
        /// The first check that the list does not have, `V15`.
        check: &'static str,
    },
    /// A check of the whole run did not pass.
    #[error(
        "the check {check} did not pass in its run: read its report, fix that and run the import \
         again"
    )]
    RunCheckNotPassed {
        /// The check, `V8`.
        check: &'static str,
    },
    /// A value that the digests leave out and that data-migration.md §11.2
    /// does not list.
    #[error(
        "its digests leave out a value of {table}.{column}, which is not one of the generated \
         values of data-migration.md §11.2, so the two runs could differ there unseen"
    )]
    UnlistedRunValue {
        /// The table.
        table: String,
        /// The column.
        column: String,
    },
    /// A member that a completed run always writes is missing or has another
    /// form.
    #[error(
        "its member {path} is missing or has another form than the import writes: the file is \
         damaged or was edited"
    )]
    Malformed {
        /// The member.
        path: String,
    },
}

/// Why two reports, each of them whole, cannot be compared with each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PairError {
    /// Both files hold the report of the same run.
    #[error(
        "both directories hold the report of the same run (the same start, end and report \
         argument), so they are equal whatever the import does: give the reports of two runs"
    )]
    SameRun,
    /// The two digest their rows by different recipes.
    #[error(
        "the digests of `a` follow recipe {a} (`digest_format`) and those of `b` recipe {b}, so \
         equal rows have different digests: run both imports with the same image"
    )]
    DigestFormats {
        /// The `digest_format` of the first report.
        a: u64,
        /// That of the second.
        b: u64,
    },
}

/// A row's ids, in the order of its table's key.
type RowKey = Vec<i64>;

/// What a report says of one table's rows and columns, taken out of the
/// document, so that the walk over the rest does not name a changed row a
/// second time.
#[derive(Debug, Clone, PartialEq, Eq)]
struct TableRows {
    /// The columns of the table's key.
    key: Vec<String>,
    /// The digest of every row, or `None` for a sealed table.
    rows: Option<BTreeMap<RowKey, String>>,
    /// The digests of every column, expected and found.
    columns: BTreeMap<String, [Value; 2]>,
    /// The columns of which these digests leave out a value of the run.
    run_columns: Vec<RunColumn>,
}

/// The `summary.json` of a completed run of the import, read and checked.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportReport {
    digest_format: u64,
    tables: BTreeMap<String, TableRows>,
    /// Every other member, as the file has it.
    rest: Value,
}

impl ImportReport {
    /// Reads the text of a `summary.json`.
    ///
    /// - `text`: the whole file.
    ///
    /// # Errors
    ///
    /// The [`ReportError`] that says why it is no report that can be
    /// compared: no JSON, of another task or layout, of a run that failed, or
    /// without the digests of its rows.
    pub fn parse(text: &str) -> Result<Self, ReportError> {
        let mut rest: Value = serde_json::from_str(text).map_err(|error| {
            if error.is_eof() {
                ReportError::Truncated { line: error.line() }
            } else {
                ReportError::NotJson {
                    line: error.line(),
                    column: error.column(),
                }
            }
        })?;
        let (Some(task), Some(format)) = (rest["task"].as_str(), rest["report_format"].as_u64())
        else {
            return Err(ReportError::NotAReport);
        };
        if task != report::TASK_NAME {
            return Err(ReportError::OtherTask);
        }
        if format != u64::from(report::REPORT_FORMAT) {
            return Err(ReportError::OtherFormat { found: format });
        }
        let digest_format = rest["digest_format"]
            .as_u64()
            .ok_or(ReportError::NoDigests)?;
        if rest["outcome"] != "completed" {
            return Err(ReportError::NotCompleted);
        }
        let listed = rest["tables"]
            .as_array_mut()
            .filter(|tables| !tables.is_empty())
            .ok_or_else(|| malformed("tables"))?;
        let mut tables = BTreeMap::new();
        for table in listed {
            let (name, rows) = take_rows(table)?;
            if tables.insert(name, rows).is_some() {
                return Err(malformed("tables"));
            }
        }
        // A sealed table is compared by this digest alone.
        if tables.values().any(|table| table.rows.is_none())
            && !is_digest(&rest["accounts"]["digest"])
        {
            return Err(malformed(ACCOUNTS_DIGEST));
        }
        require_passed_checks(&rest["checks"])?;
        Ok(Self {
            digest_format,
            tables,
            rest,
        })
    }

    /// Whether `other` is the report of the same run, which two directories
    /// may hold when one is a copy of the other.
    fn is_same_run(&self, other: &Self) -> bool {
        let run = |report: &Self| {
            [
                &report.rest["started_at"],
                &report.rest["finished_at"],
                &report.rest["arguments"]["report"],
            ]
            .map(Clone::clone)
        };
        run(self) == run(other)
    }
}

/// The [`ReportError::Malformed`] of the member at `path`.
fn malformed(path: impl Into<String>) -> ReportError {
    ReportError::Malformed { path: path.into() }
}

/// Whether `value` is a SHA-256 as the report writes it.
fn is_digest(value: &Value) -> bool {
    value.as_str().is_some_and(|text| {
        text.len() == 64
            && text
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// Whether `text` has the form of a table's, a column's or a member's name.
fn is_name(text: &str) -> bool {
    (1..=64).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

/// `text` when it has the form of a name, and otherwise words that say that
/// it is not shown: the member of a file that is no report could hold
/// anything.
fn shown_name(text: &str) -> &str {
    if is_name(text) { text } else { HIDDEN_NAME }
}

/// Refuses a report whose list `checks` (`report::RunSummary::to_json`) does
/// not say that every check of a run passed.
///
/// A completed run writes no other list, so this holds the file and not the
/// run to it: a check that did not run must not pass for one that did because
/// both files say the same. The checks that no run has a result for
/// ([`Check::not_run_here`]) must say so in both.
fn require_passed_checks(checks: &Value) -> Result<(), ReportError> {
    let listed = checks.as_array().ok_or(ReportError::NoChecks)?;
    if listed.is_empty() || listed.len() > Check::ALL.len() {
        return Err(malformed("checks"));
    }
    for (entry, check) in listed.iter().zip(Check::ALL) {
        if entry["check"] != check.id() {
            return Err(malformed("checks"));
        }
        let has = |outcome: CheckOutcome| entry["outcome"] == outcome.as_str();
        if check.not_run_here().is_some() {
            if !has(CheckOutcome::NotRun) {
                return Err(malformed("checks"));
            }
        } else if !has(CheckOutcome::Passed) {
            return Err(ReportError::RunCheckNotPassed { check: check.id() });
        }
    }
    // Last, so that a check that did not pass is named first.
    match Check::ALL.get(listed.len()) {
        Some(check) => Err(ReportError::CheckMissing { check: check.id() }),
        None => Ok(()),
    }
}

/// Checks an entry of `tables` and takes the digests of its rows and columns
/// out of it.
///
/// Returns the table's name with them.
fn take_rows(table: &mut Value) -> Result<(String, TableRows), ReportError> {
    let name = table["table"]
        .as_str()
        .filter(|name| is_name(name))
        .ok_or_else(|| malformed("tables"))?
        .to_owned();
    let of_table = |member: &str| malformed(format!("tables[{name}].{member}"));
    let checks = table["checks"]
        .as_object()
        .filter(|checks| checks.contains_key("V4"))
        .ok_or_else(|| of_table("checks"))?;
    if let Some((check, _)) = checks.iter().find(|(_, outcome)| *outcome != "passed") {
        return Err(ReportError::CheckNotPassed {
            table: name,
            check: shown_name(check).to_owned(),
        });
    }
    let sealed = table["sealed"]
        .as_bool()
        .ok_or_else(|| of_table("sealed"))?;
    let key: Vec<String> = table["key"]
        .as_array()
        .and_then(|key| {
            key.iter()
                .map(|column| {
                    column
                        .as_str()
                        .filter(|name| is_name(name))
                        .map(str::to_owned)
                })
                .collect()
        })
        .filter(|key: &Vec<String>| !key.is_empty())
        .ok_or_else(|| of_table("key"))?;
    let digests = table["digests"]
        .as_array_mut()
        .filter(|digests| !digests.is_empty())
        .ok_or_else(|| of_table("digests"))?;
    let mut columns = BTreeMap::new();
    let mut run_columns = Vec::new();
    for column in digests {
        run_columns.extend(run_column(&name, column)?);
        let (column, pair) = take_column(&name, column, sealed)?;
        if columns.insert(column, pair).is_some() {
            return Err(of_table("digests"));
        }
    }
    let rows = match table.get_mut("row_digests").map(Value::take) {
        Some(Value::Null) if sealed => None,
        Some(Value::Object(rows)) if !sealed => {
            Some(row_digests(&rows, key.len()).ok_or_else(|| of_table("row_digests"))?)
        }
        _ => return Err(of_table("row_digests")),
    };
    let rows = TableRows {
        key,
        rows,
        columns,
        run_columns,
    };
    Ok((name, rows))
}

/// The column of `table` that an entry of `digests` is about, when its
/// digests leave out a value of the run.
///
/// Such a value is refused unless data-migration.md §11.2 lists it for this
/// column ([`RUN_COLUMNS`]).
fn run_column(table: &str, column: &Value) -> Result<Option<RunColumn>, ReportError> {
    let malformed = || malformed(format!("tables[{table}].digests"));
    let name = column["column"].as_str().ok_or_else(malformed)?;
    if column["generated"].as_u64().ok_or_else(malformed)? == 0 {
        return Ok(None);
    }
    RUN_COLUMNS
        .into_iter()
        .find(|run| {
            run.table == table && run.column == name && column["run_value"] == run.value.as_str()
        })
        .map(Some)
        .ok_or_else(|| ReportError::UnlistedRunValue {
            table: table.to_owned(),
            column: shown_name(name).to_owned(),
        })
}

/// Checks an entry of `digests` of the table `table` and takes its two
/// digests out of it, which a sealed table leaves `null`.
///
/// Returns the column's name with them.
fn take_column(
    table: &str,
    column: &mut Value,
    sealed: bool,
) -> Result<(String, [Value; 2]), ReportError> {
    let of_column = || malformed(format!("tables[{table}].digests"));
    let name = column["column"]
        .as_str()
        .filter(|name| is_name(name))
        .ok_or_else(of_column)?
        .to_owned();
    let mut pair = [Value::Null, Value::Null];
    for (member, taken) in ["expected", "found"].into_iter().zip(&mut pair) {
        let digest = column.get_mut(member).ok_or_else(of_column)?.take();
        let whole = if sealed {
            digest.is_null()
        } else {
            is_digest(&digest)
        };
        if !whole {
            return Err(of_column());
        }
        *taken = digest;
    }
    Ok((name, pair))
}

/// The digests of a table's rows by key, or `None` when a key is not a list
/// of `parts` ids or a digest has another form.
fn row_digests(rows: &Map<String, Value>, parts: usize) -> Option<BTreeMap<RowKey, String>> {
    rows.iter()
        .map(|(key, digest)| {
            let ids: RowKey = key
                .split(',')
                .map(|id| id.parse().ok())
                .collect::<Option<_>>()?;
            (ids.len() == parts && is_digest(digest))
                .then(|| Some((ids, digest.as_str()?.to_owned())))?
        })
        .collect()
}

/// The rows of one table that differ between two reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableDifference {
    /// The table.
    pub table: String,
    /// The columns of its key.
    pub key: Vec<String>,
    /// The rows that only the first report has.
    pub only_a: Vec<Vec<i64>>,
    /// The rows that only the second has.
    pub only_b: Vec<Vec<i64>>,
    /// The rows that both have and that hold other values.
    pub changed: Vec<Vec<i64>>,
    /// The columns whose digests differ. Empty unless both reports have the
    /// same rows: a column's digest goes over all rows, so one row more
    /// changes every column's.
    pub columns: Vec<String>,
}

impl TableDifference {
    /// How many rows differ.
    #[must_use]
    pub fn count(&self) -> usize {
        self.only_a.len() + self.only_b.len() + self.changed.len()
    }

    /// The rows as text, `id 5; id 9` or `post_id 3, label_id 12`.
    fn rows_text(&self, rows: &[RowKey]) -> String {
        let row = |ids: &RowKey| {
            let parts: Vec<String> = self
                .key
                .iter()
                .zip(ids)
                .map(|(column, id)| format!("{column} {id}"))
                .collect();
            parts.join(", ")
        };
        rows.iter().map(row).collect::<Vec<_>>().join("; ")
    }
}

/// What two reports differ in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Comparison {
    /// The tables with a row that differs, by name.
    pub tables: Vec<TableDifference>,
    /// Where every other difference is, `tables[posts].next_id`, in the
    /// order of the members' names; never what is there.
    pub fields: Vec<String>,
    /// The members of [`LEFT_OUT`] in which the two do differ.
    pub left_out: Vec<&'static str>,
    /// The columns of which at least one report leaves a value of the run out
    /// of its digests (data-migration.md §11.2).
    pub run_columns: Vec<RunColumn>,
    /// How many rows were compared by their digests.
    pub rows: usize,
    /// How many tables they are in.
    pub row_tables: usize,
}

/// Compares two reports.
///
/// - `a`, `b`: the two runs' reports, in the order in which the texts name
///   them.
///
/// # Errors
///
/// A [`PairError`] when the two say nothing about each other: one run's
/// report given twice, or digests by different recipes.
pub fn compare(a: &ImportReport, b: &ImportReport) -> Result<Comparison, PairError> {
    if a.is_same_run(b) {
        return Err(PairError::SameRun);
    }
    if a.digest_format != b.digest_format {
        return Err(PairError::DigestFormats {
            a: a.digest_format,
            b: b.digest_format,
        });
    }
    let mut comparison = Comparison::default();
    for (name, of_a) in &a.tables {
        // A table that only one report has is named by the walk below.
        if let Some(of_b) = b.tables.get(name) {
            comparison.table(name, of_a, of_b);
        }
    }
    comparison.run_columns = RUN_COLUMNS
        .into_iter()
        .filter(|run| {
            [a, b]
                .iter()
                .flat_map(|report| report.tables.values())
                .any(|table| table.run_columns.contains(run))
        })
        .collect();
    comparison.walk("", &a.rest, &b.rest);
    Ok(comparison)
}

impl Comparison {
    /// Whether the two reports agree on everything that is compared.
    #[must_use]
    pub const fn is_equal(&self) -> bool {
        self.tables.is_empty() && self.fields.is_empty()
    }

    /// Compares the rows and the columns of one table. A sealed table has no
    /// digest to compare; one that only one report seals differs in its
    /// member `sealed`, which the walk names.
    fn table(&mut self, name: &str, a: &TableRows, b: &TableRows) {
        let (Some(of_a), Some(of_b)) = (&a.rows, &b.rows) else {
            return;
        };
        self.row_tables += 1;
        self.rows += of_a
            .keys()
            .chain(of_b.keys())
            .collect::<BTreeSet<_>>()
            .len();
        let columns: Vec<String> = a
            .columns
            .iter()
            .filter(|(column, pair)| b.columns.get(*column).is_some_and(|other| other != *pair))
            .map(|(column, _)| column.clone())
            .collect();
        let only = |rows: &BTreeMap<RowKey, String>, other: &BTreeMap<RowKey, String>| {
            rows.keys()
                .filter(|row| !other.contains_key(*row))
                .cloned()
                .collect::<Vec<_>>()
        };
        let mut difference = TableDifference {
            table: name.to_owned(),
            key: a.key.clone(),
            only_a: only(of_a, of_b),
            only_b: only(of_b, of_a),
            changed: of_a
                .iter()
                .filter(|(row, digest)| of_b.get(*row).is_some_and(|other| other != *digest))
                .map(|(row, _)| row.clone())
                .collect(),
            columns: Vec::new(),
        };
        if difference.count() == 0 {
            // No row differs, so no column can; if one does, a file was
            // edited, and the difference is named all the same.
            self.fields.extend(
                columns
                    .iter()
                    .map(|column| format!("tables[{name}].digests[{column}]")),
            );
            return;
        }
        if difference.only_a.is_empty() && difference.only_b.is_empty() {
            difference.columns = columns;
        }
        self.tables.push(difference);
    }

    /// Compares two values at `path` and notes where they differ.
    fn walk(&mut self, path: &str, a: &Value, b: &Value) {
        if a == b {
            return;
        }
        if let Some(left_out) = LEFT_OUT.iter().find(|member| member.path == path) {
            self.left_out.push(left_out.path);
            return;
        }
        match (a, b) {
            (Value::Object(a), Value::Object(b)) => {
                let names: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
                for name in names {
                    let shown = shown_name(name);
                    let path = if path.is_empty() {
                        shown.to_owned()
                    } else {
                        format!("{path}.{shown}")
                    };
                    self.pair(&path, a.get(name), b.get(name));
                }
            }
            (Value::Array(a), Value::Array(b)) => self.lists(path, a, b),
            _ => self.fields.push(path.to_owned()),
        }
    }

    /// Compares a member that at least one of the two has.
    fn pair(&mut self, path: &str, a: Option<&Value>, b: Option<&Value>) {
        match (a, b) {
            (Some(a), Some(b)) => self.walk(path, a, b),
            (Some(_), None) => self.fields.push(format!("{path} (only in a)")),
            (None, _) => self.fields.push(format!("{path} (only in b)")),
        }
    }

    /// Compares two lists: entry by entry with the same name or id where
    /// every entry has one, so that one entry more does not make every later
    /// one differ, and otherwise by their place, counted from 1.
    fn lists(&mut self, path: &str, a: &[Value], b: &[Value]) {
        let keyed = IDENTITIES
            .iter()
            .find_map(|member| Some((by_identity(a, member)?, by_identity(b, member)?)));
        if let Some((of_a, of_b)) = keyed {
            let before = self.fields.len();
            let entries: BTreeSet<&String> = of_a.keys().chain(of_b.keys()).collect();
            for entry in entries {
                self.pair(
                    &format!("{path}[{entry}]"),
                    of_a.get(entry).copied(),
                    of_b.get(entry).copied(),
                );
            }
            if self.fields.len() == before {
                // The two lists differ, but none of their entries does.
                self.fields.push(format!("{path} (another order)"));
            }
            return;
        }
        if a.len() != b.len() {
            self.fields.push(format!(
                "{path} ({} entries in a, {} in b)",
                a.len(),
                b.len()
            ));
            return;
        }
        for (place, (a, b)) in (1..).zip(a.iter().zip(b)) {
            self.walk(&format!("{path}[{place}]"), a, b);
        }
    }

    /// The last line of the task's output: whether the two are equal, and
    /// what was compared or differs. It starts with [`EQUAL`] or
    /// [`DIFFERENT`].
    #[must_use]
    pub fn verdict(&self) -> String {
        if self.is_equal() {
            return format!(
                "{EQUAL}: {} rows of {} tables, the digest of the accounts and every other \
                 compared member are the same",
                self.rows, self.row_tables
            );
        }
        let rows: usize = self.tables.iter().map(TableDifference::count).sum();
        format!(
            "{DIFFERENT}: {rows} rows of {} tables and {} other members differ",
            self.tables.len(),
            self.fields.len()
        )
    }
}

/// The members that name an entry of a list, tried in this order.
const IDENTITIES: [&str; 5] = ["check", "table", "column", "role", "id"];

/// The entries of `list` by what their member `member` names (`posts`,
/// `id 5`), or `None` when an entry has none, or two have the same.
fn by_identity<'v>(list: &'v [Value], member: &str) -> Option<BTreeMap<String, &'v Value>> {
    let mut entries = BTreeMap::new();
    for entry in list {
        let name = match entry.get(member)? {
            Value::String(name) if is_name(name) => name.clone(),
            Value::Number(id) => format!("id {}", id.as_i64()?),
            _ => return None,
        };
        if entries.insert(name, entry).is_some() {
            return None;
        }
    }
    Some(entries)
}

impl fmt::Display for Comparison {
    /// What the task prints: one line per table and kind of difference with
    /// every row, the other members that differ, what is not compared, and
    /// the verdict as the last line.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for table in &self.tables {
            let name = &table.table;
            if !table.changed.is_empty() {
                write!(f, "{name}: rows with other values: ")?;
                f.write_str(&table.rows_text(&table.changed))?;
                if !table.columns.is_empty() {
                    write!(f, " (columns: {})", table.columns.join(", "))?;
                }
                f.write_char('\n')?;
            }
            for (rows, report) in [(&table.only_a, A), (&table.only_b, B)] {
                if !rows.is_empty() {
                    writeln!(
                        f,
                        "{name}: rows only in {report}: {}",
                        table.rows_text(rows)
                    )?;
                }
            }
        }
        for field in self.fields.iter().take(SHOWN_FIELDS) {
            let hint = if field == ACCOUNTS_DIGEST {
                " (an account, a role assignment or a grant differs; the report does not say \
                 which)"
            } else {
                ""
            };
            writeln!(f, "differs: {field}{hint}")?;
        }
        let more = self.fields.len().saturating_sub(SHOWN_FIELDS);
        if more > 0 {
            writeln!(f, "differs: {more} more members")?;
        }
        writeln!(
            f,
            "Not compared, because it describes the run (data-migration.md §11.3):"
        )?;
        for left_out in LEFT_OUT {
            let seen = if self.left_out.contains(&left_out.path) {
                "differs"
            } else {
                "the same"
            };
            writeln!(f, "- {}, {} ({seen})", left_out.path, left_out.reason)?;
        }
        if !self.run_columns.is_empty() {
            writeln!(
                f,
                "Not in the digests, because the run makes the value (data-migration.md §11.2):"
            )?;
        }
        for run in &self.run_columns {
            writeln!(
                f,
                "- {}.{}, {}",
                run.table,
                run.column,
                run.value.describe()
            )?;
        }
        writeln!(f, "{}", self.verdict())
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;

    /// A value of a row, which no text may show.
    const SECRET: &str = "titkos név";

    /// A digest made of `digit`.
    fn digest(digit: char) -> String {
        digit.to_string().repeat(64)
    }

    /// A column of `digests` whose two digests are `digest`.
    fn column(name: &str, digest: &Value) -> Value {
        json!({
            "column": name, "generated": 0, "run_value": null, "expected": digest,
            "found": digest,
        })
    }

    /// The list `checks` of a completed run.
    fn run_checks() -> Value {
        Check::ALL
            .into_iter()
            .map(|check| {
                let reason = check.not_run_here();
                let outcome = if reason.is_some() {
                    "not_run"
                } else {
                    "passed"
                };
                json!({ "check": check.id(), "outcome": outcome, "detail": reason })
            })
            .collect()
    }

    /// The report of a completed run, with an entity table, a join table and
    /// a sealed one, which started at `started_at`.
    fn document(started_at: &str) -> Value {
        let checks = json!({ "V1": "passed", "V4": "passed" });
        let mut token = column("preview_token", &json!(digest('3')));
        token["generated"] = json!(1);
        token["run_value"] = json!("new_preview_token");
        json!({
            "report_format": report::REPORT_FORMAT, "digest_format": 1,
            "task": report::TASK_NAME, "outcome": "completed", "started_at": started_at,
            "finished_at": started_at, "duration_ms": 5,
            "arguments": { "mode": "apply", "report": started_at, "snapshot_at": "x" },
            "checks": run_checks(),
            "tables": [
                {
                    "table": "posts", "rows": 3, "checks": checks, "sealed": false,
                    "key": ["id"],
                    "digests": [column("title", &json!(digest('1'))), token],
                    "row_digests": {
                        "9": digest('a'), "10": digest('b'), "101": digest('c'),
                    },
                },
                {
                    "table": "post_labels", "rows": 2, "checks": checks, "sealed": false,
                    "key": ["post_id", "label_id"],
                    "digests": [column("post_id", &json!(digest('2')))],
                    "row_digests": { "9,4": digest('a'), "10,4": digest('b') },
                },
                {
                    "table": "users", "rows": 1, "checks": checks, "sealed": true,
                    "key": ["id"], "digests": [column("name", &Value::Null)],
                    "row_digests": null,
                },
            ],
            "accounts": { "users": 1, "digest": digest('d') },
            "bodies": [{
                "table": "posts",
                "rows": [{ "id": 9, "excerpt": SECRET, "rules": { "N1": 1 } }],
            }],
            "lists": [1, 2],
        })
    }

    /// The first run's report.
    fn first() -> Value {
        document("2026-10-31T18:00:00Z")
    }

    /// The second run's report, changed by `edit`.
    fn second(edit: impl FnOnce(&mut Value)) -> Value {
        let mut document = document("2026-10-31T19:00:00Z");
        edit(&mut document);
        document
    }

    fn parsed(document: &Value) -> ImportReport {
        ImportReport::parse(&document.to_string()).expect("a whole report")
    }

    fn refusal(document: &Value) -> ReportError {
        ImportReport::parse(&document.to_string()).expect_err("refused")
    }

    /// The comparison of the first report with the second one after `edit`.
    fn compared(edit: impl FnOnce(&mut Value)) -> Comparison {
        compare(&parsed(&first()), &parsed(&second(edit))).expect("two runs")
    }

    #[test]
    fn the_arguments_are_the_two_directories() {
        let read = |typed: &[&str]| {
            let typed: Vec<String> = typed.iter().map(|&token| token.to_owned()).collect();
            let given = typed
                .iter()
                .filter_map(|token| token.split_once(':'))
                .map(|(key, value)| (key.to_owned(), value.to_owned()))
                .collect();
            CompareOptions::from_arguments(&given, &typed)
        };
        assert_eq!(
            read(&["b:/reports/2", "a:/reports/1"]),
            Ok(CompareOptions {
                a: PathBuf::from("/reports/1"),
                b: PathBuf::from("/reports/2"),
            })
        );
        for (typed, error) in [
            (&[][..], ArgumentError::Missing { name: A }),
            (&["a:/x"], ArgumentError::Missing { name: B }),
            (&["a:", "b:/x"], ArgumentError::Missing { name: A }),
            (
                &["a:/x", "b:/y", "a:/z"],
                ArgumentError::Repeated { name: A },
            ),
            (
                &["a:/x", "b:/y", "mode:apply"],
                ArgumentError::Unknown {
                    name: "mode".to_owned(),
                },
            ),
        ] {
            assert_eq!(read(typed), Err(error.clone()), "{typed:?}");
            let message = error.to_string();
            assert!(
                message.contains(USAGE) && message.contains("Nothing was compared."),
                "{message}"
            );
        }
    }

    #[test]
    fn two_runs_that_differ_only_in_what_describes_a_run_are_equal() {
        let comparison = compared(|document| {
            document["arguments"]["mode"] = json!("dry-run");
            document["arguments"]["snapshot_at"] = json!("y");
            document["duration_ms"] = json!(77);
        });
        assert!(comparison.is_equal());
        assert_eq!((comparison.rows, comparison.row_tables), (5, 2));
        let text = comparison.to_string();
        for left_out in LEFT_OUT {
            assert!(comparison.left_out.contains(&left_out.path));
            assert!(
                text.contains(&format!(
                    "- {}, {} (differs)",
                    left_out.path, left_out.reason
                )),
                "{text}"
            );
        }
        // Only the value that these digests leave out is named.
        assert!(
            text.contains(
                "\n- posts.preview_token, the new random preview token of a post that had none\n\
                 EQUAL: 5 rows of 2 tables, "
            ),
            "{text}"
        );
        assert_eq!(text.lines().last(), Some(comparison.verdict().as_str()));
        assert!(comparison.verdict().starts_with(EQUAL));

        // The same report argument of two runs is said to be the same.
        let same = compared(|document| document["arguments"]["report"] = json!("other"));
        assert!(!same.left_out.contains(&"arguments.mode"));
        assert!(same.to_string().contains("(the same)"));
    }

    #[test]
    fn a_changed_row_is_named_with_its_columns() {
        let comparison = compared(|document| {
            let posts = &mut document["tables"][0];
            posts["row_digests"]["10"] = json!(digest('e'));
            posts["row_digests"]["9"] = json!(digest('e'));
            posts["digests"][0]["expected"] = json!(digest('e'));
            posts["digests"][0]["found"] = json!(digest('e'));
            document["tables"][1]["row_digests"]["10,4"] = json!(digest('e'));
        });
        assert_eq!(comparison.fields, Vec::<String>::new());
        let text = comparison.to_string();
        assert!(
            text.starts_with(
                "post_labels: rows with other values: post_id 10, label_id 4\n\
                 posts: rows with other values: id 9; id 10 (columns: title)\n"
            ),
            "{text}"
        );
        assert_eq!(
            comparison.verdict(),
            "DIFFERENT: 3 rows of 2 tables and 0 other members differ"
        );
        assert!(!comparison.is_equal());
    }

    #[test]
    fn rows_that_only_one_run_has_are_named_and_the_columns_are_not() {
        let comparison = compared(|document| {
            let posts = &mut document["tables"][0];
            let rows = posts["row_digests"].as_object_mut().expect("rows");
            rows.remove("9");
            rows.insert("102".to_owned(), json!(digest('f')));
            // One row more or less changes the digest of every column.
            posts["digests"][0]["expected"] = json!(digest('e'));
            posts["digests"][0]["found"] = json!(digest('e'));
        });
        let [table] = comparison.tables.as_slice() else {
            panic!("one table");
        };
        assert_eq!(
            (&table.only_a, &table.only_b, &table.changed),
            (&vec![vec![9]], &vec![vec![102]], &Vec::new())
        );
        assert_eq!((table.count(), &table.columns), (2, &Vec::new()));
        assert_eq!(comparison.rows, 6, "a row of either report counts once");
        let text = comparison.to_string();
        assert!(
            text.starts_with("posts: rows only in a: id 9\nposts: rows only in b: id 102\n"),
            "{text}"
        );
    }

    #[test]
    fn a_difference_outside_the_rows_is_named_by_its_place() {
        for (edit, field) in [
            (
                (|document| document["tables"][0]["next_id"] = json!(5)) as fn(&mut Value),
                "tables[posts].next_id (only in b)",
            ),
            (
                |document| document["tables"][0]["rows"] = json!(5),
                "tables[posts].rows",
            ),
            (
                |document| {
                    document["bodies"][0]["rows"][0]["excerpt"] = json!("más");
                },
                "bodies[posts].rows[id 9].excerpt",
            ),
            (
                |document| {
                    document["bodies"][0]["rows"] = json!([]);
                },
                "bodies[posts].rows[id 9] (only in a)",
            ),
            (|document| document["lists"] = json!([1, 3]), "lists[2]"),
            (
                |document| document["lists"] = json!([1]),
                "lists (2 entries in a, 1 in b)",
            ),
            (
                |document| {
                    document["tables"].as_array_mut().expect("a list").pop();
                },
                "tables[users] (only in a)",
            ),
            (
                |document| {
                    document["tables"]
                        .as_array_mut()
                        .expect("a list")
                        .swap(0, 1);
                },
                "tables (another order)",
            ),
            (
                |document| {
                    // A new part of a later step: compared without a change here.
                    document["files"] = json!({ "written": 3 });
                },
                "files (only in b)",
            ),
            (
                |document| {
                    // No row says so, so the file was edited.
                    document["tables"][0]["digests"][0]["found"] = json!(digest('9'));
                },
                "tables[posts].digests[title]",
            ),
            (
                |document| {
                    document["bodies"][0]["rows"][0]["rules"][SECRET] = json!(1);
                },
                "bodies[posts].rows[id 9].rules.(a name that is not shown) (only in b)",
            ),
        ] {
            let comparison = compared(edit);
            assert_eq!(comparison.fields, [field]);
            assert!(!comparison.is_equal(), "{field}");
            let text = comparison.to_string();
            assert!(text.contains(&format!("differs: {field}\n")), "{text}");
            assert!(!text.contains("titkos"), "{text}");
        }
    }

    #[test]
    fn a_changed_account_shows_only_in_the_one_digest() {
        let comparison = compared(|document| document["accounts"]["digest"] = json!(digest('e')));
        assert_eq!(comparison.fields, [ACCOUNTS_DIGEST]);
        assert!(
            comparison.to_string().starts_with(
                "differs: accounts.digest (an account, a role assignment or a grant differs; the \
                 report does not say which)\n"
            ),
            "{comparison}"
        );
    }

    #[test]
    fn a_table_that_one_run_seals_differs_in_that() {
        let comparison = compared(|document| {
            let table = &mut document["tables"][1];
            table["sealed"] = json!(true);
            table["row_digests"] = Value::Null;
            table["digests"] = json!([column("post_id", &Value::Null)]);
        });
        assert_eq!(comparison.fields, ["tables[post_labels].sealed"]);
        assert_eq!((comparison.rows, comparison.row_tables), (3, 1));
    }

    #[test]
    fn a_long_list_of_members_is_cut_and_counted() {
        let comparison = compared(|document| {
            for number in 0..SHOWN_FIELDS + 3 {
                document[format!("member_{number}")] = json!(1);
            }
        });
        let text = comparison.to_string();
        assert_eq!(
            text.lines()
                .filter(|line| line.starts_with("differs: member_"))
                .count(),
            SHOWN_FIELDS
        );
        assert!(text.contains("\ndiffers: 3 more members\n"), "{text}");
        assert!(
            comparison
                .verdict()
                .contains("0 rows of 0 tables and 53 other members"),
            "{text}"
        );
    }

    #[test]
    fn one_run_and_two_recipes_are_not_compared() {
        let report = parsed(&first());
        assert_eq!(compare(&report, &report), Err(PairError::SameRun));
        let other = parsed(&second(|document| document["digest_format"] = json!(2)));
        let error = compare(&report, &other).expect_err("two recipes");
        assert_eq!(error, PairError::DigestFormats { a: 1, b: 2 });
        assert!(error.to_string().contains("recipe 1"), "{error}");
        // The clock may give two runs one start; their directories differ.
        let quick = parsed(&second(|document| {
            document["started_at"] = first()["started_at"].clone();
            document["finished_at"] = first()["finished_at"].clone();
        }));
        assert!(compare(&report, &quick).expect("two runs").is_equal());
    }

    #[test]
    fn a_value_that_the_digests_leave_out_unlisted_is_refused() {
        let error = refusal(&second(|document| {
            let title = &mut document["tables"][0]["digests"][0];
            title["generated"] = json!(1);
            title["run_value"] = json!("account_pid");
        }));
        assert_eq!(
            error,
            ReportError::UnlistedRunValue {
                table: "posts".to_owned(),
                column: "title".to_owned(),
            }
        );
        assert!(error.to_string().contains("posts.title"), "{error}");
        // The kind of value counts, not the column alone.
        let error = refusal(&second(|document| {
            document["tables"][0]["digests"][1]["run_value"] = json!("history_time");
        }));
        assert!(
            matches!(error, ReportError::UnlistedRunValue { .. }),
            "{error}"
        );
    }

    #[test]
    fn a_report_that_says_nothing_about_the_import_is_refused() {
        assert_eq!(refusal(&json!([])), ReportError::NotAReport);
        assert_eq!(refusal(&json!("x")), ReportError::NotAReport);
        for (member, value, error) in [
            ("task", json!("content_normalize"), ReportError::OtherTask),
            (
                "report_format",
                json!(0),
                ReportError::OtherFormat { found: 0 },
            ),
            ("report_format", json!("1"), ReportError::NotAReport),
            ("digest_format", Value::Null, ReportError::NoDigests),
            ("outcome", json!("failed"), ReportError::NotCompleted),
            ("tables", json!([]), malformed("tables")),
            ("tables", json!({}), malformed("tables")),
            ("checks", Value::Null, ReportError::NoChecks),
            ("checks", json!([]), malformed("checks")),
            ("accounts", Value::Null, malformed("accounts.digest")),
        ] {
            assert_eq!(
                refusal(&second(|document| document[member] = value)),
                error,
                "{member}"
            );
        }
    }

    /// The list of the run's checks says for each that it passed, and for the
    /// ones that no run has a result for that it did not run: "not run" in
    /// both reports is no pass.
    #[test]
    fn a_run_whose_list_of_checks_says_less_than_passed_is_refused() {
        for (at, outcome, check) in [
            (7, "failed", "V8"),
            (7, "not_run", "V8"),
            (0, "not_run", "V1"),
            // As in a report from before the build that has them.
            (4, "not_run", "V5"),
            (5, "not_run", "V6"),
            (10, "yes", "V11"),
        ] {
            let error = refusal(&second(|document| {
                document["checks"][at]["outcome"] = json!(outcome);
            }));
            assert_eq!(error, ReportError::RunCheckNotPassed { check }, "{outcome}");
        }
        assert_eq!(
            ReportError::RunCheckNotPassed { check: "V8" }.to_string(),
            "the check V8 did not pass in its run: read its report, fix that and run the import \
             again"
        );
        let edits: [fn(&mut Value); 3] = [
            // V12, which no run passes by itself.
            |document| document["checks"][11]["outcome"] = json!("passed"),
            // One that no build knows, and two in each other's place.
            |document| {
                document["checks"]
                    .as_array_mut()
                    .expect("a list")
                    .push(json!({ "check": "V16", "outcome": "passed", "detail": null }));
            },
            |document| {
                document["checks"]
                    .as_array_mut()
                    .expect("a list")
                    .swap(0, 1);
            },
        ];
        for edit in edits {
            assert_eq!(refusal(&second(edit)), malformed("checks"));
        }
        // The list of an importer from before V15.
        let older = refusal(&second(|document| {
            document["checks"].as_array_mut().expect("a list").pop();
        }));
        assert_eq!(older, ReportError::CheckMissing { check: "V15" });
        assert!(
            older
                .to_string()
                .contains("run the import again with this image"),
            "{older}"
        );
        assert!(
            ReportError::NoChecks
                .to_string()
                .contains("run the import again with this image")
        );
    }

    /// The parts beside the tables are compared member by member, and each
    /// difference is named by its place.
    #[test]
    fn a_difference_in_the_new_parts_is_named_by_its_place() {
        let with_parts = |rows: u32| {
            move |document: &mut Value| {
                document["resolutions_sha256"] = json!(digest('a'));
                document["shapes"] = json!({
                    "known": [{ "id": 5, "shape": SECRET, "rows": rows, "occurrences": rows }],
                    "unknown": [],
                });
                document["checks"][7]["detail"] = if rows == 1 {
                    Value::Null
                } else {
                    json!(SECRET)
                };
            }
        };
        let mut a = first();
        with_parts(1)(&mut a);
        let equal = compare(&parsed(&a), &parsed(&second(with_parts(1)))).expect("two runs");
        assert!(equal.is_equal());
        let differing = compare(&parsed(&a), &parsed(&second(with_parts(2)))).expect("two runs");
        assert_eq!(
            differing.fields,
            [
                "checks[V8].detail",
                "shapes.known[id 5].occurrences",
                "shapes.known[id 5].rows",
            ]
        );
        assert!(!differing.to_string().contains(SECRET));
        // Another list of resolutions is no run over the same input.
        let other = compare(
            &parsed(&a),
            &parsed(&second(|document| {
                with_parts(1)(document);
                document["resolutions_sha256"] = json!(digest('b'));
            })),
        )
        .expect("two runs");
        assert_eq!(other.fields, ["resolutions_sha256"]);
    }

    #[test]
    fn a_table_with_a_failed_check_or_a_damaged_member_is_refused() {
        let failed = refusal(&second(|document| {
            document["tables"][0]["checks"]["V4"] = json!("not_run");
        }));
        assert_eq!(
            failed.to_string(),
            "the check V4 of the table posts did not pass in its run: read its report, fix that \
             and run the import again"
        );
        for (member, value) in [
            ("checks", json!({ "V1": "passed" })),
            ("sealed", Value::Null),
            ("sealed", json!(true)),
            ("key", json!([])),
            ("key", json!([5])),
            ("digests", json!([])),
            ("digests", json!([{ "column": "title" }])),
            (
                "digests",
                json!([{
                    "column": "title", "generated": 0, "run_value": null, "expected": "x",
                    "found": "x",
                }]),
            ),
            ("row_digests", Value::Null),
            ("row_digests", json!({ "9,4": digest('a') })),
            ("row_digests", json!({ SECRET: digest('a') })),
            ("row_digests", json!({ "9": SECRET })),
        ] {
            let error = refusal(&second(|document| {
                document["tables"][0][member] = value.clone();
            }));
            // A table marked as sealed still has its digests.
            let named = if value == json!(true) {
                "digests"
            } else {
                member
            };
            assert_eq!(
                error,
                malformed(format!("tables[posts].{named}")),
                "{member}: {value}"
            );
            assert!(!error.to_string().contains("titkos"), "{error}");
        }
        for name in [json!(SECRET), json!(""), Value::Null] {
            let error = refusal(&second(|document| document["tables"][0]["table"] = name));
            assert_eq!(error, malformed("tables"));
        }
        let same_table = refusal(&second(|document| {
            document["tables"][1] = document["tables"][0].clone();
        }));
        assert_eq!(same_table, malformed("tables"));
        let twice = refusal(&second(|document| {
            let title = document["tables"][0]["digests"][0].clone();
            document["tables"][0]["digests"][1] = title;
        }));
        assert_eq!(twice, malformed("tables[posts].digests"));
    }

    #[test]
    fn a_text_that_is_no_json_is_refused_by_its_line() {
        let whole = first().to_string();
        assert_eq!(
            ImportReport::parse(&whole[..whole.len() - 1]),
            Err(ReportError::Truncated { line: 1 })
        );
        assert_eq!(
            ImportReport::parse("{\n  titkos"),
            Err(ReportError::NotJson { line: 2, column: 3 })
        );
    }

    /// A row's digest by its id.
    fn rows() -> impl Strategy<Value = BTreeMap<u32, char>> {
        proptest::collection::btree_map(
            any::<u32>(),
            proptest::sample::select(vec!['a', 'b', 'c']),
            0..20,
        )
    }

    /// Any JSON value, a few levels deep, whose texts all hold [`SECRET`].
    fn any_json() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::from),
            any::<i64>().prop_map(Value::from),
            "[a-z]{0,3}".prop_map(|text| Value::from(format!("{text}{SECRET}"))),
        ];
        leaf.prop_recursive(3, 24, 4, |inner| {
            prop_oneof![
                proptest::collection::vec(inner.clone(), 0..4).prop_map(Value::from),
                proptest::collection::btree_map(
                    proptest::sample::select(vec![
                        "id", "table", "column", "digests", "checks", SECRET,
                    ]),
                    inner,
                    0..4
                )
                .prop_map(|members| {
                    Value::Object(
                        members
                            .into_iter()
                            .map(|(name, value)| (name.to_owned(), value))
                            .collect(),
                    )
                }),
            ]
        })
    }

    proptest! {
        /// The comparison names exactly the rows that differ, each once and
        /// on its side.
        #[test]
        fn the_rows_that_differ_are_exactly_those_named(a in rows(), b in rows()) {
            let digests = |rows: &BTreeMap<u32, char>| -> Value {
                rows.iter()
                    .map(|(id, digit)| (id.to_string(), Value::from(digest(*digit))))
                    .collect::<Map<_, _>>()
                    .into()
            };
            let mut one = first();
            one["tables"][0]["row_digests"] = digests(&a);
            let two = second(|document| document["tables"][0]["row_digests"] = digests(&b));
            let comparison = compare(&parsed(&one), &parsed(&two)).expect("two runs");
            let ids = |rows: Vec<&u32>| -> Vec<Vec<i64>> {
                rows.into_iter().map(|id| vec![i64::from(*id)]).collect()
            };
            let only_a = ids(a.keys().filter(|id| !b.contains_key(id)).collect());
            let only_b = ids(b.keys().filter(|id| !a.contains_key(id)).collect());
            let changed = ids(
                a.iter()
                    .filter(|(id, digit)| b.get(id).is_some_and(|other| other != *digit))
                    .map(|(id, _)| id)
                    .collect(),
            );
            prop_assert_eq!(comparison.is_equal(), a == b);
            let found = comparison.tables.first().map_or_else(Default::default, |table| {
                (table.only_a.clone(), table.only_b.clone(), table.changed.clone())
            });
            prop_assert_eq!(found, (only_a, only_b, changed));
        }

        /// Whatever a part of the report holds, the comparison neither panics
        /// nor shows a text of it, and it is equal exactly when the two parts
        /// are.
        #[test]
        fn no_text_shows_a_value_of_a_report(a in any_json(), b in any_json()) {
            let mut one = first();
            one["part"] = a.clone();
            let two = second(|document| document["part"] = b.clone());
            let comparison = compare(&parsed(&one), &parsed(&two)).expect("two runs");
            prop_assert_eq!(comparison.is_equal(), a == b);
            prop_assert!(!comparison.to_string().contains("titkos"));
        }

        /// Any file is either a report or refused by a text that shows
        /// nothing of it.
        #[test]
        fn no_refusal_shows_a_value_of_the_file(member in 0_usize..9, value in any_json()) {
            let names = [
                "tables", "accounts", "task", "outcome", "report_format", "digest_format",
                "arguments", "started_at", "checks",
            ];
            let edited = second(|document| document[names[member]] = value.clone());
            for text in [edited.to_string(), value.to_string(), format!("{SECRET}{value}")] {
                if let Err(error) = ImportReport::parse(&text) {
                    prop_assert!(!error.to_string().contains("titkos"), "{}", error);
                }
            }
        }
    }
}
