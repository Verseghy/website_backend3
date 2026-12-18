//! The lint behind V1 and V2 of the legacy import (data-migration.md §10):
//! what the source session read of a legacy table comes from the session's
//! rows, never from the rows that a step decoded.
//!
//! A table step's `decode` hands over `read`, a `SourceRows`, beside its
//! decoded rows (`tasks::import_mysql::writer::Decoded`), and V1 and V2 of
//! the target table compare with it. Built from the decoded rows, it would
//! leave out every row that the decode left out, and both checks would pass
//! on a lost row. Every decode so far maps each row or fails, so no test
//! of a step can tell where its `read` came from; this lint keeps the one way
//! to build it in one place. In `src/`, only the type's own file
//! ([`DEFINITION`]) and `row::source_rows` ([`SESSION_READER`]), which takes
//! the ids from the rows that the session read, may name `SourceRows::new`.
//!
//! The `#[cfg(test)]` items are skipped: a unit test may build any read it
//! needs, as the tests under `tests/` do.
//!
//! Limits: a text check, like the rest of `tests/architecture.rs`. It does
//! not see the type under another name (`use ... SourceRows as Read`), and it
//! cannot tell which rows a step hands to `row::source_rows`: recipe 4 of the
//! project skill says that a step hands the session's rows of its table, and
//! review checks it.

use std::{fs, path::Path};

use super::{
    admin_mounts::{Piece, pieces, test_items},
    src_dir,
};

/// The file, relative to `src/`, that defines `SourceRows`.
const DEFINITION: &str = "domain/import_mysql/tables.rs";

/// The file, relative to `src/`, of `row::source_rows`, the one builder of
/// what the session read.
const SESSION_READER: &str = "tasks/import_mysql/row.rs";

/// The lines of `source` that build a `SourceRows` with its constructor,
/// outside its `#[cfg(test)]` items: `SourceRows::new`, with or without a
/// path in front or angle brackets around the type, called or named.
///
/// - `source`: the text of a Rust file of `src/`.
fn constructions(source: &str) -> Vec<usize> {
    let (pieces, lines): (Vec<Piece>, Vec<usize>) = pieces(source).into_iter().unzip();
    let skipped = test_items(&pieces);
    let word = |text: &str| Piece::Word(text.to_owned());
    pieces
        .iter()
        .enumerate()
        .filter(|(index, _)| !skipped.iter().any(|range| range.contains(index)))
        .filter(|(index, piece)| {
            if **piece != word("SourceRows") {
                return false;
            }
            // `<SourceRows>::new` has the closing bracket between the type
            // and the path separator.
            let mut rest = &pieces[index + 1..];
            if let [Piece::Punct('>'), after @ ..] = rest {
                rest = after;
            }
            rest.starts_with(&[Piece::PathSep, word("new")])
        })
        .map(|(index, _)| lines[index])
        .collect()
}

#[test]
fn the_import_builds_what_the_session_read_only_from_its_rows() {
    let src = src_dir();
    let mut files = Vec::new();
    super::rust_files(&src, &mut files);
    let mut found = Vec::new();
    let mut readers = Vec::new();
    for file in files {
        let relative = file.strip_prefix(&src).expect("a file of src/");
        let source =
            fs::read_to_string(&file).unwrap_or_else(|error| panic!("{}: {error}", file.display()));
        let lines = constructions(&source);
        if relative == Path::new(DEFINITION) {
            continue;
        }
        if relative == Path::new(SESSION_READER) {
            readers.push(lines.len());
            continue;
        }
        found.extend(
            lines
                .iter()
                .map(|line| format!("src/{}:{line}", relative.display())),
        );
    }
    assert!(
        found.is_empty(),
        "these lines build what the source session read of a legacy table (`SourceRows`) \
         outside `row::source_rows`; V1 and V2 compare the target with it, so it comes from the \
         rows that the session read, never from decoded rows: call \
         `row::source_rows(table, &read.<table>)` in the step's `decode` \
         (data-migration.md §10):\n{}",
        found.join("\n")
    );
    // The check finds the one construction where it has to be, so it cannot
    // pass on files it did not read.
    assert_eq!(
        readers,
        [1],
        "src/{SESSION_READER} should build `SourceRows` once"
    );
}

#[test]
fn the_scanner_flags_each_spelling_of_the_constructor() {
    for (source, line) in [
        ("fn f() { SourceRows::new(table, ids) }", 1),
        (
            "fn f() {\n    tables::SourceRows::new(table, rows.iter().map(|row| row.id))\n}",
            2,
        ),
        (
            "fn f() { crate::domain::import_mysql::tables::SourceRows::new(t, i) }",
            1,
        ),
        ("fn f() { <SourceRows>::new(table, ids) }", 1),
        ("fn f() { ids.map(SourceRows::new) }", 1),
        ("fn f() {\n    SourceRows\n        ::new(table, ids)\n}", 2),
        // A construction after a test item is found again.
        (
            "#[cfg(test)]\nmod tests;\nfn f() { SourceRows::new(table, ids) }",
            3,
        ),
    ] {
        assert_eq!(constructions(source), [line], "{source}");
    }
    for source in [
        "use crate::domain::import_mysql::tables::SourceRows;",
        "fn f(read: SourceRows) -> SourceRows { read }",
        "fn f() { read.rows(); read.ids(); SourceRows::table(&read); }",
        "fn f() { EntityTable::new(read); SourceTable::new(name); }",
        "// SourceRows::new(table, ids)\nfn f() {}",
        r#"const TEXT: &str = "SourceRows::new";"#,
        "fn f() {}\n#[cfg(test)]\nfn read() { SourceRows::new(table, [1, 2]) }",
        "#[cfg(test)]\nmod tests { fn f() { SourceRows::new(table, ids) } }",
    ] {
        assert_eq!(constructions(source), [0; 0], "{source}");
    }
}
