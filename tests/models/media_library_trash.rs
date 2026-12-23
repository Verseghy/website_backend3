//! The media trash (`src/models/media_library/trash.rs`, ADR 0015 §5, ADR
//! 0111; parity FILE-01, NEW-05): a file or a folder deleted into
//! `media.trash_dir`, restored to its former path or deleted for good, each
//! with its `media_delete`, `media_restore` or `media_purge` entry or not at
//! all, never over another entry, never through a symbolic link, also when
//! two requests race for one item, and the file that an upload's „Csere”
//! replaces, which goes there too (D191). An undo never moves, and the
//! removal that ends a purge never removes, what another request put in an
//! item's place: each such file has bytes of its own, so a wrong undo or
//! removal shows by content, and a file that takes the name of an item
//! that was removed is shown to be another entry by device and inode number,
//! whatever the file system reuses, because the step holds its item open.
//! Every test has a volume of its own ([`TempMedia`]).

use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::{FileTypeExt as _, symlink},
    path::{Path, PathBuf},
};

use backend3::{
    domain::{
        activity::Actor,
        history::ShownActor,
        media_paths::{FileName, OnConflict, RelocationError, UploadsPath},
        media_trash::TrashedPath,
    },
    models::{
        activity_log,
        media::UploadGate,
        media_library::{
            LibraryError,
            trash::{TrashError, delete, find_trashed_path, list, purge, restore},
            upload::{MissingFolder, Target, Uploader, receive_file, store_file},
        },
    },
};
use loco_rs::app::AppContext;
use rustix::fs::{self as at, FileType, Mode};
use sea_orm::{
    ConnectionTrait as _, DatabaseConnection, DatabaseTransaction, EntityTrait as _,
    QueryOrder as _, TransactionTrait as _,
};
use serde_json::{Value, json};

use super::{
    media_library_relocate::{tree, volume},
    media_library_upload::{IMAGES, chunks, identity, lock_entries, refuse_commits, run_into_lock},
};
use crate::{
    requests::request_log::Log,
    support::{TempMedia, admin_probe::account_with, with_app},
};

/// The checked path `text`.
fn path(text: &str) -> UploadsPath {
    UploadsPath::parse(text).expect(text)
}

/// An entry of the activity log about the media trash: action, entity type,
/// trash id and details, oldest first. None has a label or a client address
/// (ADR 0011 §5: paths and size only).
pub(super) type Logged = (String, Option<String>, Option<i64>, Value);

/// Every entry of the activity log, as [`Logged`].
pub(super) async fn entries(ctx: &AppContext) -> Vec<Logged> {
    activity_log::Entity::find()
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the entries")
        .into_iter()
        .map(|entry| {
            assert_eq!((entry.label, entry.ip), (None, None));
            (
                entry.action,
                entry.entity_type,
                entry.entity_id,
                entry.details.expect("details"),
            )
        })
        .collect()
}

/// The entry of one step about the trash id `id`.
pub(super) fn logged(action: &str, id: i64, details: Value) -> Logged {
    (
        action.to_owned(),
        Some("media".to_owned()),
        Some(id),
        details,
    )
}

/// The items of the trash folder, by their names, as [`tree`] shows them.
pub(super) fn trash(volume: &TempMedia) -> BTreeMap<String, String> {
    let dir = &volume.settings().trash_dir;
    if dir.exists() {
        tree(dir)
    } else {
        BTreeMap::new()
    }
}

/// Why `path` was not deleted. Every refusal of a path comes before the
/// volume and the database are touched.
async fn delete_refused(volume: &TempMedia, path: &str) -> TrashError {
    let no_database = DatabaseConnection::default();
    delete(
        &no_database,
        Actor::System,
        None,
        volume.settings(),
        &self::path(path),
    )
    .await
    .expect_err("refused")
}

#[tokio::test]
async fn a_deleted_file_waits_in_the_trash_and_comes_back() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        let settings = volume.settings();
        let editor = account_with(&ctx, "torlo@example.test", &[], &[], |_| {}).await;
        let actor = Actor::User(editor.id);
        let before = tree(&uploads);

        let id = delete(
            &ctx.db,
            actor,
            Some("a-request".to_owned()),
            settings,
            &path("uploads/a.pdf"),
        )
        .await
        .expect("deleted");
        assert!(id > 0);
        assert!(!uploads.join("a.pdf").exists());
        assert_eq!(
            trash(&volume),
            [(id.to_string(), "a".to_owned())].into_iter().collect()
        );
        let deleted = json!({"old_path": "uploads/a.pdf", "new_path": null, "size": 1});
        assert_eq!(
            entries(&ctx).await,
            [logged("media_delete", id, deleted.clone())]
        );
        assert_eq!(
            find_trashed_path(&ctx.db, id).await.expect("read"),
            Some(TrashedPath {
                path: path("uploads/a.pdf"),
                size: Some(1),
            })
        );
        let listed = list(&ctx.db).await.expect("listed");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, id);
        assert_eq!(listed[0].trashed.path, path("uploads/a.pdf"));
        assert!(
            matches!(&listed[0].deletion.by, ShownActor::User { name, .. } if *name == editor.name),
            "{:?}",
            listed[0].deletion.by
        );

        let restored = restore(&ctx.db, actor, None, settings, id)
            .await
            .expect("restored");
        assert_eq!(restored.path, path("uploads/a.pdf"));
        assert_eq!(restored.size, Some(1));
        assert_eq!(tree(&uploads), before);
        assert_eq!(trash(&volume), BTreeMap::new());
        assert_eq!(
            entries(&ctx).await,
            [
                logged("media_delete", id, deleted),
                logged(
                    "media_restore",
                    id,
                    json!({"old_path": null, "new_path": "uploads/a.pdf", "size": 1})
                ),
            ]
        );
        assert_eq!(find_trashed_path(&ctx.db, id).await.expect("read"), None);
        assert!(list(&ctx.db).await.expect("listed").is_empty());
        // Restored once: neither step finds it again.
        for refused in [
            restore(&ctx.db, actor, None, settings, id)
                .await
                .map(|_| ()),
            purge(&ctx.db, actor, None, settings, id).await,
        ] {
            assert!(
                matches!(refused, Err(TrashError::Library(LibraryError::NotFound))),
                "{refused:?}"
            );
        }
        assert_eq!(entries(&ctx).await.len(), 2);
    })
    .await;
}

