//! The media library on the uploads volume (`src/models/media_library.rs`,
//! ADR 0015 §5, §6): what a folder lists, that no symbolic link is followed,
//! and how a folder is created with its `media_folder_create` entry, or not at
//! all. Every test has a volume of its own ([`TempMedia`]).

use std::{
    ffi::OsStr,
    fs,
    os::unix::{ffi::OsStrExt as _, fs::symlink},
    path::PathBuf,
    time::{Duration, UNIX_EPOCH},
};

use backend3::{
    domain::{
        activity::Actor,
        media_paths::{FolderName, UploadsPath},
    },
    models::{
        activity_log,
        media_library::{LibraryError, create_folder, list},
    },
    settings::MediaSettings,
};
use loco_rs::app::AppContext;
use sea_orm::{DatabaseConnection, EntityTrait as _, QueryOrder as _};
use serde_json::{Value, json};

use super::{
    media::{mode, strict_umask, umask},
    media_library_upload::{identity, lock_entries, refuse_commits, run_into_lock},
};
use crate::support::{TempMedia, admin_probe::account_with, with_app};

/// The checked path `text`.
fn path(text: &str) -> UploadsPath {
    UploadsPath::parse(text).expect(text)
}

/// The checked folder name `text`.
fn name(text: &str) -> FolderName {
    FolderName::parse(text).expect(text)
}

/// Why there is no new folder `name` in `parent`. The refusal comes before the
/// activity entry, so this has no database.
async fn refused(
    settings: &MediaSettings,
    parent: &UploadsPath,
    name: &FolderName,
) -> LibraryError {
    let no_database = DatabaseConnection::default();
    create_folder(&no_database, Actor::System, None, settings, parent, name)
        .await
        .expect_err("refused")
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
                refused(settings, &folder, &name("new")).await,
                LibraryError::NotFound
            ),
            "{folder}"
        );
    }
    assert!(!outside.join("new").exists());
    // A link or a file takes its name.
    for taken in ["link", "dangling", "file"] {
        assert!(
            matches!(
                refused(settings, &UploadsPath::root(), &name(taken)).await,
                LibraryError::NameTaken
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
            for error in [
                list(settings, &folder).await.expect_err("refused"),
                refused(settings, &folder, &name("new")).await,
            ] {
                assert!(
                    matches!(error, LibraryError::Storage { .. }),
                    "{kind}, {folder}: {error:?}"
                );
                let message = error.to_string();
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

/// The entries of the activity log: actor, request id, action and details,
/// oldest first.
async fn entries(ctx: &AppContext) -> Vec<(Option<i64>, Option<String>, String, Value)> {
    activity_log::Entity::find()
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the entries")
        .into_iter()
        .map(|entry| {
            assert_eq!((entry.entity_type, entry.label), (None, None));
            assert_eq!(entry.ip, None);
            (
                entry.actor_id,
                entry.request_id,
                entry.action,
                entry.details.expect("details"),
            )
        })
        .collect()
}

#[tokio::test]
async fn the_first_folder_creates_uploads_and_both_are_readable_by_the_media_server() {
    with_app(|_router, ctx| async move {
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
            refused(settings, &path("uploads/a"), &name("b")).await,
            LibraryError::NotFound
        ));
        assert!(!settings.root.join("uploads").exists());

        let user = account_with(&ctx, "mappa@example.test", &[], &[], |_| {}).await;
        let created = create_folder(
            &ctx.db,
            Actor::User(user.id),
            Some("an-invented-request".to_owned()),
            settings,
            &UploadsPath::root(),
            &name("képek 2026"),
        )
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
            refused(settings, &UploadsPath::root(), &name("képek 2026")).await,
            LibraryError::NameTaken
        ));
        // The editor's folder alone, not `uploads/`.
        assert_eq!(
            entries(&ctx).await,
            [(
                Some(user.id),
                Some("an-invented-request".to_owned()),
                "media_folder_create".to_owned(),
                json!({"old_path": null, "new_path": "uploads/képek 2026", "size": null})
            )]
        );
    })
    .await;
}

#[tokio::test]
async fn a_folder_without_its_entry_is_removed_again() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        // First the insert fails, for an account that does not exist, and
        // then the commit.
        for actor in [Actor::User(i64::from(i32::MAX)), Actor::System] {
            if actor == Actor::System {
                refuse_commits(&ctx.db).await;
            }
            let failed = create_folder(
                &ctx.db,
                actor,
                None,
                volume.settings(),
                &UploadsPath::root(),
                &name("a"),
            )
            .await;
            assert!(
                matches!(failed, Err(LibraryError::Entry(_))),
                "{actor:?}: {failed:?}"
            );
            assert!(!uploads.join("a").exists(), "{actor:?}");
        }
        assert_eq!(entries(&ctx).await, []);
    })
    .await;
}

#[tokio::test]
async fn a_dropped_request_removes_only_its_own_empty_folder() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        for meanwhile in ["nothing", "filled", "replaced", "recreated"] {
            let folder = uploads.join(meanwhile);
            let folder_name = name(meanwhile);
            let root = UploadsPath::root();
            let lock = lock_entries(&ctx.db).await;
            let mut creation = Box::pin(create_folder(
                &ctx.db,
                Actor::System,
                None,
                volume.settings(),
                &root,
                &folder_name,
            ));
            run_into_lock(&mut creation, &lock).await;
            assert!(folder.is_dir(), "{meanwhile}");
            match meanwhile {
                "filled" => fs::write(folder.join("a.pdf"), b"invented").expect("write"),
                "replaced" => {
                    fs::rename(&folder, uploads.join("moved")).expect("rename");
                    fs::create_dir(&folder).expect("create");
                }
                "recreated" => {
                    let created = identity(&folder);
                    fs::remove_dir(&folder).expect("remove");
                    fs::create_dir(&folder).expect("create");
                    // The creation holds its folder open, so its number is
                    // no other folder's, whatever the file system reuses.
                    assert_ne!(identity(&folder), created);
                }
                _ => {}
            }
            drop(creation);
            lock.rollback().await.expect("rollback");
            assert_eq!(folder.exists(), meanwhile != "nothing", "{meanwhile}");
        }
        assert!(uploads.join("filled/a.pdf").exists());
        assert_eq!(entries(&ctx).await, []);
    })
    .await;
}

#[tokio::test]
async fn a_folder_that_cannot_be_given_its_mode_does_not_stay() {
    // Root can open a folder without any permission, which is what this umask
    // leaves.
    if rustix::process::geteuid().is_root() {
        return;
    }
    let (volume, uploads) = volume();
    let _restore = umask(0o777);
    let error = refused(volume.settings(), &UploadsPath::root(), &name("a")).await;
    assert!(
        error
            .to_string()
            .contains("cannot open a new media library folder"),
        "{error}"
    );
    assert!(!uploads.join("a").exists());
}

#[tokio::test]
async fn a_missing_media_root_names_the_setting_and_is_never_created() {
    let volume = TempMedia::new();
    let unmounted = MediaSettings {
        root: volume.base().join("unmounted"),
        ..volume.settings().clone()
    };
    for error in [
        list(&unmounted, &UploadsPath::root())
            .await
            .expect_err("refused"),
        refused(&unmounted, &UploadsPath::root(), &name("a")).await,
    ] {
        let message = error.to_string();
        assert!(message.contains("settings.media.root"), "{message}");
        assert!(message.contains("mount the media volume"), "{message}");
    }
    assert!(!unmounted.root.exists());
}
