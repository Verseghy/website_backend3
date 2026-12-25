//! Reads the values of a legacy row (docs/design/data-migration.md §5.3).
//!
//! A step reads the rows of its table with `source::select_rows` in the
//! source session and decodes each through a [`LegacyRow`], which knows the
//! table and the row's key, so that a value that breaks a global rule stops
//! the run with a message that names table, row and column. The rules are
//! pure (`domain::import_mysql::values`); only the driver's types stay here.
//!
//! Which method reads a column depends on the legacy column, never on the
//! target's: [`LegacyRow::text`] and the others are for a legacy column that
//! is `NOT NULL`, [`LegacyRow::optional_text`] for one that admits NULL. A
//! NULL whose target column is `NOT NULL` then refuses only its row, through
//! `TargetRule::not_null` and `EntityTable::refuse`, so a dry run collects it
//! (ADR 0047 §2).
//!
//! Text is read as bytes, not as the driver's `String`: the driver would
//! refuse invalid UTF-8 with an error that names the column but not the row.
//! This file sends nothing to the source.

use std::{collections::HashSet, num::NonZeroU32};

use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use loco_rs::{Error, Result};
use serde_json::Value;
use sqlx::{MySql, Row, mysql::MySqlRow, types::Json};

use super::source::source_error;
use crate::domain::import_mysql::{
    source_tables::SourceTable,
    tables::SourceRows,
    values::{LegacyCell, RowKey},
};

/// How many errors one message about the decoding shows, over every table of
/// the run together: as many as the problems of a dry run
/// (`defects::SHOWN_PROBLEMS`). The rows that break a rule about a whole table
/// (`pages::check_dropped_columns`, `Menu::new`) are one error, whose message
/// cuts its own ids.
const SHOWN_ERRORS: usize = 50;

/// One row of a legacy table, with its key.
pub struct LegacyRow<'r> {
    table: SourceTable,
    key: RowKey,
    row: &'r MySqlRow,
}

