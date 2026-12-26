//! The media library on the uploads volume: one folder of `uploads/` listed,
//! and a folder created, with its activity entry (ADR 0015 §5, ADR 0053;
//! parity FILE-01). A model module without an entity (ADR 0008 rule 5): the
//! volume itself is the record, and no table mirrors it.
//!
//! - **No symbolic link is followed.** Every folder is opened segment by
//!   segment with `O_NOFOLLOW`, relative to its parent's descriptor, and each
//!   entry is read with `AT_SYMLINK_NOFOLLOW`. A link on the way is answered
//!   like a folder that does not exist, and a link in a folder is not listed.
//!   So neither a link nor a folder swapped for one while the request runs
//!   reaches anything outside `uploads/`.
//! - **What is listed**: folders and regular files. Dot-files are left out,
//!   as the media server never serves them (ADR 0015 §1), and so is a name
//!   that the path rules cannot address (`crate::domain::media_paths`) or
//!   that is not UTF-8; a warning in the log counts those.
//! - **`uploads/` itself may be missing**, as on a new volume: it lists as an
//!   empty folder, and the first new folder creates it. `media.root` may not:
//!   then the volume is not mounted, and every call fails with a message that
//!   names the setting (ADR 0015 §3). An `uploads` that is a file or a link
//!   fails the same way: an empty library would hide from the operator that
//!   the volume is wrong.
//! - A new folder is `0755` whatever the umask, and flushed into its parent
//!   with `fsync`, like the folders that an upload creates
//!   (`super::media`). `mkdirat` never replaces anything, so two editors who
//!   create the same folder at once get one folder and one refusal.
//! - **No folder without its entry.** The folder comes first, and its
//!   `media_folder_create` entry commits after it (ADR 0011 §5). [`NewFolder`]
//!   removes the folder again when the entry fails or the request is dropped
//!   before the commit, as an upload's file is ([`upload`] names the gaps that
//!   remain). A folder that another request has filled by then stays. An
//!   `uploads/` that is created on the way is no editor's folder and has no
//!   entry, and neither has the folder of a post's or a page's images
//!   ([`upload::MissingFolder::Create`]), which no editor named either: the
//!   upload's own entry holds its path.
//! - **An undo knows its entry by a descriptor it holds.** Every guard that
//!   undoes a change on the volume (a new folder here, an upload, a rename, a
//!   move or a step of the media trash) acts only on the entry that its
//!   change made. It holds that entry open from the change until the change
//!   is kept or undone, and the undo compares the device and inode number of
//!   the entry under the name now with those of the descriptor
//!   ([`holds_entry_at`]). A number read once
//!   and kept is not enough: ext4 and xfs give a freed inode number to the
//!   next entry created on the file system at once, so a file that another
//!   request put in the entry's place right after removing it could carry
//!   the old number, and the undo would remove or rename that file. An open
//!   descriptor, also an `O_PATH` one, keeps its inode allocated after its
//!   last name is gone, so no other entry gets the number while the guard
//!   lives. The device is compared too, because an inode number is unique
//!   only within one file system: a mount or a btrfs subvolume below
//!   `uploads/` numbers its entries on its own.
//!
//! - **A record that names a file of the library** reads its first bytes
//!   with [`file_head`], by the same rules: a Diáktoll issue checks that its
//!   PDF is one (ADR 0019 §5).
//!
//! The calls run on a blocking thread, like every file-system call of an
//! upload. [`upload`] adds a file, [`shipped`] adds an image that backend3
//! brings along itself (ADR 0142), [`relocate`] renames and moves an entry, and
//! [`trash`] deletes one into the media trash, restores it and deletes it for
//! good (ADR 0111). [`references`] tells which records name an entry, and
//! refuses those steps while a Diáktoll issue or a partner banner does.

pub mod references;
pub mod relocate;
pub mod shipped;
pub mod trash;
pub mod upload;

use std::{
    fs::File,
    io::{self, Read as _},
    os::fd::{AsFd, OwnedFd},
    path::PathBuf,
};

use chrono::{DateTime, Utc};
use loco_rs::model::ModelError;
use rustix::{
    fs::{self as at, AtFlags, Dir, FileType, Mode, OFlags, Stat},
    io::Errno,
};
use sea_orm::{DatabaseConnection, TransactionTrait as _};

