//! A file or a folder of the media library renamed or moved, with its
//! `media_rename` or `media_move` entry, and the posts and pages that name it
//! (ADR 0015 §5, "Rename, move" and "References"; parity FILE-01).
//!
//! **Within `uploads/` only.** Both paths are checked [`UploadsPath`]s, the
//! new one made by `media_paths::renamed_path` or `moved_path`, which refuse
//! `uploads` itself, the folders that backend3 names by their path
//! (`media_paths::FIXED_FOLDERS`, the Diáktoll issues' PDF folder) and a
//! folder moved into itself. Every folder on either path is opened segment
//! by segment with `O_NOFOLLOW`, as the rest of the library opens them, and
//! the entry itself with `O_PATH | O_NOFOLLOW`, which opens a link itself
//! and never waits for a named pipe: a symbolic link anywhere on either
//! path, or as the entry, is answered like a missing entry, and so is any
//! entry that is neither a folder nor a regular file, and nothing outside
//! `uploads/` is reached. An entity image lives
//! outside `uploads/` (`media_rules::EntityImageFolder`), so its row never
//! loses its file to a rename or a move.
//!
//! **Folders too.** ADR 0015 §5 lists "Rename, move: within `uploads/` only"
//! without limiting them to files, and lists "Create folder" because a move
//! needs a target, so a folder is renamed and moved like a file; the
//! addresses of the files in it change with it. A renamed file keeps its
//! extension (`media_paths::keeps_extension` says why).
//!
//! **Nothing is overwritten, also not in a race.** The rename is one
//! `renameat2` with `RENAME_NOREPLACE`, the call that puts an upload into
//! place too, so of two requests that want the same name, an upload, a new
//! folder or another rename, exactly one gets it and the other is answered
//! `NameTaken`. Before it, the target folder is read for a name of the other
//! Unicode form (`media_paths::same_name`, which compares both names in NFC),
//! which the kernel would take for another name: a rename's NFC name next to
//! an NFD one, and a moved entry's own NFD name next to an NFC one. The entry
//! itself does not count there, so a rename that only gives a name its NFC
//! form goes through. A twin that appears between that read and the rename
//! is not caught, as for an upload. `link` and `unlink` are not used in its
//! place: they cannot move a folder, and every file system of the volume
//! (xfs in production, ext4, btrfs and tmpfs locally) supports the flag; one
//! that does not answers `EINVAL`, which is reported for the operator.
//!
//! **Never a copy.** A rename is atomic on one file system only. When the
//! two folders are on different ones (a mount below `uploads/`), the kernel
//! answers `EXDEV`, and the library reports it as a storage failure for the
//! operator ([`relocate_failure`]). It never copies and deletes in its
//! place, which a crash or a full volume could leave half done.
//!
//! **No change without its entry.** The entry needs the new path, so the
//! rename comes first and the entry commits after it (ADR 0011 §5), as for a
//! new folder: [`Moved`] renames the entry back when the entry fails or the
//! request is dropped before the commit, unless another request has taken
//! either name meanwhile. It knows the entry again by a descriptor that it
//! holds from the first look at the entry, before the rename, until the
//! entry is kept or renamed back, never by an inode number alone: ext4 and
//! xfs give a freed number to the next new file at once, so a file that
//! another request put in the moved entry's place could carry its number
//! (`super`'s documentation, "An undo knows its entry"). The entry's details
//! are the old and the new path and a file's size, nothing else (ADR 0053).
//!
//! **Work under way in a moved folder.** An upload and a new folder hold
//! their folder open from their first look to their final rename (an image
//! upload for the seconds of its optimisation), and no operation of the
//! library locks a folder. So an upload or a new folder that ends after a
//! rename or a move of its folder, or of a folder above it, lands in that
//! folder under its new path, while its answer and its `media_upload` or
//! `media_folder_create` entry name the path it was sent to. Nothing is lost
//! or overwritten, and the `media_rename` or `media_move` entry of the
//! folder names both paths, so the activity log still tells where the file
//! is. Re-deriving the path after the final rename would need a lock that
//! every operation of the library takes, for a window of seconds.
//!
//! **References.** [`references`] lists the posts and pages, live and in
//! the trash, whose body names the entry's address in one of the spellings
//! of `crate::domain::media_references`. Release 1 rewrites no link: the
//! admin shows the list before the rename or the move, and the activity
//! entry keeps both paths.

use std::{io, os::fd::OwnedFd};

