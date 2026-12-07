//! The media library on the uploads volume (`src/models/media_library.rs`,
//! ADR 0015 §5, §6): what a folder lists, that no symbolic link is followed,
//! and how a folder is created. Every test has a volume of its own
//! ([`TempMedia`]).

use std::{
    ffi::OsStr,
    fs,
    os::unix::{ffi::OsStrExt as _, fs::symlink},
    path::PathBuf,
    time::{Duration, UNIX_EPOCH},
};

use backend3::{
    domain::media_paths::{FolderName, UploadsPath},
    models::media_library::{LibraryError, create_folder, list},
    settings::MediaSettings,
};

use super::media::{mode, strict_umask};
use crate::support::TempMedia;

/// The checked path `text`.
fn path(text: &str) -> UploadsPath {
    UploadsPath::parse(text).expect(text)
}

/// The checked folder name `text`.
fn name(text: &str) -> FolderName {
    FolderName::parse(text).expect(text)
}

/// A volume whose `uploads/` exists, and the path of that folder.
fn volume() -> (TempMedia, PathBuf) {
    let volume = TempMedia::new();
    let uploads = volume.settings().root.join("uploads");
    fs::create_dir(&uploads).expect("create uploads");
    (volume, uploads)
}

#[tokio::test]
async fn a_folder_lists_its_folders_then_its_files() {
    let (volume, uploads) = volume();
    let modified = UNIX_EPOCH + Duration::new(1_796_630_400, 987_654_321);
    for file in ["b.pdf", "a.jpg", "ke\u{301}p.png"] {
        fs::write(uploads.join(file), b"invented").expect("write");
        fs::File::open(uploads.join(file))
            .and_then(|file| file.set_modified(modified))
            .expect("set the time");
    }
    fs::create_dir(uploads.join("z-mappa")).expect("create");
    // Left out: a dot-file, names the path rules cannot address, a name that
    // is not UTF-8.
    for hidden in [".htaccess", "a%2Fb.jpg", "a\\b.jpg"] {
        fs::write(uploads.join(hidden), b"invented").expect("write");
    }
    fs::write(uploads.join(OsStr::from_bytes(b"a\xff.jpg")), b"invented").expect("write");

    let entries = list(volume.settings(), &UploadsPath::root())
        .await
        .expect("listed");
    let listed: Vec<(&str, Option<u64>)> = entries
        .iter()
        .map(|entry| (entry.path.as_str(), entry.size))
        .collect();
    assert_eq!(
        listed,
        [
            ("uploads/z-mappa", None),
            ("uploads/a.jpg", Some(8)),
            ("uploads/b.pdf", Some(8)),
            // The name as the volume has it, not normalised.
            ("uploads/ke\u{301}p.png", Some(8)),
        ]
    );
    // To the second.
    assert_eq!(
        entries[1].modified_at.to_rfc3339(),
        "2026-12-07T08:00:00+00:00"
    );
}

#[tokio::test]
async fn no_symbolic_link_is_listed_or_followed() {
    let (volume, uploads) = volume();
    let settings = volume.settings();
    let outside = volume.base().join("outside");
    fs::create_dir_all(outside.join("inner")).expect("create");
    fs::write(outside.join("secret.pdf"), b"invented").expect("write");
    symlink(&outside, uploads.join("link")).expect("link a folder");
    symlink(outside.join("secret.pdf"), uploads.join("link.pdf")).expect("link a file");
    symlink("nowhere", uploads.join("dangling")).expect("link nothing");
    fs::write(uploads.join("file"), b"invented").expect("write");

    let entries = list(settings, &UploadsPath::root()).await.expect("listed");
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0].path, path("uploads/file"));
    // As the folder, on the way to it, a file, or nothing.
    for folder in [
        "uploads/link",
        "uploads/link/inner",
        "uploads/dangling",
        "uploads/file",
        "uploads/missing",
    ] {
        let folder = path(folder);
        assert!(
            matches!(list(settings, &folder).await, Err(LibraryError::NotFound)),
            "{folder}"
        );
        assert!(
            matches!(
                create_folder(settings, &folder, &name("new")).await,
                Err(LibraryError::NotFound)
            ),
            "{folder}"
        );
    }
    assert!(!outside.join("new").exists());
    // A link or a file takes its name.
    for taken in ["link", "dangling", "file"] {
        assert!(
            matches!(
                create_folder(settings, &UploadsPath::root(), &name(taken)).await,
                Err(LibraryError::NameTaken)
            ),
            "{taken}"
        );
    }
}

