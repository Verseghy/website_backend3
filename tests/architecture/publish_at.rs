//! The `publish_at` lint of ADR 0018 §1.6: nothing reads or writes
//! `posts.publish_at` in release 1. The column is reserved for scheduled
//! publishing, and turning it on is a decision of its own.
//!
//! The code of `src/` and `migration/` must not name the column, as an
//! identifier (`publish_at`, `Column::PublishAt`) or in a string literal,
//! such as SQL or a JSON member (`publishAt`). Two files do, and have to
//! ([`DEFINITIONS`]): the migration that creates the column and the generated
//! entity. A `.sql` file there must not name it anywhere, comments included: it
//! is read line by line, not as SQL. The admin needs no check of its own: it
//! sees only what a DTO of `src/dtos/` sends it.
//!
//! The legacy import leaves the column NULL and has to say so, because its
//! writer refuses a row with an unset column (`tasks::import_mysql::writer`).
//! So `publish_at: Set(None)` is allowed in the import task, and nothing
//! else there. Its check V4 then compares the stored column with that NULL
//! (data-migration.md §10), for which the posts' column list names it once:
//! `DigestColumn::transform("publish_at")`, in [`IMPORT_COLUMN_LIST`] alone.
//!
//! Limits: a text check, like the rest of `tests/architecture.rs`. A query
//! that loads whole rows selects the column too, which the check does not
//! count: no code looks at the value. It does not see a name that only the
//! program computes, or one right after an escape (`"\npublish_at"`).

use std::{fs, path::Path};

use super::{
    IMPORT_TASK_DIR,
    admin_mounts::{Piece, pieces},
    sql_dates::source_files,
};

/// The files, relative to the repository root, that define the column.
const DEFINITIONS: &[&str] = &[
    "migration/src/m20261207_200000_posts.rs",
    "src/models/_entities/posts.rs",
];

/// The file with the columns of `posts` that the import's check V4 compares.
const IMPORT_COLUMN_LIST: &str = "src/domain/import_mysql/posts.rs";

/// The lowercase words of one identifier, in snake, camel or upper case:
/// `PublishAt`, `publishAt` and `PUBLISH_AT` are all `publish`, `at`.
fn identifier_words(identifier: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut after_lowercase = false;
    for character in identifier.chars() {
        if character == '_' || (after_lowercase && character.is_uppercase()) {
            words.push(String::new());
        }
        if character != '_' {
            words
                .last_mut()
                .expect("starts with one word")
                .extend(character.to_lowercase());
        }
        after_lowercase = character.is_lowercase();
    }
    words
}

/// Whether an identifier in `text` holds the column's name, alone or as a
/// part, as in `set_publish_at`.
fn names_the_column(text: &str) -> bool {
    text.split(|character: char| !character.is_alphanumeric() && character != '_')
        .any(|identifier| {
            identifier_words(identifier)
                .windows(2)
                .any(|pair| pair == ["publish", "at"])
        })
}

/// Whether the pieces after the field name at `pieces[index]` set it to
/// NULL: `: Set(None)`, with or without a path in front of `Set`.
fn is_set_to_null(pieces: &[Piece], index: usize) -> bool {
    let word = |text: &str| Piece::Word(text.to_owned());
    let mut rest = &pieces[index + 1..];
    let Some((Piece::Punct(':'), value)) = rest.split_first() else {
        return false;
    };
    rest = value;
    while let [Piece::Word(_), Piece::PathSep, after @ ..] = rest {
        rest = after;
    }
    rest.starts_with(&[
        word("Set"),
        Piece::Punct('('),
        word("None"),
        Piece::Punct(')'),
    ])
}

/// Whether the string literal at `pieces[index]` is the whole argument of
/// `DigestColumn::transform(...)`: the column as V4 compares it with the
/// value that the import computes, which is NULL on every row.
fn is_a_compared_column(pieces: &[Piece], index: usize) -> bool {
    let word = |text: &str| Piece::Word(text.to_owned());
    index
        .checked_sub(4)
        .and_then(|start| pieces.get(start..index))
        == Some(&[
            word("DigestColumn"),
            Piece::PathSep,
            word("transform"),
            Piece::Punct('('),
        ])
        && pieces.get(index + 1) == Some(&Piece::Punct(')'))
}

/// The lines of `source` that name the column.
///
/// - `relative`: the file's path below the repository root.
/// - `source`: its text; every line of a `.sql` file counts, any other file is
///   Rust, whose comments do not.
fn uses(relative: &Path, source: &str) -> Vec<usize> {
    if relative
        .extension()
        .is_some_and(|extension| extension == "sql")
    {
        return (1..)
            .zip(source.lines())
            .filter(|(_, text)| names_the_column(text))
            .map(|(line, _)| line)
            .collect();
    }
    let in_import = relative.starts_with(Path::new("src").join(IMPORT_TASK_DIR));
    let in_column_list = relative == Path::new(IMPORT_COLUMN_LIST);
    let (pieces, lines): (Vec<Piece>, Vec<usize>) = pieces(source).into_iter().unzip();
    pieces
        .iter()
        .enumerate()
        .filter(|(index, piece)| match piece {
            Piece::Word(name) => {
                names_the_column(name)
                    && !(in_import && name == "publish_at" && is_set_to_null(&pieces, *index))
            }
            Piece::Literal(text) => {
                names_the_column(text)
                    && !(in_column_list
                        && text == "publish_at"
                        && is_a_compared_column(&pieces, *index))
            }
            Piece::PathSep | Piece::Punct(_) => false,
        })
        .map(|(index, _)| lines[index])
        .collect()
}

