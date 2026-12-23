//! A file uploaded into the media library (ADR 0015 §5 and §6; parity
//! FILE-01): received, checked, put into a folder of `uploads/` under its
//! human name, and recorded in the activity log.
//!
//! An upload takes two calls, as an entity image does (`crate::models::media`):
//!
//! 1. [`receive_file`] streams the body into the staging directory. An image
//!    passes the checks of every image upload. A document is refused from its
//!    first bytes when they are not its type's, and an Office document from
//!    what its container holds once it has arrived
//!    (`crate::domain::library_types`).
//! 2. [`store_file`] optimises an image (ADR 0015 §7; a document is stored as
//!    it came), renames the file into its folder and writes the
//!    `media_upload` entry.
//!
//! An image that the editor uploads into the body of a post or a page
//! (editor.md §10.1) is stored by the same second step: the endpoint receives
//! it as any other image (`crate::models::media::receive_image`), and only
//! its [`Target`] differs, whose folder is the record's own and is created
//! with its first image ([`MissingFolder::Create`]).
//!
//! **Nothing is overwritten silently.** What happens to a name that the
//! folder already has is the editor's choice, [`OnConflict`]. Two names that
//! differ only in their Unicode form are one name (`media_paths::same_name`),
//! so „Csere” on a file whose name came from a Mac replaces that file and
//! keeps its URL. Only a regular file is ever replaced. The final rename
//! decides, not a check before it: a new name uses `RENAME_NOREPLACE`, and a
//! replacement swaps the two files with `RENAME_EXCHANGE`, so a reader of the
//! URL gets the old file or the new one, whole.
//!
//! **No file without its entry.** The entry needs the final name, so the file
//! comes first and the entry commits after it (ADR 0011 §5). Until then the
//! replaced file waits in the media trash, and [`Placement`] puts everything
//! back when the entry fails or the request is dropped, but only while the
//! uploaded file is still under its name: it holds the file open from before
//! the rename and knows it again by that descriptor, never by an inode
//! number alone, which ext4 and xfs give to the next new file at once
//! (`super`'s documentation, "An undo knows its entry"). Once the commit is
//! on its way, only its error does: PostgreSQL carries it out whether or not
//! the request is still there. The staging name's guard, which removes the
//! upload once an undo has swapped it back there, knows it by the same
//! descriptor: a replaced file that an undo could not swap back to its path
//! is never removed, keeps the staging name and is logged for the operator.
//! Two gaps remain. The file is without an entry when the process stops
//! between the rename and the commit, or when a commit fails whose request
//! was dropped. And when the connection to the database is lost during the
//! commit, there can be an entry whose upload was undone.
//!
//! **A replaced file goes to the media trash** (ADR 0109 §1; research:
//! DECISIONS R42 (D191)). Once the swap has given it the staging name, it is
//! renamed into `media.trash_dir` under a trash id of its own, as a deleted
//! file is (`super::trash`), and the upload commits two entries on one
//! transaction: the replaced file's `media_delete`, which lists it in both
//! trash views, and the upload's own `media_upload`. It can be restored from
//! there once its former path is free again, and it waits there until the
//! media trash's purge, as a deleted file does.

use std::{
    collections::HashSet,
    io::{self, Read as _, Seek as _, SeekFrom},
    os::fd::{AsFd as _, OwnedFd},
    path::Path,
    time::Duration,
};

use futures_util::Stream;
use rustix::{
    fs::{self as at, AtFlags, Dir, FileType, Mode, RenameFlags},
    io::Errno,
};
use sea_orm::DatabaseConnection;
use unicode_normalization::UnicodeNormalization as _;

use super::{
    Entry, LibraryError, Volume, commit_entries, holds_entry_at, pin_entry,
    trash::{Renamed, TrashError, create_trash, move_into_trash, size_of},
};
use crate::{
    domain::{
        activity::{Action, Actor, media_details},
        image_optimise::{ImageHeader, Treatment},
        library_types::{
            Container, DOCUMENT_SIGNATURE_BYTES, DocumentExtension, LibraryExtension,
            LibraryTypeError, Office, ZIP_TAIL_BYTES, holds_ole_stream, office_of_zip,
            zip_directory,
        },
        media_paths::{FileName, OnConflict, UploadsPath, same_name},
        media_rules::MediaRuleError,
        media_trash::TRASH_ENTITY_TYPE,
    },
    models::{
        activity_log::{self, EntityRef},
        media::{
            BodyError, Received, ReceivedImage, STORED_FILE_MODE, Staged, TMP_DIR_KEY, UploadError,
            UploadGate, UploadRefusal, blocking, hex, optimise_staged, random_name_bytes, receive,
            receive_image, rename_failure,
        },
    },
    settings::{ImageOptimisationSettings, MediaSettings},
};

