//! Writes the files that the bodies' inline `data:` images become
//! (docs/design/data-migration.md §7.1 N4, §4.3, §10 V7, §11.2).
//!
//! The normaliser takes the pictures out of the bodies and plans their
//! files without touching one (`domain::normalise::InlineImage`); what a
//! path that is taken means and what the report says are pure too
//! (`domain::import_mysql::inline_images`). This module does the I/O, and is
//! the only part of the importer that writes below `storage_root`.
//!
//! **Files first, rows after.** [`store`] runs before the first row of the
//! bodies' table is written, and every file is flushed to the disk when it
//! returns, so no committed body ever names a file that is not there. The
//! other order would leave broken images behind when the run is cut off
//! between the two. What this order leaves behind when the run stops, or the
//! transaction rolls back, is files that no row names: nothing shows them,
//! and the next run finds them with equal bytes and accepts them.
//!
//! **Nothing is replaced.** A path below `uploads/` may be an editor's own
//! upload. [`store`] looks at every path before it writes the first file, in
//! both modes, and refuses the run when something else is there; equal bytes
//! are accepted, which makes the import repeatable. Each file is then
//! written under a temporary name in the same folder and gets its own name
//! only when it is whole and on the disk, so a run that is cut off never
//! leaves half a picture under the final name, which the next run would take
//! for other bytes. What it can leave is the temporary name. That starts with
//! a dot, so the media server does not serve it (`deploy/media/nginx.conf`),
//! and is the same in every run, so the next run removes it. The task lock
//! lets one import run at a time.
//!
//! **A hard link in place of a rename.** The final name is a second link to
//! the file (`linkat`), which fails when the name is taken, and then the
//! temporary name goes. The admin's uploads rename with `RENAME_NOREPLACE`,
//! which gives the same guarantee in one call, but Linux's `CephFS` refuses
//! every flag of `renameat2` (`EINVAL`), and the staging environment, where
//! the import is rehearsed every night, keeps the uploads and the reports on
//! `CephFS`. A plain rename works there and would replace a file.
//!
//! **No symbolic link is followed** below `storage_root`, in the folders and
//! in the file, as in the admin's uploads (`models::media`) and in the media
//! server (`disable_symlinks`): the run is refused instead. The files and
//! new folders get the modes of an upload ([`STORED_FILE_MODE`],
//! [`FOLDER_MODE`]), whatever the umask is, so that everything in the served
//! tree is alike and the media server can read it (ADR 0015 §3).
//!
//! **A dry run writes nothing below `storage_root`**, not even a folder. It
//! looks at the paths there and then writes and checks the files in a
//! temporary folder of its report directory ([`TEMPORARY_FOLDER`]), which is
//! private and outside `storage_root` already (`super::paths`), and removes
//! it before it goes on. So both modes run the same code, V7 included, and a
//! dry run finds whatever is in a file's way below `storage_root`. It does
//! not prove that the files can be written there: the two are different
//! volumes on staging, and only `apply` meets the space, the permissions and
//! the hard links of the uploads volume.
//!
//! The calls block the thread. The process that runs the import serves
//! nothing else, and the pictures of the legacy bodies are some megabytes in
//! all, so they are not worth a thread of their own.

use std::{
    fs::{self, DirBuilder, File},
    io::{self, Read as _, Write as _},
    os::{fd::OwnedFd, unix::fs::DirBuilderExt as _},
    path::{Path, PathBuf},
};

use loco_rs::{Error, Result};
use rustix::{
    fs::{self as at, AtFlags, FileType, Mode as FileMode, OFlags},
    io::Errno,
};

use crate::{
    domain::{
        import_mysql::{
            inline_images::{InlineImagesPart, InlineImagesRefused, PathProblem},
            options::Mode,
            resolutions::FileDigest,
            tables::CheckOutcome,
        },
        normalise::InlineImage,
    },
    models::media::{FOLDER_MODE, STORED_FILE_MODE, settle_new_folder},
};

