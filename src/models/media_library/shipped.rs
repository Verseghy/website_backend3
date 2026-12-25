//! An image that backend3 brings along itself, put into the media library
//! byte for byte unless it is there already: the partner banners of the
//! release-1 seed (`crate::tasks::seed_release1`, ADR 0142).
//!
//! An editor's upload ([`super::upload`]) does not fit it. That optimises the
//! image, so the stored bytes would not be the reviewed ones; it renames with
//! a flag that `CephFS` refuses; and it writes an entry of its own, where the
//! seed writes one per table. The rest is the same code: every check of an
//! image upload and the free-space reserve
//! ([`crate::models::media::receive_image`]), the folders opened segment by
//! segment without following a link, and the modes of the files and folders.
//!
//! **Nothing is replaced.** The same bytes under the name are the image, also
//! when a run that was cut off left them there. Other bytes, a folder or a
//! link are an error ([`ShippedImageError::Taken`]). [`is_stored`] asks for
//! both without writing, so that a caller can look at every image before it
//! writes the first one. Two names are the same only byte for byte.
//!
//! **Whole or not there.** The image arrives in the staging directory and is
//! flushed there. Its final name is then a second link to it (`linkat`), which
//! fails when the name is taken, and the staging name goes. The importer puts
//! its images into place in the same way and says why not with a rename
//! (`crate::tasks::import_mysql::inline_images`). So a run that is cut off
//! leaves the image, or at most a staging file, which is not served.

use std::{fs::File, io::Read as _, os::fd::OwnedFd, sync::Arc};

use futures_util::stream;
use rustix::{
    fs::{self as at, AtFlags, FileType, Mode},
    io::Errno,
};

use super::{FILE_FLAGS, LibraryError, Volume, blocking};
use crate::{
    domain::media_paths::{FileName, UploadsPath},
    models::media::{BodyError, Received, STORED_FILE_MODE, UploadError, receive_image},
    settings::{ImageOptimisationSettings, MediaSettings},
};

/// An image that backend3 brings along, with its place in the library.
#[derive(Debug, Clone)]
pub struct ShippedImage {
    /// The folder, which is created when it is missing.
    folder: UploadsPath,
    /// The file's name.
    name: FileName,
    /// The file's path, `folder` and `name`.
    path: UploadsPath,
    /// The file's content.
    bytes: Arc<[u8]>,
}

impl ShippedImage {
    /// The image `bytes` for the place `name` in `folder`.
    ///
    /// - `folder`: the folder, below `uploads/`.
    /// - `name`: the file's name, whose extension says what `bytes` are.
    /// - `bytes`: the file's content, stored as it is.
    #[must_use]
    pub fn new(folder: UploadsPath, name: FileName, bytes: Vec<u8>) -> Self {
        Self {
            path: folder.join_file(&name),
            folder,
            name,
            bytes: bytes.into(),
        }
    }

    /// The image's path below `media.root`.
    #[must_use]
    pub const fn path(&self) -> &UploadsPath {
        &self.path
    }
}