use loco_rs::model::ModelError;
use rustix::{
    fs::{self as at, Dir, FileType, RenameFlags, Stat},
    io::Errno,
};
use sea_orm::{
    ColumnTrait, Condition, DatabaseConnection, EntityTrait as _, QueryFilter as _,
    QueryOrder as _, QuerySelect as _, sea_query::LikeExpr,
};

use super::{Entry, LibraryError, Volume, blocking, commit_entry, holds_entry_at, pin_entry};
use crate::{
    domain::{
        activity::{Action, Actor, media_details},
        media_paths::{
            FolderName, RelocationError, UploadsPath, extension_of, keeps_extension, moved_path,
            renamed_path, same_name,
        },
        media_references::{Named, like_patterns},
    },
    models::{
        _entities::{pages, posts},
        activity_log,
    },
    settings::MediaSettings,
};

/// Why an entry was not renamed or moved, or its references not read.
#[derive(Debug, thiserror::Error)]
pub enum RelocateError {
    /// The paths alone refuse it.
    #[error(transparent)]
    Path(#[from] RelocationError),
    /// A renamed file's new name ends in another extension than its old one.
    #[error(
        "a renamed file keeps its extension, {}",
        .extension.as_deref().unwrap_or("none")
    )]
    ExtensionChanged {
        /// The old name's extension, without its dot; `None` when it has
        /// none.
        extension: Option<String>,
    },
    /// The volume or the activity log refused it: [`LibraryError::NotFound`]
    /// for a missing entry or folder, or one reached through a symbolic link,
    /// and [`LibraryError::NameTaken`] when the target folder has the name.
    #[error(transparent)]
    Library(#[from] LibraryError),
    /// The query of [`references`] failed.
    #[error("the posts and pages that name a media library entry could not be read: {0}")]
    Query(ModelError),
}

/// Renames the file or folder at `path` to `name` in the same folder,
/// records it in the activity log and returns it under its new path.
///
/// - `db`: the database, for the activity entry.
/// - `actor`: who renames it.
/// - `request_id`: the request's id, for the entry.
/// - `media`: the media settings; `root` is used.
/// - `path`: the entry to rename, below `uploads/`.
/// - `name`: its new, checked name.
///
/// # Errors
///
/// [`RelocateError::Path`] for `uploads` itself and a fixed folder
/// (`media_paths::FIXED_FOLDERS`),
/// [`RelocateError::ExtensionChanged`] for a file whose new name has another
/// extension, and [`RelocateError::Library`] as the type says, or with
/// [`LibraryError::Storage`] when the media root is missing or the file
/// system fails, and [`LibraryError::Entry`] when the entry cannot be
/// written; the entry has its old name again then. A rename to the name
/// that the entry has is [`LibraryError::NameTaken`].
pub async fn rename(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    media: &MediaSettings,
    path: &UploadsPath,
    name: &FolderName,
) -> Result<Entry, RelocateError> {
    let to = renamed_path(path, name)?;
    relocate(db, actor, request_id, media, path, to, Action::MediaRename).await
}

/// Moves the file or folder at `path` into `folder` under its own name,
/// records it in the activity log and returns it under its new path.
///
/// - `db`, `actor`, `request_id`, `media`: as for [`rename`].
/// - `path`: the entry to move, below `uploads/`.
/// - `folder`: the folder it goes into.
///
/// # Errors
///
/// [`RelocateError::Path`] for `uploads` itself, a fixed folder and a folder
/// moved into itself or below it, and [`RelocateError::Library`] as for
/// [`rename`]; a move into the folder that holds the entry already, or into
/// one that holds its name in the other Unicode form, is
/// [`LibraryError::NameTaken`].
pub async fn move_entry(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    media: &MediaSettings,
    path: &UploadsPath,
    folder: &UploadsPath,
) -> Result<Entry, RelocateError> {
    let to = moved_path(path, folder)?;
    relocate(db, actor, request_id, media, path, to, Action::MediaMove).await
}

