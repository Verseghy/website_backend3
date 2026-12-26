//! The pure rules of the `export_rich_text_bodies` task: its argument, the
//! lines of the file that it writes, and what it prints (editor.md §13.4;
//! data-migration.md §10 V13).
//!
//! **Why the task exists.** The admin's editor must return every imported
//! body byte for byte (data-migration.md §7.1, N9). The editor is
//! TypeScript, so a Node.js program checks it (`admin/scripts/editor-corpus/`),
//! and that program reads no database: this task hands it the stored bodies
//! in one file. The bodies are private, drafts and trashed records among
//! them, so nothing that the task prints, logs or refuses may hold any part
//! of one, and the file goes nowhere but into the directory that the
//! operator names.
//!
//! - **The argument** ([`ExportOptions::from_arguments`]): `dir`, the
//!   directory of the export, which is required, because there is no place
//!   that is private in every environment. Any other argument, one given
//!   twice, an empty value and a path that is not absolute and plain are
//!   refused with a message that names the argument. The task checks the
//!   directory itself, and that it is not inside the published media root
//!   ([`check_dir_outside_media_root`]).
//! - **The file** ([`BODIES_FILE`]): JSON Lines in UTF-8. One line for each
//!   row ([`push_row_line`]), the posts by id and then the pages by id, live
//!   or in the trash, published or not:
//!   `{"resource":"posts","id":12,"policy":"content-v3","body":"<p>...</p>"}`.
//!   `body` is `null` for a row without one, and `""` for an empty body,
//!   which is another thing (data-migration.md §7.1, N9). `policy` is the
//!   row's `content_policy`, `null` where it has none.
//! - **The last line** ([`push_end_line`]) counts the rows of each table:
//!   `{"end":{"posts":2,"pages":1}}`. A file that was cut off has none, or
//!   counts more rows than it holds, so its reader notices.
//!
//! JSON escapes every control character, so a line holds exactly one line
//! feed, its last byte. U+2028 and U+2029 stay as they are, which JSON
//! allows: a reader splits the file at the byte `0x0A`, never with a line
//! reader that takes those two for line ends (Node.js's `readline` does).

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use serde::Serialize;

use super::{
    rich_text::integrity::ContentEntity,
    task_arguments::{is_plain_absolute, repeated_key},
};

/// The task's name, as `backend3-cli task export_rich_text_bodies` calls it
/// and as it locks under (ADR 0016 §4).
pub const TASK_NAME: &str = "export_rich_text_bodies";

/// The argument that names the directory of the export.
pub const DIR: &str = "dir";

/// The usage line, which every refusal of an argument ends with.
pub const USAGE: &str =
    "backend3-cli task export_rich_text_bodies dir:<absolute path of a new or empty directory>";

/// The name of the export's one file, which it gets only when it is whole.
/// `admin/scripts/editor-corpus/export-file.ts` reads the same name.
pub const BODIES_FILE: &str = "bodies.jsonl";

/// The name of the file while it is written. A run that was killed leaves
/// it behind; it holds bodies, so the operator removes the directory.
pub const UNFINISHED_FILE: &str = ".bodies.jsonl.part";

/// The line of a run that found the task's lock held.
pub const SKIPPED: &str = "export_rich_text_bodies: another run of this task holds its lock, so \
                           this one exported nothing\n";

/// The task's argument, read and checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportOptions {
    /// The directory of the export: the [`DIR`] argument, an absolute path.
    /// The task creates it when it is missing, and otherwise uses it only
    /// while it is empty.
    pub dir: PathBuf,
}

