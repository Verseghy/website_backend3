//! V7's look at the uploads volume (docs/design/data-migration.md §10): is
//! the file that an imported row names below `storage_root`?
//!
//! Which files the rows name and what the report says about a missing one
//! are pure (`domain::import_mysql::files`). This module only reads: the
//! importer copies no media and changes no file here (§9.3).

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use crate::domain::{import_mysql::files::FileProblem, owned_files::OwnedPath};

/// Looks for a file that a row names.
///
/// - `storage_root`: the run's `storage_root`, the directory served as
///   `/storage`. It may itself be a symbolic link.
/// - `file`: the file's checked path below it.
///
/// Only a regular file counts, and no symbolic link is followed below
/// `storage_root`, because the media server follows none either
/// (`disable_symlinks` in `deploy/media/nginx.conf`). The content is not
/// read.
///
/// # Errors
///
/// The [`FileProblem`] when there is no such file, or when the operating
/// system cannot say.
pub fn look_up(storage_root: &Path, file: &OwnedPath) -> Result<(), FileProblem> {
    let mut path = PathBuf::from(storage_root);
    for segment in file.folder().segments() {
        path.push(segment);
        if !metadata(&path)?.is_dir() {
            return Err(FileProblem::NotAFile);
        }
    }
    path.push(file.name());
    if metadata(&path)?.is_file() {
        Ok(())
    } else {
        Err(FileProblem::NotAFile)
    }
}

/// What `path` itself is, a symbolic link included.
fn metadata(path: &Path) -> Result<fs::Metadata, FileProblem> {
    // The text of an `io::Error` from the operating system holds no path, so
    // no stored value reaches the report through it.
    fs::symlink_metadata(path).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => FileProblem::Missing,
        _ => FileProblem::Unreadable(error.to_string()),
    })
}
