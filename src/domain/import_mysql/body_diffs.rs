//! The Diffs part of the run report (docs/design/data-migration.md §7.2,
//! §11.3): what stands in the files `posts.diff` and `pages.diff`, and what
//! `report.md` and `summary.json` say of them.
//!
//! Each file holds one unified diff per body that the normaliser changed, of
//! the legacy body and the one to store, both cut before every tag so that a
//! line is an element ([`crate::domain::content_normalize::diff`], which
//! `content_normalize` shows its changes with too), in the order of the ids.
//!
//! **Files of their own, private.** A diff is the text of a body, drafts
//! included. So it stands in no other output: not in `report.md` or
//! `summary.json`, which name the file with counts and a digest, not in the
//! sign-off sheet, not on stdout and in no log line. The files start with a
//! line that says so.
//!
//! **Bounds.** A legacy body can hold a picture of several megabytes as one
//! `data:` address, and nobody reads it. A line keeps its first and last
//! [`KEPT_CHARACTERS`] characters with a note of how many were left out
//! between them, and the diff of one body ends at [`MAX_DIFF_BYTES`] with a
//! note of how many lines were left out. The report names the bodies whose
//! diff was shortened; after an `apply`, the row and its `import_original`
//! revision hold both sides whole. The work of a diff is bounded where it is
//! made (`MAX_TABLE_CELLS`).
//!
//! The same dump gives the same bytes (V12): a diff names its row and holds no
//! time, no path and no value of the run, and `summary.json` has the digest of
//! each file, which `compare_import_reports` compares.

use std::fmt::Write as _;

use super::resolutions::FileDigest;
use crate::domain::rich_text::integrity::ContentEntity;

/// How many characters of a longer line stay at each end of it.
pub const KEPT_CHARACTERS: usize = 1000;

/// The most bytes that the diff of one body takes, its closing note left out.
/// The longest legacy bodies, less their pictures, are far below it.
pub const MAX_DIFF_BYTES: usize = 1024 * 1024;

/// The name of the file with the diffs of `table` in the report directory.
///
/// - `table`: the table of the bodies.
#[must_use]
pub const fn file_name(table: ContentEntity) -> &'static str {
    match table {
        ContentEntity::Posts => "posts.diff",
        ContentEntity::Pages => "pages.diff",
    }
}

/// The lines at the start of the file of `table`, which a diff viewer skips.
///
/// - `table`: the table of the bodies.
#[must_use]
pub fn preamble(table: ContentEntity) -> String {
    format!(
        "# import_mysql: the changed bodies of {}, one unified diff per row \
         (data-migration.md §11.3).\n\
         # Private: this file holds the text of drafts. It stays in the report directory.\n",
        table.as_str()
    )
}

/// One body's diff within the bounds of the module documentation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundedDiff {
    /// The text to write, whole lines.
    pub text: String,
    /// Whether anything was left out.
    pub shortened: bool,
}

/// Cuts `diff` to the bounds of the module documentation.
///
/// - `diff`: the unified diff of one body, whole lines.
#[must_use]
pub fn bounded(diff: &str) -> BoundedDiff {
    let mut text = String::with_capacity(diff.len().min(MAX_DIFF_BYTES));
    let mut shortened = false;
    let mut lines = diff.lines();
    while let Some(line) = lines.next() {
        let cut = shortened_line(line);
        let shown = cut.as_deref().unwrap_or(line);
        if text.len() + shown.len() + 1 > MAX_DIFF_BYTES {
            let left = 1 + lines.count();
            // Writing into a `String` cannot fail. A line that starts with a
            // backslash is a remark in a unified diff.
            let _ = writeln!(text, "\\ {left} more lines of this diff are left out");
            return BoundedDiff {
                text,
                shortened: true,
            };
        }
        shortened |= cut.is_some();
        text.push_str(shown);
        text.push('\n');
    }
    BoundedDiff { text, shortened }
}

/// The first and the last [`KEPT_CHARACTERS`] characters of a longer `line`
/// with a note between them, or `None` for one that is short enough.
fn shortened_line(line: &str) -> Option<String> {
    // Fewer bytes than that are fewer characters.
    if line.len() <= 2 * KEPT_CHARACTERS {
        return None;
    }
    let left_out = line.chars().count().checked_sub(2 * KEPT_CHARACTERS)?;
    if left_out == 0 {
        return None;
    }
    let (start, _) = line.char_indices().nth(KEPT_CHARACTERS)?;
    let (end, _) = line.char_indices().nth_back(KEPT_CHARACTERS - 1)?;
    Some(format!(
        "{} [... {left_out} characters left out ...] {}",
        &line[..start],
        &line[end..]
    ))
}