#[tokio::test]
async fn a_folder_goes_to_the_trash_whole_and_comes_back_whole() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        let settings = volume.settings();
        // A link inside goes with the folder as a link.
        symlink("../a.pdf", uploads.join("docs/link.pdf")).expect("link");
        let before = tree(&uploads);
        let id = delete(
            &ctx.db,
            Actor::System,
            None,
            settings,
            &path("uploads/docs"),
        )
        .await
        .expect("deleted");
        assert!(!uploads.join("docs").exists());
        let held = trash(&volume);
        for item in ["terv.pdf", "belső", "belső/b.pdf", "link.pdf"] {
            assert!(
                held.contains_key(&format!("{id}/{item}")),
                "{item}: {held:?}"
            );
        }
        assert_eq!(
            entries(&ctx).await,
            [logged(
                "media_delete",
                id,
                json!({"old_path": "uploads/docs", "new_path": null, "size": null})
            )]
        );
        let restored = restore(&ctx.db, Actor::System, None, settings, id)
            .await
            .expect("restored");
        assert_eq!(restored.size, None);
        assert_eq!(tree(&uploads), before);
        assert_eq!(
            entries(&ctx).await.last(),
            Some(&logged(
                "media_restore",
                id,
                json!({"old_path": null, "new_path": "uploads/docs", "size": null})
            ))
        );
    })
    .await;
}

#[tokio::test]
async fn uploads_a_fixed_folder_and_what_is_not_there_stay() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        fs::create_dir_all(uploads.join("diaktoll")).expect("create");
        fs::write(uploads.join("diaktoll/2021.pdf"), "pdf").expect("write");
        let outside = volume.base().join("outside");
        fs::create_dir(&outside).expect("create");
        fs::write(outside.join("titok.pdf"), "titok").expect("write");
        symlink(&outside, uploads.join("kifelé")).expect("link");
        symlink(outside.join("titok.pdf"), uploads.join("titok.pdf")).expect("link");
        let before = tree(&uploads);

        assert!(matches!(
            delete_refused(&volume, "uploads").await,
            TrashError::Path(RelocationError::TopFolder)
        ));
        assert!(matches!(
            delete_refused(&volume, "uploads/diaktoll").await,
            TrashError::Path(RelocationError::FixedFolder)
        ));
        // A file in it is the library's like any other.
        delete(
            &ctx.db,
            Actor::System,
            None,
            volume.settings(),
            &path("uploads/diaktoll/2021.pdf"),
        )
        .await
        .expect("a PDF of an issue may go");
        fs::write(uploads.join("diaktoll/2021.pdf"), "pdf").expect("write it again");
        for missing in [
            "uploads/nincs.pdf",
            "uploads/nincs/a.pdf",
            "uploads/a.pdf/b.pdf",
            // A link, and what lies behind one.
            "uploads/kifelé",
            "uploads/kifelé/titok.pdf",
            "uploads/titok.pdf",
        ] {
            let refused = delete(
                &ctx.db,
                Actor::System,
                None,
                volume.settings(),
                &path(missing),
            )
            .await;
            assert!(
                matches!(refused, Err(TrashError::Library(LibraryError::NotFound))),
                "{missing}: {refused:?}"
            );
        }
        assert_eq!(tree(&uploads), before);
        assert_eq!(fs::read(outside.join("titok.pdf")).expect("read"), b"titok");
        // Only the PDF's delete wrote an entry.
        assert_eq!(entries(&ctx).await.len(), 1);
    })
    .await;
}