use super::{
    activity_log,
    media::{FOLDER_MODE, ROOT_KEY, settle_new_folder},
};
use crate::{
    domain::{
        activity::{Action, Actor, media_details},
        media_paths::{FolderName, UploadsPath},
    },
    settings::MediaSettings,
};

/// How a folder below the media root is opened: as a folder, and never through
/// a symbolic link. The scan of the volume (`super::media_storage`) opens its
/// folders with the same flags.
pub(super) const FOLDER_FLAGS: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

/// How an entry is held open for an undo ([`pin_entry`]): as a place in the
/// file system only (`O_PATH`), which reads and writes nothing, opens no
/// device and never waits for the other end of a named pipe, so any entry
/// opens at once, a file and a folder alike; and never through a symbolic
/// link (`O_NOFOLLOW`): a link is opened itself, and its type shows.
const PIN_FLAGS: OFlags = OFlags::PATH.union(OFlags::NOFOLLOW).union(OFlags::CLOEXEC);

/// What the operator reads when `uploads` is there but is no folder.
const UPLOADS_NO_FOLDER: &str = "the media library's top folder is a file or a symbolic link; \
                                 replace it with a folder";

/// What the operator reads when a file or a link has the name of a folder
/// that an upload needs on its way.
const FOLDER_IN_THE_WAY: &str = "a file or a symbolic link has the name of a folder that the \
                                 editor's image uploads need; rename it or move it away";

/// How often [`Volume::open_or_create`] starts again because another request
/// created or removed the folder between its two steps.
const CREATE_ATTEMPTS: usize = 20;

/// A folder or a file of the media library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The entry's path below `media.root`.
    pub path: UploadsPath,
    /// The size of a file in bytes; `None` for a folder.
    pub size: Option<u64>,
    /// When the content last changed, to the second. For a folder: when an
    /// entry was last added, removed or renamed in it.
    pub modified_at: DateTime<Utc>,
}

impl Entry {
    /// The entry that `stat` describes, or `None` when it is neither a folder
    /// nor a regular file.
    ///
    /// - `path`: the entry's path.
    /// - `stat`: its status, read without following a link.
    fn new(path: UploadsPath, stat: &Stat) -> Option<Self> {
        let size = match FileType::from_raw_mode(stat.st_mode) {
            FileType::Directory => None,
            FileType::RegularFile => Some(u64::try_from(stat.st_size).unwrap_or(0)),
            _ => return None,
        };
        Some(Self {
            path,
            size,
            // Out of chrono's range only on a damaged file system: then 1970.
            modified_at: DateTime::from_timestamp(stat.st_mtime, 0).unwrap_or_default(),
        })
    }
}

