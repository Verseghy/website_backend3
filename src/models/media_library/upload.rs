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
//! replaced file waits in the staging directory, and [`Placement`] puts
//! everything back when the entry fails or the request is dropped. Once the
//! commit is on its way, only its error does: PostgreSQL carries it out
//! whether or not the request is still there. Two gaps remain. The file is
//! without an entry when the process stops between the rename and the
//! commit, or when a commit fails whose request was dropped. And when the
//! connection to the database is lost during the commit, there can be an
//! entry whose upload was undone.
//!
//! **A replaced file is removed after the commit, for now.** The ADRs do not
//! say whether it belongs in the media trash: ADR 0015 §5 describes the trash
//! for the files that an editor deletes, and §6 says of a replacement only
//! that the URL stays. The maintainer decided that it goes to the trash
//! (research: DECISIONS R42 (D191)), which comes with the trash's own slice.
//! Until then no copy is kept, and the dialog tells the editor so before the
//! choice.

use std::{
    collections::HashSet,
    io::{self, Read as _, Seek as _, SeekFrom},
    os::fd::{AsFd as _, OwnedFd},
    time::Duration,
};

use futures_util::Stream;
use loco_rs::model::ModelError;
use rustix::{
    fs::{self as at, AtFlags, Dir, FileType, Mode, RenameFlags},
    io::Errno,
};
use sea_orm::{DatabaseConnection, TransactionTrait as _};
use unicode_normalization::UnicodeNormalization as _;

use super::{Entry, LibraryError, Volume};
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
    },
    models::{
        activity_log,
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

/// Where an upload goes.
#[derive(Debug, Clone)]
pub struct Target {
    /// The folder.
    pub folder: UploadsPath,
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

/// A stored upload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredFile {
    /// The file in its folder.
    pub entry: Entry,
    /// Whether it replaced a file.
    pub replaced: bool,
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
    /// The folder is missing, its entry of this name is no file, or the file
    /// system failed.
    #[error(transparent)]
    Library(#[from] LibraryError),
    /// The image was refused, the volume is nearly full, or a staging step
    /// failed.
    #[error(transparent)]
    Upload(#[from] UploadError),
    /// The activity entry could not be written; the upload was undone.
    #[error("the activity entry of the upload could not be written: {0}")]
    Entry(#[from] ModelError),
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
/// - `received`: the upload from [`receive_file`], received under the same
///   name as `target`'s.
/// - `target`: where it goes.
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
        move || {
            let dir = volume.open_to_add(&target.folder)?;
            volume.slot(&dir, &target)?;
            Ok(dir)
        }
    })
    .await?;

    let volume = Volume {
        root: media.root.clone(),
    };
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
                let placement = volume.place(dir, optimised.staged, &target)?;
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
                let placement = volume.place(dir, upload.staged, &target)?;
                Ok((placement, upload.bytes, upload.bytes, None))
            })
            .await?
        }
    };

    let path = placement.entry.path.as_str();
    let old_path = placement.replaced.then_some(path);
    let entry = activity_log::Entry {
        details: Some(media_details(old_path, Some(path), stored_bytes)),
        request_id: uploader.request_id,
        ..activity_log::Entry::new(Action::MediaUpload)
    };
    // An error from here on drops the placement, which undoes it, and so
    // does a dropped request until the commit.
    let txn = db.begin().await.map_err(ModelError::from)?;
    activity_log::record(&txn, uploader.actor, entry).await?;
    // The first poll of `commit` sends the COMMIT: the insert above has read
    // its whole answer, so nothing is left to wait for (sqlx 0.9
    // `PgConnection::run`). A request that is dropped while it waits for the
    // answer therefore leaves a committed entry, and the file must stay.
    placement.kept = true;
    if let Err(error) = txn.commit().await {
        placement.kept = false;
        return Err(ModelError::from(error).into());
    }

    Ok(StoredFile {
        replaced: placement.replaced,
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

    /// Renames a staged file into its folder.
    ///
    /// - `dir`: the open folder.
    /// - `staged`: the file, flushed and with its final mode.
    /// - `target`: the upload's target.
    ///
    /// # Errors
    ///
    /// Those of [`Volume::slot`], and [`LibraryError::Storage`] when a rename
    /// fails. The folder is as it was then.
    fn place(
        &self,
        dir: OwnedFd,
        mut staged: Staged,
        target: &Target,
    ) -> Result<Placement, StoreError> {
        let new_file = at::statat(
            &*staged.dir,
            staged.name.as_str(),
            AtFlags::SYMLINK_NOFOLLOW,
        )
        .map_err(|errno| UploadError::Storage {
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
            let placement = Placement {
                dir,
                name,
                entry,
                replaced,
                inode: new_file.st_ino,
                staged,
                kept: false,
            };
            at::fsync(&placement.dir).map_err(|errno| {
                self.failed(
                    "an upload is in place, but its folder could not be flushed",
                    Some(&target.folder),
                    errno,
                )
            })?;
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
/// `kept`: a new file is removed and a replaced one comes back. These are a few system calls, which do not block in practice,
/// like the drop of a [`Staged`].
#[derive(Debug)]
struct Placement {
    /// The folder.
    dir: OwnedFd,
    /// The file's name in it.
    name: String,
    /// The file as the library lists it.
    entry: Entry,
    /// Whether the file replaced another, which then has the staging name.
    replaced: bool,
    /// The uploaded file's inode, by which an undo knows it again.
    inode: u64,
    /// The staging name's guard: it removes the replaced file, or after an
    /// undo the uploaded one. Dropped after this value's own `drop`.
    staged: Staged,
    /// Whether the upload stays when this value is dropped; a replaced file
    /// is removed then.
    kept: bool,
}

impl Placement {
    /// Undoes the upload, unless another request has put something else in
    /// its place by now.
    fn undo(&self) -> Result<(), Errno> {
        let now = at::statat(&self.dir, self.name.as_str(), AtFlags::SYMLINK_NOFOLLOW)?;
        if now.st_ino != self.inode {
            return Err(Errno::STALE);
        }
        if self.replaced {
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
}

impl Drop for Placement {
    fn drop(&mut self) {
        if self.kept {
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
    /// process id keeps parallel test processes apart.
    struct Tree(PathBuf);

    impl Tree {
        fn new() -> Self {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("target/tmp")
                .join(format!("library-replace-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(path.join("public/uploads")).expect("create the tree");
            Self(path)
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
        let tree = Tree::new();
        let media = MediaSettings {
            root: tree.0.join("public"),
            tmp_dir: tree.0.join("tmp"),
            trash_dir: tree.0.join("trash"),
            min_free_bytes: 0,
            public_base_url: BaseUrl::parse("http://localhost/storage").expect("a base URL"),
            serve_storage: false,
        };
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
}
