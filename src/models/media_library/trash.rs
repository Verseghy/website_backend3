//! The media trash (ADR 0015 §5, "Delete", as ADR 0111 amends it; parity
//! FILE-01, NEW-05): a file or a folder of the media library deleted into
//! `media.trash_dir`, restored to its former path, or deleted for good, each
//! with its `media_delete`, `media_restore` or `media_purge` entry, and the
//! items that wait in the trash, for the media library's „Lomtár” view and
//! the global trash.
//!
//! **The log is the record** (ADR 0011 §8, ADR 0111 §2). An item waits in
//! `media.trash_dir` under its trash id (`crate::domain::media_trash`), and
//! every step writes an entry about it, `("media", <trash id>)`: the
//! `media_delete` entry holds its former path and its size, and is its
//! „Törölve” and „Törölte”; the item is in the trash while that entry is the
//! latest of the three about its id. No table mirrors the trash, as none
//! mirrors the library.
//!
//! **A folder goes whole** (ADR 0111 §1). ADR 0015 §5 lists "Delete" beside
//! "Rename, move", which take folders too: a deleted folder goes to the trash
//! with everything in it as one item, and comes back whole. `uploads` itself
//! and the folders that backend3 names by their path stay, as they do for a
//! rename or a move (`media_paths::trashable_parent`).
//!
//! **Not while a record needs the file** (research: DECISIONS R70 (D332);
//! ADR 0111 §1, §4). An entry that a Diáktoll issue or a partner banner
//! names, or a folder that holds such a file, is not deleted, and an item
//! that holds a file which one of them names is not purged while the library
//! has no file at that path ("As built: only while the record still needs
//! it", research: DECISIONS R81 (D365)); `super::references`, "A permanent
//! delete", says why. The 30-day clean-up keeps such an item by the same rule
//! (D367). A record that only links to it, a post, a page, a menu item, a
//! notice, a partner banner by the link behind it or an event, refuses
//! neither (R70 (D331), R81 (D366)).
//!
//! The records are asked last, once the entry or the item is found and held
//! open, so that one that is gone is answered as gone. A database query then
//! lies between that look and the rename, so the step looks again, right
//! before the rename, whether the name still holds its entry, and answers
//! `NotFound` when it does not.
//!
//! **Every step is one rename, never a copy.** A delete, a restore and the
//! start of a purge each move the item with one `renameat2` with
//! `RENAME_NOREPLACE`, as a rename of the library does (`super::relocate`
//! says why): nothing is overwritten, and of two requests for one item or
//! one name exactly one wins. `media.trash_dir` and `media.root` are on one
//! volume (ADR 0015 §3); when they are not, the kernel answers `EXDEV`, which
//! is reported for the operator, and nothing is copied and deleted in its
//! place. Every folder of the library is opened without following a symbolic
//! link, as everywhere in the library, and so is the trash folder.
//!
//! **No step without its entry.** The rename comes first and the entry
//! commits after it (ADR 0011 §5): the guard [`Renamed`] renames the item back
//! when the entry fails or the request is dropped before the commit, unless
//! another request has put something else in its place by then. The gaps
//! are an upload's (`super::upload`): when the process stops between the
//! rename and the commit, a deleted item waits in the trash without an entry,
//! which no view lists; a restored item is back at its former path while its
//! `media_delete` entry still lists it; and an item whose purge began keeps
//! its purging name while that entry still lists it. A restore or a purge of
//! such a listed item answers that it is not in the trash; [`clean_up`], the
//! 30-day clean-up, settles all three (ADR 0111 §2).
//!
//! **A step's checks know its item by a descriptor that it holds** (ADR
//! 0111 §2; `super`'s documentation, "An undo knows its entry"). A delete,
//! a restore and a purge open the item as a place only (`O_PATH`, without
//! following a link) at their first look, before the rename, and hold it
//! until the step is kept or undone, so that no other entry of the volume
//! gets its inode number meanwhile. Each check by which a step tells
//! whether an entry is its item compares the device and inode number under
//! the name with that descriptor, never the name alone or an inode number
//! read once, which ext4 and xfs give to the next new file at once: the
//! undo of [`Renamed`], a restore that finds its former path taken or its
//! rename refused (is its item still in the trash, or has another request
//! taken it out?), and the removal that ends a purge. The renames
//! themselves name the entry by its name, as a rename or a move of the
//! library does (`super::relocate`). The file that „Csere” replaces is held
//! the same way from before its rename into the trash (`super::upload`).
//! An entry under the item's name that is neither a folder nor a regular
//! file, such as a named pipe, is no item: opening it as a place never
//! waits for a writer, and the step answers that the item is not there.
//!
//! **A restore goes back to the former path only** (ADR 0111 §3). It is
//! refused while another entry has that name, in either Unicode form
//! (`media_paths::same_name`), and while the folder that held the item is
//! gone: the editor restores or creates that folder first, which then has
//! its own entry. A restore creates no folder by itself, but `uploads` on a
//! new volume.
//!
//! **A purge removes the item only** (ADR 0111 §4). It first renames the item
//! to its purging name, out of a restore's reach, then commits its entry and
//! then removes the item, a folder with everything in it, without following
//! a symbolic link: a link inside is removed as a link, and what it points at
//! stays. A removal that fails after the commit leaves the item under its
//! purging name, which no view lists, and is logged for the operator; the
//! entry stands, as the files of an entity's purge stay orphans when their
//! job fails (ADR 0011 §6), and the next run of [`clean_up`] removes the rest.
//!
//! **Work under way in a deleted folder.** An upload or a new folder that
//! holds the folder open lands in it in the trash, as it would land in a
//! moved folder (`super::relocate`, "Work under way in a moved folder"), and
//! comes back with it.

pub mod clean_up;

use std::{
    collections::BTreeSet,
    ffi::{CStr, CString},
    io,
    os::fd::OwnedFd,
    path::{Path, PathBuf},
    str::FromStr as _,
};

use loco_rs::model::{ModelError, ModelResult};
use rustix::{
    fs::{self as at, AtFlags, Dir, FileType, Mode, OFlags, RenameFlags, Stat},
    io::Errno,
};
use sea_orm::{
    ColumnTrait as _, Condition, ConnectionTrait, DatabaseConnection, EntityTrait as _, ExprTrait,
    QueryFilter as _, QueryOrder as _, QuerySelect as _, QueryTrait as _,
    sea_query::{Alias, Expr, Query, SelectStatement},
};
use serde_json::{Map, Value};

use super::{
    Entry, LibraryError, Volume, blocking, commit_entry, holds_entry_at, pin_entry,
    references::{InUse, UseError, check_item_unneeded, check_unused, holders},
    relocate::{check_still_there, has_other_name, open_entry, relocate_failure},
};
use crate::{
    domain::{
        activity::{Action, Actor, media_details},
        history::ShownActor,
        media_paths::{RelocationError, UploadsPath, trashable_parent},
        media_trash::{
            TRASH_ENTITY_TYPE, TRASH_STEPS, TrashedPath, is_trash_id, purging_name, trash_id,
            trash_name, trashed_path,
        },
    },
    models::{
        _entities::activity_log as log,
        activity_log::{self, EntityRef},
        history,
        trash::Deletion,
    },
    settings::MediaSettings,
};

