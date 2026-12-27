//! The tables of public-api.md §17.2 name, for every legacy data shape, the
//! test that sends it through the import and asks the public API for it, and
//! this module holds them to the tests that exist.
//!
//! The document says which shapes the public API must survive, and ADR 0019 §2
//! makes that list the condition for retiring backend2: "every shape in the
//! table has a named fixture, and its tests pass". A list like that rots
//! silently, because a row that nobody tests looks like any other. So:
//!
//! - every row of §17.2's first table names a test in its last column, and each
//!   name (`` `module::function` ``) is a test function of `tests/` that runs in
//!   the ordinary run;
//! - §17.2's second table has exactly the rows of the table in ADR 0019 §2, with
//!   its numbers and words, and names for each a fixture that §17.1 or §17.2
//!   has, and such a test.
//!
//! A row of these tables must have a cell for every column, or it is refused by
//! its words: Markdown shows a row in an older form of its table, without the
//! column of the tests, like any other.
//!
//! What a row asks for is not checked here. `tasks::import_public_api`, the test
//! that most rows name, holds its questions to the rows that name it
//! ([`rows_that_name`]) and to the shapes of the second table that name it and
//! have no such row ([`shapes_that_name`]), so that nothing can name it without
//! being asked.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use crate::support::repository_root;

/// The header of the table of the legacy shapes in §17.2.
const SHAPES: &str =
    "| Legacy shape | Production (2026-10-23) | Fixture | Expected through the API | Test |";

/// The header of the table in §17.2 that maps ADR 0019 §2 to fixtures and tests.
const COVERAGE: &str = "| # | Shape of ADR 0019 §2 | Fixture | Test |";

/// The header of the tables of §17.1.
const SEED_FIXTURES: &str = "| Fixture | Shape | Pins |";

/// The header of the table of the shapes in ADR 0019 §2.
const ADR_SHAPES: &str =
    "| # | Shape seen in production | Evidence | Fixture form | Required behaviour |";

/// The text of a file of `docs/design/`.
fn document(path: &str) -> String {
    let path = repository_root().join("docs/design").join(path);
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The trimmed cells of `line`, a row of a table with `columns` columns.
///
/// # Errors
///
/// The row and its number of cells, when it has more or fewer than `columns`.
fn cells(line: &str, columns: usize) -> Result<Vec<String>, String> {
    // One bar off each end and no more, so that a row that ends in `||` has an
    // empty last cell and not one cell less.
    let inner = line.strip_prefix('|').unwrap_or(line);
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    let cells: Vec<String> = inner
        .split('|')
        .map(|cell| cell.trim().to_owned())
        .collect();
    if cells.len() == columns {
        Ok(cells)
    } else {
        Err(format!(
            "a row has {} cells in a table with {columns} columns: {line}",
            cells.len()
        ))
    }
}

/// The rows of every table of `text` that has the header line `header`, each as
/// its trimmed cells, as many as the header has. Fails the test on a row with
/// another number of cells.
fn rows(text: &str, header: &str) -> Vec<Vec<String>> {
    let columns = header.matches('|').count() - 1;
    let mut rows = Vec::new();
    let mut lines = text.lines();
    while lines.by_ref().any(|line| line == header) {
        rows.extend(
            lines
                .by_ref()
                .take_while(|line| line.starts_with('|'))
                .skip(1)
                .map(|line| cells(line, columns).unwrap_or_else(|problem| panic!("{problem}"))),
        );
    }
    rows
}

/// The names in backticks of `cell` that are paths, `module::function`.
fn test_names(cell: &str) -> Vec<&str> {
    cell.split('`')
        .skip(1)
        .step_by(2)
        .filter(|name| name.contains("::"))
        .collect()
}

/// The rows of §17.2's first table whose test column names `test`
/// (`module::function`), by the text of their first cell.
///
/// Only the test of the import asks for them, which a build without the import
/// does not have.
#[cfg(feature = "import-mysql")]
pub(crate) fn rows_that_name(test: &str) -> BTreeSet<String> {
    rows(&document("public-api.md"), SHAPES)
        .into_iter()
        .filter(|row| test_names(&row[4]).contains(&test))
        .map(|row| row[0].clone())
        .collect()
}

/// The numbers of the shapes in §17.2's second table whose test column names
/// `test` (`module::function`) and that [`rows_that_name`] does not cover: none
/// of the shape's fixtures is a row of the first table that names the test. Such
/// a shape has fixtures of §17.1 only, which the API tests write without an
/// import.
#[cfg(feature = "import-mysql")]
pub(crate) fn shapes_that_name(test: &str) -> BTreeSet<u32> {
    let covered = rows_that_name(test);
    rows(&document("public-api.md"), COVERAGE)
        .into_iter()
        .filter(|row| test_names(&row[3]).contains(&test))
        .filter(|row| {
            !row[2]
                .split("; ")
                .filter_map(|fixture| fixture.strip_prefix("17.2 "))
                .any(|fixture| covered.contains(fixture))
        })
        .map(|row| row[0].parse().expect("the number of a shape"))
        .collect()
}

/// Every source file below `directory` that holds the module `module`:
/// `<module>.rs` or `<module>/mod.rs`.
fn module_files(directory: &Path, module: &str) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in fs::read_dir(directory).expect("a directory of tests/") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            let own = path.join("mod.rs");
            if path.ends_with(module) && own.exists() {
                files.push(own);
            }
            files.extend(module_files(&path, module));
        } else if path
            .file_name()
            .is_some_and(|name| *name == *format!("{module}.rs"))
        {
            files.push(path);
        }
    }
    files
}

