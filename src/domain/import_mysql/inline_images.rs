//! The inline images of the legacy bodies as files, the pure part
//! (docs/design/data-migration.md §7.1 N4, §7.2, §10 V7, §11.3): what the run
//! report says of each, and why one stops the run.
//!
//! The normaliser takes every inline `data:` image out of a body and plans a
//! file for it (`domain::normalise::InlineImage`); the task writes the files
//! (`tasks::import_mysql::inline_images`). The report lists each with its
//! path below `storage_root`, its size, its SHA-256 and its size in pixels,
//! the same in a dry run and in `apply`, because the two reports of one dump
//! must be equal (§11.3). It never shows the content: these are pictures of
//! the school's life.
//!
//! **What stops the run** ([`InlineImagesRefused`]): something else under a
//! file's path. The import replaces no file, because the path may be an
//! editor's own upload. A file with the same bytes is accepted, so a second
//! run over the same dump passes (§11.2). Neither mode can go on past such a
//! file (§4.2), but both look at every path first, so that one message names
//! them all.

use std::fmt;

use super::{resolutions::FileDigest, tables::CheckOutcome};
use crate::domain::{
    image_optimise::Dimensions, normalise::InlineImage, rich_text::integrity::ContentEntity,
};

/// How many paths the message of [`InlineImagesRefused`] names; the rest are
/// counted. The harvested bodies hold 16 inline images in all.
const SHOWN_PATHS: usize = 20;

/// An image that left a body, as the report lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedImage {
    /// The file's path below `storage_root`, which names the record:
    /// `uploads/posts/91/inline-1.jpg`.
    pub path: String,
    /// The file's size in bytes.
    pub bytes: usize,
    /// The SHA-256 of its bytes, the ones that the `data:` address held.
    pub sha256: FileDigest,
    /// The picture's size in pixels.
    pub dimensions: Dimensions,
}

impl From<&InlineImage> for ExtractedImage {
    /// What the report says of `image`: everything but its bytes.
    fn from(image: &InlineImage) -> Self {
        Self {
            path: image.path.clone(),
            bytes: image.bytes.len(),
            sha256: FileDigest(image.sha256),
            dimensions: image.dimensions,
        }
    }
}

/// The inline images of one table's bodies in the run report. Its Files
/// section shows those of all tables together ([`v7_of_all`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineImagesPart {
    /// The table of the bodies.
    pub table: ContentEntity,
    /// Every image that left a body, by record and then by number.
    pub files: Vec<ExtractedImage>,
    /// V7 for these files (§10): whether each was read back with the bytes
    /// of its `data:` address. Not run when the run stopped before all of
    /// them were written.
    pub v7: CheckOutcome,
}

impl InlineImagesPart {
    /// The part before the files are written.
    ///
    /// - `table`: the table of the bodies.
    /// - `images`: the planned files of every body of it, in the order of
    ///   their records.
    #[must_use]
    pub fn new<'a>(
        table: ContentEntity,
        images: impl IntoIterator<Item = &'a InlineImage>,
    ) -> Self {
        Self {
            table,
            files: images.into_iter().map(ExtractedImage::from).collect(),
            v7: CheckOutcome::NotRun,
        }
    }
}

/// V7 over the inline images of every table with bodies, which the report
/// shows as one outcome: failed when one table's failed, and passed only when
/// every table's passed. A run that stopped between two tables has therefore
/// not run it, whatever the first table's files say.
///
/// - `parts`: the parts of the tables whose bodies the run normalised.
#[must_use]
pub fn v7_of_all(parts: &[InlineImagesPart]) -> CheckOutcome {
    if parts.iter().any(|part| part.v7 == CheckOutcome::Failed) {
        return CheckOutcome::Failed;
    }
    let passed = |table: ContentEntity| {
        parts
            .iter()
            .any(|part| part.table == table && part.v7 == CheckOutcome::Passed)
    };
    if ContentEntity::ALL.into_iter().all(passed) {
        CheckOutcome::Passed
    } else {
        CheckOutcome::NotRun
    }
}

/// Why a file cannot be written at its path, or read back from it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PathProblem {
    /// A regular file is there with other bytes.
    #[error("a file with other bytes is there")]
    Different,
    /// Something that is no regular file is there.
    #[error("what is there is no regular file; a symbolic link does not count")]
    NotAFile,
    /// A folder on the way is a symbolic link or no folder.
    #[error("a folder of the path is a symbolic link or no folder, and the import follows no link")]
    NotAFolder,
    /// No file is there although it was written.
    #[error("no file is there")]
    Missing,
    /// The operating system refused.
    #[error("{action}: {reason}")]
    System {
        /// What was tried.
        action: &'static str,
        /// The operating system's reason.
        reason: String,
    },
}

/// The planned files that the import cannot write, each with its path below
/// `storage_root` and why. Nothing was written for any of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineImagesRefused(pub Vec<(String, PathProblem)>);