/// The full key of `MediaSettings::trash_dir`, for messages.
pub const TRASH_DIR_KEY: &str = "settings.media.trash_dir";

/// How often a delete draws another trash id when the one it drew is taken.
/// Two draws of 53 bits are equal about never; the bound only ends a loop
/// on a broken random source.
const DRAW_ATTEMPTS: usize = 8;

/// How a folder in the trash is opened: never through a link.
const FOLDER_FLAGS: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

/// Why an item was not deleted, restored or deleted for good.
#[derive(Debug, thiserror::Error)]
pub enum TrashError {
    /// The path alone refuses the delete: `uploads` itself, or a folder that
    /// backend3 names by its path.
    #[error(transparent)]
    Path(#[from] RelocationError),
    /// Another entry has the item's former name in its folder.
    #[error("the former path of the item, {path}, is taken")]
    PathTaken {
        /// The former path.
        path: UploadsPath,
    },
    /// The folder that held the item is gone.
    #[error("the folder that held the item, {folder}, is gone")]
    FolderMissing {
        /// That folder's path.
        folder: UploadsPath,
    },
    /// A Diáktoll issue or a partner banner names the entry to delete, or a
    /// file in it, or the item to purge.
    #[error(transparent)]
    InUse(#[from] InUse),
    /// The library refused or failed: [`LibraryError::NotFound`] for an entry
    /// to delete that is not there, or a trash id that names no item in the
    /// trash; [`LibraryError::Storage`] for a failure on the media root;
    /// [`LibraryError::Entry`] when the entry cannot be written, and the
    /// step was undone.
    #[error(transparent)]
    Library(#[from] LibraryError),
    /// A file-system call on the trash folder failed; the message names the
    /// step, the setting and the path, for the operator.
    #[error("{action} ({TRASH_DIR_KEY}: {}): {source}", .path.display())]
    Storage {
        /// What the model was doing.
        action: &'static str,
        /// The path that failed.
        path: PathBuf,
        /// The operating system's error.
        source: io::Error,
    },
    /// The operating system's random source failed.
    #[error("the random source failed while a trash id was drawn: {0}")]
    Random(String),
    /// A query of the activity log, or of the records that name a file,
    /// failed.
    #[error("the media trash, or what names its files, could not be read: {0}")]
    Query(ModelError),
}

impl From<sea_orm::DbErr> for TrashError {
    fn from(error: sea_orm::DbErr) -> Self {
        Self::Query(error.into())
    }
}

impl From<UseError> for TrashError {
    fn from(error: UseError) -> Self {
        match error {
            UseError::InUse(records) => Self::InUse(records),
            UseError::Query(error) => Self::Query(error),
        }
    }
}

/// An item of the media trash, as the „Lomtár” view lists it.
#[derive(Debug, Clone)]
pub struct TrashedItem {
    /// Its trash id.
    pub id: i64,
    /// Where it was, and its size.
    pub trashed: TrashedPath,
    /// When it was deleted, and by whom: its `media_delete` entry's.
    pub deletion: Deletion,
}

/// Moves the file or folder at `path` to the media trash, records it in the
/// activity log and returns its trash id.
///
/// - `db`: the database, for the activity entry.
/// - `actor`: who deletes it.
/// - `request_id`: the request's id, for the entry.
/// - `media`: the media settings; `root` and `trash_dir` are used, and the
///   trash folder is created when it is missing.
/// - `path`: the entry to delete, below `uploads/`.
///
/// # Errors
///
/// [`TrashError::Path`] for `uploads` itself and a fixed folder,
/// [`LibraryError::NotFound`] for an entry that is not there, or is a
/// symbolic link or another kind of file, [`TrashError::InUse`] while a
/// Diáktoll issue or a partner banner names it or a file in it,
/// [`TrashError::Query`] when that cannot be read, [`TrashError::Storage`] and
/// [`LibraryError::Storage`] when the file system fails, and
/// [`LibraryError::Entry`] when the entry cannot be written; the entry is in
/// its folder again then.
pub async fn delete(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    media: &MediaSettings,
    path: &UploadsPath,
) -> Result<i64, TrashError> {
    let folder = trashable_parent(path)?;
    let root = media.root.clone();
    let trash_dir = media.trash_dir.clone();
    let from = path.clone();
    let (volume, dir, held, size) = blocking_trash({
        let from = from.clone();
        move || {
            let volume = Volume { root };
            let dir = volume.open(volume.open_root()?, &folder)?;
            // Held from this first look until the step is kept or undone, so
            // that the undo knows the entry again (`super::holds_entry_at`).
            let (held, stat) = open_entry(&volume, &dir, &from)?;
            Ok((volume, dir, held, size_of(&stat)))
        }
    })
    .await?;
    check_unused(db, path).await?;
    let (mut moved, id) = blocking_trash(move || {
        // The query took its time: another request may have put another
        // entry in the place of this one, which is not the one to delete.
        check_still_there(&volume, &dir, &from, &held)?;
        let trash = create_trash(&trash_dir)?;
        move_into_trash(&volume, dir, from.name(), held, trash, &trash_dir, &from)
    })
    .await?;
    let entry = activity_log::Entry {
        entity: Some(EntityRef::record(TRASH_ENTITY_TYPE, id)),
        details: Some(media_details(Some(path.as_str()), None, size)),
        request_id,
        ..activity_log::Entry::new(Action::MediaDelete)
    };
    // An error from here on drops the guard, which puts the entry back, and
    // so does a dropped request until the commit.
    commit_entry(db, actor, entry, &mut moved.kept).await?;
    Ok(id)
}

/// Brings the item with the trash id `id` back to its former path, records
/// it in the activity log and returns it as the library lists it.
///
/// - `db`: the database, for the activity entry.
/// - `actor`: who restores it.
/// - `request_id`: the request's id, for the entry.
/// - `media`: the media settings; `root` and `trash_dir` are used.
/// - `id`: the item's trash id, unchecked.
///
/// # Errors
///
/// [`LibraryError::NotFound`] when `id` names no item in the trash, also
/// when another request took it out meanwhile, [`TrashError::PathTaken`]
/// while the folder has another entry of the item's name in either Unicode
/// form, [`TrashError::FolderMissing`] when the folder that
/// held it is gone, and the storage, entry and query errors of [`delete`];
/// the item is in the trash again then.
pub async fn restore(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    media: &MediaSettings,
    id: i64,
) -> Result<Entry, TrashError> {
    let Some(item) = find_trashed_path(db, id).await? else {
        return Err(LibraryError::NotFound.into());
    };
    let root = media.root.clone();
    let trash_dir = media.trash_dir.clone();
    let to = item.path.clone();
    let (mut restored, entry) = blocking_trash(move || {
        let volume = Volume { root };
        let trash = open_trash(&trash_dir)?.ok_or(LibraryError::NotFound)?;
        let name = trash_name(id);
        let (held, stat) = open_item(&trash, &name, &trash_dir)?;
        // Only `uploads` has no folder, and it is never deleted.
        let folder = to.parent().ok_or(RelocationError::TopFolder)?;
        let dir = match volume.open_to_add(&folder) {
            Ok(dir) => dir,
            Err(LibraryError::NotFound) => return Err(TrashError::FolderMissing { folder }),
            Err(error) => return Err(error.into()),
        };
        if has_other_name(&volume, &folder, &dir, None, to.name())? {
            return Err(taken_or_gone(&trash, &name, &held, &trash_dir, to));
        }
        match at::renameat_with(
            &trash,
            name.as_str(),
            &dir,
            to.name(),
            RenameFlags::NOREPLACE,
        ) {
            Ok(()) => {}
            Err(Errno::EXIST) => {
                return Err(taken_or_gone(&trash, &name, &held, &trash_dir, to));
            }
            // The item is gone, restored or purged by another request
            // meanwhile, or the folder was removed after it was opened.
            Err(Errno::NOENT) => {
                return Err(match still_in_trash(&trash, &name, &held, &trash_dir) {
                    Ok(()) => TrashError::FolderMissing { folder },
                    Err(error) => error,
                });
            }
            Err(errno) => {
                return Err(volume
                    .failed(relocate_failure(errno), Some(&to), errno)
                    .into());
            }
        }
        let restored = Renamed {
            from_dir: trash,
            from_name: name,
            to_dir: dir,
            to_name: to.name().to_owned(),
            held,
            kept: false,
        };
        restored.flush().map_err(|errno| {
            volume.failed(
                "an item came back from the media trash, but the folders could not be flushed",
                Some(&to),
                errno,
            )
        })?;
        // Never `None`: `open_item` took only a folder or a regular file.
        let entry = Entry::new(to, &stat).ok_or(LibraryError::NotFound)?;
        Ok((restored, entry))
    })
    .await?;
    let record = activity_log::Entry {
        entity: Some(EntityRef::record(TRASH_ENTITY_TYPE, id)),
        details: Some(media_details(None, Some(entry.path.as_str()), item.size)),
        request_id,
        ..activity_log::Entry::new(Action::MediaRestore)
    };
    commit_entry(db, actor, record, &mut restored.kept).await?;
    Ok(entry)
}

/// Deletes the item with the trash id `id` for good: takes it out of a
/// restore's reach, records it in the activity log and then removes it.
///
/// - `db`: the database, for the activity entry.
/// - `actor`: who deletes it.
/// - `request_id`: the request's id, for the entry.
/// - `media`: the media settings; `trash_dir` is used, and `root` to look
///   for a live file at a path that a record names.
/// - `id`: the item's trash id, unchecked.
///
/// # Errors
///
/// [`LibraryError::NotFound`] when `id` names no item in the trash, or one
/// that is listed but gone from the volume, [`TrashError::InUse`] while a
/// Diáktoll issue or a partner banner names a file that the item holds and
/// the library has no file at that path, and the storage, entry and query
/// errors of [`delete`]; the item is in the trash again then. A removal that
/// fails once the entry has committed is logged, not returned (the module
/// documentation says why).
pub async fn purge(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    media: &MediaSettings,
    id: i64,
) -> Result<(), TrashError> {
    // A removal that fails is logged there, for the operator.
    purge_listed(db, actor, request_id, media, id)
        .await
        .map(drop)
}

/// [`purge`], with what became of the item once its entry had committed,
/// which the 30-day clean-up reports ([`clean_up`]).
///
/// - `db`, `actor`, `request_id`, `media`, `id`: as for [`purge`].
///
/// # Errors
///
/// As for [`purge`].
async fn purge_listed(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    media: &MediaSettings,
    id: i64,
) -> Result<Removal, TrashError> {
    let Some(item) = find_trashed_path(db, id).await? else {
        return Err(LibraryError::NotFound.into());
    };
    let trash_dir = media.trash_dir.clone();
    let held = blocking_trash(move || HeldItem::open(trash_dir, id)).await?;
    let mut purging = take_unneeded(db, media, held, id, Some(&item.path), Undo::Renames).await?;
    let details = media_details(Some(item.path.as_str()), None, item.size);
    let entry = purge_entry(id, details, request_id);
    commit_entry(db, actor, entry, &mut purging.kept).await?;
    Ok(remove_purged(media, purging).await)
}

/// What becomes of an item under its purging name when its purge stops
/// before its entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Undo {
    /// It goes back to its trash name: it is listed there, and can be
    /// restored again.
    Renames,
    /// It stays: no entry lists it, so there is nothing to go back to, and
    /// the clean-up takes the purge up where it stopped ([`clean_up`]).
    Leaves,
}

/// What became of an item whose purge has its entry.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Removal {
    /// It is gone, whole.
    Done,
    /// It could not be removed whole, for this reason; what is left keeps
    /// its purging name.
    Failed(String),
}

/// The first half of every purge, by hand and by the 30-day clean-up: asks
/// the records that may need the item, and takes it out of a restore's reach.
/// Its entry comes next, and then [`remove_purged`].
///
/// - `db`: the database, for the records.
/// - `media`: the media settings; `root` is used, to look for a live file at
///   a path that a record names.
/// - `item`: the item, held open.
/// - `id`: its trash id.
/// - `former`: where the item was; `None` when no entry tells it. A record
///   names a file by its path, so no record can be asked for it then.
/// - `undo`: what becomes of the item when the purge stops before its entry.
///
/// # Errors
///
/// [`LibraryError::NotFound`] when the item has left its name meanwhile,
/// [`TrashError::InUse`] while a record needs a file of it, and the storage
/// and query errors of [`purge`].
async fn take_unneeded(
    db: &DatabaseConnection,
    media: &MediaSettings,
    item: HeldItem,
    id: i64,
    former: Option<&UploadsPath>,
    undo: Undo,
) -> Result<Renamed, TrashError> {
    let named_by = match former {
        Some(path) => holders(db, path).await.map_err(TrashError::Query)?,
        None => Vec::new(),
    };
    let volume = Volume {
        root: media.root.clone(),
    };
    let former = former.cloned();
    blocking_trash(move || {
        // First, so that an item that is gone by now is answered as gone,
        // never with a record that would have to change for it.
        still_in_trash(&item.trash, &item.name, &item.held, &item.trash_dir)?;
        if let Some(former) = &former {
            check_item_unneeded(&volume, &item, former, &named_by)?;
        }
        item.take_out_of_reach(id, undo)
    })
    .await
}

/// The `media_purge` entry of an item.
///
/// - `id`: its trash id.
/// - `details`: its former path and its size (`activity::media_details`).
/// - `request_id`: the request's id, if a request purges it.
fn purge_entry(
    id: i64,
    details: Map<String, Value>,
    request_id: Option<String>,
) -> activity_log::Entry {
    activity_log::Entry {
        entity: Some(EntityRef::record(TRASH_ENTITY_TYPE, id)),
        details: Some(details),
        request_id,
        ..activity_log::Entry::new(Action::MediaPurge)
    }
}

/// The second half of every purge, once the item's `media_purge` entry has
/// committed: removes the item. The entry stands whatever happens here; what
/// is left of the item, should the removal fail, keeps its purging name,
/// which no view lists, and is logged for the operator.
///
/// - `media`: the media settings; `trash_dir` is used, for the log line.
/// - `purging`: the item under its purging name, kept.
async fn remove_purged(media: &MediaSettings, purging: Renamed) -> Removal {
    let path = media.trash_dir.join(&purging.to_name);
    let removed = blocking(move || {
        Ok(remove_held(&purging.held, &purging.to_dir, &purging.to_name).map_err(io::Error::from))
    })
    .await;
    let failure = match removed {
        Ok(Ok(())) => return Removal::Done,
        Ok(Err(error)) => error.to_string(),
        Err(error) => error.to_string(),
    };
    tracing::error!(
        path = %path.display(),
        error = %failure,
        "a purged media trash item could not be removed whole, or its purging name holds \
         another entry, which stays; what is there keeps the purging name ({TRASH_DIR_KEY})"
    );
    Removal::Failed(failure)
}

/// An item of the media trash that a purge holds open, in the open trash
/// folder, while it asks for the records that need the item.
#[derive(Debug)]
pub(super) struct HeldItem {
    /// The open trash folder.
    trash: OwnedFd,
    /// `media.trash_dir`, for messages.
    trash_dir: PathBuf,
    /// The item's trash name, or, for the clean-up, its purging name.
    name: String,
    /// The item itself ([`open_item`]).
    held: OwnedFd,
}

impl HeldItem {
    /// Finds the item with the trash id `id` and holds it open.
    ///
    /// - `trash_dir`: `media.trash_dir`.
    /// - `id`: the item's trash id.
    ///
    /// # Errors
    ///
    /// [`LibraryError::NotFound`] when the trash folder or the item is not
    /// there, and [`TrashError::Storage`] when it cannot be read.
    fn open(trash_dir: PathBuf, id: i64) -> Result<Self, TrashError> {
        let trash = open_trash(&trash_dir)?.ok_or(LibraryError::NotFound)?;
        let name = trash_name(id);
        let (held, _) = open_item(&trash, &name, &trash_dir)?;
        Ok(Self {
            trash,
            trash_dir,
            name,
            held,
        })
    }