/// Whether `source` has a test function `name` that the ordinary run runs: one
/// with a test attribute above it and no `#[ignore]`.
fn has_test(source: &str, name: &str) -> bool {
    let lines: Vec<&str> = source.lines().map(str::trim).collect();
    let at = lines.iter().position(|line| {
        line.strip_prefix("async ")
            .unwrap_or(line)
            .strip_prefix("fn ")
            .and_then(|rest| rest.strip_prefix(name))
            .is_some_and(|rest| rest.starts_with('('))
    });
    let Some(at) = at else { return false };
    let attributes: Vec<&str> = lines[..at]
        .iter()
        .rev()
        .take_while(|line| line.starts_with("#[") || line.starts_with("//"))
        .copied()
        .collect();
    attributes
        .iter()
        .any(|line| *line == "#[test]" || line.starts_with("#[tokio::test"))
        && !attributes.iter().any(|line| line.starts_with("#[ignore"))
}

/// What is wrong with the test column `cell`, if anything.
fn problem(cell: &str) -> Option<String> {
    let names = test_names(cell);
    if names.is_empty() {
        return Some("names no test".to_owned());
    }
    names.into_iter().find_map(|name| {
        let (module, function) = name.rsplit_once("::")?;
        let module = module.rsplit("::").next().unwrap_or(module);
        let files = module_files(&repository_root().join("tests"), module);
        let exists = files
            .iter()
            .any(|file| has_test(&fs::read_to_string(file).expect("a source file"), function));
        (!exists).then(|| format!("{name} is no test of tests/ that runs"))
    })
}

#[test]
fn every_row_of_section_17_2_names_a_test_that_exists() {
    let shapes = rows(&document("public-api.md"), SHAPES);
    assert!(shapes.len() >= 23, "the table of §17.2 has its rows");
    let problems: Vec<String> = shapes
        .iter()
        .filter_map(|row| Some(format!("{}: {}", row[0], problem(&row[4])?)))
        .collect();
    assert_eq!(problems, [] as [String; 0]);
    let titles: BTreeSet<&String> = shapes.iter().map(|row| &row[0]).collect();
    assert_eq!(titles.len(), shapes.len(), "no two rows have one name");
}