#[tokio::test]
async fn a_restore_never_replaces_and_never_creates_a_folder() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        let settings = volume.settings();
        let file = delete(&ctx.db, Actor::System, None, settings, &path("uploads/docs/terv.pdf"))
            .await
            .expect("deleted");
        let image = delete(&ctx.db, Actor::System, None, settings, &path("uploads/ke\u{301}p.jpg"))
            .await
            .expect("deleted");
        // Another entry takes each name: the same bytes, and the other
        // Unicode form, which is the same name (ADR 0015 §6).
        fs::write(uploads.join("docs/terv.pdf"), "új").expect("write");
        fs::write(uploads.join("kép.jpg"), "új kép").expect("write");
        for (id, former) in [(file, "uploads/docs/terv.pdf"), (image, "uploads/ke\u{301}p.jpg")] {
            let refused = restore(&ctx.db, Actor::System, None, settings, id).await;
            assert!(
                matches!(&refused, Err(TrashError::PathTaken { path }) if path.as_str() == former),
                "{refused:?}"
            );
        }
        assert_eq!(fs::read_to_string(uploads.join("docs/terv.pdf")).expect("read"), "új");
        assert_eq!(trash(&volume).len(), 2);

        // The folder goes, then the file has nowhere to come back to.
        fs::remove_file(uploads.join("docs/terv.pdf")).expect("remove");
        let folder = delete(&ctx.db, Actor::System, None, settings, &path("uploads/docs"))
            .await
            .expect("deleted");
        let refused = restore(&ctx.db, Actor::System, None, settings, file).await;
        assert!(
            matches!(&refused, Err(TrashError::FolderMissing { folder }) if folder.as_str() == "uploads/docs"),
            "{refused:?}"
        );
        // A folder of that name that is a link is no folder of the library.
        symlink(volume.base(), uploads.join("docs")).expect("link");
        let refused = restore(&ctx.db, Actor::System, None, settings, file).await;
        assert!(matches!(refused, Err(TrashError::FolderMissing { .. })), "{refused:?}");
        fs::remove_file(uploads.join("docs")).expect("remove the link");
        // Three deletes and no restore so far.
        assert_eq!(entries(&ctx).await.len(), 3);

        // The folder first, then the file.
        restore(&ctx.db, Actor::System, None, settings, folder).await.expect("restored");
        restore(&ctx.db, Actor::System, None, settings, file).await.expect("restored");
        assert_eq!(fs::read_to_string(uploads.join("docs/terv.pdf")).expect("read"), "terv");
        // An id that names nothing, or cannot name anything.
        for id in [1, 0, -1, i64::MAX, image + 1] {
            let refused = restore(&ctx.db, Actor::System, None, settings, id).await;
            assert!(
                matches!(refused, Err(TrashError::Library(LibraryError::NotFound))),
                "{id}: {refused:?}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn a_purge_removes_the_item_and_nothing_it_points_at() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        let settings = volume.settings();
        let outside = volume.base().join("outside");
        fs::create_dir(&outside).expect("create");
        fs::write(outside.join("kept.pdf"), "kept").expect("write");
        symlink(&outside, uploads.join("docs/kifelé")).expect("link");
        let folder = delete(
            &ctx.db,
            Actor::System,
            None,
            settings,
            &path("uploads/docs"),
        )
        .await
        .expect("deleted");
        let file = delete(
            &ctx.db,
            Actor::System,
            None,
            settings,
            &path("uploads/a.pdf"),
        )
        .await
        .expect("deleted");
        for id in [folder, file] {
            purge(&ctx.db, Actor::System, None, settings, id)
                .await
                .expect("purged");
        }
        assert_eq!(trash(&volume), BTreeMap::new());
        assert_eq!(fs::read(outside.join("kept.pdf")).expect("read"), b"kept");
        assert_eq!(
            entries(&ctx).await[2..],
            [
                logged(
                    "media_purge",
                    folder,
                    json!({"old_path": "uploads/docs", "new_path": null, "size": null})
                ),
                logged(
                    "media_purge",
                    file,
                    json!({"old_path": "uploads/a.pdf", "new_path": null, "size": 1})
                ),
            ]
        );
        assert!(list(&ctx.db).await.expect("listed").is_empty());
        for id in [folder, file] {
            let refused = restore(&ctx.db, Actor::System, None, settings, id).await;
            assert!(
                matches!(refused, Err(TrashError::Library(LibraryError::NotFound))),
                "{refused:?}"
            );
            let refused = purge(&ctx.db, Actor::System, None, settings, id).await;
            assert!(
                matches!(refused, Err(TrashError::Library(LibraryError::NotFound))),
                "{refused:?}"
            );
        }
        // An id with no item on the volume: an entry whose item is gone.
        let lost = delete(
            &ctx.db,
            Actor::System,
            None,
            settings,
            &path("uploads/README"),
        )
        .await
        .expect("deleted");
        fs::remove_file(settings.trash_dir.join(lost.to_string())).expect("remove by hand");
        let refused = purge(&ctx.db, Actor::System, None, settings, lost).await;
        assert!(
            matches!(refused, Err(TrashError::Library(LibraryError::NotFound))),
            "{refused:?}"
        );
    })
    .await;
}