/// An argument that the task refuses. The `Display` text is the message the
/// operator sees; it repeats a key or a path only in escaped form.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ArgumentError {
    /// A key other than [`DIR`].
    #[error(
        "Refusing to run task `export_rich_text_bodies`: it takes no argument {name:?}; its one \
         argument is `dir`. Usage: {USAGE}. Nothing was read or written."
    )]
    Unknown {
        /// The refused key.
        name: String,
    },
    /// [`DIR`] given more than once.
    #[error(
        "Refusing to run task `export_rich_text_bodies`: the argument `dir` is given more than \
         once; give it once. Usage: {USAGE}. Nothing was read or written."
    )]
    Repeated,
    /// No [`DIR`], or one with an empty value.
    #[error(
        "Refusing to run task `export_rich_text_bodies`: the argument `dir` is missing or empty; \
         give a new or an empty directory for the export. It gets the body of every post and \
         page, drafts and trashed ones included, so give a private directory outside \
         settings.media.root and remove it after use. Usage: {USAGE}. Nothing was read or \
         written."
    )]
    Missing,
    /// A [`DIR`] that is not an absolute path, or one with a `..` component,
    /// which would make the check that keeps the export out of the media
    /// root depend on where the command runs and on the links on the way.
    #[error(
        "Refusing to run task `export_rich_text_bodies`: the argument `dir` must be an absolute \
         path without `..` components, not {value:?}. Usage: {USAGE}. Nothing was read or \
         written."
    )]
    Path {
        /// The refused value.
        value: String,
    },
    /// A directory that is the media root or lies below it.
    #[error(
        "Refusing to run task `export_rich_text_bodies`: the argument `dir` is {dir:?}, inside \
         settings.media.root {root:?}, which the media server publishes at /storage; the bodies \
         are private, so give a directory outside it. Nothing was read or written."
    )]
    InsideMediaRoot {
        /// The directory, as compared.
        dir: String,
        /// The media root, as compared.
        root: String,
    },
}

impl ExportOptions {
    /// Reads the task's argument.
    ///
    /// - `arguments`: the `key:value` arguments as Loco hands them over
    ///   (`Vars::cli`), in which only the last of two equal keys is kept.
    /// - `given`: the same arguments as they were typed (`Vars::args`), from
    ///   which an argument given twice is told.
    ///
    /// # Errors
    ///
    /// The first problem, in this order: a key other than [`DIR`] (the first
    /// in key order), [`DIR`] given more than once, a missing or empty one,
    /// and a path that is not absolute or has a `..` component.
    pub fn from_arguments(
        arguments: &BTreeMap<String, String>,
        given: &[String],
    ) -> Result<Self, ArgumentError> {
        if let Some(name) = arguments.keys().find(|name| *name != DIR) {
            return Err(ArgumentError::Unknown { name: name.clone() });
        }
        if repeated_key(&[DIR], given).is_some() {
            return Err(ArgumentError::Repeated);
        }
        let value = arguments
            .get(DIR)
            .filter(|value| !value.is_empty())
            .ok_or(ArgumentError::Missing)?;
        let dir = PathBuf::from(value);
        if !is_plain_absolute(&dir) {
            return Err(ArgumentError::Path {
                value: value.clone(),
            });
        }
        Ok(Self { dir })
    }
}

/// Refuses a directory that is the media root or lies below it: the media
/// server publishes the root at `/storage`, and the bodies are private.
///
/// - `dir`: the directory of the export, absolute and with every symbolic
///   link resolved, as `std::fs::canonicalize` returns it.
/// - `root`: `settings.media.root` in the same form.
///
/// The comparison is by path component, so a sibling whose name only starts
/// like the root's is accepted.
///
/// # Errors
///
/// [`ArgumentError::InsideMediaRoot`] when `dir` is `root` or lies below it.
pub fn check_dir_outside_media_root(dir: &Path, root: &Path) -> Result<(), ArgumentError> {
    if dir.starts_with(root) {
        return Err(ArgumentError::InsideMediaRoot {
            dir: dir.to_string_lossy().into_owned(),
            root: root.to_string_lossy().into_owned(),
        });
    }
    Ok(())
}

/// One row of the export. The members are written in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ExportedRow<'a> {
    /// The row's table, `posts` or `pages`: also the name of the record's
    /// resource in the admin.
    pub resource: &'a str,
    /// The row's id.
    pub id: i64,
    /// Its `content_policy`.
    pub policy: Option<&'a str>,
    /// Its stored body, byte for byte; `None` for a row without one.
    pub body: Option<&'a str>,
}