/// The folder of the report directory in which a dry run writes and checks
/// the files, which it removes again.
pub const TEMPORARY_FOLDER: &str = ".inline-images";

/// The mode of [`TEMPORARY_FOLDER`]: like the report's files, for the
/// task's own user only.
const TEMPORARY_FOLDER_MODE: u32 = 0o700;

/// How a directory is opened: never through a symbolic link.
const FOLDER_FLAGS: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

/// Writes the planned `images` and reads each back (V7), as the module
/// documentation says: below `storage_root` in `apply`, and in a temporary
/// folder of `report` in a dry run.
///
/// - `mode`: the run's mode.
/// - `storage_root`: the directory served as `/storage`, which the path
///   checks found. It may itself be a symbolic link.
/// - `report`: the run's report directory, used by a dry run only.
/// - `images`: the files to write, each path once.
/// - `part`: the report's part about them, which gains V7's outcome.
///
/// # Errors
///
/// - Something other than the same file is at a path ([`InlineImagesRefused`],
///   which names every such path), before anything is written;
/// - a file or folder that cannot be made;
/// - V7: a file that does not hold the bytes of its `data:` address.
///
/// The files written before an error stay where they are; the next run
/// accepts them.
pub fn store(
    mode: Mode,
    storage_root: &Path,
    report: &Path,
    images: &[InlineImage],
    part: &mut InlineImagesPart,
) -> Result<()> {
    if images.is_empty() {
        part.v7 = CheckOutcome::Passed;
        return Ok(());
    }
    let root = open_directory(storage_root, "storage_root")?;
    let taken: Vec<_> = images
        .iter()
        .filter_map(|image| {
            let problem = is_there(&root, image).err()?;
            Some((image.path.clone(), problem))
        })
        .collect();
    if !taken.is_empty() {
        return Err(Error::msg(InlineImagesRefused(taken)));
    }
    match mode {
        Mode::Apply => write_and_check(&root, images, part),
        Mode::DryRun => {
            let folder = TemporaryFolder::create(report)?;
            let root = open_directory(&folder.0, "temporary folder")?;
            let written = write_and_check(&root, images, part);
            // The run's own error is the one to fix.
            written.and(folder.remove())
        }
    }
}

/// Writes every image that is not there below `root`, then reads each one
/// back.
///
/// - `root`: the open directory to write below.
/// - `images`, `part`: as for [`store`].
fn write_and_check(
    root: &OwnedFd,
    images: &[InlineImage],
    part: &mut InlineImagesPart,
) -> Result<()> {
    for image in images {
        write_if_absent(root, image).map_err(|problem| {
            Error::Message(format!(
                "the inline image {} cannot be written: {problem}",
                image.path
            ))
        })?;
    }
    for image in images {
        if let Err(problem) = holds_its_bytes(root, image) {
            part.v7 = CheckOutcome::Failed;
            return Err(Error::Message(format!(
                "V7 failed: the inline image {} was written and does not read back: {problem} \
                 (data-migration.md §10)",
                image.path
            )));
        }
    }
    part.v7 = CheckOutcome::Passed;
    Ok(())
}

/// Opens a directory that is given as a path of its own, following a
/// symbolic link in it: the operator named it.
///
/// - `path`: the directory.
/// - `what`: what it is, for the message.
fn open_directory(path: &Path, what: &str) -> Result<OwnedFd> {
    at::open(
        path,
        FOLDER_FLAGS.difference(OFlags::NOFOLLOW),
        FileMode::empty(),
    )
    .map_err(|errno| {
        Error::Message(format!(
            "the {what} {} cannot be opened: {}",
            path.display(),
            io::Error::from(errno)
        ))
    })
}

/// A failed system call as a [`PathProblem`].
///
/// - `action`: what was tried.
/// - `reason`: the operating system's error, whose text holds no path.
fn system(action: &'static str, reason: impl Into<io::Error>) -> PathProblem {
    PathProblem::System {
        action,
        reason: reason.into().to_string(),
    }
}

