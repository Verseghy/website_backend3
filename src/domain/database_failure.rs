//! What the log line of a failed database statement may say about it
//! (ADR 0023 §9, "Logs").
//!
//! Why this module exists: the error that the database driver returns
//! carries the server's whole report. Its `DETAIL` quotes the refused row
//! for a CHECK or NOT NULL violation ("Failing row contains (...)") and the
//! key for a unique or foreign key violation ("Key (name)=(...)"), and the
//! message of a few data exceptions quotes the input. Those are values that
//! a request sent, which ADR 0023 §9 never logs, like the request body
//! itself. So the line of a database failure names facts about the schema
//! and about the kind of failure, and nothing the rows hold:
//! [`DatabaseFailure`] is that line's content, and it has no place for any
//! other text.
//!
//! - **The kind** ([`FailureKind`]): what failed, as a stable `snake_case`
//!   name. For an error that the server reported, it follows from the
//!   SQLSTATE ([`Sqlstate::kind`]): the condition names of PostgreSQL's
//!   class 23, the integrity constraint violations, where a row's values
//!   are refused (PostgreSQL 18 documentation, Appendix A), and
//!   `server_error` for every other code. The other kinds name a failure
//!   before or after the server: no connection, a value that did not
//!   convert, no row.
//! - **The SQLSTATE**: the server's five-character code, kept only in its
//!   documented form ([`Sqlstate::parse`]).
//! - **The constraint, the table and the column**: the names of schema
//!   objects that the server reports with the error (a NOT NULL violation
//!   names its table and column, but no constraint). Each is kept only when
//!   it has the shape of a name that PostgreSQL makes ([`identifier`]), so
//!   a field that a driver ever filled with other text could not carry a
//!   value into the log.
//!
//! The server's message, its detail and hint, and the driver's own text are
//! never part of it. `models::database_failure` reads these facts from the
//! driver's error; `controllers::error` writes the line.

use std::fmt;

/// The longest name, in bytes, that PostgreSQL gives a schema object:
/// `NAMEDATALEN - 1`, 63 in every standard build; it truncates longer ones.
pub const MAX_IDENTIFIER_BYTES: usize = 63;

/// What failed in the database, for the `error.kind` of the log line.
///
/// The first eight variants are errors that the server reported, whose
/// SQLSTATE decides the variant ([`Sqlstate::kind`]); the others are
/// failures that the server did not report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FailureKind {
    /// SQLSTATE 23505: a unique index or constraint refused the row.
    UniqueViolation,
    /// SQLSTATE 23503: a foreign key refused the row, or the delete of a
    /// row that others refer to.
    ForeignKeyViolation,
    /// SQLSTATE 23502: a NOT NULL column got no value.
    NotNullViolation,
    /// SQLSTATE 23514: a CHECK constraint refused the row.
    CheckViolation,
    /// SQLSTATE 23P01: an exclusion constraint refused the row.
    ExclusionViolation,
    /// SQLSTATE 23001: a `RESTRICT` foreign key refused a change.
    RestrictViolation,
    /// SQLSTATE 23000, and any other code of class 23 that PostgreSQL may
    /// add: an integrity constraint refused the row.
    IntegrityConstraintViolation,
    /// Any other error that the server reported; the SQLSTATE says which.
    ServerError,
    /// No connection of the pool came free in time.
    ConnectionTimeout,
    /// The pool was closed while the statement waited for a connection.
    ConnectionClosed,
    /// Talking to the server failed: the network, TLS, the protocol, or the
    /// driver's connection worker.
    Connection,
    /// A value read from the database did not convert into its Rust type,
    /// or the result had no such column.
    Decode,
    /// A value did not convert into what the statement sends.
    Encode,
    /// A statement that needs a row found none.
    RecordNotFound,
    /// An insert wrote no row.
    RecordNotInserted,
    /// An update changed no row.
    RecordNotUpdated,
    /// Any other failure inside the ORM, before or after the statement.
    Orm,
    /// Any other failure inside the driver.
    Driver,
}

