//! V7, the pure part (docs/design/data-migration.md §10): which files the
//! rows of an imported table name, and what the report says about one that
//! is not there.
//!
//! An imported row keeps the stored value of its file as the legacy row has
//! it, and the importer copies no media (§9.3), so a value without its file
//! is a broken image on the public site. The file-owner registry
//! (`domain::owned_files::FILE_OWNERS`) says which columns hold such values
//! and in which folder their files are. The table writer
//! (`tasks::import_mysql::writer`) therefore checks every registered column
//! of every table it writes, and a step does nothing for V7 itself.
//!
//! A missing file fails the run in both modes, but only after the last table
//! (`super::report::ReportParts::conclude`), so that one report names every
//! one.
//!
//! No message shows the stored value. The legacy file names are not all
//! random (see `domain::owned_files`), and the error ends up in the log; the
//! table, the key and the column are enough to find it.

use std::fmt;

use super::{tables::CheckOutcome, values::RowKey};
use crate::domain::{
    media_rules::EntityImageFolder,
    owned_files::{FileOwner, OwnedPath, OwnedPathError, column_values},
    revision::SnapshotObject,
};

/// A file that a row names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredFile {
    /// The column that names it, with the folder it belongs in.
    pub owner: FileOwner,
    /// Its path below `storage_root`, or why the stored value names no file
    /// of that folder.
    pub path: Result<OwnedPath, OwnedPathError>,
}

/// The files that a row names, column by column.
///
/// - `owners`: the registry's columns of the row's table
///   (`domain::owned_files::snapshot_owners`).
/// - `snapshot`: the row's revision snapshot, which holds each of these
///   columns as the table stores it.
#[must_use]
pub fn stored_files(owners: &[FileOwner], snapshot: &SnapshotObject) -> Vec<StoredFile> {
    owners
        .iter()
        .filter_map(|owner| Some((*owner, column_values(snapshot.get(owner.column)?))))
        .flat_map(|(owner, found)| {
            let named = found
                .values
                .into_iter()
                .map(move |value| OwnedPath::from_stored_value(owner.folder, value));
            // No snapshot type can write one, but a value that is no text
            // must not pass as a column without a file.
            let unusable = found
                .unusable
                .into_iter()
                .map(|_| Err(OwnedPathError::NotInAnEntityImageFolder));
            named
                .chain(unusable)
                .map(move |path| StoredFile { owner, path })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Why a stored value has no file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileProblem {
    /// The value is not the name of a file in the column's folder.
    NoFileName(OwnedPathError),
    /// No file has that name. Names are compared exactly, so `a.jpg` is not
    /// `a.JPG`.
    Missing,
    /// What has that name, or the folder itself, is a symbolic link or of
    /// another wrong kind. The media server follows no symbolic link below
    /// its root (ADR 0015 §1), so it would not serve the file.
    NotAFile,
    /// The operating system could not say, with its reason.
    Unreadable(String),
}

/// A file that an imported row names and that is not there. Its text names
/// the table, the row, the column and the folder: `` `authors` id 5: `image`
/// names a file that is not in authors_images/ ``.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingFile {
    /// The row's key.
    pub key: RowKey,
    /// The table and the column that name the file, and its folder.
    pub owner: FileOwner,
    /// What is wrong.
    pub problem: FileProblem,
}

impl MissingFile {
    /// The folder that the file belongs in.
    const fn folder(&self) -> EntityImageFolder {
        self.owner.folder
    }

    /// What is wrong, without the row: `names a file that is not in
    /// authors_images/`.
    #[must_use]
    pub fn detail(&self) -> String {
        let folder = self.folder().path();
        match &self.problem {
            FileProblem::NoFileName(error) => {
                format!("is not the name of a file in {folder}/: {error}")
            }
            FileProblem::Missing => format!("names a file that is not in {folder}/"),
            FileProblem::NotAFile => format!(
                "names something in {folder}/ that is not a regular file, or the folder is not a \
                 directory; a symbolic link does not count"
            ),
            FileProblem::Unreadable(reason) => {
                format!("names a file in {folder}/ that cannot be looked up: {reason}")
            }
        }
    }
}

impl fmt::Display for MissingFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let FileOwner { entity, column, .. } = self.owner;
        write!(f, "`{entity}` {}: `{column}` {}", self.key, self.detail())
    }
}

/// V7 for one table whose rows name files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TableFiles {
    /// How the check ended; not run until the table is written and has
    /// passed V1 to V3.
    pub outcome: CheckOutcome,
    /// How many files the written rows name.
    pub checked: usize,
    /// Those that are not there.
    pub missing: Vec<MissingFile>,
}