/// The work that [`rename`] and [`move_entry`] share, once the new path is
/// known.
///
/// - `db`, `actor`, `request_id`, `media`: as for [`rename`].
/// - `from`: the entry's path now.
/// - `to`: its new path, below `uploads/` but not `uploads` itself.
/// - `action`: the entry's action, `media_rename` or `media_move`.
async fn relocate(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    media: &MediaSettings,
    from: &UploadsPath,
    to: UploadsPath,
    action: Action,
) -> Result<Entry, RelocateError> {
    let root = media.root.clone();
    let from_path = from.clone();
    // An error from here on drops the guard, which renames the entry back.
    let (mut moved, entry) =
        blocking_relocate(move || relocate_blocking(&Volume { root }, &from_path, &to)).await?;
    let details = media_details(Some(from.as_str()), Some(entry.path.as_str()), entry.size);
    let record = activity_log::Entry {
        details: Some(details),
        request_id,
        ..activity_log::Entry::new(action)
    };
    commit_entry(db, actor, record, &mut moved.kept).await?;
    Ok(entry)
}

/// [`blocking`] for work that answers a [`RelocateError`].
///
/// - `work`: the file-system calls.
async fn blocking_relocate<T, F>(work: F) -> Result<T, RelocateError>
where
    F: FnOnce() -> Result<T, RelocateError> + Send + 'static,
    T: Send + 'static,
{
    // The work's own result travels through `blocking`'s as its value.
    blocking(move || Ok(work())).await?
}

/// The message of a failed `renameat2` of the library, for the operator.
///
/// - `errno`: the error that the call returned, other than `EEXIST` and
///   `ENOENT`, which the library answers itself.
#[must_use]
pub fn relocate_failure(errno: Errno) -> &'static str {
    match errno {
        Errno::XDEV => {
            "the two folders are on different file systems (a mount point below uploads/), so \
             the entry cannot be renamed atomically; the media library never copies and deletes \
             in its place: move it on the volume by hand, or remove the mount"
        }
        Errno::INVAL => {
            "the media file system refused the rename: it does not support renaming without \
             replacing (RENAME_NOREPLACE), or another request moved the target folder into the \
             entry meanwhile"
        }
        Errno::NOTEMPTY | Errno::ISDIR | Errno::NOTDIR => {
            "an entry of another kind took the new name while the media library renamed into it"
        }
        _ => "cannot rename a media library entry",
    }
}

/// The folder of `path`; `uploads` itself has none, and is refused.
///
/// - `path`: a path of the library.
fn parent_of(path: &UploadsPath) -> Result<UploadsPath, RelocateError> {
    path.parent()
        .ok_or(RelocateError::Path(RelocationError::TopFolder))
}

/// The entry at `path` in `dir`, held open (`super::pin_entry`), with its
/// status, when it is a folder or a regular file; anything else, a symbolic
/// link included, is [`LibraryError::NotFound`].
///
/// - `volume`: the volume, for the error of a failed call.
/// - `dir`: the open folder of `path`.
/// - `path`: the entry's path, whose last segment is opened in `dir`.
pub(super) fn open_entry(
    volume: &Volume,
    dir: &OwnedFd,
    path: &UploadsPath,
) -> Result<(OwnedFd, Stat), LibraryError> {
    match pin_entry(dir, path.name()) {
        Ok((held, stat)) => match FileType::from_raw_mode(stat.st_mode) {
            FileType::Directory | FileType::RegularFile => Ok((held, stat)),
            _ => Err(LibraryError::NotFound),
        },
        Err(Errno::NOENT | Errno::NOTDIR) => Err(LibraryError::NotFound),
        Err(errno) => Err(volume.failed("cannot read a media library entry", Some(path), errno)),
    }
}