#[tokio::test]
async fn a_step_without_its_entry_is_undone() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        let settings = volume.settings();
        let restored = delete(
            &ctx.db,
            Actor::System,
            None,
            settings,
            &path("uploads/a.pdf"),
        )
        .await
        .expect("deleted");
        let purged = delete(
            &ctx.db,
            Actor::System,
            None,
            settings,
            &path("uploads/README"),
        )
        .await
        .expect("deleted");
        let before = (tree(&uploads), trash(&volume));
        refuse_commits(&ctx.db).await;

        let refused = delete(
            &ctx.db,
            Actor::System,
            None,
            settings,
            &path("uploads/docs"),
        )
        .await;
        assert!(
            matches!(refused, Err(TrashError::Library(LibraryError::Entry(_)))),
            "{refused:?}"
        );
        let refused = restore(&ctx.db, Actor::System, None, settings, restored).await;
        assert!(
            matches!(refused, Err(TrashError::Library(LibraryError::Entry(_)))),
            "{refused:?}"
        );
        let refused = purge(&ctx.db, Actor::System, None, settings, purged).await;
        assert!(
            matches!(refused, Err(TrashError::Library(LibraryError::Entry(_)))),
            "{refused:?}"
        );
        assert_eq!((tree(&uploads), trash(&volume)), before);
        assert_eq!(entries(&ctx).await.len(), 2);
    })
    .await;
}

#[tokio::test]
async fn a_dropped_request_leaves_the_item_where_it_was() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        let settings = volume.settings();
        let id = delete(
            &ctx.db,
            Actor::System,
            None,
            settings,
            &path("uploads/a.pdf"),
        )
        .await
        .expect("deleted");
        let before = (tree(&uploads), trash(&volume));
        // Each waits for its entry, and is dropped there.
        let lock = lock_entries(&ctx.db).await;
        let docs = path("uploads/docs");
        let mut deleted = Box::pin(delete(&ctx.db, Actor::System, None, settings, &docs));
        run_into_lock(&mut deleted, &lock).await;
        drop(deleted);
        let mut restored = Box::pin(restore(&ctx.db, Actor::System, None, settings, id));
        run_into_lock(&mut restored, &lock).await;
        drop(restored);
        let mut purged = Box::pin(purge(&ctx.db, Actor::System, None, settings, id));
        run_into_lock(&mut purged, &lock).await;
        drop(purged);
        lock.rollback().await.expect("rollback");
        assert_eq!((tree(&uploads), trash(&volume)), before);
        assert_eq!(entries(&ctx).await.len(), 1);
    })
    .await;
}

/// Holds back the inserts into the activity log, not its reads, until the
/// returned transaction ends: a restore reads its item's entries first, so
/// under [`lock_entries`] it would wait before it renames anything, and
/// under this lock it waits for its own entry after the rename. `SHARE`
/// conflicts with an insert's `ROW EXCLUSIVE` and not with a read's
/// `ACCESS SHARE`.
pub(super) async fn lock_inserts(db: &DatabaseConnection) -> DatabaseTransaction {
    let lock = db.begin().await.expect("begin");
    lock.execute_unprepared("LOCK TABLE activity_log IN SHARE MODE")
        .await
        .expect("lock");
    lock
}

/// The top-level items of the trash folder, by their names.
pub(super) fn trash_items(volume: &TempMedia) -> Vec<String> {
    trash(volume)
        .into_keys()
        .filter(|name| !name.contains('/'))
        .collect()
}

/// What another request does to an item while the step that moved it waits
/// for its entry, before the step's guard undoes it. Either way a file of
/// that request's own takes the item's new name, with bytes of its own, so
/// a wrong undo, which would move that file, shows by content.
#[derive(Debug, Clone, Copy)]
enum Meanwhile {
    /// The item is renamed elsewhere, and the other file takes its name.
    MovedOn,
    /// The item is removed, and the other file takes its name: on ext4 and
    /// xfs, which give a freed inode number to the next new file at once,
    /// with the item's number, were the item not held open.
    Replaced,
}

impl Meanwhile {
    /// Both, in turn.
    const ALL: [Self; 2] = [Self::MovedOn, Self::Replaced];

    /// Does it to the entry at `at`, a file or a folder: renames it to
    /// `away` or removes it, and then writes `bytes` at `at`. The new file
    /// is another entry than the item, by device and inode number, whatever
    /// the file system reuses, because the step holds the item open.
    fn act(self, at: &Path, away: &Path, bytes: &str) {
        let item = identity(at);
        match self {
            Self::MovedOn => fs::rename(at, away).expect("move it on"),
            Self::Replaced if at.is_dir() => fs::remove_dir_all(at).expect("remove"),
            Self::Replaced => fs::remove_file(at).expect("remove"),
        }
        fs::write(at, bytes).expect("write another");
        assert_ne!(identity(at), item, "{self:?}");
    }

    /// The bytes of the other request's file in one round, unlike those of
    /// any item and of any other round.
    fn bytes(self, step: &str, item: &str) -> String {
        format!("{step} {item}: {self:?}")
    }
}

/// The items of [`volume`] that each step is tried on: a file and a folder.
const ITEMS: [&str; 2] = ["a.pdf", "docs"];

/// What the guard of a trash step logs when it gives an undo up.
const TRASH_STEP_KEPT: &str = "a media trash step without an activity entry could not be undone";