    /// Whether the item holds a regular file at `below`: itself for no name,
    /// and for a folder what lies there, reached without following a
    /// symbolic link, as everywhere in the library.
    ///
    /// - `below`: the names on the way from the item to the file, those of a
    ///   checked path (`UploadsPath`), so never `..`.
    ///
    /// # Errors
    ///
    /// [`TrashError::Storage`] when the item cannot be read.
    pub(super) fn holds_file<'a>(
        &self,
        below: impl Iterator<Item = &'a str>,
    ) -> Result<bool, TrashError> {
        let failed = |errno| {
            trash_failed(
                "cannot look for a file in an item of the media trash",
                &self.trash_dir.join(&self.name),
                errno,
            )
        };
        let mut found: Option<(OwnedFd, Stat)> = None;
        for name in below {
            let dir = found.as_ref().map_or(&self.held, |(held, _)| held);
            match pin_entry(dir, name) {
                Ok(next) => found = Some(next),
                // Nothing there, or a file or a link on the way.
                Err(Errno::NOENT | Errno::NOTDIR) => return Ok(false),
                Err(errno) => return Err(failed(errno)),
            }
        }
        let stat = match found {
            Some((_, stat)) => stat,
            None => at::fstat(&self.held).map_err(failed)?,
        };
        Ok(size_of(&stat).is_some())
    }

