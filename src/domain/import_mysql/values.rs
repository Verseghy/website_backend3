//! The global rules for legacy values (docs/design/data-migration.md §5.3):
//! what a value read from the source must be before a step may use it.
//!
//! The task decodes the driver's rows (`tasks::import_mysql::row`) and hands
//! every value to a [`LegacyCell`], which knows where the value stands: the
//! legacy table, the row's key and the column. A value that the import cannot
//! read stops the run, in `apply` and in a dry run alike (data-migration.md
//! §4.2), with a [`ValueRefusal`] that names all three:
//!
//! - text that is not valid UTF-8, or that holds U+0000, which PostgreSQL's
//!   `text` and `jsonb` cannot store;
//! - a `tinyint(1)` other than 0 and 1;
//! - a row's own id outside 1 to 4,294,967,295, the range of the legacy
//!   `int unsigned` keys, and a reference that a `bigint` cannot hold;
//! - a NULL in a legacy column that is `NOT NULL`. The schema fingerprint
//!   rules it out, so it means that a step reads a nullable column as if it
//!   were not.
//!
//! These are not the rows that a rule of the target refuses, which a dry run
//! collects (ADR 0047, [`super::tables`]). A NULL of a nullable legacy column
//! whose target column is `NOT NULL` is one of those
//! ([`super::tables::TargetRule::not_null`]), and so is a reference to a row
//! that is not there, 0 included, which the target's foreign key refuses.
//!
//! No message shows a text value. A legacy row may hold a person's name, an
//! e-mail address or a password hash, and the error ends up in the log; the
//! table, the key and the column are enough to find it.

use std::{fmt, num::NonZeroU32};

use super::source_tables::SourceTable;

/// The key of a row, as messages and the run report name it: `id 5`, or
/// `labels_id 3, posts_id 12` for a join table, which has no id of its own.
///
/// A legacy row and the target row it becomes have the same key, because
/// every id is preserved (data-migration.md §5.1).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RowKey(Vec<(&'static str, i64)>);

impl RowKey {
    /// The key of a row with an `id`.
    ///
    /// - `id`: the row's id.
    #[must_use]
    pub fn id(id: i64) -> Self {
        Self(vec![("id", id)])
    }

    /// The key made of `columns`.
    ///
    /// - `columns`: the key's columns with their values, in the order
    ///   messages show them. Empty for a row whose key could not be read.
    #[must_use]
    pub const fn new(columns: Vec<(&'static str, i64)>) -> Self {
        Self(columns)
    }
}

impl fmt::Display for RowKey {
    /// `id 5`; `labels_id 3, posts_id 12`; `a row without a readable key`
    /// for an empty key.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return f.write_str("a row without a readable key");
        }
        for (index, (column, value)) in self.0.iter().enumerate() {
            let separator = if index == 0 { "" } else { ", " };
            write!(f, "{separator}{column} {value}")?;
        }
        Ok(())
    }
}

/// Which rule of data-migration.md §5.3 a legacy value breaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueProblem {
    /// Text that is not valid UTF-8.
    InvalidUtf8 {
        /// How many bytes at the start of the value are valid.
        valid_up_to: usize,
    },
    /// Text that holds U+0000.
    Nul,
    /// A flag that is neither 0 nor 1.
    NotBoolean {
        /// The value.
        found: i64,
    },
    /// A NULL in a legacy column that is `NOT NULL`.
    Null,
    /// A number that no legacy id can be.
    NotAnId {
        /// The value.
        found: u64,
    },
}

impl fmt::Display for ValueProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUtf8 { valid_up_to } => write!(
                f,
                "the text is not valid UTF-8 (the first invalid byte is at offset {valid_up_to})"
            ),
            Self::Nul => {
                f.write_str("the text holds the character U+0000, which PostgreSQL cannot store")
            }
            Self::NotBoolean { found } => {
                write!(f, "the value is {found}, but a tinyint(1) flag is 0 or 1")
            }
            Self::Null => f.write_str("the value is NULL, but the legacy column is NOT NULL"),
            Self::NotAnId { found } => write!(
                f,
                "the value is {found}, but a legacy id is a number from 1 to {}",
                u32::MAX
            ),
        }
    }
}

/// A legacy value that stops the run.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "refusing to import: the legacy table `{}`, {key}, column `{column}`: {problem} \
     (data-migration.md §5.3). The editors fix it in the current admin before the final dump, or, \
     where the admin cannot repair the value, the importer needs a rule for it. Never edit the \
     legacy database (ADR 0017 §4)",
    table.name()
)]
pub struct ValueRefusal {
    /// The legacy table.
    pub table: SourceTable,
    /// The row's key.
    pub key: RowKey,
    /// The column.
    pub column: &'static str,
    /// The rule the value breaks.
    pub problem: ValueProblem,
}