/// The folder and the name of a planned file.
///
/// - `image`: the file, whose path N4 built from constants, an id and a
///   number.
fn split(image: &InlineImage) -> (&str, &str) {
    image.path.rsplit_once('/').unwrap_or(("", &image.path))
}

/// Opens the folder of `image` below `root`, one segment at a time and never
/// through a symbolic link.
///
/// - `root`: the open directory that the path starts at.
/// - `image`: the planned file.
/// - `create`: whether to make the segments that are missing, as an upload
///   makes them.
///
/// Returns `None` when a segment is missing and is not to be made.
///
/// # Errors
///
/// [`PathProblem::NotAFolder`], or the failed call.
fn open_folder(
    root: &OwnedFd,
    image: &InlineImage,
    create: bool,
) -> Result<Option<OwnedFd>, PathProblem> {
    let mut folder: Option<OwnedFd> = None;
    for segment in split(image).0.split('/') {
        let parent = folder.as_ref().unwrap_or(root);
        let open = || at::openat(parent, segment, FOLDER_FLAGS, FileMode::empty());
        let opened = match open() {
            Err(Errno::NOENT) if !create => return Ok(None),
            Err(Errno::NOENT) => {
                match at::mkdirat(parent, segment, FileMode::from_raw_mode(FOLDER_MODE)) {
                    Ok(()) => {
                        let created = open();
                        if let Ok(created) = &created {
                            settle_new_folder(parent, created)
                                .map_err(|(action, errno)| system(action, errno))?;
                        }
                        created
                    }
                    // An editor's upload made it meanwhile, and settles it.
                    Err(Errno::EXIST) => open(),
                    Err(errno) => return Err(system("cannot make a folder of the path", errno)),
                }
            }
            other => other,
        };
        folder = Some(opened.map_err(|errno| match errno {
            Errno::LOOP | Errno::NOTDIR => PathProblem::NotAFolder,
            errno => system("cannot open a folder of the path", errno),
        })?);
    }
    Ok(folder)
}

/// Opens the regular file `name` of `folder` for reading, or returns `None`
/// when nothing has that name.
///
/// - `folder`: the open folder.
/// - `name`: the file's name.
///
/// # Errors
///
/// [`PathProblem::NotAFile`] for anything but a regular file, a symbolic
/// link included, or the failed call.
fn open_file(folder: &OwnedFd, name: &str) -> Result<Option<File>, PathProblem> {
    // Without NONBLOCK, opening a named pipe would wait for its writer.
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let file = match at::openat(folder, name, flags, FileMode::empty()) {
        Ok(file) => file,
        Err(Errno::NOENT) => return Ok(None),
        // A symbolic link, or a socket.
        Err(Errno::LOOP | Errno::NXIO) => return Err(PathProblem::NotAFile),
        Err(errno) => return Err(system("cannot open the file that is there", errno)),
    };
    let stat = at::fstat(&file).map_err(|errno| system("cannot look at what is there", errno))?;
    if FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile {
        Ok(Some(File::from(file)))
    } else {
        Err(PathProblem::NotAFile)
    }
}

/// Whether the file `name` of `folder` is there with the bytes of `image`.
///
/// - `folder`: the open folder of the planned file.
/// - `name`: the file's name.
/// - `image`: the planned file.
///
/// # Errors
///
/// [`PathProblem::Different`] for a file with other bytes, and those of
/// [`open_file`].
fn is_in(folder: &OwnedFd, name: &str, image: &InlineImage) -> Result<bool, PathProblem> {
    let Some(file) = open_file(folder, name)? else {
        return Ok(false);
    };
    // One byte more than the picture has tells a longer file, whatever its
    // length, without reading it whole.
    let limit = u64::try_from(image.bytes.len()).map_or(u64::MAX, |length| length + 1);
    let mut found = Vec::with_capacity(image.bytes.len());
    file.take(limit)
        .read_to_end(&mut found)
        .map_err(|error| system("cannot read the file that is there", error))?;
    if FileDigest::of(&found).0 == image.sha256 {
        Ok(true)
    } else {
        Err(PathProblem::Different)
    }
}