    /// Renames the item to its purging name, out of a restore's reach, and
    /// flushes the trash folder: the guard that renames it back, unless it is
    /// kept. An item that already has that name, from a purge that stopped,
    /// needs no rename.
    ///
    /// - `id`: the item's trash id.
    /// - `undo`: whether the guard renames it back; under [`Undo::Leaves`] it
    ///   is kept from the start.
    ///
    /// # Errors
    ///
    /// [`LibraryError::NotFound`] when another request took the item out of
    /// the trash meanwhile, and [`TrashError::Storage`] when the file system
    /// fails; the item is in the trash then, under its trash name unless
    /// `undo` leaves it.
    fn take_out_of_reach(self, id: i64, undo: Undo) -> Result<Renamed, TrashError> {
        let Self {
            trash,
            trash_dir,
            name,
            held,
        } = self;
        let purging = purging_name(id);
        let purging_path = trash_dir.join(&purging);
        let failed = |errno| {
            trash_failed(
                "cannot take an item of the media trash out of reach before its purge",
                &purging_path,
                errno,
            )
        };
        if name != purging {
            match at::renameat_with(
                &trash,
                name.as_str(),
                &trash,
                purging.as_str(),
                RenameFlags::NOREPLACE,
            ) {
                Ok(()) => {}
                // Restored or purged by another request meanwhile.
                Err(Errno::NOENT) => return Err(LibraryError::NotFound.into()),
                Err(errno) => return Err(failed(errno)),
            }
        }
        let purging = Renamed {
            from_dir: trash.try_clone().map_err(|source| TrashError::Storage {
                action: "cannot hold the media trash folder open twice",
                path: trash_dir.clone(),
                source,
            })?,
            from_name: name,
            to_dir: trash,
            to_name: purging,
            held,
            kept: undo == Undo::Leaves,
        };
        purging.flush().map_err(failed)?;
        Ok(purging)
    }
}

/// Removes the item that a purge took out of a restore's reach, once its
/// `media_purge` entry has committed: only while its purging name still
/// holds the entry that the caller holds open (`super::holds_entry_at`), so
/// that an entry that something else put under that name meanwhile stays. An
/// item that is gone already is no error: the purge wanted it gone.
///
/// - `held`: the item, held open: by a purge since its first look at it, by
///   the clean-up since it read how old the leftover is.
/// - `trash`: the open trash folder.
/// - `name`: the item's purging name.
///
/// # Errors
///
/// `ESTALE` when the purging name holds another entry, and the operating
/// system's error of a failed removal; what is left keeps the purging name.
fn remove_held(held: &OwnedFd, trash: &OwnedFd, name: &str) -> Result<(), Errno> {
    match holds_entry_at(held, trash, name) {
        Ok(true) => remove_entry(trash, name),
        Ok(false) => Err(Errno::STALE),
        Err(Errno::NOENT) => Ok(()),
        Err(errno) => Err(errno),
    }
}

/// The former path and the size of the item with the trash id `id`, while
/// it is in the trash: while the latest of its entries is its
/// `media_delete`.
///
/// Its name says what it reads and is no method of the standard library
/// (such as `str::find`): the architecture test of the public API knows a
/// model function that takes a connection by its name only, and fails a
/// public module's method call of that name, whatever its receiver
/// (`the_public_api_reads_only_through_live_row_finders`).
///
/// - `db`: the connection or transaction to read with.
/// - `id`: the trash id, unchecked; one that cannot name an item names none.
///
/// # Errors
///
/// [`TrashError::Query`] when the query fails or the entry's action is
/// unknown.
pub async fn find_trashed_path(
    db: &impl ConnectionTrait,
    id: i64,
) -> Result<Option<TrashedPath>, TrashError> {
    if !is_trash_id(id) {
        return Ok(None);
    }
    let latest = log::Entity::find()
        .filter(log::Column::EntityType.eq(TRASH_ENTITY_TYPE))
        .filter(log::Column::EntityId.eq(id))
        .filter(log::Column::Action.is_in(TRASH_STEPS.map(Action::as_str)))
        // The highest id, as for every record's state
        // (`models::history::record_states`).
        .order_by_desc(log::Column::Id)
        .one(db)
        .await?;
    let Some(latest) = latest else {
        return Ok(None);
    };
    let action = Action::from_str(&latest.action)
        .map_err(|error| TrashError::Query(ModelError::wrap(error)))?;
    Ok(trashed_path(action, latest.details.as_ref()))
}