/// Why the media library could not do what it was asked.
#[derive(Debug, thiserror::Error)]
pub enum LibraryError {
    /// The folder does not exist, is not a folder, or is reached through a
    /// symbolic link. When `uploads` itself is a file or a link, the error is
    /// [`LibraryError::Storage`].
    #[error("there is no such folder in the media library")]
    NotFound,
    /// The folder already has an entry with the name: any entry for a new
    /// folder, and for an upload one that it cannot replace, because it is no
    /// file or has a name that the library cannot address.
    #[error("the folder already has an entry with this name")]
    NameTaken,
    /// A file-system call failed, or `uploads` is no folder; the message
    /// names the step, the setting and the path, for the operator.
    #[error("{action} ({ROOT_KEY}: {}): {source}", .path.display())]
    Storage {
        /// What the model was doing.
        action: &'static str,
        /// The path that failed.
        path: PathBuf,
        /// The operating system's error.
        source: io::Error,
    },
    /// The blocking work did not finish: it panicked.
    #[error("the file-system work of the media library did not finish: {0}")]
    Interrupted(String),
    /// The activity entry could not be written; the change was undone.
    #[error("the activity entry of a media library change could not be written: {0}")]
    Entry(#[from] ModelError),
}

/// The entries of one folder: its folders first, then its files, each by
/// name in code point order (the admin sorts them in Hungarian order).
///
/// - `media`: the media settings; `root` is used.
/// - `folder`: the folder to list.
///
/// # Errors
///
/// [`LibraryError::NotFound`] when there is no such folder, except
/// `uploads/` itself, which then is empty; [`LibraryError::Storage`] when the
/// media root is missing, `uploads` is a file or a link, or the file system
/// fails.
pub async fn list(media: &MediaSettings, folder: &UploadsPath) -> Result<Vec<Entry>, LibraryError> {
    let root = media.root.clone();
    let folder = folder.clone();
    blocking(move || list_blocking(&Volume { root }, &folder)).await
}

/// The first `len` bytes of the regular file at `path`, all of a shorter
/// file, or `None` when the media library has no regular file there: a save
/// that names a file of the library reads what it holds with it, such as a
/// Diáktoll issue's PDF (`crate::domain::library_refs::pdf_content`).
///
/// - `media`: the media settings; `root` is used.
/// - `path`: the file's path, below `uploads/`.
/// - `len`: how many leading bytes to read.
///
/// The file is reached like every folder of the library, segment by segment
/// without following a symbolic link, so a link, in its folders or as the
/// file itself, is answered as no file. Only a regular file is read: the
/// file is opened without blocking and checked before any read, so a named
/// pipe or a device in its place never holds up the request.
///
/// # Errors
///
/// [`LibraryError::Storage`] when the media root is missing, `uploads` is a
/// file or a link, or the file system fails, and
/// [`LibraryError::Interrupted`] when the blocking work does not finish.
pub async fn file_head(
    media: &MediaSettings,
    path: &UploadsPath,
    len: usize,
) -> Result<Option<Vec<u8>>, LibraryError> {
    let root = media.root.clone();
    let path = path.clone();
    blocking(move || file_head_blocking(&Volume { root }, &path, len)).await
}

/// Creates the folder `name` in `parent`, records it in the activity log and
/// returns it.
///
/// - `db`: the database, for the activity entry.
/// - `actor`: who creates it.
/// - `request_id`: the request's id, for the entry.
/// - `media`: the media settings; `root` is used.
/// - `parent`: the folder that gets the new one.
/// - `name`: the new folder's checked name.
///
/// # Errors
///
/// [`LibraryError::NotFound`] when there is no such parent (a missing
/// `uploads/` is created), [`LibraryError::NameTaken`] when it already has an
/// entry of that name, a link or a file included,
/// [`LibraryError::Storage`] when the media root is missing, `uploads` is a
/// file or a link, or the file system fails, and [`LibraryError::Entry`] when
/// the entry cannot be written. No new folder is left then, except one that
/// another request has filled meanwhile.
pub async fn create_folder(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    media: &MediaSettings,
    parent: &UploadsPath,
    name: &FolderName,
) -> Result<Entry, LibraryError> {
    let root = media.root.clone();
    let parent = parent.clone();
    let name = name.clone();
    // An error from here on drops the new folder's guard, which removes it.
    let (mut created, folder) =
        blocking(move || create_blocking(&Volume { root }, &parent, &name)).await?;
    let entry = activity_log::Entry {
        details: Some(media_details(None, Some(folder.path.as_str()), folder.size)),
        request_id,
        ..activity_log::Entry::new(Action::MediaFolderCreate)
    };
    commit_entry(db, actor, entry, &mut created.kept).await?;
    Ok(folder)
}

/// Writes the activity entry of a change that is already made on the volume,
/// on a transaction of its own.
///
/// - `db`: the database.
/// - `actor`: who made the change.
/// - `entry`: the entry.
/// - `kept`: whether the guard of the change lets it stay; `false` until the
///   commit, so that an error or a dropped request undoes the change.
///
/// # Errors
///
/// [`LibraryError::Entry`] when the entry cannot be written; `kept` is
/// `false` then.
async fn commit_entry(
    db: &DatabaseConnection,
    actor: Actor,
    entry: activity_log::Entry,
    kept: &mut bool,
) -> Result<(), LibraryError> {
    commit_entries(db, actor, vec![entry], kept).await
}

/// [`commit_entry`] for a change that writes several entries, in their
/// order, on one transaction: all of them or none. An upload that replaces a
/// file writes the replaced file's `media_delete` and its own `media_upload`
/// (ADR 0109 §1).
///
/// - `db`, `actor`, `kept`: as for [`commit_entry`].
/// - `entries`: the entries.
///
/// # Errors
///
/// As for [`commit_entry`].
async fn commit_entries(
    db: &DatabaseConnection,
    actor: Actor,
    entries: Vec<activity_log::Entry>,
    kept: &mut bool,
) -> Result<(), LibraryError> {
    let txn = db.begin().await.map_err(ModelError::from)?;
    for entry in entries {
        activity_log::record(&txn, actor, entry).await?;
    }
    // The first poll of `commit` sends the COMMIT: the inserts above have read
    // its whole answer, so nothing is left to wait for (sqlx 0.9
    // `PgConnection::run`). A request that is dropped while it waits for the
    // answer therefore leaves a committed entry, and the change must stay.
    *kept = true;
    if let Err(error) = txn.commit().await {
        *kept = false;
        return Err(ModelError::from(error).into());
    }
    Ok(())
}

/// Runs `work` on the runtime's pool for blocking calls; the request awaits
/// it, so it is no background work (ADR 0016).
///
/// - `work`: the file-system calls.
async fn blocking<T, F>(work: F) -> Result<T, LibraryError>
where
    F: FnOnce() -> Result<T, LibraryError> + Send + 'static,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| LibraryError::Interrupted(error.to_string()))?
}

