//! A directory that an operator names for a task's private output, such as
//! the report of `content_normalize`, `smoke_public_api` or `export_activity`,
//! or the bodies that `export_rich_text_bodies` writes: resolved, so that the
//! caller can keep it out of the published media root, and then created for
//! the owner only, or taken while it is empty. It also creates the private
//! files in it.
//!
//! `import_mysql` has stricter rules of its own (`tasks::import_mysql`),
//! because the operator makes its directory beforehand (data-migration.md
//! §11.3).
//!
//! A model module without an entity (ADR 0008 rule 5), because several tasks
//! share it. The functions block on the file system, so an async caller runs
//! them on tokio's blocking pool. The reasons that they return complete a
//! sentence that names the argument and the directory ("the argument `dir`
//! is \"/x\", which is not a directory"): the caller writes its start,
//! because only it knows the argument.

use std::{
    fs::{self, DirBuilder, File, OpenOptions},
    io::{self, Write as _},
    os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _},
    path::{Path, PathBuf},
};

/// The mode of every private file: read and write for the owner only. The
/// umask can only take bits away.
pub const FILE_MODE: u32 = 0o600;

/// The mode of a directory that [`create_or_check_empty`] creates, and of
/// the parents that it creates for it: the owner only.
pub const DIR_MODE: u32 = 0o700;

/// Where `dir` and `media_root` really are, every symbolic link on the way
/// that exists resolved, so that a link or a relative media root cannot hide
/// the media root from the caller's comparison. Creates nothing.
///
/// - `dir`: the operator's directory, absolute and plain
///   (`domain::task_arguments::is_plain_absolute`), which need not exist.
/// - `media_root`: `settings.media.root`, absolute or relative to the
///   working directory, which need not exist either.
///
/// Returns the two paths, `dir`'s first.
///
/// # Errors
///
/// The reason, when an ancestor of one of them exists but cannot be
/// resolved.
pub fn resolve_beside_media_root(
    dir: &Path,
    media_root: &Path,
) -> Result<(PathBuf, PathBuf), String> {
    let dir = resolved(dir).map_err(|error| format!("whose path cannot be resolved ({error})"))?;
    let root = std::path::absolute(media_root)
        .and_then(|root| resolved(&root))
        .map_err(|error| {
            format!(
                "and settings.media.root {:?} cannot be resolved ({error})",
                media_root.to_string_lossy()
            )
        })?;
    Ok((dir, root))
}

/// Creates `dir` with its missing parents, for the owner only
/// ([`DIR_MODE`]), or, when it exists, checks that it is an empty directory,
/// so that a run never mixes its files with another run's.
///
/// - `dir`: the directory, which the caller has compared with the media root
///   first ([`resolve_beside_media_root`]).
///
/// # Errors
///
/// The reason: a path that cannot be created, read or listed, one that is
/// not a directory, and a directory that is not empty.
pub fn create_or_check_empty(dir: &Path) -> Result<(), String> {
    match fs::symlink_metadata(dir) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => DirBuilder::new()
            .recursive(true)
            .mode(DIR_MODE)
            .create(dir)
            .map_err(|error| format!("which cannot be created ({error})")),
        Err(error) => Err(format!("which cannot be read ({error})")),
        Ok(metadata) if !metadata.is_dir() => {
            Err("which is not a directory; give a new or an empty directory".to_owned())
        }
        Ok(_) => {
            let mut entries =
                fs::read_dir(dir).map_err(|error| format!("which cannot be listed ({error})"))?;
            match entries.next() {
                None => Ok(()),
                Some(Ok(_)) => Err(
                    "which is not empty, so it may hold the files of another run; give a new or \
                     an empty directory"
                        .to_owned(),
                ),
                Some(Err(error)) => Err(format!("which cannot be listed ({error})")),
            }
        }
    }
}

/// Creates the new file `path`, readable and writable by the owner only
/// ([`FILE_MODE`]), and opens it for writing. It never opens a file that is
/// there already, nor follows a link of that name.
///
/// - `path`: the file, in a directory that exists.
///
/// # Errors
///
/// The operating system's error, `AlreadyExists` for a taken name.
pub fn create_file(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(FILE_MODE)
        .open(path)
}