/// How many rows an export holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct ExportedRows {
    /// The rows of `posts`.
    pub posts: u64,
    /// The rows of `pages`.
    pub pages: u64,
}

impl ExportedRows {
    /// Counts one row of `entity`.
    ///
    /// - `entity`: the row's table.
    pub const fn count(&mut self, entity: ContentEntity) {
        match entity {
            ContentEntity::Posts => self.posts += 1,
            ContentEntity::Pages => self.pages += 1,
        }
    }
}

/// The last line of an export.
#[derive(Debug, Serialize)]
struct EndLine {
    /// The number of rows above it.
    end: ExportedRows,
}

/// Adds the line of one row to `lines`.
///
/// - `lines`: the lines so far, UTF-8.
/// - `row`: the row.
///
/// # Errors
///
/// None in practice: a [`serde_json::Error`] comes from a writer that
/// fails or a value that JSON cannot hold, and neither a `Vec` nor text and
/// a number is one. Its text names no value.
pub fn push_row_line(lines: &mut Vec<u8>, row: &ExportedRow<'_>) -> serde_json::Result<()> {
    push_line(lines, row)
}

/// Adds the last line, which counts the rows, to `lines`.
///
/// - `lines`: the lines so far.
/// - `rows`: the number of rows in the whole file.
///
/// # Errors
///
/// As [`push_row_line`].
pub fn push_end_line(lines: &mut Vec<u8>, rows: ExportedRows) -> serde_json::Result<()> {
    push_line(lines, &EndLine { end: rows })
}

/// Adds `value` as one line of JSON to `lines`.
fn push_line(lines: &mut Vec<u8>, value: &impl Serialize) -> serde_json::Result<()> {
    serde_json::to_writer(&mut *lines, value)?;
    lines.push(b'\n');
    Ok(())
}