impl TableFiles {
    /// The check of a table whose written rows name `checked` files.
    ///
    /// - `checked`: how many files were looked up.
    /// - `missing`: those that are not there; any fails the check.
    #[must_use]
    pub const fn new(checked: usize, missing: Vec<MissingFile>) -> Self {
        Self {
            outcome: if missing.is_empty() {
                CheckOutcome::Passed
            } else {
                CheckOutcome::Failed
            },
            checked,
            missing,
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::{Value, json};

    use super::*;
    use crate::domain::{media_rules::PathRuleError, owned_files::FILE_OWNERS};

    /// The registered columns of `entity`.
    fn owners(entity: &str) -> Vec<FileOwner> {
        FILE_OWNERS
            .iter()
            .filter(|owner| owner.entity == entity)
            .copied()
            .collect()
    }

    fn object(value: Value) -> SnapshotObject {
        match value {
            Value::Object(object) => object,
            other => panic!("{other} is no object"),
        }
    }

    /// The columns and the paths of the files that `snapshot` names.
    fn paths(entity: &str, snapshot: Value) -> Vec<(&'static str, Result<String, OwnedPathError>)> {
        stored_files(&owners(entity), &object(snapshot))
            .into_iter()
            .map(|file| {
                let path = file.path.map(|path| path.path().to_owned());
                (file.owner.column, path)
            })
            .collect()
    }

    #[test]
    fn a_row_names_the_files_of_its_registered_columns() {
        // The name keeps its case, as the legacy uploads have it.
        assert_eq!(
            paths("authors", json!({"name": "a.png", "image": "0F1e.JPG"})),
            [("image", Ok("authors_images/0F1e.JPG".to_owned()))]
        );
        assert_eq!(paths("authors", json!({"image": null})), []);
        assert_eq!(
            paths(
                "posts",
                json!({"index_image": "index/a.png", "images": ["b.jpg", "c.pdf"]})
            ),
            [
                ("index_image", Ok("posts_images/index/a.png".to_owned())),
                ("images", Ok("posts_images/b.jpg".to_owned())),
                ("images", Ok("posts_images/c.pdf".to_owned())),
            ]
        );
        assert_eq!(paths("labels", json!({"name": "a.png"})), []);
    }

    #[test]
    fn a_value_that_names_no_file_of_the_folder_is_kept_as_a_problem() {
        for (value, error) in [
            (
                json!(""),
                OwnedPathError::Unsafe(PathRuleError::EmptySegment),
            ),
            (
                json!("../a.jpg"),
                OwnedPathError::Unsafe(PathRuleError::DotSegment),
            ),
            (json!("sub/a.jpg"), OwnedPathError::NotInAnEntityImageFolder),
            (json!(7), OwnedPathError::NotInAnEntityImageFolder),
        ] {
            assert_eq!(
                paths("authors", json!({ "image": value })),
                [("image", Err(error))],
                "{value}"
            );
        }
    }

    #[test]
    fn a_missing_file_names_the_row_the_column_and_the_folder() {
        let text = |problem| {
            MissingFile {
                key: RowKey::id(5),
                owner: owners("authors")[0],
                problem,
            }
            .to_string()
        };
        assert_eq!(
            text(FileProblem::Missing),
            "`authors` id 5: `image` names a file that is not in authors_images/"
        );
        assert_eq!(
            text(FileProblem::NoFileName(OwnedPathError::Unsafe(
                PathRuleError::EmptySegment
            ))),
            "`authors` id 5: `image` is not the name of a file in authors_images/: the path is \
             not a safe path below the media root: the path has an empty segment"
        );
        assert_eq!(
            text(FileProblem::NotAFile),
            "`authors` id 5: `image` names something in authors_images/ that is not a regular \
             file, or the folder is not a directory; a symbolic link does not count"
        );
        assert_eq!(
            text(FileProblem::Unreadable("Permission denied".to_owned())),
            "`authors` id 5: `image` names a file in authors_images/ that cannot be looked up: \
             Permission denied"
        );
    }

    #[test]
    fn one_missing_file_fails_the_check() {
        assert_eq!(TableFiles::default().outcome, CheckOutcome::NotRun);
        assert_eq!(TableFiles::new(0, Vec::new()).outcome, CheckOutcome::Passed);
        let missing = MissingFile {
            key: RowKey::id(5),
            owner: owners("authors")[0],
            problem: FileProblem::Missing,
        };
        assert_eq!(
            TableFiles::new(49, vec![missing]).outcome,
            CheckOutcome::Failed
        );
    }

    proptest! {
        /// Every stored value is accounted for, in order, and a path leads
        /// back to exactly the value that the row stores.
        #[test]
        fn every_stored_value_is_looked_up_verbatim_or_a_problem(
            index_image in proptest::option::of(prop_oneof!["index/[0-9a-fA-F]{1,8}\\.JPG", any::<String>()]),
            images in proptest::collection::vec(prop_oneof!["[0-9a-fA-F]{1,8}\\.[a-zA-Z]{3}", any::<String>()], 0..6),
        ) {
            let snapshot = object(json!({ "index_image": &index_image, "images": &images }));
            let files = stored_files(&owners("posts"), &snapshot);
            let values: Vec<&String> = index_image.iter().chain(&images).collect();
            prop_assert_eq!(files.len(), values.len());
            for (file, value) in files.iter().zip(values) {
                if let Ok(path) = &file.path {
                    prop_assert_eq!(path.stored_value(), value);
                    prop_assert_eq!(path.folder(), file.owner.folder);
                }
            }
        }
    }
}