/// How much of a ZIP file's directory is read: 1 MiB, the names of more than
/// ten thousand parts. A file with a larger one is refused.
const MAX_ZIP_DIRECTORY: u64 = 1024 * 1024;

/// How much of an OLE2 file is looked at in one piece.
const OLE_BLOCK: usize = 64 * 1024;

/// How often a placement starts again because another request changed the
/// folder between its look and its rename.
const PLACE_ATTEMPTS: usize = 20;

/// What an upload does when its folder does not exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissingFolder {
    /// It is refused with [`LibraryError::NotFound`]: an editor chose the
    /// folder in the media library, and somebody has moved or deleted it
    /// since. Only `uploads/` itself is created.
    Refuse,
    /// The folder and those on the way to it are created, with no activity
    /// entry of their own: backend3 named the folder, after the record that
    /// the image is for ([`UploadsPath::of_body`]).
    Create,
}

/// Where an upload goes.
#[derive(Debug, Clone)]
pub struct Target {
    /// The folder.
    pub folder: UploadsPath,
    /// What to do when the folder does not exist.
    pub missing_folder: MissingFolder,
    /// The file's name.
    pub name: FileName,
    /// What to do when the folder already has the name.
    pub on_conflict: OnConflict,
}

/// Who uploads, for the activity entry.
#[derive(Debug, Clone)]
pub struct Uploader {
    /// The account.
    pub actor: Actor,
    /// The request's id.
    pub request_id: Option<String>,
}

/// An upload that has arrived and whose type was accepted. Dropping it
/// removes its staging file.
#[derive(Debug)]
pub struct ReceivedFile(Content);

/// What arrived.
#[derive(Debug)]
enum Content {
    /// An image, still to be optimised.
    Image(ReceivedImage),
    /// A document.
    Document(Received),
}

impl From<ReceivedImage> for ReceivedFile {
    /// An image that arrived through an endpoint which takes images only, by
    /// the rules and with the refusals of `media::receive_image`.
    fn from(image: ReceivedImage) -> Self {
        Self(Content::Image(image))
    }
}

/// A stored upload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredFile {
    /// The file in its folder.
    pub entry: Entry,
    /// Whether it replaced a file.
    pub replaced: bool,
    /// The trash id of the file it replaced, which went to the media trash
    /// (ADR 0109 §1); `None` when it replaced none.
    pub trashed: Option<i64>,
    /// How many bytes were uploaded.
    pub received_bytes: u64,
    /// How many bytes were stored.
    pub stored_bytes: u64,
    /// For an image: what the optimiser found and did.
    pub image: Option<StoredImageFacts>,
}

/// What the optimiser found and did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoredImageFacts {
    /// The format, and the width and height, which optimising never changes.
    pub header: ImageHeader,
    /// What was done.
    pub treatment: Treatment,
    /// How long it took, for the upload metrics.
    pub optimise_time: Duration,
}