/// Writes `bytes` as the new file `path`, readable and writable by the owner
/// only ([`create_file`]), and syncs it to disk.
///
/// - `path`: the file, in a directory that exists.
/// - `bytes`: its content.
///
/// # Errors
///
/// The operating system's error, `AlreadyExists` for a taken name, whose
/// file keeps its content.
pub fn write_new_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = create_file(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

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
fn resolved(path: &Path) -> io::Result<PathBuf> {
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

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    use super::*;

    /// A new directory below the crate's target directory for one test,
    /// which the test removes.
    fn scratch(label: &str) -> PathBuf {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target/tmp")
            .join(format!("private-dir-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("a scratch directory");
        dir
    }

    /// The permission bits of `path`.
    fn mode(path: &Path) -> u32 {
        fs::metadata(path).expect("exists").permissions().mode() & 0o777
    }

    #[test]
    fn a_missing_directory_is_created_for_the_owner_only_and_an_empty_one_is_taken() {
        let dir = scratch("created");
        let private = dir.join("a/b");
        create_or_check_empty(&private).expect("a new directory");
        assert_eq!(mode(&private) & 0o077, 0);
        assert_eq!(mode(&dir.join("a")) & 0o077, 0);
        create_or_check_empty(&private).expect("an empty directory");
        fs::remove_dir_all(&dir).expect("removed");
    }

    #[test]
    fn a_full_directory_a_file_and_a_link_are_refused() {
        let dir = scratch("refused");
        let full = dir.join("full");
        fs::create_dir(&full).expect("a directory");
        fs::write(full.join(".hidden"), "x").expect("a file");
        let empty = dir.join("empty");
        fs::create_dir(&empty).expect("a directory");
        symlink(&empty, dir.join("link")).expect("a link");
        for (path, words) in [
            (full.clone(), "which is not empty"),
            (full.join(".hidden"), "which is not a directory"),
            (dir.join("link"), "which is not a directory"),
        ] {
            let reason = create_or_check_empty(&path).expect_err("refused");
            assert!(reason.contains(words), "{reason}");
        }
        fs::remove_dir_all(&dir).expect("removed");
    }

    #[test]
    fn a_new_file_is_the_owner_s_only_and_never_replaces_one() {
        let dir = scratch("file");
        let path = dir.join("x");
        create_file(&path).expect("a new file");
        let written = dir.join("y");
        write_new_file(&written, b"first").expect("a new file");
        for file in [&path, &written] {
            assert_eq!(mode(file) & 0o177, 0);
            assert_eq!(
                create_file(file).expect_err("taken").kind(),
                io::ErrorKind::AlreadyExists
            );
            assert_eq!(
                write_new_file(file, b"other").expect_err("taken").kind(),
                io::ErrorKind::AlreadyExists
            );
        }
        assert_eq!(fs::read(&written).expect("there"), b"first");
        fs::remove_dir_all(&dir).expect("removed");
    }

    #[test]
    fn both_paths_resolve_through_their_existing_ancestors() {
        let dir = scratch("resolved");
        let canonical = fs::canonicalize(&dir).expect("exists");
        let media = dir.join("media");
        fs::create_dir(&media).expect("a media root");
        symlink(&media, dir.join("link")).expect("a link");
        // Through the link, and past what exists.
        assert_eq!(
            resolve_beside_media_root(&dir.join("link/x/y"), &dir.join("link")),
            Ok((canonical.join("media/x/y"), canonical.join("media")))
        );
        // A media root relative to the working directory, which is the
        // package's own in a unit test.
        let (_, root) = resolve_beside_media_root(&dir, Path::new("target")).expect("resolves");
        assert!(root.is_absolute(), "{root:?}");
        assert!(canonical.starts_with(&root), "{root:?}");
        fs::remove_dir_all(&dir).expect("removed");
    }
}