/// Whether the folder `dir` has an entry other than `own` whose name is
/// `name` once both are in NFC (`media_paths::same_name`).
///
/// - `volume`, `folder`: the volume and the folder's path, for the error of a
///   failed read.
/// - `dir`: the open folder.
/// - `own`: the name of the entry being renamed, when it is in this folder.
/// - `name`: the wanted name.
pub(super) fn has_other_name(
    volume: &Volume,
    folder: &UploadsPath,
    dir: &OwnedFd,
    own: Option<&str>,
    name: &str,
) -> Result<bool, LibraryError> {
    let unreadable =
        |errno| volume.failed("cannot read a media library folder", Some(folder), errno);
    for item in Dir::read_from(dir).map_err(unreadable)? {
        let item = item.map_err(unreadable)?;
        // A name that is not UTF-8 is never the same as a checked one.
        let Ok(existing) = item.file_name().to_str() else {
            continue;
        };
        // Both in NFC: a rename's name is, but a moved entry keeps its own,
        // which may be NFD next to an NFC twin in the target folder.
        if Some(existing) != own && same_name(existing, name) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The file-system work of [`relocate`]: the rename's guard, and the entry
/// under its new path.
///
/// - `volume`: the media root.
/// - `from`: the entry's path now.
/// - `to`: its new path.
fn relocate_blocking(
    volume: &Volume,
    from: &UploadsPath,
    to: &UploadsPath,
) -> Result<(Moved, Entry), RelocateError> {
    let from_folder = parent_of(from)?;
    let to_folder = parent_of(to)?;
    let from_dir = volume.open(volume.open_root()?, &from_folder)?;
    // Held from this first look until the change is kept or renamed back,
    // so that its checks, the answer and the undo are all of this entry.
    let (held, before) = open_entry(volume, &from_dir, from)?;
    // A rename to its own name, or a move into its own folder.
    if from == to {
        return Err(LibraryError::NameTaken.into());
    }
    let is_file = FileType::from_raw_mode(before.st_mode) == FileType::RegularFile;
    if is_file && !keeps_extension(from.name(), to.name()) {
        return Err(RelocateError::ExtensionChanged {
            extension: extension_of(from.name()).map(str::to_owned),
        });
    }
    let same_folder = from_folder == to_folder;
    let to_dir = if same_folder {
        from_dir
            .try_clone()
            .map_err(|source| LibraryError::Storage {
                action: "cannot read a media library folder",
                path: volume.root.join(from_folder.as_str()),
                source,
            })?
    } else {
        volume.open(volume.open_root()?, &to_folder)?
    };
    let own = same_folder.then(|| from.name());
    if has_other_name(volume, &to_folder, &to_dir, own, to.name())? {
        return Err(LibraryError::NameTaken.into());
    }
    match at::renameat_with(
        &from_dir,
        from.name(),
        &to_dir,
        to.name(),
        RenameFlags::NOREPLACE,
    ) {
        Ok(()) => {}
        // Another request took the name meanwhile.
        Err(Errno::EXIST) => return Err(LibraryError::NameTaken.into()),
        // Removed, or its folder removed, since it was read.
        Err(Errno::NOENT) => return Err(LibraryError::NotFound.into()),
        Err(errno) => {
            return Err(volume
                .failed(relocate_failure(errno), Some(to), errno)
                .into());
        }
    }
    let moved = Moved {
        from_dir,
        from: from.clone(),
        to_dir,
        to: to.clone(),
        held,
        kept: false,
    };
    // The new name first, then the old one's removal.
    let flushed = at::fsync(&moved.to_dir).and_then(|()| {
        if same_folder {
            Ok(())
        } else {
            at::fsync(&moved.from_dir)
        }
    });
    flushed.map_err(|errno| {
        volume.failed(
            "an entry was renamed, but its folders could not be flushed",
            Some(to),
            errno,
        )
    })?;
    // The entry as it is now: a moved folder's own time can change with its
    // `..`. Read from the held descriptor, it is never an entry that another
    // request has put under the new name meanwhile, and its kind is the one
    // checked before.
    let after = at::fstat(&moved.held).unwrap_or(before);
    let entry = Entry::new(to.clone(), &after).ok_or(LibraryError::NotFound)?;
    Ok((moved, entry))
}

/// An entry under its new name. Dropping it renames the entry back, unless
/// it is `kept`. These are a few system calls, which do not block in
/// practice.
#[derive(Debug)]
struct Moved {
    /// The folder that held the entry.
    from_dir: OwnedFd,
    /// The entry's old path.
    from: UploadsPath,
    /// The folder that holds it now; the same folder for a rename.
    to_dir: OwnedFd,
    /// Its new path.
    to: UploadsPath,
    /// The entry itself, held open (`O_PATH`) since before the rename, by
    /// which the undo knows it again (`super::holds_entry_at`). While it is
    /// open, no other entry of the volume gets its inode number, also after
    /// another request removed the entry.
    held: OwnedFd,
    /// Whether the change stays when this value is dropped.
    kept: bool,
}

impl Moved {
    /// Renames the entry back, unless another request has put something else
    /// in its place or taken its old name by now.
    fn undo(&self) -> Result<(), Errno> {
        if !holds_entry_at(&self.held, &self.to_dir, self.to.name())? {
            return Err(Errno::STALE);
        }
        at::renameat_with(
            &self.to_dir,
            self.to.name(),
            &self.from_dir,
            self.from.name(),
            RenameFlags::NOREPLACE,
        )?;
        at::fsync(&self.from_dir)
    }
}

impl Drop for Moved {
    fn drop(&mut self) {
        if self.kept {
            return;
        }
        if let Err(errno) = self.undo() {
            tracing::error!(
                from = %self.from,
                to = %self.to,
                error = %io::Error::from(errno),
                "a renamed or moved media library entry without an activity entry could not be \
                 renamed back"
            );
        }
    }
}

/// Which table names an entry of the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ReferenceTable {
    /// `posts`.
    Posts,
    /// `pages`.
    Pages,
}

/// A post or a page whose body names an entry of the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    /// The record's table.
    pub table: ReferenceTable,
    /// Its id.
    pub id: i64,
    /// Its title.
    pub title: String,
    /// Whether it is in the trash.
    pub trashed: bool,
}