/// The media root, as the blocking functions use it.
#[derive(Debug)]
struct Volume {
    /// `media.root`.
    root: PathBuf,
}

impl Volume {
    /// The [`LibraryError::Storage`] of a failed call.
    ///
    /// - `action`: what failed.
    /// - `path`: the path it was about, `None` for the root itself.
    /// - `errno`: the operating system's error.
    fn failed(
        &self,
        action: &'static str,
        path: Option<&UploadsPath>,
        errno: Errno,
    ) -> LibraryError {
        LibraryError::Storage {
            action,
            path: path.map_or_else(|| self.root.clone(), |path| self.root.join(path.as_str())),
            source: errno.into(),
        }
    }

    /// Opens the media root, which must exist.
    fn open_root(&self) -> Result<OwnedFd, LibraryError> {
        at::open(
            &self.root,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|errno| {
            self.failed(
                "cannot open the media root; mount the media volume there, or create the \
                 directory in a local environment",
                None,
                errno,
            )
        })
    }

    /// Opens `folder`, one segment at a time, never through a link.
    ///
    /// - `root`: the open media root.
    /// - `folder`: the folder's path.
    fn open(&self, root: OwnedFd, folder: &UploadsPath) -> Result<OwnedFd, LibraryError> {
        folder
            .segments()
            .enumerate()
            .try_fold(root, |parent, (depth, segment)| {
                at::openat(&parent, segment, FOLDER_FLAGS, Mode::empty()).map_err(|errno| {
                    match errno {
                        // NOTDIR and LOOP: a file or a symbolic link. As
                        // `uploads` itself, the first segment, it is the
                        // operator's to mend.
                        Errno::NOTDIR | Errno::LOOP if depth == 0 => {
                            self.failed(UPLOADS_NO_FOLDER, Some(&UploadsPath::root()), errno)
                        }
                        Errno::NOENT | Errno::NOTDIR | Errno::LOOP => LibraryError::NotFound,
                        errno => {
                            self.failed("cannot open a media library folder", Some(folder), errno)
                        }
                    }
                })
            })
    }

    /// Opens `folder` to add an entry to it. `uploads/` itself is created
    /// when it is missing.
    ///
    /// - `folder`: the folder's path.
    fn open_to_add(&self, folder: &UploadsPath) -> Result<OwnedFd, LibraryError> {
        let root = self.open_root()?;
        let uploads = UploadsPath::root();
        if *folder == uploads {
            match self.create(&root, &uploads) {
                // NameTaken: it exists, as it does on every volume in use.
                Ok(_) | Err(LibraryError::NameTaken) => {}
                Err(error) => return Err(error),
            }
        }
        self.open(root, folder)
    }