#[test]
fn every_shape_of_adr_0019_names_a_fixture_and_a_test_that_exist() {
    let api = document("public-api.md");
    let coverage = rows(&api, COVERAGE);
    let first_two = |rows: &[Vec<String>]| -> Vec<(String, String)> {
        rows.iter()
            .map(|row| (row[0].clone(), row[1].clone()))
            .collect()
    };
    let adr = rows(
        &document("adr/0019-scope-parity-tracking-retired-features-release-1-additions.md"),
        ADR_SHAPES,
    );
    assert_eq!(first_two(&coverage), first_two(&adr));

    let titles = |section: &str, header: &str| -> Vec<String> {
        rows(&api, header)
            .iter()
            .map(|row| format!("{section} {}", row[0]))
            .collect()
    };
    let fixtures = [titles("17.1", SEED_FIXTURES), titles("17.2", SHAPES)].concat();
    let mut problems = Vec::new();
    for row in &coverage {
        problems.extend(
            row[2]
                .split("; ")
                .filter(|fixture| !fixtures.iter().any(|known| known == fixture))
                .map(|fixture| format!("{}: no fixture {fixture}", row[1])),
        );
        problems.extend(problem(&row[3]).map(|problem| format!("{}: {problem}", row[1])));
    }
    assert_eq!(problems, [] as [String; 0]);
}

/// A row that somebody writes in the table's old form, without the column of the
/// tests, is no row without a problem, and neither is one with an empty cell
/// there, however its bars are written.
#[test]
fn a_row_without_a_cell_for_its_test_is_found() {
    let old = "| A new shape | 3 posts | one such post | kept as it is";
    for end in ["", " |"] {
        let found = cells(&format!("{old}{end}"), 5).expect_err("a row of four cells");
        assert!(
            found.contains("4 cells in a table with 5 columns") && found.contains("A new shape"),
            "{found}"
        );
    }
    for end in [" ||", " | |"] {
        let row = cells(&format!("{old}{end}"), 5).expect("a row of five cells");
        assert_eq!(problem(&row[4]).as_deref(), Some("names no test"), "{end}");
    }
    let long = cells(&format!("{old} | `x::y` | more |"), 5);
    assert!(long.is_err(), "a cell too many hides the test as well");
}

/// The reader refuses a whole table for such a row.
#[test]
#[should_panic(expected = "a row has 1 cells in a table with 2 columns: | two |")]
fn a_table_with_a_short_row_is_refused() {
    rows(
        "| A | B |\n|---|---|\n| one | `x::y` |\n| two |",
        "| A | B |",
    );
}

/// The reader of the tables and the search for a test see what is missing.
#[test]
fn a_name_without_a_test_is_found() {
    let table = "| A | B |\n|---|---|\n| one | `x::y`; stops: `z::w`, `not_a_path` |\n\ntext\n\
                 | A | B |\n|---|---|\n| two | — |\n| three | |";
    let read = rows(table, "| A | B |");
    let first: Vec<&str> = read.iter().map(|row| row[0].as_str()).collect();
    assert_eq!(first, ["one", "two", "three"]);
    assert_eq!(test_names(&read[0][1]), ["x::y", "z::w"]);
    assert_eq!(test_names(&read[1][1]), [] as [&str; 0]);

    let source = "#[test]\nfn plain() {}\n\n/// Text.\n#[tokio::test]\nasync fn served() {}\n\n\
                  #[test]\n#[ignore = \"slow\"]\nfn left_out() {}\n\nfn helper() {}\n";
    assert!(has_test(source, "plain") && has_test(source, "served"));
    for name in ["left_out", "helper", "plai", "gone"] {
        assert!(!has_test(source, name), "{name}");
    }

    let own = "legacy_shape_table::a_name_without_a_test_is_found";
    assert_eq!(problem(&format!("`{own}`")), None);
    for cell in [
        "",
        "none yet",
        "`legacy_shape_table::rows_that_name`",
        "`legacy_shape_table::a_name_without_a_test`",
        "`no_such_module::a_name_without_a_test_is_found`",
        &format!("`{own}`; the import stops: `import_posts::gone`"),
    ] {
        assert!(problem(cell).is_some(), "{cell}");
    }
}