/// Asserts that `path` holds the item `item` of [`volume`], whole.
fn assert_holds_item(path: &Path, item: &str) {
    let (file, content) = if item == "docs" {
        (path.join("terv.pdf"), "terv")
    } else {
        (path.to_owned(), "a")
    };
    assert_eq!(
        fs::read_to_string(&file).expect("read"),
        content,
        "{}",
        path.display()
    );
}

/// The number of `message` lines in `log`, each of which must be an error
/// with `ESTALE`: an undo that found another entry under the name.
fn given_up(log: &Log, message: &str) -> usize {
    let lines: Vec<_> = log
        .take()
        .into_iter()
        .filter(|(_, line)| line["fields"]["message"] == message)
        .collect();
    for (text, line) in &lines {
        assert_eq!(line["level"], "ERROR", "{text}");
        let error = line["fields"]["error"].as_str().expect("an error");
        assert!(error.contains("os error 116"), "{text}");
    }
    lines.len()
}

#[tokio::test]
async fn an_undone_delete_leaves_what_another_request_put_in_the_items_place() {
    with_app(|_router, ctx| async move {
        let (log, guard) = Log::capture();
        for meanwhile in Meanwhile::ALL {
            for item in ITEMS {
                let (volume, uploads) = volume();
                let settings = volume.settings();
                let target = path(&format!("uploads/{item}"));
                let lock = lock_inserts(&ctx.db).await;
                let mut deleted = Box::pin(delete(&ctx.db, Actor::System, None, settings, &target));
                run_into_lock(&mut deleted, &lock).await;
                let items = trash_items(&volume);
                let [name] = items.as_slice() else {
                    panic!("one item: {items:?}");
                };
                let in_trash = settings.trash_dir.join(name);
                let away = volume.base().join("elvitt");
                let bytes = meanwhile.bytes("delete", item);
                meanwhile.act(&in_trash, &away, &bytes);
                drop(deleted);
                lock.rollback().await.expect("rollback");
                // The other file stays in the trash, and the item's old name
                // stays free.
                assert!(!uploads.join(item).exists(), "{meanwhile:?}: {item}");
                assert_eq!(
                    fs::read_to_string(&in_trash).expect("read"),
                    bytes,
                    "{meanwhile:?}: {item}"
                );
                if let Meanwhile::MovedOn = meanwhile {
                    assert_holds_item(&away, item);
                }
            }
        }
        // Each undo that was given up is logged for the operator.
        drop(guard);
        assert_eq!(given_up(&log, TRASH_STEP_KEPT), 4);
        assert_eq!(entries(&ctx).await, []);
    })
    .await;
}

#[tokio::test]
async fn an_undone_restore_leaves_what_another_request_put_in_the_items_place() {
    with_app(|_router, ctx| async move {
        let (log, guard) = Log::capture();
        for meanwhile in Meanwhile::ALL {
            for item in ITEMS {
                let (volume, uploads) = volume();
                let settings = volume.settings();
                let target = path(&format!("uploads/{item}"));
                let id = delete(&ctx.db, Actor::System, None, settings, &target)
                    .await
                    .expect("deleted");
                let lock = lock_inserts(&ctx.db).await;
                let mut restored = Box::pin(restore(&ctx.db, Actor::System, None, settings, id));
                run_into_lock(&mut restored, &lock).await;
                let back = uploads.join(item);
                assert_holds_item(&back, item);
                let away = volume.base().join("elvitt");
                let bytes = meanwhile.bytes("restore", item);
                meanwhile.act(&back, &away, &bytes);
                drop(restored);
                lock.rollback().await.expect("rollback");
                // The other file keeps the former path, and nothing goes
                // into the trash.
                assert_eq!(
                    fs::read_to_string(&back).expect("read"),
                    bytes,
                    "{meanwhile:?}: {item}"
                );
                assert_eq!(
                    trash_items(&volume),
                    Vec::<String>::new(),
                    "{meanwhile:?}: {item}"
                );
                if let Meanwhile::MovedOn = meanwhile {
                    assert_holds_item(&away, item);
                }
            }
        }
        drop(guard);
        assert_eq!(given_up(&log, TRASH_STEP_KEPT), 4);
        // Only the deletes have their entries.
        assert_eq!(entries(&ctx).await.len(), 4);
    })
    .await;
}