/// The condition that `column` matches one of `patterns`, `LIKE` patterns
/// whose escape character is `\`.
///
/// - `column`: a body column.
/// - `patterns`: the patterns of `media_references::like_patterns`.
fn names_any<C: ColumnTrait>(column: C, patterns: &[String]) -> Condition {
    patterns
        .iter()
        .fold(Condition::any(), |condition, pattern| {
            condition.add(column.like(LikeExpr::new(pattern.as_str()).escape('\\')))
        })
}

/// The posts and pages, live and in the trash, whose body names the file or
/// folder at `path` (the module documentation says how): the posts first,
/// then the pages, each by id.
///
/// - `db`: the database.
/// - `media`: the media settings; `root` is used.
/// - `path`: the entry, below `uploads/`.
///
/// # Errors
///
/// [`RelocateError::Path`] for `uploads` itself, which the library cannot
/// rename or move, [`RelocateError::Library`] with
/// [`LibraryError::NotFound`] when there is no such entry, or it is reached
/// through a symbolic link, or with [`LibraryError::Storage`] when the volume
/// fails, and [`RelocateError::Query`] when the query fails.
pub async fn references(
    db: &DatabaseConnection,
    media: &MediaSettings,
    path: &UploadsPath,
) -> Result<Vec<Reference>, RelocateError> {
    let root = media.root.clone();
    let entry = path.clone();
    let named = blocking_relocate(move || {
        let volume = Volume { root };
        let dir = volume.open(volume.open_root()?, &parent_of(&entry)?)?;
        let (_, stat) = open_entry(&volume, &dir, &entry)?;
        Ok(match FileType::from_raw_mode(stat.st_mode) {
            FileType::Directory => Named::Folder,
            _ => Named::File,
        })
    })
    .await?;
    let patterns = like_patterns(path, named);
    let found_posts: Vec<(i64, String, bool)> = posts::Entity::find()
        .select_only()
        .column(posts::Column::Id)
        .column(posts::Column::Title)
        .expr(posts::Column::DeletedAt.is_not_null())
        .filter(names_any(posts::Column::Content, &patterns))
        .order_by_asc(posts::Column::Id)
        .into_tuple()
        .all(db)
        .await
        .map_err(|error| RelocateError::Query(error.into()))?;
    let found_pages: Vec<(i64, String, bool)> = pages::Entity::find()
        .select_only()
        .column(pages::Column::Id)
        .column(pages::Column::Title)
        .expr(pages::Column::DeletedAt.is_not_null())
        .filter(names_any(pages::Column::Content, &patterns))
        .order_by_asc(pages::Column::Id)
        .into_tuple()
        .all(db)
        .await
        .map_err(|error| RelocateError::Query(error.into()))?;
    let reference = |table| {
        move |(id, title, trashed)| Reference {
            table,
            id,
            title,
            trashed,
        }
    };
    Ok(found_posts
        .into_iter()
        .map(reference(ReferenceTable::Posts))
        .chain(
            found_pages
                .into_iter()
                .map(reference(ReferenceTable::Pages)),
        )
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rename_across_file_systems_is_reported_never_copied() {
        assert!(relocate_failure(Errno::XDEV).contains("never copies and deletes"));
        assert!(relocate_failure(Errno::XDEV).contains("different file systems"));
        assert!(relocate_failure(Errno::INVAL).contains("RENAME_NOREPLACE"));
        for errno in [Errno::NOTEMPTY, Errno::ISDIR, Errno::NOTDIR] {
            assert!(
                relocate_failure(errno).contains("another kind"),
                "{errno:?}"
            );
        }
        assert_eq!(
            relocate_failure(Errno::IO),
            "cannot rename a media library entry"
        );
    }
}