/// Why an image could not be put into the library.
#[derive(Debug, thiserror::Error)]
pub enum ShippedImageError {
    /// Something else has the image's name.
    #[error(
        "the media library has something else at {path}: another file, a folder or a symbolic \
         link; rename it or move it away in the admin's media library, or find out who put it \
         there"
    )]
    Taken {
        /// The image's path.
        path: UploadsPath,
    },
    /// The image did not pass a check of every image upload, or could not be
    /// staged.
    #[error(transparent)]
    Upload(#[from] UploadError),
    /// The library's folders could not be read or written.
    #[error(transparent)]
    Library(#[from] LibraryError),
}

/// Whether the library has `image` already, byte for byte. It writes nothing.
///
/// - `media`: the media settings; `root` is used.
/// - `image`: the image.
///
/// # Errors
///
/// [`ShippedImageError::Taken`] when something else is there, and
/// [`ShippedImageError::Library`] when the media root is missing, a file or a
/// link has the name of a folder on the way, or the file system fails.
pub async fn is_stored(
    media: &MediaSettings,
    image: &ShippedImage,
) -> Result<bool, ShippedImageError> {
    let volume = volume(media);
    let image = image.clone();
    blocking(move || Ok(look(&volume, &image).map(|folder| folder.is_some()))).await?
}

/// Puts `image` into the library unless it is there already, and says whether
/// it did.
///
/// - `media`: the media settings: `root` and `tmp_dir` are written to and
///   `min_free_bytes` is kept free.
/// - `images`: the image settings; the pixel budget is used, for the check of
///   every image upload.
/// - `image`: the image.
///
/// When it returns, the file and the name are on the disk.
///
/// # Errors
///
/// Those of [`is_stored`], every error of `receive_image`, and
/// [`ShippedImageError::Library`] when the folder or the name cannot be
/// written. No file is replaced after any of them, and none is there in part.
pub async fn store_if_absent(
    media: &MediaSettings,
    images: &ImageOptimisationSettings,
    image: &ShippedImage,
) -> Result<bool, ShippedImageError> {
    let (present, wanted) = (volume(media), image.clone());
    let stored = blocking(move || {
        Ok(match look(&present, &wanted) {
            // A run that was cut off may have left the name unflushed.
            Ok(Some(folder)) => flush(&present, &folder, &wanted).map(|()| true),
            Ok(None) => Ok(false),
            Err(error) => Err(error),
        })
    })
    .await??;
    if stored {
        return Ok(false);
    }
    let body = stream::iter([Ok::<_, BodyError>(Arc::clone(&image.bytes))]);
    let received = receive_image(media, images, Some(image.name.as_str()), body)
        .await?
        .into_received();
    let (volume, image) = (volume(media), image.clone());
    blocking(move || Ok(place(&volume, &received, &image))).await?
}

/// The media root of `media`, as this module's blocking functions use it.
fn volume(media: &MediaSettings) -> Volume {
    Volume {
        root: media.root.clone(),
    }
}

/// The open folder of `image` when the image is in it, `None` when nothing has
/// its name.
///
/// - `volume`: the media root.
/// - `image`: the image.
///
/// # Errors
///
/// Those of [`is_stored`].
fn look(volume: &Volume, image: &ShippedImage) -> Result<Option<OwnedFd>, ShippedImageError> {
    let Some(folder) = volume.open_own(&image.folder, false)? else {
        return Ok(None);
    };
    Ok(holds(volume, &folder, image)?.then_some(folder))
}

/// Whether the open folder `folder` holds `image`; `false` when nothing has
/// its name.
///
/// - `volume`: the media root, for messages.
/// - `folder`: the open folder.
/// - `image`: the image.
///
/// # Errors
///
/// [`ShippedImageError::Taken`] for anything else under the name, and
/// [`ShippedImageError::Library`] when it cannot be read.
fn holds(
    volume: &Volume,
    folder: &OwnedFd,
    image: &ShippedImage,
) -> Result<bool, ShippedImageError> {
    let taken = || ShippedImageError::Taken {
        path: image.path.clone(),
    };
    let failed =
        |errno| volume.failed("cannot read a media library file", Some(&image.path), errno);
    let file = match at::openat(folder, image.name.as_str(), FILE_FLAGS, Mode::empty()) {
        Ok(file) => file,
        Err(Errno::NOENT) => return Ok(false),
        // A symbolic link, or a socket.
        Err(Errno::LOOP | Errno::NXIO) => return Err(taken()),
        Err(errno) => return Err(failed(errno).into()),
    };
    let stat = at::fstat(&file).map_err(failed)?;
    let length = u64::try_from(image.bytes.len()).unwrap_or(u64::MAX);
    if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile
        || u64::try_from(stat.st_size).ok() != Some(length)
    {
        return Err(taken());
    }
    let mut found = Vec::with_capacity(image.bytes.len());
    File::from(file)
        // One byte more than the image, should the file have grown.
        .take(length.saturating_add(1))
        .read_to_end(&mut found)
        .map_err(|source| LibraryError::Storage {
            action: "cannot read a media library file",
            path: volume.root.join(image.path.as_str()),
            source,
        })?;
    if found == *image.bytes {
        Ok(true)
    } else {
        Err(taken())
    }
}

/// Gives the staged image its name in the library, and says whether it did:
/// `false` when the same image has come there meanwhile.
///
/// - `volume`: the media root.
/// - `received`: the staged image; its staging name goes when the caller drops
///   it.
/// - `image`: the image.
///
/// # Errors
///
/// As for [`store_if_absent`].
fn place(
    volume: &Volume,
    received: &Received,
    image: &ShippedImage,
) -> Result<bool, ShippedImageError> {
    let failed =
        |action: &'static str| move |errno: Errno| volume.failed(action, Some(&image.path), errno);
    at::fchmod(&received.file, Mode::from_raw_mode(STORED_FILE_MODE))
        .and_then(|()| at::fsync(&received.file))
        .map_err(failed("cannot set the mode of a new media library file"))?;
    let folder = volume
        .open_own(&image.folder, true)?
        .ok_or(LibraryError::NotFound)?;
    let staged = &received.staged;
    let linked = match at::linkat(
        &*staged.dir,
        staged.name.as_str(),
        &folder,
        image.name.as_str(),
        AtFlags::empty(),
    ) {
        Ok(()) => true,
        Err(Errno::EXIST) if holds(volume, &folder, image)? => false,
        Err(errno) => {
            return Err(failed(
                "cannot give a new media library file its name; settings.media.tmp_dir has to be \
                 on the same file system as settings.media.root",
            )(errno)
            .into());
        }
    };
    flush(volume, &folder, image)?;
    Ok(linked)
}

/// Flushes the names of the open folder `folder` to the disk.
///
/// - `volume`: the media root, for messages.
/// - `folder`: the image's folder.
/// - `image`: the image, for messages.
fn flush(volume: &Volume, folder: &OwnedFd, image: &ShippedImage) -> Result<(), ShippedImageError> {
    at::fsync(folder)
        .map_err(|errno| {
            volume.failed(
                "a media library file is in place, but its folder could not be flushed",
                Some(&image.path),
                errno,
            )
        })
        .map_err(ShippedImageError::from)
}
