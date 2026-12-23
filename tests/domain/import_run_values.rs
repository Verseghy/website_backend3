//! The closed list of the values that two runs of the import may store
//! differently (`domain::import_mysql::digests::RUN_COLUMNS`) is the one that
//! data-migration.md §11.2 gives, name by name.
//!
//! V12 accepts only these differences. That the list is complete, so that a
//! new random or real-time value fails a test, is what
//! `tests/tasks/import_determinism.rs` shows on two databases.

use std::{collections::BTreeSet, fs};

use backend3::domain::import_mysql::digests::RUN_COLUMNS;

use crate::support::repository_root;

/// The heading of the section with the list.
const SECTION: &str = "\n### 11.2 ";

/// The start of the table's row of the generated values.
const ROW: &str = "| Generated values |";

/// The names in backticks of `text`, in their order.
fn code_names(text: &str) -> impl Iterator<Item = &str> {
    text.split('`').skip(1).step_by(2)
}

#[test]
fn the_design_document_lists_exactly_the_values_of_the_run() {
    let path = repository_root().join("docs/design/data-migration.md");
    let document = fs::read_to_string(path).expect("data-migration.md");
    let (_, section) = document.split_once(SECTION).expect("§11.2");
    let section = section.split("\n### ").next().expect("a section");
    let row = section
        .lines()
        .find(|line| line.starts_with(ROW))
        .expect("the row of the generated values");
    // A column, such as `users.pid`; the row also names a file of the code.
    let documented: BTreeSet<&str> = code_names(row)
        .filter(|name| name.contains('.') && !name.contains('/'))
        .collect();
    let listed: BTreeSet<String> = RUN_COLUMNS
        .iter()
        .map(|run| format!("{}.{}", run.table, run.column))
        .collect();
    assert_eq!(
        documented,
        listed.iter().map(String::as_str).collect(),
        "data-migration.md §11.2 and RUN_COLUMNS name the same columns"
    );
}