impl<'r> LegacyRow<'r> {
    /// The row `row` of `table`, whose key is `key_columns`.
    ///
    /// - `table`: the legacy table the row was read from.
    /// - `row`: the row, which holds the key columns.
    /// - `key_columns`: the id columns of the table's primary key: `id`, or
    ///   the two columns of a join table. They only name the row here, so a
    ///   join table's reference to a row that is not there passes
    ///   ([`Self::reference`]).
    ///
    /// # Errors
    ///
    /// A key column that is missing, or whose value is no number that a
    /// `bigint` can hold.
    pub fn new(
        table: SourceTable,
        row: &'r MySqlRow,
        key_columns: &[&'static str],
    ) -> Result<Self> {
        let mut legacy = Self {
            table,
            key: RowKey::new(Vec::new()),
            row,
        };
        // A key column that cannot be read is named itself; the empty key
        // shows as a row without a readable one.
        let key = key_columns
            .iter()
            .map(|column| Ok((*column, legacy.reference(column)?)))
            .collect::<Result<Vec<_>>>()?;
        legacy.key = RowKey::new(key);
        Ok(legacy)
    }

    /// The row's own id in `column`, which the target row keeps. An id of
    /// another row is read with [`Self::reference`].
    ///
    /// - `column`: the unsigned integer column of the row's id.
    ///
    /// # Errors
    ///
    /// A value that is no legacy id, or a column that is missing or of
    /// another type.
    pub fn id(&self, column: &'static str) -> Result<NonZeroU32> {
        let value = self.required::<u64>(column)?;
        self.cell(column).id(value).map_err(Error::msg)
    }

    /// The id of another row in `column`, unchanged. A row that is not there
    /// is the target's foreign key to refuse, which a dry run collects.
    ///
    /// - `column`: an unsigned integer column that is `NOT NULL`.
    ///
    /// # Errors
    ///
    /// A number that a `bigint` cannot hold, or a column that is missing or
    /// of another type.
    pub fn reference(&self, column: &'static str) -> Result<i64> {
        let value = self.required::<u64>(column)?;
        self.cell(column).reference(value).map_err(Error::msg)
    }

    /// The id of another row in `column`, unchanged, or `None` for NULL,
    /// which stays NULL (data-migration.md §5.3).
    ///
    /// - `column`: an unsigned integer column that admits NULL.
    ///
    /// # Errors
    ///
    /// As [`Self::reference`], but for NULL.
    pub fn optional_reference(&self, column: &'static str) -> Result<Option<i64>> {
        self.value::<u64>(column)?
            .map(|value| self.cell(column).reference(value).map_err(Error::msg))
            .transpose()
    }

    /// The text in `column`, verbatim.
    ///
    /// - `column`: a text column that is `NOT NULL`.
    ///
    /// # Errors
    ///
    /// A value that is NULL, is not valid UTF-8 or holds U+0000, or a column
    /// that is missing or of another type.
    pub fn text(&self, column: &'static str) -> Result<String> {
        let bytes = self.required::<Vec<u8>>(column)?;
        self.cell(column).text(bytes).map_err(Error::msg)
    }

    /// The text in `column`, verbatim, or `None` for NULL, which stays NULL
    /// (data-migration.md §5.3) unless the target column is `NOT NULL`.
    ///
    /// - `column`: a text column that admits NULL.
    ///
    /// # Errors
    ///
    /// As [`Self::text`], but for NULL.
    pub fn optional_text(&self, column: &'static str) -> Result<Option<String>> {
        self.value::<Vec<u8>>(column)?
            .map(|bytes| self.cell(column).text(bytes).map_err(Error::msg))
            .transpose()
    }

    /// The number in the `smallint unsigned` column `column`, unchanged, or
    /// `None` for NULL: a code such as `colleagues_data.category`, which
    /// data-migration.md §5.3 copies as a `smallint` and which must be one
    /// that the target knows. That is the step's rule: a code that the target
    /// does not know, like a NULL for a `NOT NULL` target column, refuses only
    /// its row, which a dry run collects (ADR 0047 §2).
    ///
    /// - `column`: a `smallint unsigned` column that admits NULL.
    ///
    /// # Errors
    ///
    /// A column that is missing or of another type.
    pub fn optional_code(&self, column: &'static str) -> Result<Option<u16>> {
        self.value(column)
    }

    /// The number in the `smallint unsigned` column `column`, unchanged: a
    /// code such as `canteen_menus.type`, which data-migration.md §5.3
    /// copies as a `smallint` and which must be one that the target knows.
    /// As for [`Self::optional_code`], that is the step's rule, which refuses
    /// only the row.
    ///
    /// - `column`: a `smallint unsigned` column that is `NOT NULL`.
    ///
    /// # Errors
    ///
    /// A value that is NULL, or a column that is missing or of another type.
    pub fn code(&self, column: &'static str) -> Result<u16> {
        self.required(column)
    }

    /// The number in the `int unsigned` column `column`, unchanged, or `None`
    /// for NULL: `menu_items.lft`, the item's place in the nested set, which
    /// is no id of a row and which only orders the items (data-migration.md
    /// §6.11).
    ///
    /// - `column`: an `int unsigned` column that admits NULL.
    ///
    /// # Errors
    ///
    /// A column that is missing or of another type.
    pub fn optional_number(&self, column: &'static str) -> Result<Option<u32>> {
        self.value(column)
    }

    /// The instant in the `TIMESTAMP` column `column`, or `None` for NULL,
    /// which the step replaces with `snapshot_at` and counts in the report
    /// (data-migration.md §5.2).
    ///
    /// - `column`: a `TIMESTAMP` column, read in the `+00:00` source session,
    ///   so that the value the server returns is UTC.
    ///
    /// # Errors
    ///
    /// A column that is missing or of another type.
    pub fn optional_instant(&self, column: &'static str) -> Result<Option<DateTime<Utc>>> {
        self.value(column)
    }

    /// The instant in the `DATETIME` column `column`, which Laravel wrote as
    /// UTC wall time and the import reads as UTC (data-migration.md §5.2).
    /// The driver decodes a `DATETIME` with no conversion of time zone.
    ///
    /// - `column`: a `DATETIME` column that is `NOT NULL`.
    ///
    /// # Errors
    ///
    /// A value that is NULL, or a column that is missing or of another type.
    /// MySQL's zero `DATETIME`, `0000-00-00 00:00:00`, counts as NULL: the
    /// driver reads it so ([`Self::optional_date`]), and the run stops on it.
    pub fn utc_datetime(&self, column: &'static str) -> Result<DateTime<Utc>> {
        self.required(column)
    }

    /// The wall time in the `DATETIME` column `column`, as it stands: an
    /// event's start or end, which an editor typed as Europe/Budapest wall
    /// time (data-migration.md §5.2). The driver decodes a `DATETIME` with no
    /// conversion of time zone, whatever the session's `time_zone`; the step
    /// converts it to its instant through the one Budapest module (ADR 0010
    /// points 5 and 6), never here.
    ///
    /// - `column`: a `DATETIME` column that is `NOT NULL`.
    ///
    /// # Errors
    ///
    /// A value that is NULL, or a column that is missing or of another type.
    /// MySQL's zero `DATETIME` counts as NULL, as for [`Self::utc_datetime`].
    pub fn wall_datetime(&self, column: &'static str) -> Result<NaiveDateTime> {
        self.required(column)
    }

    /// The calendar day in the `DATE` column `column`, or `None` for NULL.
    ///
    /// MySQL's zero date, `0000-00-00`, is `None` too: sqlx-mysql 0.9.1
    /// reads a zero `DATE`, `DATETIME` or `TIMESTAMP` as NULL and does not
    /// make the raw value public, so this reader cannot tell the two apart.
    /// A zero date therefore imports as no date: the table's CHECK refuses a
    /// published post without one, and a draft is listed as exempted from
    /// the date rule (data-migration.md §4.3). The legacy data holds no zero
    /// date (research: SYNTHESIS §4.6.1, §4.10), and Laravel's strict
    /// session refused one (`NO_ZERO_DATE`).
    ///
    /// - `column`: a `DATE` column that admits NULL.
    ///
    /// # Errors
    ///
    /// A column that is missing or of another type.
    pub fn optional_date(&self, column: &'static str) -> Result<Option<NaiveDate>> {
        self.value(column)
    }

    /// The calendar day in the `DATE` column `column`, such as
    /// `canteen_data.date`.
    ///
    /// - `column`: a `DATE` column that is `NOT NULL`.
    ///
    /// # Errors
    ///
    /// A value that is NULL, or a column that is missing or of another type.
    /// MySQL's zero date, `0000-00-00`, counts as NULL: the driver reads it
    /// so ([`Self::optional_date`]), and the run stops on it. The legacy data
    /// holds none (research: SYNTHESIS §4.10).
    pub fn date(&self, column: &'static str) -> Result<NaiveDate> {
        self.required(column)
    }

    /// The JSON value in the `json` column `column`, as MySQL returns it.
    ///
    /// - `column`: a `json` column that is `NOT NULL`. MySQL accepts only
    ///   valid JSON into one, so its value always parses.
    ///
    /// # Errors
    ///
    /// A value that is NULL or does not parse, or a column that is missing or
    /// of another type.
    pub fn json(&self, column: &'static str) -> Result<Value> {
        self.required::<Json<Value>>(column).map(|json| json.0)
    }

    /// The flag in the `tinyint(1)` column `column`.
    ///
    /// - `column`: a signed integer column that is `NOT NULL`, as every flag
    ///   of the legacy schema is.
    ///
    /// # Errors
    ///
    /// A value that is NULL or neither 0 nor 1, or a column that is missing
    /// or of another type.
    pub fn boolean(&self, column: &'static str) -> Result<bool> {
        // As a number: the driver's `bool` reads every number but 0 as true.
        let value = self.required::<i64>(column)?;
        self.cell(column).boolean(value).map_err(Error::msg)
    }

    /// The value in `column`, which is `NOT NULL` in the legacy schema, or
    /// the refusal of a NULL.
    fn required<T>(&self, column: &'static str) -> Result<T>
    where
        T: sqlx::Decode<'r, MySql> + sqlx::Type<MySql>,
    {
        let value = self.value(column)?;
        self.cell(column).required(value).map_err(Error::msg)
    }

    /// The value in `column` as the driver decodes it, `None` for NULL.
    fn value<T>(&self, column: &'static str) -> Result<Option<T>>
    where
        T: sqlx::Decode<'r, MySql> + sqlx::Type<MySql>,
    {
        self.row.try_get(column).map_err(|error| {
            let table = self.table.name();
            source_error(
                &format!("reading `{table}`.`{column}` ({})", self.key),
                &error,
            )
        })
    }

    /// Where the value of `column` stands.
    fn cell(&self, column: &'static str) -> LegacyCell<'_> {
        LegacyCell {
            table: self.table,
            key: &self.key,
            column,
        }
    }
}

/// The decoded `rows` of one legacy table. Every row that cannot be decoded
/// is named, not only the first, so that one run shows them all.
///
/// - `rows`: the result of each row, in the order of the source.
///
/// # Errors
///
/// The error of every bad row, in the order of the source. A row has one, for
/// its first column that cannot be read, because its decoding ends there.
pub fn decoded<T>(rows: impl Iterator<Item = Result<T>>) -> Result<Vec<T>, Unread> {
    let mut unread = Unread::default();
    let kept = rows.filter_map(|row| unread.keep(row)).collect();
    if unread.errors.is_empty() {
        Ok(kept)
    } else {
        Err(unread)
    }
}

/// The errors of the legacy rows that could not be decoded, one per row: what
/// the `decode` of a step returns for its tables, and [`super::run`] for those
/// of every step together.
///
/// A step with several tables keeps the result of each and goes on, because a
/// `?` after the first table would hide the bad rows of the others until the
/// next run. The errors stay apart until [`Self::into_error`] makes the one
/// message of the run, so that its limit and the removal of what two steps
/// both found are over all of them.
#[derive(Debug, Default)]
pub struct Unread {
    errors: Vec<Error>,
}

impl Unread {
    /// The value of `result`, or `None` for one that could not be decoded,
    /// whose errors are kept.
    ///
    /// - `result`: a decoded row, table or step.
    pub fn keep<T>(&mut self, result: Result<T, impl Into<Self>>) -> Option<T> {
        result
            .map_err(|unread| self.errors.extend(unread.into().errors))
            .ok()
    }

    /// The one error for everything that was kept: a single one as it is, and
    /// of several the messages, each of which names its table and row, one
    /// below the other: the first [`SHOWN_ERRORS`] of them and a count of the
    /// rest.
    ///
    /// An error that two steps found is said once: the pages step and the menu
    /// step both decode the menu, and the labels step and the run the labels of
    /// the posts.
    #[must_use]
    pub fn into_error(mut self) -> Error {
        let mut said = HashSet::new();
        self.errors.retain(|error| said.insert(error.to_string()));
        if self.errors.len() == 1 {
            return self.errors.remove(0);
        }
        let mut lines: Vec<String> = self
            .errors
            .iter()
            .take(SHOWN_ERRORS)
            .map(ToString::to_string)
            .collect();
        if let more @ 1.. = self.errors.len().saturating_sub(SHOWN_ERRORS) {
            lines.push(format!("and {more} more"));
        }
        Error::Message(lines.join("\n"))
    }
}

/// An error that is not about one row, such as a rule about a whole table, is
/// kept beside those of the rows.
impl From<Error> for Unread {
    fn from(error: Error) -> Self {
        Self {
            errors: vec![error],
        }
    }
}

/// The one error of [`Unread::into_error`], for a caller that decodes a single
/// step.
impl From<Unread> for Error {
    fn from(unread: Unread) -> Self {
        unread.into_error()
    }
}

/// What the source session read of the legacy table `table`, a table keyed by
/// its own `id`: how many rows it has and their ids, which V1 and V2 of the
/// target table compare with (data-migration.md §10).
///
/// - `table`: the legacy table.
/// - `rows`: every row that the session read of it, each with its `id`.
///
/// A step reads them from the session's rows themselves, apart from the rows
/// it decodes, so that nothing it does with those changes what the checks
/// expect (`writer::Decoded`). It does so after it has decoded its rows,
/// which refuse a row without a readable `id` first, so a run stops on the
/// same row and with the same message as before the read was counted.
///
/// # Errors
///
/// A row whose `id` is missing, or is no number that a `bigint` can hold.
pub fn source_rows(table: SourceTable, rows: &[MySqlRow]) -> Result<SourceRows> {
    let ids = rows
        .iter()
        .map(|row| LegacyRow::new(table, row, &["id"])?.reference("id"))
        .collect::<Result<Vec<i64>>>()?;
    Ok(SourceRows::new(table, ids))
}