#[tokio::test]
async fn an_undone_purge_leaves_what_another_request_put_in_the_items_place() {
    with_app(|_router, ctx| async move {
        let (log, guard) = Log::capture();
        for meanwhile in Meanwhile::ALL {
            for item in ITEMS {
                let (volume, _uploads) = volume();
                let settings = volume.settings();
                let target = path(&format!("uploads/{item}"));
                let id = delete(&ctx.db, Actor::System, None, settings, &target)
                    .await
                    .expect("deleted");
                let lock = lock_inserts(&ctx.db).await;
                let mut purged = Box::pin(purge(&ctx.db, Actor::System, None, settings, id));
                run_into_lock(&mut purged, &lock).await;
                let purging = format!("{id}.purge");
                assert_eq!(trash_items(&volume), std::slice::from_ref(&purging));
                let at_purging = settings.trash_dir.join(&purging);
                let away = volume.base().join("elvitt");
                let bytes = meanwhile.bytes("purge", item);
                meanwhile.act(&at_purging, &away, &bytes);
                drop(purged);
                lock.rollback().await.expect("rollback");
                // The other file keeps the purging name, and the trash id
                // names nothing on the volume, as after a crash (ADR 0111
                // §2): a restore finds no item.
                assert_eq!(trash_items(&volume), [purging], "{meanwhile:?}: {item}");
                assert_eq!(
                    fs::read_to_string(&at_purging).expect("read"),
                    bytes,
                    "{meanwhile:?}: {item}"
                );
                if let Meanwhile::MovedOn = meanwhile {
                    assert_holds_item(&away, item);
                }
                let refused = restore(&ctx.db, Actor::System, None, settings, id).await;
                assert!(
                    matches!(refused, Err(TrashError::Library(LibraryError::NotFound))),
                    "{refused:?}"
                );
            }
        }
        drop(guard);
        assert_eq!(given_up(&log, TRASH_STEP_KEPT), 4);
        // Only the deletes have their entries.
        assert_eq!(entries(&ctx).await.len(), 4);
    })
    .await;
}

/// What a purge logs when, after its entry has committed, its purging name
/// holds another entry than its item, which stays.
const PURGE_LEFT_ANOTHER: &str = "a purged media trash item could not be removed whole, or its \
                                  purging name holds another entry, which stays; what is there \
                                  keeps the purging name (settings.media.trash_dir)";

/// Once its entry has committed, a purge removes its purging name only while
/// that name holds the item that it took out of reach. Another request
/// replaces the item there, or moves it on, while the purge waits for its
/// entry, and the entry then commits: that request's file, with bytes of its
/// own, keeps the purging name, and an item that was moved on stays whole
/// where it went.
#[tokio::test]
async fn a_kept_purge_removes_only_the_item_that_it_holds() {
    with_app(|_router, ctx| async move {
        let (log, guard) = Log::capture();
        for meanwhile in Meanwhile::ALL {
            for item in ITEMS {
                let (volume, _uploads) = volume();
                let settings = volume.settings();
                let target = path(&format!("uploads/{item}"));
                let id = delete(&ctx.db, Actor::System, None, settings, &target)
                    .await
                    .expect("deleted");
                let lock = lock_inserts(&ctx.db).await;
                let mut purged = Box::pin(purge(&ctx.db, Actor::System, None, settings, id));
                run_into_lock(&mut purged, &lock).await;
                let purging = format!("{id}.purge");
                let at_purging = settings.trash_dir.join(&purging);
                let away = volume.base().join("elvitt");
                let bytes = meanwhile.bytes("kept purge", item);
                meanwhile.act(&at_purging, &away, &bytes);
                lock.rollback().await.expect("rollback");
                purged.await.expect("purged");
                assert_eq!(
                    trash_items(&volume),
                    std::slice::from_ref(&purging),
                    "{meanwhile:?}: {item}"
                );
                assert_eq!(
                    fs::read_to_string(&at_purging).expect("read"),
                    bytes,
                    "{meanwhile:?}: {item}"
                );
                if let Meanwhile::MovedOn = meanwhile {
                    assert_holds_item(&away, item);
                }
            }
        }
        drop(guard);
        assert_eq!(given_up(&log, PURGE_LEFT_ANOTHER), 4);
        // Every delete and every purge has its entry.
        let actions: Vec<_> = entries(&ctx)
            .await
            .into_iter()
            .map(|(action, ..)| action)
            .collect();
        assert_eq!(actions, ["media_delete", "media_purge"].repeat(4));
    })
    .await;
}

/// The file that „Csere” replaced waits in the trash while the upload waits
/// for its entries. When another request takes it from there and puts a
/// file of its own in its place, the upload's undo cannot bring the old
/// file back: it leaves both files where they are, the new upload too,
/// rather than move the other request's file or leave the path empty.
#[tokio::test]
async fn an_undone_replacement_leaves_what_another_request_put_in_the_old_files_place() {
    with_app(|_router, ctx| async move {
        let (log, guard) = Log::capture();
        let gate = UploadGate::new();
        let images = IMAGES;
        let old = b"%PDF-1.7 old".to_vec();
        let new = b"%PDF-1.7 new, longer".to_vec();
        for meanwhile in Meanwhile::ALL {
            let volume = TempMedia::new();
            let settings = volume.settings();
            let uploads = settings.root.join("uploads");
            replace(&ctx, &volume, "terv.pdf", &old).await;
            let file = FileName::parse("terv.pdf").expect("a name");
            let received = receive_file(settings, &images, &file, chunks(&new))
                .await
                .expect("received");
            let lock = lock_inserts(&ctx.db).await;
            let mut stored = Box::pin(store_file(
                &ctx.db,
                Uploader {
                    actor: Actor::System,
                    request_id: None,
                },
                received,
                Target {
                    folder: UploadsPath::root(),
                    missing_folder: MissingFolder::Refuse,
                    name: file,
                    on_conflict: OnConflict::Replace,
                },
                settings,
                &images,
                &gate,
            ));
            run_into_lock(&mut stored, &lock).await;
            let items = trash_items(&volume);
            let [name] = items.as_slice() else {
                panic!("one item: {items:?}");
            };
            let in_trash = settings.trash_dir.join(name);
            assert_eq!(fs::read(&in_trash).expect("read"), old);
            let away = volume.base().join("elvitt");
            let bytes = meanwhile.bytes("replace", "terv.pdf");
            meanwhile.act(&in_trash, &away, &bytes);
            drop(stored);
            lock.rollback().await.expect("rollback");
            assert_eq!(
                fs::read(uploads.join("terv.pdf")).expect("read"),
                new,
                "{meanwhile:?}"
            );
            assert_eq!(
                fs::read_to_string(&in_trash).expect("read"),
                bytes,
                "{meanwhile:?}"
            );
            if let Meanwhile::MovedOn = meanwhile {
                assert_eq!(fs::read(&away).expect("read"), old);
            }
            assert_eq!(TempMedia::files(&settings.tmp_dir), Vec::<PathBuf>::new());
        }
        drop(guard);
        assert_eq!(
            given_up(
                &log,
                "an upload without an activity entry could not be undone"
            ),
            2
        );
        // Only the first upload of each round has its entry.
        assert_eq!(entries(&ctx).await.len(), 2);
    })
    .await;
}