#[tokio::test]
async fn an_uploads_that_is_no_folder_is_an_error_for_the_operator() {
    let volume = TempMedia::new();
    let settings = volume.settings();
    let uploads = settings.root.join("uploads");
    let outside = volume.base().join("outside");
    fs::create_dir_all(outside.join("inner")).expect("create");
    // Never the empty library of a new volume, and never followed.
    for kind in ["link", "dangling link", "file"] {
        match kind {
            "link" => symlink(&outside, &uploads),
            "dangling link" => symlink("nowhere", &uploads),
            _ => fs::write(&uploads, b"invented"),
        }
        .expect(kind);
        for folder in ["uploads", "uploads/inner"] {
            let folder = path(folder);
            for result in [
                list(settings, &folder).await.map(|_| ()),
                create_folder(settings, &folder, &name("new"))
                    .await
                    .map(|_| ()),
            ] {
                let message = match result {
                    Err(error @ LibraryError::Storage { .. }) => error.to_string(),
                    other => panic!("{kind}, {folder}: {other:?}"),
                };
                for part in [
                    "is a file or a symbolic link",
                    "settings.media.root",
                    uploads.to_str().expect("UTF-8"),
                ] {
                    assert!(message.contains(part), "{kind}, {folder}: {message}");
                }
            }
        }
        fs::remove_file(&uploads).expect("remove");
    }
    assert!(!outside.join("new").exists());
    assert!(!outside.join("inner/new").exists());
    assert!(!settings.root.join("nowhere").exists());
}

#[tokio::test]
async fn the_first_folder_creates_uploads_and_both_are_readable_by_the_media_server() {
    // Without the `fchmod`, the folders that a process with this umask
    // creates would be private to backend3.
    let _restore = strict_umask();
    let volume = TempMedia::new();
    let settings = volume.settings();
    // A new volume has no `uploads/`: it is empty, and nothing is below it.
    assert_eq!(
        list(settings, &UploadsPath::root()).await.expect("listed"),
        []
    );
    assert!(matches!(
        create_folder(settings, &path("uploads/a"), &name("b")).await,
        Err(LibraryError::NotFound)
    ));
    assert!(!settings.root.join("uploads").exists());

    let created = create_folder(settings, &UploadsPath::root(), &name("képek 2026"))
        .await
        .expect("created");
    assert_eq!(created.path, path("uploads/képek 2026"));
    assert_eq!(created.size, None);
    assert_eq!(
        list(settings, &UploadsPath::root()).await.expect("listed"),
        [created]
    );
    for folder in ["uploads", "uploads/képek 2026"] {
        assert_eq!(mode(&settings.root.join(folder)), 0o755, "{folder}");
    }
    assert!(matches!(
        create_folder(settings, &UploadsPath::root(), &name("képek 2026")).await,
        Err(LibraryError::NameTaken)
    ));
}

#[tokio::test]
async fn a_missing_media_root_names_the_setting_and_is_never_created() {
    let volume = TempMedia::new();
    let unmounted = MediaSettings {
        root: volume.base().join("unmounted"),
        ..volume.settings().clone()
    };
    for error in [
        list(&unmounted, &UploadsPath::root()).await.map(|_| ()),
        create_folder(&unmounted, &UploadsPath::root(), &name("a"))
            .await
            .map(|_| ()),
    ] {
        let message = error.expect_err("refused").to_string();
        assert!(message.contains("settings.media.root"), "{message}");
        assert!(message.contains("mount the media volume"), "{message}");
    }
    assert!(!unmounted.root.exists());
}