    /// Opens the folder that an upload names itself, a record's, creating it
    /// and the folders on the way to it where they are missing.
    ///
    /// - `folder`: the folder's path.
    /// - `create`: `false` only looks: `None` then says that a folder is
    ///   missing, and nothing has changed.
    ///
    /// # Errors
    ///
    /// [`LibraryError::Storage`] also when a file or a symbolic link is in
    /// the way. Unlike in [`Volume::open`], no editor chose this path, so
    /// "not found" would send the uploader after a folder that nobody asked
    /// for: it is the operator's to mend, or a library user's to rename.
    fn open_own(
        &self,
        folder: &UploadsPath,
        create: bool,
    ) -> Result<Option<OwnedFd>, LibraryError> {
        let mut on_the_way: Vec<_> =
            std::iter::successors(Some(folder.clone()), UploadsPath::parent).collect();
        on_the_way.reverse();
        let mut dir = self.open_root()?;
        for path in &on_the_way {
            dir = match self.open_or_create(&dir, path, create)? {
                Some(next) => next,
                None => return Ok(None),
            };
        }
        Ok(Some(dir))
    }

    /// One step of [`Volume::open_own`]: opens the last segment of `path` in
    /// its open parent.
    ///
    /// - `parent`: the open parent of `path`.
    /// - `path`: the folder's path.
    /// - `create`: whether a missing folder is created, or `None` is
    ///   returned.
    fn open_or_create(
        &self,
        parent: &OwnedFd,
        path: &UploadsPath,
        create: bool,
    ) -> Result<Option<OwnedFd>, LibraryError> {
        for _ in 0..CREATE_ATTEMPTS {
            match at::openat(parent, path.name(), FOLDER_FLAGS, Mode::empty()) {
                Ok(folder) => return Ok(Some(folder)),
                Err(Errno::NOENT) if !create => return Ok(None),
                Err(Errno::NOENT) => match self.create(parent, path) {
                    Ok(folder) => return Ok(Some(folder)),
                    // Another upload to the same record was faster: open the
                    // folder that it made.
                    Err(LibraryError::NameTaken) => {}
                    Err(error) => return Err(error),
                },
                Err(errno @ (Errno::NOTDIR | Errno::LOOP)) => {
                    return Err(self.failed(FOLDER_IN_THE_WAY, Some(path), errno));
                }
                Err(errno) => {
                    return Err(self.failed(
                        "cannot open a media library folder",
                        Some(path),
                        errno,
                    ));
                }
            }
        }
        Err(self.failed(
            "a media library folder kept coming and going while an upload created it",
            Some(path),
            Errno::AGAIN,
        ))
    }

    /// Creates a folder, and gives it its mode and its place on the disk. When
    /// that fails, the folder is removed again: nobody would record it.
    ///
    /// - `parent`: the open parent.
    /// - `path`: the new folder's path, whose last segment is created.
    fn create(&self, parent: &OwnedFd, path: &UploadsPath) -> Result<OwnedFd, LibraryError> {
        at::mkdirat(parent, path.name(), Mode::from_raw_mode(FOLDER_MODE)).map_err(|errno| {
            match errno {
                Errno::EXIST => LibraryError::NameTaken,
                // The parent was removed after it was opened.
                Errno::NOENT => LibraryError::NotFound,
                errno => self.failed("cannot create a media library folder", Some(path), errno),
            }
        })?;
        let settled = at::openat(parent, path.name(), FOLDER_FLAGS, Mode::empty())
            .map_err(|errno| ("cannot open a new media library folder", errno))
            .and_then(|created| settle_new_folder(parent, &created).map(|()| created));
        settled.map_err(|(action, errno)| {
            // Only an empty folder. The error to report is the first one.
            let _ = at::unlinkat(parent, path.name(), AtFlags::REMOVEDIR);
            self.failed(action, Some(path), errno)
        })
    }
}