impl fmt::Display for InlineImagesRefused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "refusing to import: an inline image of a body becomes a file below storage_root, and \
             the import replaces nothing there (data-migration.md §4.2, §7.1 N4). Look at each \
             path, move away what should not be there, and run again:",
        )?;
        for (path, problem) in self.0.iter().take(SHOWN_PATHS) {
            write!(f, "\n- {path}: {problem}")?;
        }
        match self.0.len().saturating_sub(SHOWN_PATHS) {
            0 => Ok(()),
            more => write!(f, "\n- and {more} more"),
        }
    }
}

impl std::error::Error for InlineImagesRefused {}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// A planned file of `bytes`.
    fn planned(path: &str, bytes: &[u8]) -> InlineImage {
        InlineImage {
            path: path.to_owned(),
            bytes: bytes.to_vec(),
            sha256: FileDigest::of(bytes).0,
            dimensions: Dimensions::new(3, 2).expect("a size"),
        }
    }

    #[test]
    fn the_part_lists_every_file_without_its_bytes() {
        let images = [
            planned("uploads/posts/91/inline-1.jpg", b"egy"),
            planned("uploads/posts/92/inline-1.png", b""),
        ];
        let part = InlineImagesPart::new(ContentEntity::Posts, &images);
        assert_eq!(part.table, ContentEntity::Posts);
        assert_eq!(part.v7, CheckOutcome::NotRun);
        assert_eq!(
            part.files,
            [
                ExtractedImage {
                    path: "uploads/posts/91/inline-1.jpg".to_owned(),
                    bytes: 3,
                    sha256: FileDigest::of(b"egy"),
                    dimensions: Dimensions::new(3, 2).expect("a size"),
                },
                ExtractedImage {
                    path: "uploads/posts/92/inline-1.png".to_owned(),
                    bytes: 0,
                    sha256: FileDigest::of(b""),
                    dimensions: Dimensions::new(3, 2).expect("a size"),
                },
            ]
        );
        assert_eq!(InlineImagesPart::new(ContentEntity::Pages, &[]).files, []);
    }

    #[test]
    fn v7_passes_only_when_the_files_of_every_table_did() {
        use CheckOutcome::{Failed, NotRun, Passed};
        let part = |table, v7| InlineImagesPart {
            v7,
            ..InlineImagesPart::new(table, &[])
        };
        let posts = |v7| part(ContentEntity::Posts, v7);
        let pages = |v7| part(ContentEntity::Pages, v7);
        assert_eq!(v7_of_all(&[]), NotRun);
        // The run stopped between the posts and the pages.
        assert_eq!(v7_of_all(&[posts(Passed)]), NotRun);
        assert_eq!(v7_of_all(&[posts(Failed)]), Failed);
        for (first, second, all) in [
            (Passed, Passed, Passed),
            (Passed, NotRun, NotRun),
            (Passed, Failed, Failed),
            (NotRun, NotRun, NotRun),
            (Failed, NotRun, Failed),
        ] {
            assert_eq!(v7_of_all(&[posts(first), pages(second)]), all);
        }
    }

    #[test]
    fn a_refusal_names_each_path_with_its_problem() {
        let refused = InlineImagesRefused(vec![
            (
                "uploads/posts/91/inline-1.jpg".to_owned(),
                PathProblem::Different,
            ),
            (
                "uploads/posts/91/inline-2.jpg".to_owned(),
                PathProblem::NotAFile,
            ),
            (
                "uploads/posts/92/inline-1.png".to_owned(),
                PathProblem::NotAFolder,
            ),
            (
                "uploads/posts/92/inline-2.png".to_owned(),
                PathProblem::System {
                    action: "cannot open the file",
                    reason: "Permission denied (os error 13)".to_owned(),
                },
            ),
        ]);
        let text = refused.to_string();
        assert!(text.starts_with("refusing to import: "), "{text}");
        assert!(
            text.ends_with(
                "\n- uploads/posts/91/inline-1.jpg: a file with other bytes is there\
                 \n- uploads/posts/91/inline-2.jpg: what is there is no regular file; a symbolic \
                 link does not count\
                 \n- uploads/posts/92/inline-1.png: a folder of the path is a symbolic link or no \
                 folder, and the import follows no link\
                 \n- uploads/posts/92/inline-2.png: cannot open the file: Permission denied (os \
                 error 13)"
            ),
            "{text}"
        );
    }

    proptest! {
        // The message names at most `SHOWN_PATHS` paths and counts the rest.
        #[test]
        fn a_refusal_is_bounded(count in 1_usize..60) {
            let refused = InlineImagesRefused(
                (0..count)
                    .map(|number| (format!("uploads/posts/{number}/inline-1.png"), PathProblem::Different))
                    .collect(),
            );
            let text = refused.to_string();
            prop_assert_eq!(text.matches("uploads/posts/").count(), count.min(SHOWN_PATHS));
            prop_assert_eq!(text.contains("more"), count > SHOWN_PATHS);
            if count > SHOWN_PATHS {
                let expected = format!("and {} more", count - SHOWN_PATHS);
                prop_assert!(text.ends_with(&expected));
            }
        }
    }
}