/// The items in the media trash, the latest deletion first, each with when
/// and by whom it was deleted: the media library's „Lomtár” view.
///
/// - `db`: the pool.
///
/// # Errors
///
/// [`ModelError::DbErr`] when a query fails, and those of
/// `history::shown_accounts`.
pub async fn list(db: &DatabaseConnection) -> ModelResult<Vec<TrashedItem>> {
    let entries = log::Entity::find()
        .filter(in_trash())
        .order_by_desc(log::Column::Id)
        .all(db)
        .await?;
    let ids: BTreeSet<i64> = entries.iter().filter_map(|entry| entry.actor_id).collect();
    let accounts = history::shown_accounts(db, &ids).await?;
    let mut items = Vec::with_capacity(entries.len());
    for entry in entries {
        let Some((id, trashed)) = listed_item(&entry) else {
            continue;
        };
        items.push(TrashedItem {
            id,
            trashed,
            deletion: Deletion {
                at: entry.occurred_at,
                by: entry
                    .actor_id
                    .and_then(|actor| accounts.get(&actor).cloned())
                    .unwrap_or(ShownActor::System),
            },
        });
    }
    Ok(items)
}

/// The trash id, the former path and the size that a `media_delete` entry
/// gives its item, or `None`, with a warning in the log, for an entry without
/// a trash id or a former path, which backend3 never writes.
///
/// - `entry`: the entry.
fn listed_item(entry: &log::Model) -> Option<(i64, TrashedPath)> {
    let trashed = Action::from_str(&entry.action)
        .ok()
        .and_then(|action| trashed_path(action, entry.details.as_ref()));
    let item = entry.entity_id.zip(trashed);
    if item.is_none() {
        tracing::warn!(
            entry = entry.id,
            "a media_delete entry without a trash id or a former path is not listed"
        );
    }
    item
}