/// The work of [`list`].
fn list_blocking(volume: &Volume, folder: &UploadsPath) -> Result<Vec<Entry>, LibraryError> {
    let dir = match volume.open(volume.open_root()?, folder) {
        Ok(dir) => dir,
        // Absent, as on a new volume.
        Err(LibraryError::NotFound) if *folder == UploadsPath::root() => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let unreadable =
        |errno| volume.failed("cannot read a media library folder", Some(folder), errno);
    let mut entries = Vec::new();
    let mut unlisted = 0_usize;
    for item in Dir::read_from(dir.as_fd()).map_err(unreadable)? {
        let item = item.map_err(unreadable)?;
        let raw_name = item.file_name();
        if raw_name.to_bytes().starts_with(b".") {
            continue;
        }
        let path = raw_name
            .to_str()
            .ok()
            .and_then(|name| folder.child(name).ok());
        let Some(path) = path else {
            unlisted += 1;
            continue;
        };
        match at::statat(&dir, raw_name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(stat) => entries.extend(Entry::new(path, &stat)),
            // Removed since the folder was read.
            Err(Errno::NOENT) => {}
            Err(errno) => return Err(unreadable(errno)),
        }
    }
    if unlisted > 0 {
        tracing::warn!(
            %folder,
            unlisted,
            "the media library left out entries whose names are not UTF-8 or break its path rules"
        );
    }
    entries.sort_by(|a, b| (a.size.is_some(), &a.path).cmp(&(b.size.is_some(), &b.path)));
    Ok(entries)
}

/// A new folder. Dropping it removes the folder, unless it is `kept`. These
/// are a few system calls, which do not block in practice.
#[derive(Debug)]
struct NewFolder {
    /// The open parent.
    parent: OwnedFd,
    /// The folder itself, held open, by which an undo knows it again
    /// ([`holds_entry_at`]).
    folder: OwnedFd,
    /// The folder's path.
    path: UploadsPath,
    /// Whether the folder stays when this value is dropped.
    kept: bool,
}

impl NewFolder {
    /// Removes the folder, unless it is no longer empty or another request
    /// has put something else in its place by now.
    fn undo(&self) -> Result<(), Errno> {
        let name = self.path.name();
        if !holds_entry_at(&self.folder, &self.parent, name)? {
            return Err(Errno::STALE);
        }
        at::unlinkat(&self.parent, name, AtFlags::REMOVEDIR)
    }
}

/// Opens the entry `name` in `dir` to hold it while a change of it may still
/// be undone, never through a symbolic link, and reads its status from the
/// descriptor, so that the status is the held entry's ([`PIN_FLAGS`] says
/// why every kind of entry opens at once).
///
/// - `dir`: the open folder of the entry.
/// - `name`: the entry's name in it.
///
/// # Errors
///
/// The operating system's: `ENOENT` for a missing entry, `ENOTDIR` when
/// `dir` is no folder.
fn pin_entry(dir: &OwnedFd, name: &str) -> Result<(OwnedFd, Stat), Errno> {
    let held = at::openat(dir, name, PIN_FLAGS, Mode::empty())?;
    let stat = at::fstat(&held)?;
    Ok((held, stat))
}

/// Whether two statuses are of one entry: the same inode number on the same
/// device, the identity of a file on Unix. Either number alone is not.
///
/// - `a`, `b`: the statuses, each read without following a link.
fn same_entry(a: &Stat, b: &Stat) -> bool {
    a.st_dev == b.st_dev && a.st_ino == b.st_ino
}

/// Whether the entry `name` in `dir` is the entry that `held` holds open.
/// Only an entry that has been held open since its change is known again
/// for sure: the module documentation says why a kept number is not.
///
/// - `held`: a descriptor of the entry, opened when its change was made and
///   open since, by [`pin_entry`] or as a folder.
/// - `dir`: the open folder in which the entry should be.
/// - `name`: its name there.
///
/// # Errors
///
/// The operating system's: `ENOENT` when `dir` has no entry `name`.
fn holds_entry_at(held: &OwnedFd, dir: &OwnedFd, name: &str) -> Result<bool, Errno> {
    let now = at::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
    Ok(same_entry(&now, &at::fstat(held)?))
}

impl Drop for NewFolder {
    fn drop(&mut self) {
        if self.kept {
            return;
        }
        if let Err(errno) = self.undo() {
            tracing::error!(
                path = %self.path,
                error = %io::Error::from(errno),
                "a new media library folder without an activity entry could not be removed"
            );
        }
    }
}

/// The file-system work of [`create_folder`]: the new folder's guard, and the
/// folder as the library lists it.
fn create_blocking(
    volume: &Volume,
    parent: &UploadsPath,
    name: &FolderName,
) -> Result<(NewFolder, Entry), LibraryError> {
    let dir = volume.open_to_add(parent)?;
    let path = parent.join(name);
    let folder = volume.create(&dir, &path)?;
    let created = NewFolder {
        parent: dir,
        folder,
        path: path.clone(),
        kept: false,
    };
    let stat = at::fstat(&created.folder).map_err(|errno| {
        volume.failed("cannot read a new media library folder", Some(&path), errno)
    })?;
    // Always a folder: it was opened as one.
    let entry = Entry::new(path, &stat).ok_or(LibraryError::NotFound)?;
    Ok((created, entry))
}

/// How a file of the library is opened for [`file_head`]: never through a
/// link, never as the controlling terminal, and without blocking, so that
/// opening a named pipe returns at once (its type then refuses it).
const FILE_FLAGS: OFlags = OFlags::RDONLY
    .union(OFlags::NOFOLLOW)
    .union(OFlags::NONBLOCK)
    .union(OFlags::NOCTTY)
    .union(OFlags::CLOEXEC);

/// The work of [`file_head`].
fn file_head_blocking(
    volume: &Volume,
    path: &UploadsPath,
    len: usize,
) -> Result<Option<Vec<u8>>, LibraryError> {
    // The file's folder: the path without its last segment, which a prefix
    // of a checked path always is. `uploads` alone has no folder in it, and
    // so names no file.
    let Some(folder) = path
        .as_str()
        .rsplit_once('/')
        .and_then(|(folder, _)| UploadsPath::parse(folder).ok())
    else {
        return Ok(None);
    };
    let dir = match volume.open(volume.open_root()?, &folder) {
        Ok(dir) => dir,
        Err(LibraryError::NotFound) => return Ok(None),
        Err(error) => return Err(error),
    };
    let file = match at::openat(&dir, path.name(), FILE_FLAGS, Mode::empty()) {
        Ok(file) => file,
        // Missing, a symbolic link (LOOP), or a socket (NXIO).
        Err(Errno::NOENT | Errno::LOOP | Errno::NOTDIR | Errno::NXIO) => return Ok(None),
        Err(errno) => {
            return Err(volume.failed("cannot open a media library file", Some(path), errno));
        }
    };
    let stat = at::fstat(&file)
        .map_err(|errno| volume.failed("cannot read a media library file", Some(path), errno))?;
    if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
        return Ok(None);
    }
    let mut head = Vec::with_capacity(len);
    File::from(file)
        .take(u64::try_from(len).unwrap_or(u64::MAX))
        .read_to_end(&mut head)
        .map_err(|source| LibraryError::Storage {
            action: "cannot read a media library file",
            path: volume.root.join(path.as_str()),
            source,
        })?;
    Ok(Some(head))
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        os::unix::fs::symlink,
        path::{Path, PathBuf},
        sync::Barrier,
        thread,
    };

    use super::*;

    /// A folder below the git-ignored `target/tmp`, open, and removed on
    /// drop. The label and the process id keep tests and processes apart.
    struct Folder {
        path: PathBuf,
        dir: OwnedFd,
    }

    impl Folder {
        fn new(label: &str) -> Self {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("target/tmp")
                .join(format!("library-held-{label}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("create the folder");
            let dir = at::open(&path, FOLDER_FLAGS, Mode::empty()).expect("open the folder");
            Self { path, dir }
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    /// Whole uploads seldom meet here, because the optimiser hands over one
    /// file at a time: a test over `upload::store_file` passes without the
    /// second look of [`Volume::open_or_create`]. Callers that start together
    /// do meet.
    #[test]
    fn everyone_who_creates_a_record_s_folder_at_once_gets_it() {
        const CALLERS: usize = 6;
        let folder = Folder::new("race");
        let volume = Volume {
            root: folder.path.clone(),
        };
        for record in 1..=32 {
            let path = UploadsPath::parse(&format!("uploads/posts/{record}")).expect("a path");
            let start = Barrier::new(CALLERS);
            let numbers: Vec<_> = thread::scope(|scope| {
                let callers: Vec<_> = (0..CALLERS)
                    .map(|_| {
                        scope.spawn(|| {
                            start.wait();
                            let opened = volume.open_own(&path, true).expect("no error");
                            at::fstat(opened.expect("a folder")).expect("fstat").st_ino
                        })
                    })
                    .collect();
                callers
                    .into_iter()
                    .map(|caller| caller.join().expect("no panic"))
                    .collect()
            });
            assert!(
                numbers.iter().all(|number| *number == numbers[0]),
                "{record}"
            );
        }
    }

    #[test]
    fn one_entry_is_one_inode_number_on_one_device() {
        let stat = at::stat(env!("CARGO_MANIFEST_DIR")).expect("stat");
        assert!(same_entry(&stat, &stat));
        // The same number on another file system is another entry, and so
        // is another number on the same one.
        let mut other_device = stat;
        other_device.st_dev = other_device.st_dev.wrapping_add(1);
        assert!(!same_entry(&stat, &other_device));
        assert!(!same_entry(&other_device, &stat));
        let mut other_inode = stat;
        other_inode.st_ino = other_inode.st_ino.wrapping_add(1);
        assert!(!same_entry(&stat, &other_inode));
        assert!(!same_entry(&other_inode, &stat));
        // What changes with the entry's content and names does not count.
        let mut changed = stat;
        changed.st_size = changed.st_size.wrapping_add(1);
        changed.st_mtime = changed.st_mtime.wrapping_add(1);
        changed.st_nlink = changed.st_nlink.wrapping_add(1);
        assert!(same_entry(&stat, &changed));
    }

    /// Whichever file system runs it: ext4 and xfs would give a freed
    /// number to the next new entry at once, btrfs and tmpfs would not, and
    /// a held entry's number is never freed.
    #[test]
    fn no_other_entry_gets_the_number_of_a_held_one() {
        let folder = Folder::new("numbers");
        for kind in ["file", "folder"] {
            let name = format!("held {kind}");
            let path = folder.path.join(&name);
            let create = || {
                if kind == "file" {
                    fs::write(&path, kind)
                } else {
                    fs::create_dir(&path)
                }
            };
            let remove = || {
                if kind == "file" {
                    fs::remove_file(&path)
                } else {
                    fs::remove_dir(&path)
                }
            };
            create().expect("create");
            let (held, stat) = pin_entry(&folder.dir, &name).expect("held");
            assert!(
                holds_entry_at(&held, &folder.dir, &name).expect("compare"),
                "{kind}"
            );
            remove().expect("remove");
            for round in 0..32 {
                create().expect("create");
                let now = at::statat(&folder.dir, name.as_str(), AtFlags::SYMLINK_NOFOLLOW)
                    .expect("stat");
                assert!(!same_entry(&now, &stat), "{kind}, round {round}");
                assert!(
                    !holds_entry_at(&held, &folder.dir, &name).expect("compare"),
                    "{kind}, round {round}"
                );
                remove().expect("remove");
            }
            // The held entry is still itself, under no name.
            assert!(
                same_entry(&at::fstat(&held).expect("fstat"), &stat),
                "{kind}"
            );
            assert_eq!(
                holds_entry_at(&held, &folder.dir, &name),
                Err(Errno::NOENT),
                "{kind}"
            );
        }
    }

    #[test]
    fn every_kind_of_entry_is_held_at_once_and_a_link_as_itself() {
        let folder = Folder::new("kinds");
        fs::write(folder.path.join("file"), "file").expect("write");
        fs::create_dir(folder.path.join("folder")).expect("create");
        symlink("file", folder.path.join("link")).expect("link");
        // Opened for reading, a named pipe would wait for a writer.
        at::mknodat(
            &folder.dir,
            "pipe",
            FileType::Fifo,
            Mode::from_raw_mode(0o644),
            0,
        )
        .expect("mkfifo");
        for (name, kind) in [
            ("file", FileType::RegularFile),
            ("folder", FileType::Directory),
            ("link", FileType::Symlink),
            ("pipe", FileType::Fifo),
        ] {
            let (held, stat) = pin_entry(&folder.dir, name).expect(name);
            assert_eq!(FileType::from_raw_mode(stat.st_mode), kind, "{name}");
            assert!(
                holds_entry_at(&held, &folder.dir, name).expect("compare"),
                "{name}"
            );
        }
        assert_eq!(pin_entry(&folder.dir, "missing").err(), Some(Errno::NOENT));
    }
}