/// Whether `image` is there below `root` already, with its bytes; nothing is
/// written.
///
/// - `root`: the open directory that the path starts at.
/// - `image`: the planned file.
///
/// # Errors
///
/// Why the file cannot be written at its path: something else is there.
fn is_there(root: &OwnedFd, image: &InlineImage) -> Result<bool, PathProblem> {
    match open_folder(root, image, false)? {
        Some(folder) => is_in(&folder, split(image).1, image),
        None => Ok(false),
    }
}

/// V7 for one file: it is there below `root`, a regular file with the bytes
/// of its `data:` address.
///
/// - `root`: the open directory that the path starts at.
/// - `image`: the planned file.
///
/// # Errors
///
/// What is there instead, [`PathProblem::Missing`] when nothing is.
fn holds_its_bytes(root: &OwnedFd, image: &InlineImage) -> Result<(), PathProblem> {
    if is_there(root, image)? {
        Ok(())
    } else {
        Err(PathProblem::Missing)
    }
}

/// Writes `image` below `root` unless it is there already.
///
/// - `root`: the open directory that the path starts at.
/// - `image`: the planned file.
///
/// # Errors
///
/// Why the file could not be written. Its temporary name is gone then,
/// unless the process ended or the folder does not let it go.
fn write_if_absent(root: &OwnedFd, image: &InlineImage) -> Result<(), PathProblem> {
    let folder = open_folder(root, image, true)?.ok_or(PathProblem::NotAFolder)?;
    let name = split(image).1;
    let temporary = temporary_name(name);
    // Left by a run that was cut off, before or after the file got its own
    // name.
    remove(&folder, &temporary)?;
    if !is_in(&folder, name, image)? {
        let written = write_new(&folder, &temporary, image)
            .and_then(|()| give_name(&folder, &temporary, name, image));
        // The file has its own name now, or nobody needs it. The first
        // failure is the one to fix.
        written.and(remove(&folder, &temporary))?;
    }
    // Also for a file that was there: the run that wrote it may have been cut
    // off before this.
    at::fsync(&folder).map_err(|errno| system("cannot flush the folder", errno))
}

/// The name that a file is written under before it gets its own.
///
/// - `name`: the file's name.
fn temporary_name(name: &str) -> String {
    format!(".{name}.import-mysql.tmp")
}

/// Removes the temporary name `temporary` from `folder`, if it is there.
///
/// - `folder`: the open folder.
/// - `temporary`: the name.
///
/// # Errors
///
/// The failed call.
fn remove(folder: &OwnedFd, temporary: &str) -> Result<(), PathProblem> {
    match at::unlinkat(folder, temporary, AtFlags::empty()) {
        Ok(()) | Err(Errno::NOENT) => Ok(()),
        Err(errno) => Err(system("cannot remove its temporary file", errno)),
    }
}

/// Writes the bytes of `image` into the new file `temporary` of `folder` and
/// flushes them to the disk.
///
/// - `folder`: the open folder.
/// - `temporary`: the name to write under, which nothing has.
/// - `image`: the planned file.
///
/// # Errors
///
/// The failed call.
fn write_new(folder: &OwnedFd, temporary: &str, image: &InlineImage) -> Result<(), PathProblem> {
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mode = FileMode::from_raw_mode(STORED_FILE_MODE);
    let file = at::openat(folder, temporary, flags, mode)
        .map_err(|errno| system("cannot create a temporary file", errno))?;
    // `openat` applies the umask to the mode.
    at::fchmod(&file, mode).map_err(|errno| system("cannot set the file's mode", errno))?;
    let mut file = File::from(file);
    file.write_all(&image.bytes)
        .and_then(|()| file.sync_all())
        .map_err(|error| system("cannot write the file", error))
}