impl FailureKind {
    /// Every kind, in the order of the declaration.
    pub const ALL: [Self; 18] = [
        Self::UniqueViolation,
        Self::ForeignKeyViolation,
        Self::NotNullViolation,
        Self::CheckViolation,
        Self::ExclusionViolation,
        Self::RestrictViolation,
        Self::IntegrityConstraintViolation,
        Self::ServerError,
        Self::ConnectionTimeout,
        Self::ConnectionClosed,
        Self::Connection,
        Self::Decode,
        Self::Encode,
        Self::RecordNotFound,
        Self::RecordNotInserted,
        Self::RecordNotUpdated,
        Self::Orm,
        Self::Driver,
    ];

    /// The kind's name in the log line: PostgreSQL's condition name for the
    /// kinds of class 23, `snake_case` for the others. A log search matches
    /// on it, so a name never changes.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::UniqueViolation => "unique_violation",
            Self::ForeignKeyViolation => "foreign_key_violation",
            Self::NotNullViolation => "not_null_violation",
            Self::CheckViolation => "check_violation",
            Self::ExclusionViolation => "exclusion_violation",
            Self::RestrictViolation => "restrict_violation",
            Self::IntegrityConstraintViolation => "integrity_constraint_violation",
            Self::ServerError => "server_error",
            Self::ConnectionTimeout => "connection_timeout",
            Self::ConnectionClosed => "connection_closed",
            Self::Connection => "connection",
            Self::Decode => "decode",
            Self::Encode => "encode",
            Self::RecordNotFound => "record_not_found",
            Self::RecordNotInserted => "record_not_inserted",
            Self::RecordNotUpdated => "record_not_updated",
            Self::Orm => "orm",
            Self::Driver => "driver",
        }
    }

    /// Whether the kind is one that the server reports, with a SQLSTATE:
    /// the first eight.
    #[must_use]
    pub const fn is_reported_by_the_server(self) -> bool {
        matches!(
            self,
            Self::UniqueViolation
                | Self::ForeignKeyViolation
                | Self::NotNullViolation
                | Self::CheckViolation
                | Self::ExclusionViolation
                | Self::RestrictViolation
                | Self::IntegrityConstraintViolation
                | Self::ServerError
        )
    }
}

/// A SQLSTATE in its documented form: five characters, each a digit or an
/// upper-case ASCII letter (PostgreSQL 18 documentation, Appendix A).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Sqlstate([u8; 5]);

impl Sqlstate {
    /// The SQLSTATE of `code`, or `None` when it is not in the documented
    /// form, so that nothing else reaches the log as a SQLSTATE.
    ///
    /// - `code`: the code as the server reported it.
    #[must_use]
    pub fn parse(code: &str) -> Option<Self> {
        let bytes: [u8; 5] = code.as_bytes().try_into().ok()?;
        bytes
            .iter()
            .all(|byte| byte.is_ascii_digit() || byte.is_ascii_uppercase())
            .then_some(Self(bytes))
    }

    /// The code as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        // `parse` admits ASCII digits and letters only, which are UTF-8.
        std::str::from_utf8(&self.0).unwrap_or_default()
    }

    /// The kind of an error that the server reported with this code: the
    /// condition of class 23 that it names, the class itself
    /// ([`FailureKind::IntegrityConstraintViolation`]) for a code of class
    /// 23 that is not listed, as the SQL standard lets an application read
    /// an unknown code by its first two characters, and
    /// [`FailureKind::ServerError`] for every other class.
    #[must_use]
    pub fn kind(&self) -> FailureKind {
        match self.as_str() {
            "23505" => FailureKind::UniqueViolation,
            "23503" => FailureKind::ForeignKeyViolation,
            "23502" => FailureKind::NotNullViolation,
            "23514" => FailureKind::CheckViolation,
            "23P01" => FailureKind::ExclusionViolation,
            "23001" => FailureKind::RestrictViolation,
            code if code.starts_with("23") => FailureKind::IntegrityConstraintViolation,
            _ => FailureKind::ServerError,
        }
    }
}