/// Where a legacy value stands, which every refusal names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LegacyCell<'a> {
    /// The legacy table.
    pub table: SourceTable,
    /// The row's key.
    pub key: &'a RowKey,
    /// The column.
    pub column: &'static str,
}

impl LegacyCell<'_> {
    /// The value of a legacy column that is `NOT NULL`.
    ///
    /// - `value`: the value, `None` for NULL.
    ///
    /// # Errors
    ///
    /// [`ValueProblem::Null`] for NULL.
    pub fn required<T>(&self, value: Option<T>) -> Result<T, ValueRefusal> {
        value.ok_or_else(|| self.refuse(ValueProblem::Null))
    }

    /// The text of `bytes`, verbatim: not trimmed, not normalised, with
    /// nothing decoded (data-migration.md §5.3).
    ///
    /// - `bytes`: the value as the `utf8mb4` session returned it.
    ///
    /// # Errors
    ///
    /// [`ValueProblem::InvalidUtf8`] for bytes that are not UTF-8, and
    /// [`ValueProblem::Nul`] for text with a U+0000.
    pub fn text(&self, bytes: Vec<u8>) -> Result<String, ValueRefusal> {
        let text = String::from_utf8(bytes).map_err(|error| {
            self.refuse(ValueProblem::InvalidUtf8 {
                valid_up_to: error.utf8_error().valid_up_to(),
            })
        })?;
        if text.contains('\0') {
            return Err(self.refuse(ValueProblem::Nul));
        }
        Ok(text)
    }

    /// The flag of a `tinyint(1)`: 0 is `false`, 1 is `true`.
    ///
    /// - `value`: the number the column holds.
    ///
    /// # Errors
    ///
    /// [`ValueProblem::NotBoolean`] for any other number: MySQL stores every
    /// `tinyint` in such a column, and PHP would have read it as true.
    pub fn boolean(&self, value: i64) -> Result<bool, ValueRefusal> {
        match value {
            0 => Ok(false),
            1 => Ok(true),
            found => Err(self.refuse(ValueProblem::NotBoolean { found })),
        }
    }

    /// The row's own id `value`, which the target row keeps.
    ///
    /// - `value`: the number the column holds.
    ///
    /// # Errors
    ///
    /// [`ValueProblem::NotAnId`] for 0, which MySQL never issues, and for a
    /// number above the `int unsigned` of the legacy keys.
    pub fn id(&self, value: u64) -> Result<NonZeroU32, ValueRefusal> {
        u32::try_from(value)
            .ok()
            .and_then(NonZeroU32::new)
            .ok_or_else(|| self.refuse(ValueProblem::NotAnId { found: value }))
    }

    /// The id `value` of another row, unchanged. Whether that row exists is
    /// the target's foreign key to say, whose refusal a dry run collects
    /// (ADR 0047 §2), so 0 passes here.
    ///
    /// - `value`: the number the column holds.
    ///
    /// # Errors
    ///
    /// [`ValueProblem::NotAnId`] for a number that a `bigint` cannot hold,
    /// which only a `bigint unsigned` can have (`model_has_roles.model_id`).
    pub fn reference(&self, value: u64) -> Result<i64, ValueRefusal> {
        i64::try_from(value).map_err(|_| self.refuse(ValueProblem::NotAnId { found: value }))
    }

    /// The refusal of this cell's value for `problem`.
    fn refuse(&self, problem: ValueProblem) -> ValueRefusal {
        ValueRefusal {
            table: self.table,
            key: self.key.clone(),
            column: self.column,
            problem,
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn cell<'a>(key: &'a RowKey, column: &'static str) -> LegacyCell<'a> {
        LegacyCell {
            table: SourceTable::from_name("posts_labels").expect("allow-listed"),
            key,
            column,
        }
    }

    /// The refusal of label 5's `name` for `problem`, as text.
    fn refusal(problem: &str) -> String {
        format!(
            "refusing to import: the legacy table `posts_labels`, id 5, column `name`: {problem} \
             (data-migration.md §5.3). The editors fix it in the current admin before the final \
             dump, or, where the admin cannot repair the value, the importer needs a rule for it. \
             Never edit the legacy database (ADR 0017 §4)"
        )
    }

    #[test]
    fn a_key_shows_its_columns() {
        assert_eq!(RowKey::id(5).to_string(), "id 5");
        assert_eq!(
            RowKey::new(vec![("labels_id", 3), ("posts_id", 12)]).to_string(),
            "labels_id 3, posts_id 12"
        );
        assert_eq!(
            RowKey::new(Vec::new()).to_string(),
            "a row without a readable key"
        );
    }

    #[test]
    fn every_refusal_names_the_table_the_row_and_the_column() {
        let key = RowKey::id(5);
        let cell = cell(&key, "name");
        for (message, problem) in [
            (
                cell.required(None::<bool>).expect_err("NULL").to_string(),
                "the value is NULL, but the legacy column is NOT NULL",
            ),
            (
                // "Hí" and a lone continuation byte.
                cell.text(b"H\xc3\xad\x80".to_vec())
                    .expect_err("not UTF-8")
                    .to_string(),
                "the text is not valid UTF-8 (the first invalid byte is at offset 3)",
            ),
            (
                cell.text(b"H\0rek".to_vec()).expect_err("NUL").to_string(),
                "the text holds the character U+0000, which PostgreSQL cannot store",
            ),
            (
                cell.boolean(2).expect_err("2").to_string(),
                "the value is 2, but a tinyint(1) flag is 0 or 1",
            ),
            (
                cell.boolean(-1).expect_err("-1").to_string(),
                "the value is -1, but a tinyint(1) flag is 0 or 1",
            ),
            (
                cell.id(0).expect_err("0").to_string(),
                "the value is 0, but a legacy id is a number from 1 to 4294967295",
            ),
            (
                cell.id(1 << 32).expect_err("2^32").to_string(),
                "the value is 4294967296, but a legacy id is a number from 1 to 4294967295",
            ),
            (
                cell.reference(1 << 63).expect_err("2^63").to_string(),
                "the value is 9223372036854775808, but a legacy id is a number from 1 to \
                 4294967295",
            ),
        ] {
            assert_eq!(message, refusal(problem));
        }
    }

    #[test]
    fn values_within_the_rules_pass_verbatim() {
        let key = RowKey::id(5);
        let cell = cell(&key, "name");
        assert_eq!(cell.required(Some(7)), Ok(7));
        assert_eq!(cell.boolean(0), Ok(false));
        assert_eq!(cell.boolean(1), Ok(true));
        assert_eq!(cell.text(Vec::new()), Ok(String::new()));
        // Not trimmed, not normalised (the second i is `i` and U+0301), no
        // entity decoded.
        let legacy = "  Hírek \u{feff}\r\n Hi\u{301}rek &amp; 😀 ";
        assert_eq!(cell.text(legacy.into()), Ok(legacy.to_owned()));
        assert_eq!(cell.id(u64::from(u32::MAX)), Ok(NonZeroU32::MAX));
        // A reference that points nowhere is the foreign key's to refuse.
        assert_eq!(cell.reference(0), Ok(0));
        assert_eq!(cell.reference((1 << 63) - 1), Ok(i64::MAX));
    }

    proptest! {
        #[test]
        fn text_passes_exactly_when_it_is_utf8_without_nul(
            bytes in prop_oneof![
                proptest::collection::vec(any::<u8>(), 0..40),
                any::<String>().prop_map(String::into_bytes),
            ],
        ) {
            let key = RowKey::id(1);
            let expected = std::str::from_utf8(&bytes)
                .ok()
                .filter(|text| !text.contains('\0'))
                .map(str::to_owned);
            prop_assert_eq!(cell(&key, "name").text(bytes).ok(), expected);
        }

        #[test]
        fn a_flag_passes_exactly_for_zero_and_one(value in prop_oneof![-3i64..4, any::<i64>()]) {
            let key = RowKey::id(1);
            let expected = [(0, false), (1, true)]
                .into_iter()
                .find_map(|(number, flag)| (number == value).then_some(flag));
            prop_assert_eq!(cell(&key, "name").boolean(value).ok(), expected);
        }

        #[test]
        fn an_id_passes_unchanged_or_not_at_all(
            value in prop_oneof![0u64..4, (u64::from(u32::MAX) - 2)..(u64::from(u32::MAX) + 3), any::<u64>()],
        ) {
            let key = RowKey::id(1);
            match cell(&key, "name").id(value) {
                Ok(id) => prop_assert_eq!(u64::from(id.get()), value),
                Err(_) => prop_assert!(value == 0 || value > u64::from(u32::MAX)),
            }
        }

        #[test]
        fn no_refusal_shows_the_text(secret in "[a-z]{12}") {
            let key = RowKey::id(1);
            for tail in [&b"\xff"[..], b"\0"] {
                let refusal = cell(&key, "name")
                    .text([secret.as_bytes(), tail].concat())
                    .expect_err("refused");
                prop_assert!(!refusal.to_string().contains(&secret), "{}", refusal);
            }
        }
    }
}
