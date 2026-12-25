//! An image that backend3 brings along, put into the media library
//! (`src/models/media_library/shipped.rs`, ADR 0142): byte for byte, once, and
//! over nothing. Every test has a volume of its own; the images are the
//! corpus's, and the names are invented.

use std::{
    fs,
    os::unix::fs::{MetadataExt as _, symlink},
    path::PathBuf,
};

use backend3::{
    domain::media_paths::{FileName, UploadsPath},
    models::{
        media::UploadError,
        media_library::{
            LibraryError,
            shipped::{ShippedImage, ShippedImageError, is_stored, store_if_absent},
        },
    },
    settings::MediaSettings,
};

use super::{
    media::{mode, strict_umask},
    media_library_upload::IMAGES,
};
use crate::support::{TempMedia, image_fixture};

/// A picture that the optimiser would write anew.
const PICTURE: &str = "jpeg/high-quality.jpg";

/// The picture's place below the media root.
const PLACE: &str = "uploads/partnerek/2026/logo.jpg";

/// `bytes` for the place `path` below the media root.
fn image(path: &str, bytes: &[u8]) -> ShippedImage {
    let (folder, name) = path.rsplit_once('/').expect("a folder and a name");
    let folder = UploadsPath::parse(folder).expect("a folder of the library");
    let name = FileName::parse_image(name).expect("a name");
    let image = ShippedImage::new(folder, name, bytes.to_vec());
    assert_eq!(image.path().as_str(), path);
    image
}

/// Stores `image`, and says whether it was written.
async fn store(media: &MediaSettings, image: &ShippedImage) -> Result<bool, ShippedImageError> {
    store_if_absent(media, &IMAGES, image).await
}

#[tokio::test]
async fn an_image_is_stored_byte_for_byte_and_only_once() {
    let volume = TempMedia::new();
    let media = volume.settings();
    let bytes = image_fixture(PICTURE);
    let picture = image(PLACE, &bytes);
    assert!(!is_stored(media, &picture).await.expect("look"));
    assert_eq!(TempMedia::files(volume.base()), Vec::<PathBuf>::new());

    let stored = {
        let _umask = strict_umask();
        store(media, &picture).await.expect("stored")
    };
    assert!(stored);
    let file = media.root.join(PLACE);
    assert_eq!(fs::read(&file).expect("the file"), bytes);
    // Served by another process, and with no second name in the staging
    // directory.
    assert_eq!(mode(&file), 0o644);
    assert_eq!(fs::metadata(&file).expect("the file").nlink(), 1);
    for folder in ["uploads", "uploads/partnerek", "uploads/partnerek/2026"] {
        assert_eq!(mode(&media.root.join(folder)), 0o755, "{folder}");
    }
    assert_eq!(TempMedia::files(&media.root), [PathBuf::from(PLACE)]);
    assert_eq!(TempMedia::files(&media.tmp_dir), Vec::<PathBuf>::new());

    let written = fs::metadata(&file).expect("the file");
    assert!(is_stored(media, &picture).await.expect("look"));
    assert!(!store(media, &picture).await.expect("there already"));
    let after = fs::metadata(&file).expect("the file");
    assert_eq!(
        (after.ino(), after.mtime_nsec(), after.ctime_nsec()),
        (written.ino(), written.mtime_nsec(), written.ctime_nsec())
    );
}

#[tokio::test]
async fn nothing_else_in_the_place_is_ever_replaced() {
    let volume = TempMedia::new();
    let media = volume.settings();
    let bytes = image_fixture(PICTURE);
    let picture = image(PLACE, &bytes);
    let file = media.root.join(PLACE);
    let elsewhere = volume.base().join("elsewhere.jpg");
    fs::create_dir_all(file.parent().expect("a folder")).expect("the folder");
    fs::write(&elsewhere, &bytes).expect("a file");

    let mut other = bytes.clone();
    *other.last_mut().expect("a byte") ^= 1;
    let longer = [bytes.as_slice(), b"."].concat();
    let refused = async |context: &str| {
        for outcome in [
            is_stored(media, &picture).await,
            store(media, &picture).await,
        ] {
            let error = outcome.expect_err(context);
            assert!(
                matches!(&error, ShippedImageError::Taken { path } if path.as_str() == PLACE),
                "{context}: {error:?}"
            );
        }
    };
    for content in [other, longer, Vec::new()] {
        fs::write(&file, &content).expect("another file");
        refused("another file").await;
        assert_eq!(fs::read(&file).expect("the file"), content);
        fs::remove_file(&file).expect("remove");
    }
    // The same bytes, but behind a link.
    symlink(&elsewhere, &file).expect("a link");
    refused("a link").await;
    fs::remove_file(&file).expect("remove");
    fs::create_dir(&file).expect("a folder");
    refused("a folder").await;
    assert_eq!(TempMedia::files(&media.root), Vec::<PathBuf>::new());

    // A link on the way is not followed.
    let folder = file.parent().expect("a folder");
    fs::remove_dir_all(folder).expect("remove");
    symlink(volume.base(), folder).expect("a link");
    for outcome in [
        is_stored(media, &picture).await,
        store(media, &picture).await,
    ] {
        let error = outcome.expect_err("a link on the way");
        assert!(matches!(error, ShippedImageError::Library(_)), "{error:?}");
    }
    assert_eq!(
        TempMedia::files(volume.base()),
        [
            PathBuf::from("elsewhere.jpg"),
            PathBuf::from("public/uploads/partnerek/2026")
        ]
    );
}

#[tokio::test]
async fn the_checks_of_an_upload_and_a_missing_volume_store_nothing() {
    let volume = TempMedia::new();
    let media = volume.settings();
    let bytes = image_fixture(PICTURE);
    let picture = image(PLACE, &bytes);

    // Other bytes than the name says.
    let text = image(PLACE, b"no picture");
    let error = store(media, &text).await.expect_err("no picture");
    assert!(
        matches!(error, ShippedImageError::Upload(UploadError::Refused(_))),
        "{error:?}"
    );
    // The free-space reserve.
    let full = volume.settings_with_reserve(u64::MAX);
    let error = store(&full, &picture).await.expect_err("no space");
    assert!(
        matches!(
            error,
            ShippedImageError::Upload(UploadError::InsufficientSpace { .. })
        ),
        "{error:?}"
    );
    assert_eq!(TempMedia::files(volume.base()), Vec::<PathBuf>::new());

    // A volume that is not mounted is not made anew.
    fs::remove_dir_all(&media.root).expect("unmount");
    let error = is_stored(media, &picture).await.expect_err("no volume");
    assert!(
        matches!(
            error,
            ShippedImageError::Library(LibraryError::Storage { .. })
        ),
        "{error:?}"
    );
    store(media, &picture).await.expect_err("no volume");
    assert!(!media.root.exists());
}

#[tokio::test]
async fn many_stores_of_one_image_at_once_write_it_once() {
    let volume = TempMedia::new();
    let media = volume.settings();
    let bytes = image_fixture(PICTURE);
    let picture = image(PLACE, &bytes);
    let stores = (0..8).map(|_| store(media, &picture));
    let written: usize = futures_util::future::join_all(stores)
        .await
        .into_iter()
        .map(|outcome| usize::from(outcome.expect("stored")))
        .sum();
    assert_eq!(written, 1);
    assert_eq!(fs::read(media.root.join(PLACE)).expect("the file"), bytes);
    assert_eq!(TempMedia::files(&media.tmp_dir), Vec::<PathBuf>::new());
}