impl fmt::Display for Sqlstate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// `name`, when it has the shape of a name that PostgreSQL gives a schema
/// object: 1 to [`MAX_IDENTIFIER_BYTES`] bytes and no control character.
/// `None` otherwise, and the log line then leaves the name out.
///
/// - `name`: a constraint, table or column name as the server reported it.
#[must_use]
pub fn identifier(name: &str) -> Option<&str> {
    (!name.is_empty() && name.len() <= MAX_IDENTIFIER_BYTES && !name.chars().any(char::is_control))
        .then_some(name)
}

/// What the log line of a failed database statement says about it: its
/// kind, and for an error that the server reported, the SQLSTATE and the
/// schema objects it names. The module documentation says why there is
/// nothing else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatabaseFailure {
    /// What failed.
    pub kind: FailureKind,
    /// The server's code, when the server reported the error.
    pub sqlstate: Option<Sqlstate>,
    /// The constraint that refused the row, when the server names one.
    pub constraint: Option<String>,
    /// The table of the row, when the server names one.
    pub table: Option<String>,
    /// The column, when the server names one (a NOT NULL violation does).
    pub column: Option<String>,
}

impl DatabaseFailure {
    /// The failure of an error that the server reported.
    ///
    /// - `code`: its SQLSTATE; one that is missing or not in the documented
    ///   form is left out and gives [`FailureKind::ServerError`].
    /// - `constraint`, `table`, `column`: the schema objects that the server
    ///   named; each is kept only when it passes [`identifier`].
    #[must_use]
    pub fn reported(
        code: Option<&str>,
        constraint: Option<&str>,
        table: Option<&str>,
        column: Option<&str>,
    ) -> Self {
        let sqlstate = code.and_then(Sqlstate::parse);
        let name = |name: Option<&str>| name.and_then(identifier).map(str::to_owned);
        Self {
            kind: sqlstate.map_or(FailureKind::ServerError, |code| code.kind()),
            sqlstate,
            constraint: name(constraint),
            table: name(table),
            column: name(column),
        }
    }

    /// A failure that the server did not report, which has a kind only.
    ///
    /// - `kind`: what failed. A kind that the server reports is turned into
    ///   [`FailureKind::ServerError`] without a SQLSTATE, the most that can
    ///   be said of it without one.
    #[must_use]
    pub const fn unreported(kind: FailureKind) -> Self {
        Self {
            kind: if kind.is_reported_by_the_server() {
                FailureKind::ServerError
            } else {
                kind
            },
            sqlstate: None,
            constraint: None,
            table: None,
            column: None,
        }
    }
}