#[test]
fn nothing_reads_or_writes_publish_at() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for dir in ["src", "migration"] {
        source_files(&root.join(dir), &mut files);
    }
    let mut found = Vec::new();
    let mut definitions = Vec::new();
    for file in files {
        let relative = file.strip_prefix(root).expect("below the repository root");
        let source = fs::read_to_string(&file).expect("read source");
        let lines = uses(relative, &source);
        if DEFINITIONS.iter().any(|path| relative == Path::new(path)) {
            definitions.push((relative.to_path_buf(), lines.is_empty()));
        } else {
            found.extend(
                lines
                    .iter()
                    .map(|line| format!("{}:{line}", relative.display())),
            );
        }
    }
    assert!(
        found.is_empty(),
        "posts.publish_at is reserved for scheduled publishing, and nothing reads or writes it in \
         release 1 (ADR 0018 §1.6); these lines name it:\n{}",
        found.join("\n")
    );
    // The check finds the name where it has to be, so it cannot pass on
    // files it did not read.
    definitions.sort();
    let expected: Vec<_> = DEFINITIONS
        .iter()
        .map(|path| (Path::new(path).to_path_buf(), false))
        .collect();
    assert_eq!(definitions, expected);
}

#[test]
fn the_scanner_flags_every_spelling_of_the_column() {
    let model = Path::new("src/models/posts.rs");
    for source in [
        "fn f() { post.publish_at }",
        "fn f() { Column::PublishAt.lte(now) }",
        "struct Post { publishAt: String }",
        "const PUBLISH_AT: &str = NAME;",
        "fn set_publish_at() {}",
        "fn f() { ActiveModel { publish_at: Set(None) } }",
        r#"const SQL: &str = "SELECT id FROM posts WHERE publish_at <= now()";"#,
        r##"const SQL: &str = r#"SELECT "publish_at" FROM posts"#;"##,
        r#"#[serde(rename = "publishAt")] struct Other;"#,
    ] {
        assert_eq!(uses(model, source), [1], "{source}");
    }
    assert_eq!(
        uses(model, "fn f() {\n    post\n        .publish_at\n}"),
        [3]
    );
    for source in [
        "// publish_at is reserved\nfn f() {}",
        "/// Not [`Column::PublishAt`].\nfn f() {}",
        "fn f() { unpublish(at); publish(at); published_at; publish_attempt; publishAttempt }",
        r#"const TEXT: &str = "publish at noon";"#,
    ] {
        assert_eq!(uses(model, source), [0; 0], "{source}");
    }
}

#[test]
fn the_scanner_reads_sql_files_whole() {
    let sql = "SELECT 1;\n-- publish_at is due\nUPDATE posts SET published = true\n\
               WHERE \"publish_at\" <= now();\nSELECT published_at;\n";
    // Also below the import task, whose exception is for Rust only.
    for path in ["migration/src/due.sql", "src/tasks/import_mysql/due.sql"] {
        assert_eq!(uses(Path::new(path), sql), [2, 4], "{path}");
    }
}

#[test]
fn the_import_may_only_set_the_column_to_null() {
    let import = Path::new("src/tasks/import_mysql/posts.rs");
    for source in [
        "fn f() { ActiveModel { publish_at: Set(None), id } }",
        "fn f() { ActiveModel { publish_at: ActiveValue::Set(None) } }",
        "fn f() { ActiveModel { publish_at: sea_orm::ActiveValue::Set(None) } }",
    ] {
        assert_eq!(uses(import, source), [0; 0], "{source}");
    }
    for source in [
        "fn f() { ActiveModel { publish_at: Set(Some(at)) } }",
        "fn f() { ActiveModel { publish_at: Set(at) } }",
        "fn f() { ActiveModel { publish_at } }",
        "fn f() { row.publish_at }",
        "fn f() { Column::PublishAt }",
    ] {
        assert_eq!(uses(import, source), [1], "{source}");
    }
    // The same line anywhere else is a write.
    let other = Path::new("src/tasks/import_mysql_report.rs");
    assert_eq!(
        uses(other, "fn f() { ActiveModel { publish_at: Set(None) } }"),
        [1]
    );
}

#[test]
fn only_the_imports_column_list_may_name_the_column_to_check_its_null() {
    let list = Path::new(IMPORT_COLUMN_LIST);
    let compared = r#"const C: [DigestColumn; 1] = [DigestColumn::transform("publish_at")];"#;
    assert_eq!(uses(list, compared), [0; 0]);
    for source in [
        // The legacy row has no such value.
        r#"const C: [DigestColumn; 1] = [DigestColumn::source("publish_at")];"#,
        r#"const C: [Other; 1] = [Other::transform("publish_at")];"#,
        r#"fn f() { DigestColumn::transform("publish_at IS NULL") }"#,
        r#"const C: &str = "publish_at";"#,
        "fn f() { row.publish_at }",
    ] {
        assert_eq!(uses(list, source), [1], "{source}");
    }
    for path in ["src/domain/import_mysql/pages.rs", "src/models/posts.rs"] {
        assert_eq!(uses(Path::new(path), compared), [1], "{path}");
    }
}