/// Why a received upload was not stored. Nothing has changed on the volume
/// then.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// The folder already has a file of this name, and the upload asked to
    /// be refused then ([`OnConflict::Refuse`]). Holds the file's name.
    #[error("the folder already has the file {0}")]
    FileExists(String),
    /// The folder is missing, its entry of this name is no file, the file
    /// system failed, or the activity entry could not be written.
    #[error(transparent)]
    Library(#[from] LibraryError),
    /// The image was refused, the volume is nearly full, or a staging step
    /// failed.
    #[error(transparent)]
    Upload(#[from] UploadError),
    /// The file that the upload replaces could not be moved to the media
    /// trash; the upload was undone.
    #[error(transparent)]
    Trash(TrashError),
}

impl From<TrashError> for StoreError {
    /// The library's own errors keep their variant, so that a caller answers
    /// them as it answers any other.
    fn from(error: TrashError) -> Self {
        match error {
            TrashError::Library(error) => Self::Library(error),
            error => Self::Trash(error),
        }
    }
}

/// Streams one uploaded file into the staging directory and checks its type
/// (step 1 of the module documentation).
///
/// - `media`, `images`: the settings, as `media::receive_image` takes them.
/// - `name`: the file's checked name, whose extension the content must match.
/// - `body`: the file's bytes, chunk by chunk.
///
/// # Errors
///
/// [`UploadError::Refused`] when the content is not what the extension says
/// or is an image that the image rules refuse, and the storage, space and
/// body errors of `media::receive_image`. The staging file is gone then.
pub async fn receive_file<S, B>(
    media: &MediaSettings,
    images: &ImageOptimisationSettings,
    name: &FileName,
    body: S,
) -> Result<ReceivedFile, UploadError>
where
    S: Stream<Item = Result<B, BodyError>>,
    B: AsRef<[u8]>,
{
    let extension = name.extension();
    let document = match extension {
        LibraryExtension::Image(_) => {
            return match receive_image(media, images, Some(name.as_str()), body).await {
                Ok(image) => Ok(ReceivedFile(Content::Image(image))),
                // No image at all. The image rules would say that only
                // images are accepted, which is not so here.
                Err(UploadError::Refused(UploadRefusal::Rule(
                    MediaRuleError::UnrecognisedContent,
                ))) => Err(mismatch(extension)),
                Err(error) => Err(error),
            };
        }
        LibraryExtension::Document(document) => document,
    };
    let received = receive(media, body, |head, ended| {
        if !ended && head.len() < DOCUMENT_SIGNATURE_BYTES {
            Ok(false)
        } else if document.starts(head) {
            Ok(true)
        } else {
            Err(mismatch(extension))
        }
    })
    .await?;
    blocking(move || {
        let mut received = received;
        let matches =
            holds_document(&mut received, document).map_err(|source| UploadError::Storage {
                action: "cannot read the staged upload back",
                key: TMP_DIR_KEY,
                path: received.staged.path.clone(),
                source,
            })?;
        if matches {
            Ok(ReceivedFile(Content::Document(received)))
        } else {
            Err(mismatch(extension))
        }
    })
    .await
}

/// The refusal of a file whose content is not what its extension says.
///
/// - `extension`: the file name's extension.
fn mismatch(extension: LibraryExtension) -> UploadError {
    UploadError::Refused(UploadRefusal::Type(LibraryTypeError::ContentMismatch(
        extension,
    )))
}

/// Whether the container of a received document holds what its extension
/// says. At most a block of the file is in memory at a time.
///
/// - `received`: the document, whose first bytes have passed.
/// - `document`: its extension.
///
/// # Errors
///
/// The operating system's error when the staging file cannot be read.
fn holds_document(received: &mut Received, document: DocumentExtension) -> io::Result<bool> {
    match document.container() {
        Container::Pdf => Ok(true),
        Container::Zip(office) => Ok(zip_office(received)? == Some(office)),
        Container::Ole2(office) => {
            received.file.seek(SeekFrom::Start(0))?;
            let mut block = Vec::with_capacity(OLE_BLOCK);
            loop {
                block.clear();
                // Whole blocks but for the last, so that each starts where a
                // directory entry can.
                let limit = u64::try_from(OLE_BLOCK).unwrap_or(u64::MAX);
                if (&received.file).take(limit).read_to_end(&mut block)? == 0 {
                    return Ok(false);
                }
                if holds_ole_stream(office, &block) {
                    return Ok(true);
                }
            }
        }
    }
}

/// The application whose document a received ZIP file is, if any.
///
/// - `received`: the ZIP file.
fn zip_office(received: &mut Received) -> io::Result<Option<Office>> {
    let mut read = |start: u64, len: u64| -> io::Result<Vec<u8>> {
        let mut part = Vec::new();
        received.file.seek(SeekFrom::Start(start))?;
        (&received.file).take(len).read_to_end(&mut part)?;
        Ok(part)
    };
    let tail_len = received
        .bytes
        .min(u64::try_from(ZIP_TAIL_BYTES).unwrap_or(u64::MAX));
    let tail = read(received.bytes - tail_len, tail_len)?;
    match zip_directory(&tail, received.bytes) {
        Some(range) if range.end - range.start <= MAX_ZIP_DIRECTORY => {
            Ok(office_of_zip(&read(range.start, range.end - range.start)?))
        }
        _ => Ok(None),
    }
}

/// Stores a received upload in its folder and records it (step 2 of the
/// module documentation).
///
/// - `db`: the database, for the activity entry.
/// - `uploader`: who uploads.
/// - `received`: the upload from [`receive_file`], or an image from
///   `media::receive_image`, received under the same name as `target`'s.
/// - `target`: where it goes. A folder that is created for it stays when the
///   upload fails after that: it is empty, and the next upload to the record
///   uses it.
/// - `media`, `images`, `gate`: as `media::store_entity_image` takes them.
///
/// # Errors
///
/// [`StoreError`]; nothing has changed on the volume then.
pub async fn store_file(
    db: &DatabaseConnection,
    uploader: Uploader,
    received: ReceivedFile,
    target: Target,
    media: &MediaSettings,
    images: &ImageOptimisationSettings,
    gate: &UploadGate,
) -> Result<StoredFile, StoreError> {
    // Looked up before the optimiser runs, so that a conflict costs no
    // optimisation; `place` looks again.
    let volume = Volume {
        root: media.root.clone(),
    };
    let dir = blocking_store({
        let target = target.clone();
        move || match target.missing_folder {
            MissingFolder::Refuse => {
                let dir = volume.open_to_add(&target.folder)?;
                volume.slot(&dir, &target)?;
                Ok(Some(dir))
            }
            // Only whether something is in the way. The folder is created
            // once the image has passed the optimiser, so that a refused one
            // leaves no empty folder behind.
            MissingFolder::Create => {
                volume.open_own(&target.folder, false)?;
                Ok(None)
            }
        }
    })
    .await?;

    let volume = Volume {
        root: media.root.clone(),
    };
    let trash_dir = media.trash_dir.clone();
    let (mut placement, received_bytes, stored_bytes, image) = match received.0 {
        Content::Image(upload) => {
            let staging_name = format!("library-{}", hex(random_name_bytes()?));
            let permit = gate.acquire().await?;
            let media = media.clone();
            let images = *images;
            blocking_store(move || {
                // Held to the end of the optimisation, also when the request
                // is dropped meanwhile.
                let permit = permit;
                let received_bytes = upload.received_bytes();
                let optimised = optimise_staged(upload, staging_name, &media, &images)?;
                drop(permit);
                let facts = StoredImageFacts {
                    header: optimised.header,
                    treatment: optimised.treatment,
                    optimise_time: optimised.time,
                };
                let dir = volume.folder_of(dir, &target)?;
                let placement = volume.place(dir, optimised.staged, &target, &trash_dir)?;
                Ok((placement, received_bytes, optimised.bytes, Some(facts)))
            })
            .await?
        }
        Content::Document(upload) => {
            blocking_store(move || {
                // The staging file was private while it arrived.
                at::fchmod(&upload.file, Mode::from_raw_mode(STORED_FILE_MODE))
                    .and_then(|()| at::fsync(&upload.file))
                    .map_err(|errno| UploadError::Storage {
                        action: "cannot set the mode of a staged upload",
                        key: TMP_DIR_KEY,
                        path: upload.staged.path.clone(),
                        source: errno.into(),
                    })?;
                let dir = volume.folder_of(dir, &target)?;
                let placement = volume.place(dir, upload.staged, &target, &trash_dir)?;
                Ok((placement, upload.bytes, upload.bytes, None))
            })
            .await?
        }
    };

    let path = placement.entry.path.as_str();
    let old_path = placement.replaced.then_some(path);
    let mut entries = Vec::with_capacity(2);
    // The replaced file's delete first, as it happened first.
    let trashed = placement.trashed.as_ref().map(|replaced| {
        entries.push(activity_log::Entry {
            entity: Some(EntityRef::record(TRASH_ENTITY_TYPE, replaced.id)),
            details: Some(media_details(Some(path), None, Some(replaced.size))),
            request_id: uploader.request_id.clone(),
            ..activity_log::Entry::new(Action::MediaDelete)
        });
        replaced.id
    });
    entries.push(activity_log::Entry {
        details: Some(media_details(old_path, Some(path), Some(stored_bytes))),
        request_id: uploader.request_id,
        ..activity_log::Entry::new(Action::MediaUpload)
    });
    // An error from here on drops the placement, which undoes it, and so
    // does a dropped request until the commit.
    commit_entries(db, uploader.actor, entries, &mut placement.kept).await?;

    Ok(StoredFile {
        replaced: placement.replaced,
        trashed,
        entry: placement.entry.clone(),
        received_bytes,
        stored_bytes,
        image,
    })
}

/// Runs `work` on a blocking thread, as `media::blocking` does.
///
/// - `work`: the file-system calls.
async fn blocking_store<T, F>(work: F) -> Result<T, StoreError>
where
    F: FnOnce() -> Result<T, StoreError> + Send + 'static,
    T: Send + 'static,
{
    blocking(move || Ok(work())).await?
}

/// The name that an upload takes in its folder.
#[derive(Debug, PartialEq, Eq)]
enum Slot {
    /// A name that the folder does not have.
    Free(String),
    /// The name of a regular file, which the upload replaces.
    Taken(String),
}

impl Volume {
    /// The open folder that a staged file goes into: the one that was opened
    /// before the optimiser ran, or the record's own, created when it is
    /// missing ([`MissingFolder::Create`]).
    ///
    /// - `opened`: the folder, if it is open already.
    /// - `target`: the upload's target.
    ///
    /// # Errors
    ///
    /// Those of [`Volume::open_own`].
    fn folder_of(&self, opened: Option<OwnedFd>, target: &Target) -> Result<OwnedFd, LibraryError> {
        match opened {
            Some(dir) => Ok(dir),
            // Always a folder: with `create`, no missing one is reported.
            None => self
                .open_own(&target.folder, true)?
                .ok_or(LibraryError::NotFound),
        }
    }

    /// The name that `target` asks for, by what the folder holds now.
    ///
    /// - `dir`: the open folder.
    /// - `target`: the upload's target.
    ///
    /// # Errors
    ///
    /// [`StoreError::FileExists`] and [`LibraryError::NameTaken`], as
    /// `target.on_conflict` asks, and [`LibraryError::Storage`].
    fn slot(&self, dir: &OwnedFd, target: &Target) -> Result<Slot, StoreError> {
        let unreadable = |errno| {
            self.failed(
                "cannot read a media library folder",
                Some(&target.folder),
                errno,
            )
        };
        let mut names = Vec::new();
        for item in Dir::read_from(dir.as_fd()).map_err(unreadable)? {
            // A name that is not UTF-8 is never an upload's.
            if let Ok(name) = item.map_err(unreadable)?.file_name().to_str() {
                names.push(name.to_owned());
            }
        }
        let wanted = target.name.as_str();
        // The very name first, should the folder have both Unicode forms.
        let existing = names
            .iter()
            .find(|name| *name == wanted)
            .or_else(|| names.iter().find(|name| same_name(name, wanted)));
        let Some(existing) = existing else {
            return Ok(Slot::Free(wanted.to_owned()));
        };
        if target.on_conflict == OnConflict::KeepBoth {
            let taken: HashSet<String> = names.iter().map(|name| name.nfc().collect()).collect();
            // One more number than there are names, so one is free.
            let free = (1..=u32::MAX)
                .map(|number| target.name.numbered(number))
                .find(|name| !taken.contains(name.as_str()));
            return match free {
                Some(name) => Ok(Slot::Free(name.to_string())),
                None => Err(LibraryError::NameTaken.into()),
            };
        }
        match at::statat(dir, existing.as_str(), AtFlags::SYMLINK_NOFOLLOW) {
            Ok(stat) if !is_file(&stat) => Err(LibraryError::NameTaken.into()),
            // Its NFC form keeps the path rules, and the name itself does not.
            // The library cannot list such a file, so nobody can mean it.
            Ok(_) if target.folder.child(existing).is_err() => Err(LibraryError::NameTaken.into()),
            Ok(_) if target.on_conflict == OnConflict::Replace => Ok(Slot::Taken(existing.clone())),
            Ok(_) => Err(StoreError::FileExists(existing.clone())),
            // Removed since the folder was read.
            Err(Errno::NOENT) => Ok(Slot::Free(wanted.to_owned())),
            Err(errno) => Err(unreadable(errno).into()),
        }
    }

    /// Renames a staged file into its folder, and the file that it replaces,
    /// if any, into the media trash.
    ///
    /// - `dir`: the open folder.
    /// - `staged`: the file, flushed and with its final mode.
    /// - `target`: the upload's target.
    /// - `trash_dir`: `media.trash_dir`, created when it is missing.
    ///
    /// # Errors
    ///
    /// Those of [`Volume::slot`], [`LibraryError::Storage`] when a rename
    /// fails, and [`StoreError::Trash`] when the replaced file cannot be
    /// moved to the trash. The folder is as it was then.
    fn place(
        &self,
        dir: OwnedFd,
        mut staged: Staged,
        target: &Target,
        trash_dir: &Path,
    ) -> Result<Placement, StoreError> {
        // Held from before the rename until the upload is kept or undone, by
        // which the undo knows the file again (`super::holds_entry_at`).
        let (held, new_file) =
            pin_entry(&staged.dir, staged.name.as_str()).map_err(|errno| UploadError::Storage {
                action: "cannot read a staged upload",
                key: TMP_DIR_KEY,
                path: staged.path.clone(),
                source: errno.into(),
            })?;
        for _ in 0..PLACE_ATTEMPTS {
            let (name, replaced) = match self.slot(&dir, target)? {
                Slot::Free(name) => (name, false),
                Slot::Taken(name) => (name, true),
            };
            // Before the rename, because nothing may fail between it and the
            // placement that undoes it. There always is an entry: `slot`
            // returns only names that keep the path rules.
            let path = target.folder.child(&name).ok();
            let entry = path
                .and_then(|path| Entry::new(path, &new_file))
                .ok_or(LibraryError::NameTaken)?;
            let renamed = if replaced {
                self.replace(&dir, &staged, &name, &target.folder)?
            } else {
                self.add(&dir, &mut staged, &name, &target.folder)?
            };
            if !renamed {
                continue;
            }
            let mut placement = Placement {
                dir,
                name,
                entry,
                replaced,
                held,
                staged,
                trashed: None,
                kept: false,
            };
            at::fsync(&placement.dir).map_err(|errno| {
                self.failed(
                    "an upload is in place, but its folder could not be flushed",
                    Some(&target.folder),
                    errno,
                )
            })?;
            if replaced {
                placement.trash_replaced(self, trash_dir)?;
            }
            return Ok(placement);
        }
        Err(self
            .failed(
                "the folder kept changing while an upload was put into it",
                Some(&target.folder),
                Errno::AGAIN,
            )
            .into())
    }

    /// Renames a staged file to a name that the folder does not have, and
    /// disarms its guard. Returns `false` when another request took the name.
    ///
    /// - `dir`: the open folder, whose path is `folder`.
    /// - `staged`: the file.
    /// - `name`: the new name.
    ///
    /// # Errors
    ///
    /// [`LibraryError::Storage`] when the rename fails.
    fn add(
        &self,
        dir: &OwnedFd,
        staged: &mut Staged,
        name: &str,
        folder: &UploadsPath,
    ) -> Result<bool, LibraryError> {
        let source = staged.name.as_str();
        match at::renameat_with(&*staged.dir, source, dir, name, RenameFlags::NOREPLACE) {
            Ok(()) => {
                staged.disarm();
                Ok(true)
            }
            Err(Errno::EXIST) => Ok(false),
            Err(errno) => Err(self.failed(rename_failure(errno), Some(folder), errno)),
        }
    }

    /// Swaps a staged file with the file `name`, which then has the staging
    /// name. Returns `false` when `name` is gone by now.
    ///
    /// - `dir`, `staged`, `folder`: as for [`Volume::add`].
    /// - `name`: the name of the file to replace.
    ///
    /// # Errors
    ///
    /// [`LibraryError::NameTaken`] when a folder or a link has taken the name
    /// since [`Volume::slot`] looked; it is back in its place then.
    /// [`LibraryError::Storage`] when a rename fails.
    fn replace(
        &self,
        dir: &OwnedFd,
        staged: &Staged,
        name: &str,
        folder: &UploadsPath,
    ) -> Result<bool, LibraryError> {
        let source = staged.name.as_str();
        let swap = || at::renameat_with(&*staged.dir, source, dir, name, RenameFlags::EXCHANGE);
        match swap() {
            Ok(()) => {}
            Err(Errno::NOENT) => return Ok(false),
            Err(errno) => return Err(self.failed(rename_failure(errno), Some(folder), errno)),
        }
        let old = at::statat(&*staged.dir, source, AtFlags::SYMLINK_NOFOLLOW);
        if old.is_ok_and(|old| is_file(&old)) {
            return Ok(true);
        }
        swap().map_err(|errno| {
            self.failed(
                "cannot put back an entry that an upload must not replace",
                Some(folder),
                errno,
            )
        })?;
        Err(LibraryError::NameTaken)
    }
}

/// Whether `stat` is a regular file's.
///
/// - `stat`: a status, read without following a link.
fn is_file(stat: &at::Stat) -> bool {
    FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile
}

/// An upload in its folder. Dropping it undoes the upload, unless it is
/// `kept`: a new file is removed and a replaced one comes back from the
/// media trash. These are a few system calls, which do not block in
/// practice, like the drop of a [`Staged`].
#[derive(Debug)]
struct Placement {
    /// The folder.
    dir: OwnedFd,
    /// The file's name in it.
    name: String,
    /// The file as the library lists it.
    entry: Entry,
    /// Whether the file replaced another, which then has the staging name
    /// until [`Placement::trash_replaced`] moves it to the media trash.
    replaced: bool,
    /// The uploaded file, held open (`O_PATH`) since before its rename, by
    /// which an undo knows it again (`super::holds_entry_at`). While it is
    /// open, no other file of the volume gets its inode number, also after
    /// another request removed the upload.
    held: OwnedFd,
    /// The staging name's guard: after an undo, it removes the uploaded
    /// file, which then has the staging name, and nothing else
    /// ([`Placement::spare_the_replaced_file`]). Dropped after this value's
    /// own `drop`.
    staged: Staged,
    /// The replaced file in the media trash.
    trashed: Option<ReplacedInTrash>,
    /// Whether the upload stays when this value is dropped.
    kept: bool,
}

/// The file that an upload replaced, in the media trash (ADR 0109 §1).
#[derive(Debug)]
struct ReplacedInTrash {
    /// The rename from the staging name into the trash. It is kept on its
    /// own: [`Placement::undo`] undoes it, before the swap that it must
    /// precede.
    guard: Renamed,
    /// Its trash id.
    id: i64,
    /// Its size in bytes.
    size: u64,
}

impl Placement {
    /// Moves the replaced file, which has the staging name, to the media
    /// trash under a trash id of its own.
    ///
    /// - `volume`: the media root, for messages.
    /// - `trash_dir`: `media.trash_dir`, created when it is missing.
    ///
    /// # Errors
    ///
    /// [`StoreError::Upload`] when the staged file cannot be read, and the
    /// errors of moving it to the trash; it keeps the staging name then.
    fn trash_replaced(&mut self, volume: &Volume, trash_dir: &Path) -> Result<(), StoreError> {
        let failed = |action, source| UploadError::Storage {
            action,
            key: TMP_DIR_KEY,
            path: self.staged.path.clone(),
            source,
        };
        // Held from before its rename into the trash until the upload is
        // kept or undone, by which the trash guard's undo knows it again
        // (`super::holds_entry_at`).
        let (held, stat) =
            pin_entry(&self.staged.dir, self.staged.name.as_str()).map_err(|errno| {
                failed("cannot read the file that an upload replaced", errno.into())
            })?;
        let staging =
            self.staged.dir.try_clone().map_err(|source| {
                failed("cannot hold the upload staging folder open twice", source)
            })?;
        let trash = create_trash(trash_dir)?;
        let (mut guard, id) = move_into_trash(
            volume,
            staging,
            &self.staged.name,
            held,
            trash,
            trash_dir,
            &self.entry.path,
        )?;
        guard.kept = true;
        self.trashed = Some(ReplacedInTrash {
            guard,
            id,
            // Only a regular file is ever replaced.
            size: size_of(&stat).unwrap_or(0),
        });
        Ok(())
    }

    /// Undoes the upload, unless another request has put something else in
    /// its place by now: the replaced file comes back from the trash to the
    /// staging name, and the two files are swapped back.
    fn undo(&mut self) -> Result<(), Errno> {
        if !holds_entry_at(&self.held, &self.dir, self.name.as_str())? {
            return Err(Errno::STALE);
        }
        if self.replaced {
            if let Some(trashed) = &mut self.trashed {
                trashed.guard.undo()?;
            }
            at::renameat_with(
                &*self.staged.dir,
                self.staged.name.as_str(),
                &self.dir,
                self.name.as_str(),
                RenameFlags::EXCHANGE,
            )
        } else {
            at::unlinkat(&self.dir, self.name.as_str(), AtFlags::empty())
        }
    }

    /// Leaves the staging name's guard armed only while that name holds the
    /// uploaded file, which an undo of a replacement swaps back there: the
    /// guard removes the upload then, when it is dropped after this value.
    /// Any other entry under the staging name is the replaced file, which
    /// an undo could not swap back to its path: the upload had left its
    /// name, or the trash step had failed, when [`Placement::undo`] ran, or
    /// the exchange failed after the file came back from the trash. It is
    /// never removed. It keeps the staging name, and the error log names it
    /// for the operator. The guard knows the upload by the descriptor that
    /// this value holds (`super::holds_entry_at`), as every undo of the
    /// library does, never by the name alone.
    fn spare_the_replaced_file(&mut self) {
        let error = match holds_entry_at(&self.held, &self.staged.dir, self.staged.name.as_str()) {
            Ok(true) => return,
            // Nothing to remove.
            Err(Errno::NOENT) => {
                self.staged.disarm();
                return;
            }
            Ok(false) => "the staging name holds another entry than the upload".to_owned(),
            // Unknown, so left alone.
            Err(errno) => std::io::Error::from(errno).to_string(),
        };
        self.staged.disarm();
        tracing::error!(
            path = %self.staged.path.display(),
            replaced = %self.entry.path,
            error = %error,
            "the file that an upload replaced could not be put back at its path; what the \
             staging name holds stays there ({TMP_DIR_KEY})"
        );
    }
}

impl Drop for Placement {
    fn drop(&mut self) {
        if self.kept {
            // The staging name holds nothing once the replaced file is in
            // the trash.
            if self.trashed.is_some() {
                self.staged.disarm();
            }
            return;
        }
        if let Err(errno) = self.undo() {
            tracing::error!(
                path = %self.entry.path,
                replaced = self.replaced,
                error = %std::io::Error::from(errno),
                "an upload without an activity entry could not be undone"
            );
        }
        // A new name's upload left the staging name at its rename, and
        // `add` disarmed its guard then.
        if self.replaced {
            self.spare_the_replaced_file();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        os::unix::fs::symlink,
        path::{Path, PathBuf},
    };

    use futures_util::stream;

    use super::*;
    use crate::domain::base_url::BaseUrl;

    /// A directory below the git-ignored `target/tmp`, removed on drop. The
    /// test's name and the process id keep tests apart, in one process and
    /// in parallel ones.
    struct Tree(PathBuf);

    impl Tree {
        fn new(name: &str) -> Self {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("target/tmp")
                .join(format!("library-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(path.join("public/uploads")).expect("create the tree");
            Self(path)
        }

        /// The media settings of a volume in the tree, with the staging and
        /// the trash folders beside the media root, as on the volume.
        fn media(&self) -> MediaSettings {
            MediaSettings {
                root: self.0.join("public"),
                tmp_dir: self.0.join("tmp"),
                trash_dir: self.0.join("trash"),
                min_free_bytes: 0,
                public_base_url: BaseUrl::parse("http://localhost/storage").expect("a base URL"),
                serve_storage: false,
            }
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// The race that `slot` cannot see: the name was a file's when it looked.
    #[tokio::test]
    async fn what_took_the_name_of_a_file_is_put_back() {
        let tree = Tree::new("replace");
        let media = tree.media();
        let uploads = media.root.join("uploads");
        fs::create_dir(uploads.join("folder.pdf")).expect("create");
        fs::write(uploads.join("folder.pdf/inner.pdf"), b"inner").expect("write");
        fs::write(uploads.join("a.pdf"), b"old").expect("write");
        symlink("a.pdf", uploads.join("link.pdf")).expect("link");

        let body = stream::iter([Ok::<_, BodyError>(b"new")]);
        let staged = receive(&media, body, |_, _| Ok(true))
            .await
            .expect("received")
            .staged;
        let volume = Volume {
            root: media.root.clone(),
        };
        let folder = UploadsPath::root();
        let dir = volume.open_to_add(&folder).expect("open");
        let replace = |name: &str| volume.replace(&dir, &staged, name, &folder);
        for name in ["folder.pdf", "link.pdf"] {
            let refused = replace(name);
            assert!(
                matches!(refused, Err(LibraryError::NameTaken)),
                "{name}: {refused:?}"
            );
            assert_eq!(fs::read(&staged.path).expect("read"), b"new", "{name}");
        }
        assert_eq!(
            fs::read(uploads.join("folder.pdf/inner.pdf")).expect("read"),
            b"inner"
        );
        assert!(uploads.join("link.pdf").is_symlink());

        assert!(matches!(replace("missing.pdf"), Ok(false)));
        assert!(matches!(replace("a.pdf"), Ok(true)));
        assert_eq!(fs::read(uploads.join("a.pdf")).expect("read"), b"new");
        assert_eq!(fs::read(&staged.path).expect("read"), b"old");
    }

    /// An undone „Csere” brings the replaced file back from the trash under
    /// the staging name and then swaps it with the upload. When another
    /// request has moved the upload on before the swap, the swap cannot
    /// happen, and the replaced file, with its own bytes, stays under the
    /// staging name: the staging name's guard removes only the upload, which
    /// it knows by the descriptor that the placement holds. An undo that
    /// nothing hinders swaps the files back, and the guard removes the
    /// upload.
    #[tokio::test]
    async fn an_undo_never_removes_the_replaced_file_from_the_staging_name() {
        let tree = Tree::new("undo");
        let media = tree.media();
        let uploads = media.root.join("uploads");
        let volume = Volume {
            root: media.root.clone(),
        };
        let target = Target {
            folder: UploadsPath::root(),
            missing_folder: MissingFolder::Refuse,
            name: FileName::parse("a.pdf").expect("a name"),
            on_conflict: OnConflict::Replace,
        };
        for moved_on in [false, true] {
            fs::write(uploads.join("a.pdf"), b"old").expect("write");
            let body = stream::iter([Ok::<_, BodyError>(b"new")]);
            let staged = receive(&media, body, |_, _| Ok(true))
                .await
                .expect("received")
                .staged;
            let staging = staged.path.clone();
            let dir = volume.open_to_add(&target.folder).expect("open");
            let mut placement = volume
                .place(dir, staged, &target, &media.trash_dir)
                .expect("placed");
            assert_eq!(fs::read(uploads.join("a.pdf")).expect("read"), b"new");
            assert!(!staging.exists(), "{moved_on}");
            if moved_on {
                // The undo's own first step, by hand: the replaced file is
                // back under the staging name. Then another request moves
                // the upload on, before the undo swaps the two.
                let mut trashed = placement.trashed.take().expect("in the trash");
                trashed.guard.undo().expect("back from the trash");
                assert_eq!(fs::read(&staging).expect("read"), b"old");
                fs::rename(uploads.join("a.pdf"), uploads.join("b.pdf")).expect("move it on");
            }
            drop(placement);
            if moved_on {
                assert_eq!(fs::read(&staging).expect("read"), b"old");
                assert_eq!(fs::read(uploads.join("b.pdf")).expect("read"), b"new");
                assert!(!uploads.join("a.pdf").exists());
                fs::remove_file(&staging).expect("remove");
                fs::remove_file(uploads.join("b.pdf")).expect("remove");
            } else {
                assert_eq!(fs::read(uploads.join("a.pdf")).expect("read"), b"old");
                assert!(!staging.exists());
            }
            assert_eq!(
                fs::read_dir(&media.trash_dir).expect("read").count(),
                0,
                "{moved_on}"
            );
        }
    }
}