impl fmt::Display for DatabaseFailure {
    /// The failure in one line, for a `Debug` or `Display` of an error that
    /// holds it: `check_violation (SQLSTATE 23514, constraint
    /// labels_name_check, table labels)`, or the kind alone.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.kind.name())?;
        let facts = [
            ("SQLSTATE", self.sqlstate.as_ref().map(Sqlstate::as_str)),
            ("constraint", self.constraint.as_deref()),
            ("table", self.table.as_deref()),
            ("column", self.column.as_deref()),
        ];
        let mut separator = " (";
        for (label, value) in facts {
            if let Some(value) = value {
                write!(formatter, "{separator}{label} {value}")?;
                separator = ", ";
            }
        }
        if separator == ", " {
            formatter.write_str(")")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use proptest::prelude::*;

    use super::*;

    #[test]
    fn every_kind_has_its_own_stable_snake_case_name() {
        let names: Vec<&str> = FailureKind::ALL.iter().map(|kind| kind.name()).collect();
        assert_eq!(
            names,
            [
                "unique_violation",
                "foreign_key_violation",
                "not_null_violation",
                "check_violation",
                "exclusion_violation",
                "restrict_violation",
                "integrity_constraint_violation",
                "server_error",
                "connection_timeout",
                "connection_closed",
                "connection",
                "decode",
                "encode",
                "record_not_found",
                "record_not_inserted",
                "record_not_updated",
                "orm",
                "driver",
            ]
        );
        assert_eq!(
            names.iter().collect::<HashSet<_>>().len(),
            names.len(),
            "{names:?}"
        );
    }

    #[test]
    fn the_server_reports_the_first_eight_kinds() {
        for (index, kind) in FailureKind::ALL.into_iter().enumerate() {
            assert_eq!(kind.is_reported_by_the_server(), index < 8, "{kind:?}");
        }
    }

    #[test]
    fn class_23_names_its_conditions_and_every_other_class_is_a_server_error() {
        // PostgreSQL 18 documentation, Appendix A, class 23, in full.
        for (code, kind) in [
            ("23000", FailureKind::IntegrityConstraintViolation),
            ("23001", FailureKind::RestrictViolation),
            ("23502", FailureKind::NotNullViolation),
            ("23503", FailureKind::ForeignKeyViolation),
            ("23505", FailureKind::UniqueViolation),
            ("23514", FailureKind::CheckViolation),
            ("23P01", FailureKind::ExclusionViolation),
            // A code of the class that PostgreSQL may add later.
            ("23P99", FailureKind::IntegrityConstraintViolation),
            ("23999", FailureKind::IntegrityConstraintViolation),
            ("42P01", FailureKind::ServerError),
            ("40001", FailureKind::ServerError),
            ("22P02", FailureKind::ServerError),
            ("57014", FailureKind::ServerError),
            ("XX000", FailureKind::ServerError),
            ("02300", FailureKind::ServerError),
        ] {
            let sqlstate = Sqlstate::parse(code).expect(code);
            assert_eq!(sqlstate.kind(), kind, "{code}");
            assert_eq!(sqlstate.as_str(), code);
            assert_eq!(sqlstate.to_string(), code);
        }
    }

    #[test]
    fn only_the_documented_form_is_a_sqlstate() {
        for code in [
            "",
            "2351",
            "235140",
            "23p01",
            " 2351",
            "2351 ",
            "235\u{1}4",
            "ÁÉ123",
            "23\u{0}14",
            "Failing row contains (1, x)",
        ] {
            assert_eq!(Sqlstate::parse(code), None, "{code:?}");
        }
    }

    #[test]
    fn an_identifier_is_a_name_postgresql_could_make() {
        let longest = "x".repeat(MAX_IDENTIFIER_BYTES);
        // „ő” is two bytes: 31 of them and an „x” are 63 bytes.
        let accented = format!("{}x", "ő".repeat(31));
        for name in [
            "labels",
            "labels_name_check",
            "Címkék",
            "with space",
            longest.as_str(),
            accented.as_str(),
        ] {
            assert_eq!(identifier(name), Some(name), "{name:?}");
        }
        let too_long = "x".repeat(MAX_IDENTIFIER_BYTES + 1);
        let accented_too_long = "ő".repeat(32);
        for name in [
            "",
            too_long.as_str(),
            accented_too_long.as_str(),
            "a\nb",
            "a\u{0}b",
            "tab\there",
            "\u{7f}",
            "\u{85}",
        ] {
            assert_eq!(identifier(name), None, "{name:?}");
        }
    }

    #[test]
    fn a_reported_failure_keeps_the_code_and_the_names_that_pass() {
        assert_eq!(
            DatabaseFailure::reported(
                Some("23514"),
                Some("labels_name_check"),
                Some("labels"),
                None
            ),
            DatabaseFailure {
                kind: FailureKind::CheckViolation,
                sqlstate: Sqlstate::parse("23514"),
                constraint: Some("labels_name_check".to_owned()),
                table: Some("labels".to_owned()),
                column: None,
            }
        );
        let too_long = "x".repeat(MAX_IDENTIFIER_BYTES + 1);
        assert_eq!(
            DatabaseFailure::reported(
                Some("Failing row contains (1, x)"),
                Some(""),
                Some(&too_long),
                Some("name\n")
            ),
            DatabaseFailure {
                kind: FailureKind::ServerError,
                sqlstate: None,
                constraint: None,
                table: None,
                column: None,
            }
        );
        assert_eq!(
            DatabaseFailure::reported(None, None, Some("labels"), Some("name")).kind,
            FailureKind::ServerError
        );
    }

    #[test]
    fn an_unreported_failure_has_its_kind_only() {
        for kind in FailureKind::ALL {
            let failure = DatabaseFailure::unreported(kind);
            let expected = if kind.is_reported_by_the_server() {
                FailureKind::ServerError
            } else {
                kind
            };
            assert_eq!(
                failure,
                DatabaseFailure {
                    kind: expected,
                    sqlstate: None,
                    constraint: None,
                    table: None,
                    column: None,
                }
            );
        }
    }

    #[test]
    fn the_one_line_form_names_the_facts_that_are_known() {
        let failure = DatabaseFailure::reported(
            Some("23514"),
            Some("labels_name_check"),
            Some("labels"),
            None,
        );
        assert_eq!(
            failure.to_string(),
            "check_violation (SQLSTATE 23514, constraint labels_name_check, table labels)"
        );
        let not_null = DatabaseFailure::reported(Some("23502"), None, Some("labels"), Some("name"));
        assert_eq!(
            not_null.to_string(),
            "not_null_violation (SQLSTATE 23502, table labels, column name)"
        );
        assert_eq!(
            DatabaseFailure::unreported(FailureKind::ConnectionTimeout).to_string(),
            "connection_timeout"
        );
    }

    /// Any text, ASCII-heavy so that some of it has the shape of a code.
    fn text() -> impl Strategy<Value = String> {
        prop_oneof![
            "[0-9A-Z]{5}",
            "23[0-9A-Z]{3}",
            "[0-9A-Za-z_ ]{0,70}",
            any::<String>(),
        ]
    }

    proptest! {
        #[test]
        fn a_code_is_kept_exactly_when_it_is_in_the_documented_form(code in text()) {
            let documented = code.len() == 5
                && code.bytes().all(|byte| byte.is_ascii_digit() || byte.is_ascii_uppercase());
            let parsed = Sqlstate::parse(&code);
            prop_assert_eq!(parsed.is_some(), documented);
            if let Some(sqlstate) = parsed {
                prop_assert_eq!(sqlstate.as_str(), code.as_str());
                // Class 23 and only class 23 is a constraint kind.
                prop_assert_eq!(
                    sqlstate.kind() != FailureKind::ServerError,
                    code.starts_with("23")
                );
                prop_assert!(sqlstate.kind().is_reported_by_the_server());
            }
        }

        #[test]
        fn a_name_is_kept_exactly_when_it_has_the_shape_of_one(name in text()) {
            let shaped = !name.is_empty()
                && name.len() <= MAX_IDENTIFIER_BYTES
                && !name.chars().any(char::is_control);
            prop_assert_eq!(identifier(&name), shaped.then_some(name.as_str()));
        }

        #[test]
        fn a_reported_failure_holds_nothing_but_what_passed(
            code in proptest::option::of(text()),
            constraint in proptest::option::of(text()),
            table in proptest::option::of(text()),
            column in proptest::option::of(text()),
        ) {
            let failure = DatabaseFailure::reported(
                code.as_deref(),
                constraint.as_deref(),
                table.as_deref(),
                column.as_deref(),
            );
            let sqlstate = code.as_deref().and_then(Sqlstate::parse);
            prop_assert_eq!(failure.sqlstate, sqlstate);
            prop_assert_eq!(
                failure.kind,
                sqlstate.map_or(FailureKind::ServerError, |code| code.kind())
            );
            let kept = |name: &Option<String>| {
                name.as_deref().and_then(identifier).map(str::to_owned)
            };
            prop_assert_eq!(&failure.constraint, &kept(&constraint));
            prop_assert_eq!(&failure.table, &kept(&table));
            prop_assert_eq!(&failure.column, &kept(&column));
            // The line holds the kept facts and fixed words, and nothing
            // that was left out.
            let line = failure.to_string();
            prop_assert!(line.starts_with(failure.kind.name()));
            prop_assert!(!line.chars().any(char::is_control));
        }
    }
}