/// What the report says of the file of one table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodyDiffsPart {
    /// The file's name in the report directory ([`file_name`]).
    pub file: &'static str,
    /// How many bodies it holds a diff of.
    pub bodies: usize,
    /// The ids of the rows whose diff was shortened.
    pub shortened: Vec<i64>,
    /// The size of the file.
    pub bytes: usize,
    /// The SHA-256 of the file, by which two runs are compared.
    pub sha256: FileDigest,
}

/// What the tests of the report share.
#[cfg(test)]
pub(super) mod testing {
    use super::{BodyDiffsPart, file_name, preamble};
    use crate::domain::{
        import_mysql::resolutions::FileDigest, rich_text::integrity::ContentEntity,
    };

    /// The part of a file without a diff.
    pub(crate) fn no_diffs(table: ContentEntity) -> BodyDiffsPart {
        let text = preamble(table);
        BodyDiffsPart {
            file: file_name(table),
            bodies: 0,
            shortened: Vec::new(),
            bytes: text.len(),
            sha256: FileDigest::of(text.as_bytes()),
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::domain::content_normalize::diff::unified_diff;

    #[test]
    fn each_table_has_a_file_that_says_it_is_private() {
        assert_eq!(
            ContentEntity::ALL.map(file_name),
            ["posts.diff", "pages.diff"]
        );
        for table in ContentEntity::ALL {
            let preamble = preamble(table);
            assert!(preamble.contains("Private"), "{preamble}");
            assert!(preamble.contains(table.as_str()), "{preamble}");
            assert!(preamble.lines().all(|line| line.starts_with("# ")));
        }
    }

    #[test]
    fn a_diff_within_the_bounds_stays_as_it_is() {
        let diff = unified_diff(
            "posts/1 stored",
            "posts/1 normalised",
            "<b>a</b>",
            "<p>a</p>",
        );
        assert_eq!(
            bounded(&diff),
            BoundedDiff {
                text: diff,
                shortened: false
            }
        );
        let line = "é".repeat(2 * KEPT_CHARACTERS);
        assert_eq!(bounded(&line).text, format!("{line}\n"));
    }

    #[test]
    fn a_long_line_keeps_its_two_ends() {
        let line = format!(
            "-{}{}{}",
            "á".repeat(KEPT_CHARACTERS - 1),
            "x".repeat(5),
            "b".repeat(KEPT_CHARACTERS)
        );
        assert_eq!(
            bounded(&format!("{line}\n+c\n")),
            BoundedDiff {
                text: format!(
                    "-{} [... 5 characters left out ...] {}\n+c\n",
                    "á".repeat(KEPT_CHARACTERS - 1),
                    "b".repeat(KEPT_CHARACTERS)
                ),
                shortened: true
            }
        );
    }

    #[test]
    fn a_long_diff_ends_with_the_number_of_the_lines_left_out() {
        let line = format!("+{}\n", "a".repeat(1022));
        let fits = MAX_DIFF_BYTES / line.len();
        let whole = line.repeat(fits);
        assert_eq!(whole.len(), MAX_DIFF_BYTES);
        assert_eq!(
            bounded(&whole),
            BoundedDiff {
                text: whole.clone(),
                shortened: false
            }
        );
        let cut = bounded(&line.repeat(fits + 3));
        assert!(cut.shortened);
        assert_eq!(
            cut.text,
            format!("{whole}\\ 3 more lines of this diff are left out\n")
        );
    }

    proptest! {
        /// Whatever the bodies, a diff stays within its bounds, says whether it
        /// is whole, and is the same text every time.
        #[test]
        fn a_diff_is_bounded_and_deterministic(
            before in "(<p>|</p>|<b>|[a-zá \n]{0,3000}){0,6}",
            after in "(<p>|</p>|[a-zá]{0,3000}){0,6}",
        ) {
            let diff = unified_diff("posts/1 stored", "posts/1 normalised", &before, &after);
            let cut = bounded(&diff);
            prop_assert_eq!(&cut, &bounded(&diff));
            prop_assert_eq!(cut.shortened, cut.text != diff);
            prop_assert_eq!(cut.text.lines().count(), diff.lines().count());
            for line in cut.text.lines() {
                prop_assert!(line.chars().count() <= 2 * KEPT_CHARACTERS + 60);
            }
        }
    }
}
