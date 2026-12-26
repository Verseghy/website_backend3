//! The directory that a task writes its run report into: a new or an empty
//! one, readable by the owner only.
//!
//! `content_normalize` and `smoke_public_api` write one report per run, into
//! a directory that the operator names. The rules are the same for both: a
//! run never mixes its files with another run's, never overwrites one, and
//! nobody but the owner reads them. Where the directory may lie is each
//! task's own rule, so a task compares the resolved paths itself
//! ([`resolved`]) before anything is created. `import_mysql` has stricter
//! rules of its own (`tasks::import_mysql`), because the operator makes its
//! directory beforehand (data-migration.md §11.3).
//!
//! It is a model module without an entity (ADR 0008 rule 5): file-system code
//! that several callers share and no Sea-ORM entity owns.

use std::{
    fs::{self, DirBuilder, OpenOptions},
    io::{self, Write as _},
    os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _},
    path::{Path, PathBuf},
};

/// The mode of every report file: read and write for the owner only. The
/// umask can only take bits away.
pub const REPORT_FILE_MODE: u32 = 0o600;

/// The mode of a report directory that a run creates, and of the parents it
/// creates for it: the owner only.
pub const REPORT_DIR_MODE: u32 = 0o700;

/// The canonical form of `path`'s longest existing ancestor, with the rest
/// of `path` after it: where `path` will be once it is created, with every
/// symbolic link on the way that exists resolved.
///
/// - `path`: an absolute path without `..` components.
///
/// # Errors
///
/// The error of `fs::canonicalize` for an ancestor that exists but cannot be
/// resolved.
pub fn resolved(path: &Path) -> io::Result<PathBuf> {
    let mut rest = Vec::new();
    let mut existing = path;
    loop {
        match fs::canonicalize(existing) {
            Ok(mut canonical) => {
                canonical.extend(rest.iter().rev());
                return Ok(canonical);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let (Some(parent), Some(name)) = (existing.parent(), existing.file_name()) else {
                    return Err(error);
                };
                rest.push(name.to_owned());
                existing = parent;
            }
            Err(error) => return Err(error),
        }
    }
}

/// Creates `report` with its missing parents, or accepts it when it is an
/// empty directory already.
///
/// - `report`: the directory.
///
/// # Errors
///
/// What is wrong with it, as the end of a sentence that names the path: it
/// is no directory, is not empty, or cannot be created, read or listed.
pub fn create_or_require_empty(report: &Path) -> Result<(), String> {
    match fs::symlink_metadata(report) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => DirBuilder::new()
            .recursive(true)
            .mode(REPORT_DIR_MODE)
            .create(report)
            .map_err(|error| format!("which cannot be created ({error})")),
        Err(error) => Err(format!("which cannot be read ({error})")),
        Ok(metadata) if !metadata.is_dir() => {
            Err("which is not a directory; give a new or an empty directory".to_owned())
        }
        Ok(_) => {
            let mut entries = fs::read_dir(report)
                .map_err(|error| format!("which cannot be listed ({error})"))?;
            match entries.next() {
                None => Ok(()),
                Some(Ok(_)) => Err(
                    "which is not empty, so it may hold the report of another run; give a new \
                     or an empty directory"
                        .to_owned(),
                ),
                Some(Err(error)) => Err(format!("which cannot be listed ({error})")),
            }
        }
    }
}

/// Writes `bytes` as a new file, readable by the owner only
/// ([`REPORT_FILE_MODE`]), and syncs it to disk.
///
/// - `path`: the file, which must not exist, also not as a dangling link.
/// - `bytes`: its content.
///
/// # Errors
///
/// The error of the file system, also for a file that exists already, which
/// keeps its content.
pub fn write_new_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(REPORT_FILE_MODE)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    /// A new directory below the crate's target directory for one test,
    /// which the test removes.
    fn scratch(label: &str) -> PathBuf {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target/tmp")
            .join(format!("report-dir-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("a scratch directory");
        dir
    }

    #[test]
    fn a_path_resolves_through_its_existing_ancestor() {
        let dir = scratch("resolved");
        let canonical = fs::canonicalize(&dir).expect("exists");
        assert_eq!(
            resolved(&dir.join("x/y")).expect("resolves"),
            canonical.join("x/y")
        );
        assert_eq!(resolved(&dir).expect("resolves"), canonical);
        fs::remove_dir_all(&dir).expect("removed");
    }

    #[test]
    fn a_new_directory_is_the_owners_and_a_used_one_is_refused() {
        let dir = scratch("created");
        let report = dir.join("a/b");
        create_or_require_empty(&report).expect("a new directory");
        create_or_require_empty(&report).expect("an empty directory");
        let mode = |path: &Path| fs::metadata(path).expect("there").permissions().mode();
        assert_eq!(mode(&report) & 0o077, 0);
        let file = report.join("summary.json");
        write_new_file(&file, b"{}").expect("a new file");
        assert_eq!(mode(&file) & 0o777, REPORT_FILE_MODE);
        assert_eq!(
            write_new_file(&file, b"other").expect_err("there").kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&file).expect("there"), b"{}");
        for (path, words) in [(&report, "not empty"), (&file, "not a directory")] {
            let refusal = create_or_require_empty(path).expect_err("refused");
            assert!(refusal.contains(words), "{refusal}");
        }
        fs::remove_dir_all(&dir).expect("removed");
    }
}