/// Gives the file `temporary` of `folder` its own name as well, never in the
/// place of another file (the module documentation says why with a link).
///
/// - `folder`: the open folder.
/// - `temporary`: the name of the whole file.
/// - `name`: its own name.
/// - `image`: the planned file.
///
/// # Errors
///
/// The failed call, or what somebody else put under `name` since the look at
/// it, unless it is the same file.
fn give_name(
    folder: &OwnedFd,
    temporary: &str,
    name: &str,
    image: &InlineImage,
) -> Result<(), PathProblem> {
    match at::linkat(folder, temporary, folder, name, AtFlags::empty()) {
        Ok(()) => Ok(()),
        Err(Errno::EXIST) => is_in(folder, name, image)?
            .then_some(())
            .ok_or(PathProblem::Missing),
        Err(errno) => Err(system("cannot give the written file its name", errno)),
    }
}

/// The temporary folder of a dry run, removed at the latest when it is
/// dropped.
struct TemporaryFolder(PathBuf);

impl TemporaryFolder {
    /// Makes [`TEMPORARY_FOLDER`] in the report directory, which held
    /// nothing when the run started.
    ///
    /// - `report`: the report directory.
    fn create(report: &Path) -> Result<Self> {
        let path = report.join(TEMPORARY_FOLDER);
        DirBuilder::new()
            .mode(TEMPORARY_FOLDER_MODE)
            .create(&path)
            .map_err(|error| {
                Error::Message(format!(
                    "the dry run cannot make its temporary folder {} for the inline images: \
                     {error}",
                    path.display()
                ))
            })?;
        Ok(Self(path))
    }

    /// Removes the folder and what is in it.
    ///
    /// # Errors
    ///
    /// The folder cannot be removed, so the report directory would keep the
    /// pictures.
    fn remove(self) -> Result<()> {
        fs::remove_dir_all(&self.0).map_err(|error| {
            Error::Message(format!(
                "the dry run cannot remove its temporary folder {}: {error}; remove it by hand",
                self.0.display()
            ))
        })
    }
}

impl Drop for TemporaryFolder {
    fn drop(&mut self) {
        // After `remove` there is nothing left; on an error or a panic the
        // run's own message matters more than this one.
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    //! The one case that no test of [`store`] can bring about
    //! (`tests/tasks/import_inline_images.rs`): a name that is taken between
    //! the look at it and the link.

    use super::*;
    use crate::domain::image_optimise::Dimensions;

    /// A directory below the git-ignored `target/tmp`, removed on drop, so
    /// also when the test fails.
    struct Tree(PathBuf);

    impl Tree {
        fn new(name: &str) -> Self {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("target/tmp")
                .join(format!("import-inline-{name}-{}", std::process::id()));
            // Left by a killed run whose process had the same id.
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("create the tree");
            Self(path)
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_name_that_was_taken_meanwhile_is_never_replaced() {
        let tree = Tree::new("give-name");
        let path = &tree.0;
        let folder = open_directory(path, "folder").expect("open");
        let bytes = b"a picture";
        let image = InlineImage {
            path: "uploads/posts/91/inline-1.png".to_owned(),
            bytes: bytes.to_vec(),
            sha256: FileDigest::of(bytes).0,
            dimensions: Dimensions::new(2, 2).expect("a size"),
        };
        write_new(&folder, "temporary", &image).expect("written");
        let given = |name| give_name(&folder, "temporary", name, &image);

        assert_eq!(given("free"), Ok(()));
        assert_eq!(given("free"), Ok(()), "the same bytes are accepted");
        fs::write(path.join("taken"), "an upload").expect("a file");
        assert_eq!(given("taken"), Err(PathProblem::Different));
        let read = |name: &str| fs::read(path.join(name)).expect("a file");
        assert_eq!(read("free"), bytes);
        assert_eq!(read("taken"), b"an upload");

        remove(&folder, "temporary").expect("removed");
        remove(&folder, "temporary").expect("nothing to remove");
        assert!(
            matches!(given("late"), Err(PathProblem::System { .. })),
            "no file to name"
        );
    }
}