/// Each step holds its item as a place only (`O_PATH`), and a named pipe
/// opened to be read would wait for a writer that never comes: a pipe at a
/// path to delete, or in an item's place in the trash, is no item, and each
/// step answers at once that it is not there.
#[tokio::test]
async fn a_named_pipe_is_no_item_and_holds_nothing_up() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        let settings = volume.settings();
        let mkfifo = |path: &Path| {
            at::mknodat(at::CWD, path, FileType::Fifo, Mode::from_raw_mode(0o644), 0)
                .expect("mkfifo");
        };
        let pipe = uploads.join("cső.pdf");
        mkfifo(&pipe);
        let refused = delete_refused(&volume, "uploads/cső.pdf").await;
        assert!(
            matches!(refused, TrashError::Library(LibraryError::NotFound)),
            "{refused:?}"
        );
        let id = delete(
            &ctx.db,
            Actor::System,
            None,
            settings,
            &path("uploads/a.pdf"),
        )
        .await
        .expect("deleted");
        let in_trash = settings.trash_dir.join(id.to_string());
        fs::remove_file(&in_trash).expect("remove by hand");
        mkfifo(&in_trash);
        for refused in [
            restore(&ctx.db, Actor::System, None, settings, id)
                .await
                .map(|_| ()),
            purge(&ctx.db, Actor::System, None, settings, id).await,
        ] {
            assert!(
                matches!(refused, Err(TrashError::Library(LibraryError::NotFound))),
                "{refused:?}"
            );
        }
        for pipe in [&pipe, &in_trash] {
            let kind = fs::symlink_metadata(pipe).expect("stat").file_type();
            assert!(kind.is_fifo(), "{}: {kind:?}", pipe.display());
        }
        assert!(!uploads.join("a.pdf").exists());
        // The trash's names only: `trash_items` reads every file, and the
        // read of a named pipe would wait for a writer.
        let names: Vec<String> = fs::read_dir(&settings.trash_dir)
            .expect("read the trash")
            .map(|item| {
                item.expect("an entry")
                    .file_name()
                    .into_string()
                    .expect("a name")
            })
            .collect();
        assert_eq!(names, [id.to_string()]);
        assert_eq!(entries(&ctx).await.len(), 1);
    })
    .await;
}

#[tokio::test]
async fn of_two_steps_on_one_item_exactly_one_takes_it() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        let settings = volume.settings();
        let gone =
            |error: &TrashError| matches!(error, TrashError::Library(LibraryError::NotFound));
        for round in 0..10 {
            let id = delete(
                &ctx.db,
                Actor::System,
                None,
                settings,
                &path("uploads/a.pdf"),
            )
            .await
            .expect("deleted");
            let (first, second) = tokio::join!(
                restore(&ctx.db, Actor::System, None, settings, id),
                restore(&ctx.db, Actor::System, None, settings, id),
            );
            let wins = [first.is_ok(), second.is_ok()];
            assert_eq!(wins.iter().filter(|won| **won).count(), 1, "round {round}");
            for result in [&first, &second] {
                if let Err(error) = result {
                    assert!(gone(error), "{error:?}");
                }
            }
            assert_eq!(
                fs::read_to_string(uploads.join("a.pdf")).expect("read"),
                "a"
            );

            // A restore and a purge.
            let id = delete(
                &ctx.db,
                Actor::System,
                None,
                settings,
                &path("uploads/a.pdf"),
            )
            .await
            .expect("deleted");
            let (restored, purged) = tokio::join!(
                restore(&ctx.db, Actor::System, None, settings, id),
                purge(&ctx.db, Actor::System, None, settings, id),
            );
            assert_ne!(restored.is_ok(), purged.is_ok(), "round {round}");
            if let Err(error) = &restored {
                assert!(gone(error), "{error:?}");
                fs::write(uploads.join("a.pdf"), "a").expect("write it again");
            }
            if let Err(error) = &purged {
                assert!(gone(error), "{error:?}");
            }
            assert_eq!(trash(&volume), BTreeMap::new(), "round {round}");
        }
        // One entry per step that was taken: per round a delete and a
        // restore, then a delete and a restore or a purge.
        let logged = entries(&ctx).await;
        assert_eq!(logged.len(), 40);
    })
    .await;
}

