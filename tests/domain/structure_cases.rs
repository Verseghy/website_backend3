//! The structure case table, `tests/fixtures/structure_cases.json`, against
//! the import normaliser (N5b (3) and (4) of data-migration.md §7.1).
//!
//! Why the table is a file: N5b gives a legacy body the tables, blocks,
//! marks and white space that the admin's editor stores, with a Rust copy of
//! what the editor does (`src/domain/normalise/tables.rs`, `structure.rs` and
//! `text_blocks.rs`). The admin's Vitest test
//! (`admin/src/rich-text/structure-cases.test.ts`) makes the same `stored`
//! body from the same `legacy` one with the editor's own code, so a rule that
//! changes on one side and not on the other fails one of the two tests.
//!
//! A case whose `editor` is not `null` is one where the import stores on
//! purpose another form (data-migration.md §7.4, the readings): `editor` is
//! what the editor makes of the same body, which only the admin's test
//! checks. Each case must leave nothing for review, and its stored form must
//! be the normaliser's fixed point. The file itself is checked too: an
//! unknown or a missing member (`editor` included, which may be `null` but
//! not left out), a repeated name and a case without a change fail.

use std::collections::BTreeSet;

use backend3::domain::normalise::{Step, normalise};
use backend3::domain::rich_text::{SanitizePolicy, Sanitizer};
use serde::Deserialize;

use crate::support::repository_root;

/// The case table's path below the repository root.
const CASES: &str = "tests/fixtures/structure_cases.json";

/// The case table: what it is, and its cases.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CaseFile {
    /// What the file holds, for its readers.
    description: String,
    /// The bodies, the tables' first.
    cases: Vec<Case>,
}

/// One legacy body.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    /// What the case shows, unique in the file.
    name: String,
    /// The legacy body.
    legacy: String,
    /// What the import stores for it.
    stored: String,
    /// What the editor would store instead, or `null` when it stores the
    /// same. The member is required: `deserialize_with` keeps serde from
    /// reading a missing one as `null`.
    #[serde(deserialize_with = "Option::deserialize")]
    editor: Option<String>,
}

/// Reads and parses the case table; panics with what is wrong.
fn read_cases() -> Vec<Case> {
    let path = repository_root().join(CASES);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let file: CaseFile = serde_json::from_str(&text).unwrap_or_else(|error| {
        panic!("{CASES} is not the case table its module documentation describes: {error}")
    });
    assert!(
        !file.description.trim().is_empty(),
        "{CASES} says what it holds"
    );
    file.cases
}

#[test]
fn the_case_table_is_well_formed() {
    let cases = read_cases();
    let mut names = BTreeSet::new();
    for case in &cases {
        assert!(!case.name.trim().is_empty(), "{CASES}: a case has no name");
        assert!(
            names.insert(case.name.as_str()),
            "{}: the name is repeated",
            case.name
        );
        assert_ne!(case.legacy, case.stored, "{}: nothing changes", case.name);
        assert_ne!(
            case.editor.as_ref(),
            Some(&case.stored),
            "{}: the editor stores the same, so `editor` is null",
            case.name
        );
    }
    assert!(!cases.is_empty(), "{CASES} has cases");
}

#[test]
fn every_case_is_what_the_normaliser_writes() {
    let sanitizer = Sanitizer::new(SanitizePolicy::content_v1()).expect("a valid policy");
    for Case {
        name,
        legacy,
        stored,
        ..
    } in read_cases()
    {
        let out = normalise(&legacy, &sanitizer)
            .unwrap_or_else(|error| panic!("{name}: the body was refused: {error}"));
        assert_eq!(out.html, stored, "{name}");
        assert!(
            out.report.hits().any(|(rule, _)| rule.step() == Step::N5b),
            "{name}: {:?}",
            out.report
        );
        assert!(
            !out.report.has_unplanned_removals(),
            "{name}: {:?}",
            out.report
        );
        let again = normalise(&stored, &sanitizer)
            .unwrap_or_else(|error| panic!("{name}: the stored form was refused: {error}"));
        assert_eq!(again.html, stored, "{name}");
        assert!(!again.report.has_hits(), "{name}: {:?}", again.report);
    }
}