/// What a finished run prints: the file and the number of rows, never
/// anything of a row.
///
/// - `file`: the export's file.
/// - `rows`: the number of rows in it.
#[must_use]
pub fn render_done(file: &Path, rows: ExportedRows) -> String {
    format!(
        "export_rich_text_bodies: wrote {} posts and {} pages to {:?}. The file holds private \
         content: remove it after use.\n",
        rows.posts,
        rows.pages,
        file.to_string_lossy()
    )
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::{Value, json};

    use super::*;

    /// The options that the arguments `tokens` give, as Loco reads them.
    fn read(tokens: &[&str]) -> Result<ExportOptions, ArgumentError> {
        let given: Vec<String> = tokens.iter().map(|&token| token.to_owned()).collect();
        let arguments = given
            .iter()
            .filter_map(|token| token.split_once(':'))
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .collect();
        ExportOptions::from_arguments(&arguments, &given)
    }

    /// The line of a row, as text.
    fn row_line(row: &ExportedRow<'_>) -> String {
        let mut lines = Vec::new();
        push_row_line(&mut lines, row).expect("a Vec takes every line");
        String::from_utf8(lines).expect("UTF-8")
    }

    #[test]
    fn a_new_directory_is_the_one_argument() {
        assert_eq!(
            read(&["dir:/data/corpus/run-1"]),
            Ok(ExportOptions {
                dir: PathBuf::from("/data/corpus/run-1")
            })
        );
    }

    #[test]
    fn every_other_argument_is_refused_by_name() {
        for (tokens, words) in [
            (
                &["dir:/a", "report:/b"][..],
                "it takes no argument \"report\"",
            ),
            (
                &["dir:/a", "dir:/a"],
                "the argument `dir` is given more than once",
            ),
            (&[], "the argument `dir` is missing or empty"),
            (&["dir:"], "the argument `dir` is missing or empty"),
            (
                &["dir:corpus"],
                "the argument `dir` must be an absolute path",
            ),
            (&["dir:/data/../media"], "without `..` components"),
        ] {
            let message = read(tokens).expect_err("refused").to_string();
            assert!(message.contains(words), "{tokens:?}: {message}");
            assert!(
                message.contains(&format!("Usage: {USAGE}.")),
                "{tokens:?}: {message}"
            );
            assert!(
                message.ends_with("Nothing was read or written."),
                "{tokens:?}: {message}"
            );
        }
    }

    #[test]
    fn a_directory_inside_the_media_root_is_refused_and_a_sibling_is_not() {
        let root = Path::new("/data/app/public");
        for dir in ["/data/app/public", "/data/app/public/uploads/x"] {
            let message = check_dir_outside_media_root(Path::new(dir), root)
                .expect_err("refused")
                .to_string();
            assert!(message.contains(&format!("{dir:?}")), "{message}");
            assert!(message.contains("inside settings.media.root"), "{message}");
        }
        for dir in ["/data/app/public-corpus", "/data/app", "/corpus"] {
            assert_eq!(check_dir_outside_media_root(Path::new(dir), root), Ok(()));
        }
    }

    #[test]
    fn a_row_is_one_line_with_its_members_in_a_fixed_order() {
        let row = ExportedRow {
            resource: ContentEntity::Posts.as_str(),
            id: 12,
            policy: Some("content-v3"),
            body: Some("<p>\"Ő\"\\\r\n\t\u{2028}\u{0b}</p>"),
        };
        assert_eq!(
            row_line(&row),
            "{\"resource\":\"posts\",\"id\":12,\"policy\":\"content-v3\",\
             \"body\":\"<p>\\\"Ő\\\"\\\\\\r\\n\\t\u{2028}\\u000b</p>\"}\n"
        );
    }

    #[test]
    fn a_row_without_a_body_is_not_a_row_with_an_empty_one() {
        let row = |body| ExportedRow {
            resource: ContentEntity::Pages.as_str(),
            id: 3,
            policy: None,
            body,
        };
        assert_eq!(
            row_line(&row(None)),
            "{\"resource\":\"pages\",\"id\":3,\"policy\":null,\"body\":null}\n"
        );
        assert_eq!(
            row_line(&row(Some(""))),
            "{\"resource\":\"pages\",\"id\":3,\"policy\":null,\"body\":\"\"}\n"
        );
    }

    #[test]
    fn the_last_line_counts_the_rows_of_each_table() {
        let mut rows = ExportedRows::default();
        rows.count(ContentEntity::Posts);
        rows.count(ContentEntity::Pages);
        rows.count(ContentEntity::Posts);
        let mut lines = Vec::new();
        push_end_line(&mut lines, rows).expect("a Vec takes every line");
        assert_eq!(lines, b"{\"end\":{\"posts\":2,\"pages\":1}}\n");
        assert_eq!(
            render_done(Path::new("/data/corpus/bodies.jsonl"), rows),
            "export_rich_text_bodies: wrote 2 posts and 1 pages to \"/data/corpus/bodies.jsonl\". \
             The file holds private content: remove it after use.\n"
        );
    }

    /// Bodies with what a line format can get wrong: line ends of every
    /// kind, quotes, backslashes, escapes as text, control characters and
    /// characters outside the basic plane, beside any text.
    fn body() -> impl Strategy<Value = String> {
        prop_oneof![
            any::<String>(),
            prop::collection::vec(
                prop::sample::select(vec![
                    "\n", "\r", "\r\n", "\u{2028}", "\u{2029}", "\u{85}", "\"", "\\", "\\u0000",
                    "\\ud800", "\0", "\u{1f}", "\u{7f}", "\u{feff}", "é", "😀", "<p>", "</p>",
                    "null",
                ]),
                0..40,
            )
            .prop_map(|parts| parts.concat()),
        ]
    }

    proptest! {
        /// Whatever a row holds, its line has one line feed, the last byte,
        /// and reads back as the row, byte for byte.
        #[test]
        fn a_line_ends_once_and_reads_back_as_its_row(
            pages in any::<bool>(),
            id in any::<i64>(),
            policy in prop::option::of("[a-z0-9-]{0,20}"),
            body in prop::option::of(body()),
        ) {
            let entity = if pages { ContentEntity::Pages } else { ContentEntity::Posts };
            let mut lines = Vec::new();
            push_row_line(&mut lines, &ExportedRow {
                resource: entity.as_str(),
                id,
                policy: policy.as_deref(),
                body: body.as_deref(),
            }).expect("a Vec takes every line");
            prop_assert_eq!(
                lines.iter().position(|&byte| byte == b'\n'),
                Some(lines.len() - 1)
            );
            let read: Value = serde_json::from_slice(&lines).expect("one JSON value");
            prop_assert_eq!(read, json!({
                "resource": entity.as_str(),
                "id": id,
                "policy": policy,
                "body": body,
            }));
        }

        /// Whatever the counts, the last line is one more line with one line
        /// feed, its last byte, leaves the lines before it alone, and reads
        /// back as the counts of the two tables.
        #[test]
        fn the_last_line_ends_once_and_reads_back_as_its_counts(
            posts in any::<u64>(),
            pages in any::<u64>(),
        ) {
            let mut lines = b"{}\n".to_vec();
            push_end_line(&mut lines, ExportedRows { posts, pages })
                .expect("a Vec takes every line");
            let last = lines.strip_prefix(b"{}\n").expect("the lines before it");
            prop_assert_eq!(
                last.iter().position(|&byte| byte == b'\n'),
                Some(last.len() - 1)
            );
            let read: Value = serde_json::from_slice(last).expect("one JSON value");
            prop_assert_eq!(read, json!({"end": {"posts": posts, "pages": pages}}));
        }

        /// Whatever the path holds, a line end or another control character
        /// too, a finished run prints one line, with both counts and the path
        /// in its escaped form.
        #[test]
        fn a_finished_run_prints_one_line_with_its_counts_and_its_file(
            posts in any::<u64>(),
            pages in any::<u64>(),
            path in prop_oneof![any::<String>(), "/[a-z\n\r\u{85}\u{2028}\"\\\\]{0,12}"],
        ) {
            let line = render_done(Path::new(&path), ExportedRows { posts, pages });
            let text = line.strip_suffix('\n').expect("a line end");
            prop_assert!(!text.contains(|c: char| c.is_control() || c == '\u{2028}'), "{}", text);
            let counts = format!(": wrote {posts} posts and {pages} pages to {path:?}. ");
            prop_assert!(text.contains(&counts), "{}", text);
        }

        /// Only `dir` is read, whatever its value: it is taken as it is when
        /// it is absolute and plain, and refused otherwise; another key is
        /// always refused.
        #[test]
        fn a_directory_is_taken_exactly_when_it_is_absolute_and_plain(
            absolute in any::<bool>(),
            parts in prop::collection::vec("[a-zé ._:-]{1,8}", 1..5),
            other in "[a-c]{1,3}",
        ) {
            let path = format!("{}{}", if absolute { "/" } else { "" }, parts.join("/"));
            let plain = absolute && !parts.iter().any(|part| part == "..");
            let read = read(&[&format!("dir:{path}")]);
            prop_assert_eq!(read.is_ok(), plain, "{}", path);
            if let Ok(options) = read {
                prop_assert_eq!(options.dir, PathBuf::from(&path));
            }
            prop_assert!(ExportOptions::from_arguments(
                &BTreeMap::from([(other.clone(), path)]), &[],
            ).is_err());
        }

        /// The comparison is by component: a directory is refused exactly
        /// when the root is one of its ancestors or the directory itself.
        #[test]
        fn a_directory_is_refused_exactly_when_it_lies_below_the_root(
            root in prop::collection::vec("[ab]{1,2}", 1..4),
            dir in prop::collection::vec("[ab]{1,2}", 1..6),
        ) {
            let inside = dir.len() >= root.len() && dir[..root.len()] == root[..];
            let path = |parts: &[String]| PathBuf::from(format!("/{}", parts.join("/")));
            prop_assert_eq!(
                check_dir_outside_media_root(&path(&dir), &path(&root)).is_err(),
                inside
            );
        }
    }
}