/// Uploads `content` as the PDF `uploads/name`, replacing what has the name.
async fn replace(ctx: &AppContext, volume: &TempMedia, name: &str, content: &[u8]) -> Option<i64> {
    let file = FileName::parse(name).expect(name);
    let received = receive_file(volume.settings(), &IMAGES, &file, chunks(content))
        .await
        .expect("received");
    let stored = store_file(
        &ctx.db,
        Uploader {
            actor: Actor::System,
            request_id: None,
        },
        received,
        Target {
            folder: UploadsPath::root(),
            missing_folder: MissingFolder::Refuse,
            name: file,
            on_conflict: OnConflict::Replace,
        },
        volume.settings(),
        &IMAGES,
        &UploadGate::new(),
    )
    .await
    .expect("stored");
    assert_eq!(stored.replaced, stored.trashed.is_some());
    stored.trashed
}

#[tokio::test]
async fn a_replaced_file_goes_to_the_trash_and_comes_back_once_its_name_is_free() {
    with_app(|_router, ctx| async move {
        let volume = TempMedia::new();
        let uploads = volume.settings().root.join("uploads");
        let old = b"%PDF-1.7 old".to_vec();
        let new = b"%PDF-1.7 new, longer".to_vec();
        assert_eq!(replace(&ctx, &volume, "terv.pdf", &old).await, None);
        let id = replace(&ctx, &volume, "terv.pdf", &new)
            .await
            .expect("the old file went to the trash");
        assert_eq!(fs::read(uploads.join("terv.pdf")).expect("read"), new);
        assert_eq!(
            fs::read(volume.settings().trash_dir.join(id.to_string())).expect("read"),
            old
        );
        assert_eq!(TempMedia::files(&volume.settings().tmp_dir), Vec::<std::path::PathBuf>::new());
        // The delete comes before the upload, on one transaction.
        let logged = entries(&ctx).await;
        assert_eq!(
            logged[1..],
            [
                logged_delete(id, old.len()),
                (
                    "media_upload".to_owned(),
                    None,
                    None,
                    json!({"old_path": "uploads/terv.pdf", "new_path": "uploads/terv.pdf", "size": new.len()})
                ),
            ]
        );
        // The new file has the name: the old one waits.
        let refused = restore(&ctx.db, Actor::System, None, volume.settings(), id).await;
        assert!(matches!(refused, Err(TrashError::PathTaken { .. })), "{refused:?}");
        let newer = delete(&ctx.db, Actor::System, None, volume.settings(), &path("uploads/terv.pdf"))
            .await
            .expect("deleted");
        restore(&ctx.db, Actor::System, None, volume.settings(), id)
            .await
            .expect("restored");
        assert_eq!(fs::read(uploads.join("terv.pdf")).expect("read"), old);
        assert_eq!(find_trashed_path(&ctx.db, newer).await.expect("read").map(|item| item.size), Some(Some(new.len() as u64)));
    })
    .await;
}

/// The `media_delete` entry of the file `uploads/terv.pdf` of `size` bytes.
fn logged_delete(id: i64, size: usize) -> Logged {
    logged(
        "media_delete",
        id,
        json!({"old_path": "uploads/terv.pdf", "new_path": null, "size": size}),
    )
}

#[tokio::test]
async fn a_replacement_without_its_entries_brings_the_old_file_back() {
    with_app(|_router, ctx| async move {
        let volume = TempMedia::new();
        let uploads = volume.settings().root.join("uploads");
        let old = b"%PDF-1.7 old".to_vec();
        replace(&ctx, &volume, "terv.pdf", &old).await;
        refuse_commits(&ctx.db).await;
        let file = FileName::parse("terv.pdf").expect("a name");
        let received = receive_file(volume.settings(), &IMAGES, &file, chunks(b"%PDF-1.7 new"))
            .await
            .expect("received");
        let failed = store_file(
            &ctx.db,
            Uploader {
                actor: Actor::System,
                request_id: None,
            },
            received,
            Target {
                folder: UploadsPath::root(),
                missing_folder: MissingFolder::Refuse,
                name: file,
                on_conflict: OnConflict::Replace,
            },
            volume.settings(),
            &IMAGES,
            &UploadGate::new(),
        )
        .await;
        assert!(failed.is_err(), "{failed:?}");
        assert_eq!(fs::read(uploads.join("terv.pdf")).expect("read"), old);
        assert_eq!(trash(&volume), BTreeMap::new());
        assert_eq!(
            TempMedia::files(&volume.settings().tmp_dir),
            Vec::<std::path::PathBuf>::new()
        );
        assert_eq!(entries(&ctx).await.len(), 1);
    })
    .await;
}