/// The select of the items in the media trash with the columns that the
/// global trash reads from every type (`models::global_trash::page`):
/// `resource`, the trash id as `id`, the former path as `label`, and the
/// time and the actor of the `media_delete` entry as `deleted_at` and
/// `deleted_by` (ADR 0011 §8).
///
/// - `resource`: the type's ra-core resource name.
#[must_use]
pub fn trashed_rows(resource: &'static str) -> SelectStatement {
    // The casts give `resource` and `label` the SQL type of every other
    // type's (`models::global_trash::trashed_rows`).
    log::Entity::find()
        .select_only()
        .column_as(Expr::val(resource).cast_as("text"), "resource")
        .column_as(log::Column::EntityId, "id")
        .column_as(
            Expr::cust(r#""activity_log"."details" ->> 'old_path'"#).cast_as("text"),
            "label",
        )
        .column_as(log::Column::OccurredAt, "deleted_at")
        .column_as(log::Column::ActorId, "deleted_by")
        .filter(in_trash())
        .into_query()
}

/// The condition that an entry of the activity log is the `media_delete` of
/// an item that is still in the trash: no later step is about its id. The
/// index on `(entity_type, entity_id, occurred_at)` serves both lookups.
fn in_trash() -> Condition {
    let later = Alias::new("later");
    let mut newer = Query::select();
    newer
        .expr(Expr::val(1))
        .from_as(log::Entity, later.clone())
        .and_where(Expr::col((later.clone(), log::Column::EntityType)).eq(TRASH_ENTITY_TYPE))
        .and_where(
            Expr::col((later.clone(), log::Column::EntityId))
                .equals((log::Entity, log::Column::EntityId)),
        )
        .and_where(
            Expr::col((later.clone(), log::Column::Action)).is_in(TRASH_STEPS.map(Action::as_str)),
        )
        .and_where(
            Expr::col((later, log::Column::Id)).gt(Expr::col((log::Entity, log::Column::Id))),
        );
    Condition::all()
        .add(log::Column::EntityType.eq(TRASH_ENTITY_TYPE))
        .add(log::Column::EntityId.is_not_null())
        .add(log::Column::Action.eq(Action::MediaDelete.as_str()))
        .add(Expr::exists(newer).not())
}

/// Moves the entry `name` of the open folder `dir` into the trash under a
/// new trash id, drawing again while the id is taken, and flushes both
/// folders: the delete of [`delete`], and the step of an upload that
/// replaces a file, which moves the file it replaced from the staging
/// folder (ADR 0109 §1). Returns the guard that puts the entry back, unless
/// it is kept, and the id.
///
/// - `volume`: the media root, for the error of a failed rename.
/// - `dir`: the open folder of the entry.
/// - `name`: the entry's name in it.
/// - `held`: the entry, held open since it was first looked at
///   (`super::pin_entry`), by which the guard's undo knows it again.
/// - `trash`: the open trash folder, at `trash_dir`.
/// - `trash_dir`: `media.trash_dir`, for messages.
/// - `path`: the entry's path in the library, for messages.
///
/// # Errors
///
/// [`LibraryError::NotFound`] when the entry is gone, [`TrashError::Random`]
/// and the storage errors; the entry is in its folder then.
pub(super) fn move_into_trash(
    volume: &Volume,
    dir: OwnedFd,
    name: &str,
    held: OwnedFd,
    trash: OwnedFd,
    trash_dir: &Path,
    path: &UploadsPath,
) -> Result<(Renamed, i64), TrashError> {
    for _ in 0..DRAW_ATTEMPTS {
        let mut random = [0; 8];
        getrandom::fill(&mut random).map_err(|error| TrashError::Random(error.to_string()))?;
        let id = trash_id(random);
        // An earlier purge of an item with this id may have left its
        // purging name; an item with the id would never be purged then.
        if at::statat(&trash, purging_name(id).as_str(), AtFlags::SYMLINK_NOFOLLOW).is_ok() {
            continue;
        }
        let to_name = trash_name(id);
        match at::renameat_with(&dir, name, &trash, to_name.as_str(), RenameFlags::NOREPLACE) {
            Ok(()) => {}
            Err(Errno::EXIST) => continue,
            Err(Errno::NOENT) => return Err(LibraryError::NotFound.into()),
            Err(Errno::XDEV) => {
                return Err(trash_failed(
                    "the media trash is on another file system than the media library, so an \
                     entry cannot be moved there atomically; the library never copies and \
                     deletes in its place: put both on the media volume",
                    trash_dir,
                    Errno::XDEV,
                ));
            }
            Err(errno) => {
                return Err(volume
                    .failed(relocate_failure(errno), Some(path), errno)
                    .into());
            }
        }
        let moved = Renamed {
            from_dir: dir,
            from_name: name.to_owned(),
            to_dir: trash,
            to_name,
            held,
            kept: false,
        };
        moved.flush().map_err(|errno| {
            trash_failed(
                "an entry was moved to the media trash, but the folders could not be flushed",
                trash_dir,
                errno,
            )
        })?;
        return Ok((moved, id));
    }
    Err(trash_failed(
        "every trash id that was drawn was taken; the random source may be broken",
        trash_dir,
        Errno::EXIST,
    ))
}

/// Opens the trash folder, never through a symbolic link, for a restore or
/// a purge: `None` when it is missing, since nothing waits there then.
///
/// - `trash_dir`: `media.trash_dir`.
///
/// # Errors
///
/// [`TrashError::Storage`] when it cannot be opened, or is a symbolic link.
fn open_trash(trash_dir: &Path) -> Result<Option<OwnedFd>, TrashError> {
    match at::open(trash_dir, FOLDER_FLAGS, Mode::empty()) {
        Ok(trash) => Ok(Some(trash)),
        Err(Errno::NOENT) => Ok(None),
        Err(errno) => Err(unopened(trash_dir, errno)),
    }
}

/// Opens the trash folder, never through a symbolic link, for a delete: it
/// is created with its parents when it is missing, as the staging folder is
/// on the first upload (`crate::models::media`).
///
/// - `trash_dir`: `media.trash_dir`.
///
/// # Errors
///
/// [`TrashError::Storage`] when it cannot be created or opened, or is a
/// symbolic link.
pub(super) fn create_trash(trash_dir: &Path) -> Result<OwnedFd, TrashError> {
    std::fs::create_dir_all(trash_dir).map_err(|source| TrashError::Storage {
        action: "cannot create the media trash folder",
        path: trash_dir.to_owned(),
        source,
    })?;
    at::open(trash_dir, FOLDER_FLAGS, Mode::empty()).map_err(|errno| unopened(trash_dir, errno))
}

/// The error of a trash folder that could not be opened.
///
/// - `trash_dir`: `media.trash_dir`.
/// - `errno`: the operating system's error.
fn unopened(trash_dir: &Path, errno: Errno) -> TrashError {
    trash_failed(
        "cannot open the media trash folder; it must be a folder, not a symbolic link",
        trash_dir,
        errno,
    )
}

/// The item `name` of the trash, held open (`super::pin_entry`), with its
/// status, when it is a folder or a regular file; anything else, a symbolic
/// link or a named pipe included, is [`LibraryError::NotFound`]. The entry
/// is opened as a place only (`O_PATH`), so a named pipe under the name
/// answers at once and never waits for a writer. A step that renames the
/// item holds it from this first look until the step is kept or undone, and
/// knows it by that descriptor ([`still_in_trash`], [`Renamed::undo`],
/// [`remove_held`]).
///
/// - `trash`: the open trash folder.
/// - `name`: the item's trash name.
/// - `trash_dir`: `media.trash_dir`, for messages.
fn open_item(trash: &OwnedFd, name: &str, trash_dir: &Path) -> Result<(OwnedFd, Stat), TrashError> {
    match pin_entry(trash, name) {
        Ok((held, stat)) if is_item(&stat) => Ok((held, stat)),
        Ok(_) | Err(Errno::NOENT) => Err(LibraryError::NotFound.into()),
        Err(errno) => Err(trash_failed(
            "cannot read an item of the media trash",
            &trash_dir.join(name),
            errno,
        )),
    }
}

/// Whether the item that `held` holds open is still the item `name` of the
/// trash: `Ok` while that name has the held entry, by device and inode
/// number (`super::holds_entry_at`), and [`LibraryError::NotFound`] once the
/// item has left it, also when another entry has the name by now. A name
/// alone, or an inode number read once, would take such an entry for the
/// item (`super`'s documentation, "An undo knows its entry").
///
/// - `trash`: the open trash folder.
/// - `name`: the item's trash name.
/// - `held`: the item, held open by [`open_item`] since the step's first
///   look at it.
/// - `trash_dir`: `media.trash_dir`, for messages.
///
/// # Errors
///
/// [`LibraryError::NotFound`] as above, and [`TrashError::Storage`] when
/// the name cannot be read.
fn still_in_trash(
    trash: &OwnedFd,
    name: &str,
    held: &OwnedFd,
    trash_dir: &Path,
) -> Result<(), TrashError> {
    match holds_entry_at(held, trash, name) {
        Ok(true) => Ok(()),
        Ok(false) | Err(Errno::NOENT) => Err(LibraryError::NotFound.into()),
        Err(errno) => Err(trash_failed(
            "cannot read an item of the media trash",
            &trash_dir.join(name),
            errno,
        )),
    }
}

/// The refusal of a restore that found its former path taken: while the
/// item that it holds is still in the trash, [`TrashError::PathTaken`];
/// once that item has left it, the error of [`still_in_trash`],
/// [`LibraryError::NotFound`]. Two restores of one item can both find it in
/// the trash before either renames it; the later one then finds its path
/// taken by the very item that the first one brought back, which is no
/// other entry, and answers as a restore that comes after the first one
/// does. The rename is atomic, so an item that this still finds under its
/// trash name was not brought back by another request.
///
/// - `trash`: the open trash folder.
/// - `name`: the item's trash name.
/// - `held`: the item, held open since the restore's first look at it.
/// - `trash_dir`: `media.trash_dir`, for messages.
/// - `path`: the item's former path.
fn taken_or_gone(
    trash: &OwnedFd,
    name: &str,
    held: &OwnedFd,
    trash_dir: &Path,
    path: UploadsPath,
) -> TrashError {
    match still_in_trash(trash, name, held, trash_dir) {
        Ok(()) => TrashError::PathTaken { path },
        Err(error) => error,
    }
}

/// The size of a regular file; `None` for anything else.
///
/// - `stat`: a status, read without following a link.
pub(super) fn size_of(stat: &Stat) -> Option<u64> {
    (FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile)
        .then(|| u64::try_from(stat.st_size).unwrap_or(0))
}

/// Whether `stat` is that of an item of the trash: a folder or a regular
/// file.
///
/// - `stat`: a status, read without following a link.
fn is_item(stat: &Stat) -> bool {
    matches!(
        FileType::from_raw_mode(stat.st_mode),
        FileType::Directory | FileType::RegularFile
    )
}

/// The [`TrashError::Storage`] of a failed call.
///
/// - `action`: what failed.
/// - `path`: the path it was about.
/// - `errno`: the operating system's error.
fn trash_failed(action: &'static str, path: &Path, errno: Errno) -> TrashError {
    TrashError::Storage {
        action,
        path: path.to_owned(),
        source: errno.into(),
    }
}

/// [`blocking`] for work that answers a [`TrashError`].
///
/// - `work`: the file-system calls.
async fn blocking_trash<T, F>(work: F) -> Result<T, TrashError>
where
    F: FnOnce() -> Result<T, TrashError> + Send + 'static,
    T: Send + 'static,
{
    blocking(move || Ok(work())).await?
}

/// An entry renamed from one folder to another, or within one, by a step of
/// the trash. Dropping it renames the entry back, unless it is `kept`. These
/// are a few system calls, which do not block in practice, so the drop may
/// run on the async runtime when a request is dropped.
#[derive(Debug)]
pub(super) struct Renamed {
    /// The folder that held the entry.
    from_dir: OwnedFd,
    /// Its name there.
    from_name: String,
    /// The folder that holds it now.
    to_dir: OwnedFd,
    /// Its name there.
    to_name: String,
    /// The entry itself, held open (`O_PATH`) since before the rename, by
    /// which the undo knows it again (`super::holds_entry_at`). While it is
    /// open, no other entry of the volume gets its inode number, also after
    /// another request removed the entry.
    held: OwnedFd,
    /// Whether the rename stays when this value is dropped.
    pub(super) kept: bool,
}

impl Renamed {
    /// Flushes both folders, so that the rename survives a crash.
    fn flush(&self) -> Result<(), Errno> {
        at::fsync(&self.to_dir).and_then(|()| at::fsync(&self.from_dir))
    }

    /// Renames the entry back, unless another request has put something
    /// else in its place or taken its old name by now; the caller logs the
    /// error. The guard keeps the entry where it is after this call.
    pub(super) fn undo(&mut self) -> Result<(), Errno> {
        self.kept = true;
        if !holds_entry_at(&self.held, &self.to_dir, self.to_name.as_str())? {
            return Err(Errno::STALE);
        }
        at::renameat_with(
            &self.to_dir,
            self.to_name.as_str(),
            &self.from_dir,
            self.from_name.as_str(),
            RenameFlags::NOREPLACE,
        )?;
        self.flush()
    }
}

impl Drop for Renamed {
    fn drop(&mut self) {
        if self.kept {
            return;
        }
        if let Err(errno) = self.undo() {
            tracing::error!(
                from = %self.from_name,
                to = %self.to_name,
                error = %io::Error::from(errno),
                "a media trash step without an activity entry could not be undone"
            );
        }
    }
}

/// Removes the entry `name` of the open folder `parent`: a file or a symbolic
/// link with `unlinkat`, which never follows a link, and a folder with
/// everything in it, opened without following a link. An entry that is gone
/// already is no error, nor is one in it that goes meanwhile: two runs of the
/// clean-up may remove one leftover together.
///
/// - `parent`: the open folder.
/// - `name`: the entry's name.
fn remove_entry(parent: &OwnedFd, name: &str) -> Result<(), Errno> {
    remove_named(parent, &CString::new(name).map_err(|_| Errno::INVAL)?)
}

/// [`remove_entry`] for a name of any bytes, as a folder in the trash may
/// hold names that are not UTF-8.
///
/// - `parent`, `name`: as for [`remove_entry`].
fn remove_named(parent: &OwnedFd, name: &CStr) -> Result<(), Errno> {
    match at::unlinkat(parent, name, AtFlags::empty()) {
        Ok(()) | Err(Errno::NOENT) => return Ok(()),
        // A folder: Linux answers `EISDIR` to `unlinkat` without
        // `AT_REMOVEDIR`, POSIX allows `EPERM`.
        Err(Errno::ISDIR | Errno::PERM) => {}
        Err(errno) => return Err(errno),
    }
    let folder = match at::openat(parent, name, FOLDER_FLAGS, Mode::empty()) {
        Ok(folder) => folder,
        Err(Errno::NOENT) => return Ok(()),
        Err(errno) => return Err(errno),
    };
    let mut children = Vec::new();
    for item in Dir::read_from(&folder)? {
        let item = item?;
        let child = item.file_name();
        if child.to_bytes() != b"." && child.to_bytes() != b".." {
            children.push(child.to_owned());
        }
    }
    for child in &children {
        remove_named(&folder, child)?;
    }
    match at::unlinkat(parent, name, AtFlags::REMOVEDIR) {
        Ok(()) | Err(Errno::NOENT) => Ok(()),
        Err(errno) => Err(errno),
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, os::unix::fs::symlink};

    use super::*;

    /// A directory below the git-ignored `target/tmp`, removed on drop.
    struct Tree(PathBuf);

    impl Tree {
        fn new(name: &str) -> Self {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("target/tmp")
                .join(format!("media-trash-{name}-{}", std::process::id()));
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
    fn a_folder_goes_whole_and_a_link_only_as_a_link() {
        let tree = Tree::new("remove");
        let outside = tree.0.join("outside");
        fs::create_dir(&outside).expect("create");
        fs::write(outside.join("kept.pdf"), b"kept").expect("write");
        let item = tree.0.join("trash/7.purge");
        fs::create_dir_all(item.join("a/b")).expect("create");
        fs::write(item.join("a/b/c.pdf"), b"c").expect("write");
        fs::write(item.join("d.pdf"), b"d").expect("write");
        symlink(&outside, item.join("a/to-outside")).expect("link");
        symlink(outside.join("kept.pdf"), item.join("to-file")).expect("link");
        let trash = open_trash(&tree.0.join("trash"))
            .expect("opens")
            .expect("there");
        remove_entry(&trash, "7.purge").expect("removed");
        assert!(!item.exists());
        assert_eq!(fs::read(outside.join("kept.pdf")).expect("read"), b"kept");
        // A file, and a name that is gone already.
        fs::write(tree.0.join("trash/8.purge"), b"e").expect("write");
        remove_entry(&trash, "8.purge").expect("removed");
        remove_entry(&trash, "8.purge").expect("nothing to remove");
        assert_eq!(fs::read_dir(tree.0.join("trash")).expect("read").count(), 0);
    }

    /// The device and inode number of a status: what tells one entry from
    /// another (`super::super::same_entry`).
    fn identity(stat: &Stat) -> (u64, u64) {
        (stat.st_dev, stat.st_ino)
    }

    /// The identity of the entry `name` of `dir`, read without following a
    /// link.
    fn identity_at(dir: &OwnedFd, name: &str) -> (u64, u64) {
        identity(&at::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW).expect("stat"))
    }

    /// Removes the file or the folder at `path`, a folder with what it
    /// holds.
    fn remove(path: &Path) {
        if path.is_dir() {
            fs::remove_dir_all(path).expect("remove the folder");
        } else {
            fs::remove_file(path).expect("remove the file");
        }
    }

    /// A media root with `uploads/a.pdf` ("a") and `uploads/mappa/b.pdf`
    /// ("b"), and its trash folder, beside it as on the volume.
    fn library(tree: &Tree) -> (Volume, PathBuf, PathBuf) {
        let root = tree.0.join("public");
        let uploads = root.join("uploads");
        fs::create_dir_all(uploads.join("mappa")).expect("create");
        fs::write(uploads.join("a.pdf"), "a").expect("write");
        fs::write(uploads.join("mappa/b.pdf"), "b").expect("write");
        (Volume { root }, uploads, tree.0.join("trash"))
    }

    /// Moves `uploads/<name>` into the trash as a delete does, holding it
    /// from before the rename: the guard and the item's trash path.
    fn trashed(volume: &Volume, trash_dir: &Path, name: &str) -> (Renamed, PathBuf) {
        let path = UploadsPath::root().child(name).expect("a path");
        let dir = volume
            .open(volume.open_root().expect("root"), &UploadsPath::root())
            .expect("uploads");
        let (held, _) = open_entry(volume, &dir, &path).expect("held");
        let trash = create_trash(trash_dir).expect("trash");
        let (guard, id) =
            move_into_trash(volume, dir, name, held, trash, trash_dir, &path).expect("moved");
        (guard, trash_dir.join(trash_name(id)))
    }

    /// The guard's undo is the step that ext4 and xfs could fool: another
    /// request removes the item from its trash name and creates its own
    /// entry there, which those file systems may give the freed inode
    /// number. The held item keeps its number, whatever the file system
    /// reuses, so the undo leaves the other entry where it is, by content.
    #[test]
    fn an_undo_renames_back_only_the_item_that_it_holds() {
        let tree = Tree::new("undo");
        let (volume, uploads, trash_dir) = library(&tree);
        for name in ["a.pdf", "mappa"] {
            // Nothing happened meanwhile: the item comes back whole.
            let (mut guard, at_trash) = trashed(&volume, &trash_dir, name);
            assert!(!uploads.join(name).exists(), "{name}");
            guard.undo().expect("renamed back");
            assert!(!at_trash.exists(), "{name}");
            assert!(uploads.join(name).exists(), "{name}");

            let (mut guard, at_trash) = trashed(&volume, &trash_dir, name);
            let held = identity(&at::fstat(&guard.held).expect("fstat"));
            assert_eq!(identity(&at::stat(&at_trash).expect("stat")), held);
            remove(&at_trash);
            let trash_name = at_trash
                .file_name()
                .and_then(|n| n.to_str())
                .expect("a name");
            for round in 0..32 {
                fs::write(&at_trash, format!("{round}")).expect("write");
                assert_ne!(
                    identity_at(&guard.to_dir, trash_name),
                    held,
                    "{name}, round {round}"
                );
                fs::remove_file(&at_trash).expect("remove");
            }
            fs::write(&at_trash, "más").expect("write another");
            assert_eq!(guard.undo(), Err(Errno::STALE), "{name}");
            assert_eq!(
                fs::read_to_string(&at_trash).expect("read"),
                "más",
                "{name}"
            );
            assert!(!uploads.join(name).exists(), "{name}");
            // The guard has given up: a second call or its drop does nothing.
            assert!(guard.kept);
            fs::remove_file(&at_trash).expect("remove");
            fs::write(uploads.join("a.pdf"), "a").expect("write it again");
            fs::create_dir_all(uploads.join("mappa")).expect("create it again");
        }
    }

    /// A restore that finds its former path taken, or its rename refused,
    /// asks whether its item is still in the trash: only the entry that it
    /// holds counts, not another one under the same trash name.
    #[test]
    fn a_restore_knows_its_item_by_the_descriptor_that_it_holds() {
        let tree = Tree::new("restore");
        let trash_dir = tree.0.join("trash");
        let trash = create_trash(&trash_dir).expect("trash");
        let former = UploadsPath::parse("uploads/a.pdf").expect("a path");
        let gone = |result: Result<(), TrashError>| {
            matches!(result, Err(TrashError::Library(LibraryError::NotFound)))
        };
        for kind in ["file", "folder"] {
            let item = trash_dir.join("7");
            if kind == "file" {
                fs::write(&item, "a").expect("write");
            } else {
                fs::create_dir(&item).expect("create");
                fs::write(item.join("b.pdf"), "b").expect("write");
            }
            let (held, _) = open_item(&trash, "7", &trash_dir).expect("held");
            assert!(
                still_in_trash(&trash, "7", &held, &trash_dir).is_ok(),
                "{kind}"
            );
            assert!(
                matches!(
                    taken_or_gone(&trash, "7", &held, &trash_dir, former.clone()),
                    TrashError::PathTaken { .. }
                ),
                "{kind}"
            );
            // Another entry under the trash name is not the item.
            let before = identity_at(&trash, "7");
            remove(&item);
            fs::write(&item, "más").expect("write another");
            assert_ne!(identity_at(&trash, "7"), before, "{kind}");
            assert!(
                gone(still_in_trash(&trash, "7", &held, &trash_dir)),
                "{kind}"
            );
            assert!(
                matches!(
                    taken_or_gone(&trash, "7", &held, &trash_dir, former.clone()),
                    TrashError::Library(LibraryError::NotFound)
                ),
                "{kind}"
            );
            assert_eq!(fs::read_to_string(&item).expect("read"), "más", "{kind}");
            // And no entry at all is no item either.
            fs::remove_file(&item).expect("remove");
            assert!(
                gone(still_in_trash(&trash, "7", &held, &trash_dir)),
                "{kind}"
            );
        }
    }

    /// After its entry has committed, a purge removes its purging name only
    /// while that name holds the item that the purge took out of reach.
    #[test]
    fn a_purge_removes_only_the_item_that_it_holds() {
        let tree = Tree::new("purge");
        let trash_dir = tree.0.join("trash");
        let trash = create_trash(&trash_dir).expect("trash");
        let purging = |meanwhile: &str| {
            let item = trash_dir.join("8");
            fs::create_dir(&item).expect("create");
            fs::write(item.join("b.pdf"), "b").expect("write");
            let (held, _) = open_item(&trash, "8", &trash_dir).expect("held");
            at::renameat_with(&trash, "8", &trash, "8.purge", RenameFlags::NOREPLACE)
                .expect("out of reach");
            let at_purging = trash_dir.join("8.purge");
            match meanwhile {
                "replaced" => {
                    let before = identity_at(&trash, "8.purge");
                    remove(&at_purging);
                    fs::write(&at_purging, "más").expect("write another");
                    assert_ne!(identity_at(&trash, "8.purge"), before);
                }
                "gone" => remove(&at_purging),
                _ => {}
            }
            Renamed {
                from_dir: trash.try_clone().expect("clone"),
                from_name: "8".to_owned(),
                to_dir: trash.try_clone().expect("clone"),
                to_name: "8.purge".to_owned(),
                held,
                // Its entry has committed.
                kept: true,
            }
        };
        let removed =
            |purging: &Renamed| remove_held(&purging.held, &purging.to_dir, &purging.to_name);
        assert_eq!(removed(&purging("nothing")), Ok(()));
        assert_eq!(fs::read_dir(&trash_dir).expect("read").count(), 0);
        assert_eq!(removed(&purging("gone")), Ok(()));
        assert_eq!(fs::read_dir(&trash_dir).expect("read").count(), 0);
        assert_eq!(removed(&purging("replaced")), Err(Errno::STALE));
        assert_eq!(
            fs::read_to_string(trash_dir.join("8.purge")).expect("read"),
            "más"
        );
    }

    /// Opened to be read, a named pipe would wait for a writer that never
    /// comes; held as a place, it is answered at once as no item.
    #[test]
    fn a_named_pipe_in_the_trash_is_no_item_and_holds_nothing_up() {
        let tree = Tree::new("pipe");
        let trash_dir = tree.0.join("trash");
        let trash = create_trash(&trash_dir).expect("trash");
        at::mknodat(&trash, "9", FileType::Fifo, Mode::from_raw_mode(0o644), 0).expect("mkfifo");
        let refused = open_item(&trash, "9", &trash_dir);
        assert!(
            matches!(refused, Err(TrashError::Library(LibraryError::NotFound))),
            "{refused:?}"
        );
        let kind = fs::symlink_metadata(trash_dir.join("9"))
            .expect("stat")
            .file_type();
        assert!(std::os::unix::fs::FileTypeExt::is_fifo(&kind), "{kind:?}");
    }

    #[test]
    fn a_missing_trash_is_created_only_for_a_delete() {
        let tree = Tree::new("open");
        let trash_dir = tree.0.join("deep/trash");
        assert!(matches!(open_trash(&trash_dir), Ok(None)));
        assert!(!trash_dir.exists());
        assert!(create_trash(&trash_dir).is_ok());
        assert!(trash_dir.is_dir());
        assert!(matches!(open_trash(&trash_dir), Ok(Some(_))));
        // A second delete finds it there.
        assert!(create_trash(&trash_dir).is_ok());
        let link = tree.0.join("link");
        symlink(&trash_dir, &link).expect("link");
        let refused = open_trash(&link);
        assert!(
            matches!(&refused, Err(TrashError::Storage { .. })),
            "{refused:?}"
        );
        let refused = create_trash(&link);
        assert!(
            matches!(&refused, Err(TrashError::Storage { .. })),
            "{refused:?}"
        );
    }
}
