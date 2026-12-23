//! The records that name a file of the media library
//! (`src/models/media_library/references.rs`, ADR 0015 §5, ADR 0111 §1, §4;
//! research: DECISIONS R68 (D314), R70 (D332); parity FILE-01, NEW-05): a
//! Diáktoll issue's PDF and cover and a partner banner's image, live or in
//! the trash, keep their file, and a folder that holds it, from a rename, a
//! move, a delete and a permanent delete, and the link of a menu item, a
//! notice or a partner banner and an event's description only show in the
//! list (R81 (D366)). The bodies of posts and pages are in
//! `media_library_relocate.rs`. A step asks for the records between its
//! first look at the volume and its rename, so another request can change
//! the volume meanwhile: the last tests hold that query back with a lock on
//! `banners`. Every test has a volume of its own.

use std::{fs, os::unix::fs::symlink, path::PathBuf};

use backend3::{
    domain::{
        activity::Actor,
        media_paths::{FolderName, UploadsPath},
    },
    models::{
        activity_log,
        media_library::{
            LibraryError,
            references::{InUse, Keeper, Reference, ReferenceTable, references_of},
            relocate::{RelocateError, move_entry, rename},
            trash::{TrashError, delete, list, purge},
        },
    },
    settings::MediaSettings,
};
use loco_rs::app::AppContext;
use sea_orm::{
    ConnectionTrait as _, DatabaseTransaction, EntityTrait as _, PaginatorTrait as _, Statement,
    TransactionTrait as _,
};

use super::{
    media_library_relocate::{tree, volume},
    media_library_upload::run_into_table_lock,
};
use crate::support::{TempMedia, with_app};

/// The checked path `text`.
fn path(text: &str) -> UploadsPath {
    UploadsPath::parse(text).expect(text)
}

/// [`volume`], with a PDF, `uploads/diaktoll/régi/szám.pdf`, and an image,
/// `uploads/logók/a_b.png`, beside its files.
fn volume_with_named_files() -> (TempMedia, PathBuf) {
    let (volume, uploads) = volume();
    for (folder, file) in [("diaktoll/régi", "szám.pdf"), ("logók", "a_b.png")] {
        fs::create_dir_all(uploads.join(folder)).expect("create");
        fs::write(uploads.join(folder).join(file), file).expect("write");
    }
    (volume, uploads)
}

/// Runs `sql`, an `INSERT … RETURNING id`, and returns the id.
async fn insert(ctx: &AppContext, sql: &str) -> i64 {
    ctx.db
        .query_one_raw(Statement::from_string(ctx.db.get_database_backend(), sql))
        .await
        .expect(sql)
        .expect("a row")
        .try_get::<i64>("", "id")
        .expect("an id")
}

/// Runs `sql`.
async fn run(ctx: &AppContext, sql: &str) {
    ctx.db.execute_unprepared(sql).await.expect(sql);
}

/// The SQL of a `deleted_at`.
const fn deleted_at(trashed: bool) -> &'static str {
    if trashed { "CURRENT_TIMESTAMP" } else { "NULL" }
}

/// Stores an invented issue of 2026-12-14 and returns its id.
pub(super) async fn issue(
    ctx: &AppContext,
    title: &str,
    pdf: &str,
    cover: &str,
    trashed: bool,
) -> i64 {
    let deleted = deleted_at(trashed);
    insert(
        ctx,
        &format!(
            "INSERT INTO diaktoll_issues (title, date, pdf, cover_image, deleted_at) VALUES \
             ('{title}', '2026-12-14 00:00:00 Europe/Budapest', '{pdf}', NULLIF('{cover}', ''), \
             {deleted}) RETURNING id"
        ),
    )
    .await
}

/// Stores an invented banner at the 0-based `position` and returns its id.
pub(super) async fn banner(
    ctx: &AppContext,
    alt: &str,
    image: &str,
    position: i32,
    trashed: bool,
) -> i64 {
    let deleted = deleted_at(trashed);
    insert(
        ctx,
        &format!(
            "INSERT INTO banners (image, alt, link, position, deleted_at) VALUES \
             ('{image}', '{alt}', '/', {position}, {deleted}) RETURNING id"
        ),
    )
    .await
}

/// Stores an invented menu item with `link` and returns its id.
async fn menu_item(ctx: &AppContext, name: &str, link: &str, place: i32, trashed: bool) -> i64 {
    let kind = if link.starts_with('/') {
        "internal_link"
    } else {
        "external_link"
    };
    let deleted = deleted_at(trashed);
    insert(
        ctx,
        &format!(
            "INSERT INTO menu_items (name, kind, link, position, deleted_at) VALUES \
             ('{name}', '{kind}', '{link}', {place}, {deleted}) RETURNING id"
        ),
    )
    .await
}

/// Stores an invented notice with `link` and returns its id.
async fn notice(ctx: &AppContext, message: &str, link: &str, trashed: bool) -> i64 {
    let deleted = deleted_at(trashed);
    insert(
        ctx,
        &format!(
            "INSERT INTO notices (message, link, priority, deleted_at) VALUES \
             ('{message}', '{link}', 'low', {deleted}) RETURNING id"
        ),
    )
    .await
}

/// Stores an invented banner of another image, at the 0-based `position`,
/// with `link` behind it, and returns its id.
async fn linked_banner(
    ctx: &AppContext,
    alt: &str,
    link: &str,
    position: i32,
    trashed: bool,
) -> i64 {
    let id = banner(ctx, alt, "uploads/partnerek/más.png", position, trashed).await;
    run(
        ctx,
        &format!("UPDATE banners SET link = '{link}' WHERE id = {id}"),
    )
    .await;
    id
}

/// Stores an invented event of 2026-12-14 with `description` and returns its
/// id.
async fn event(ctx: &AppContext, title: &str, description: &str, trashed: bool) -> i64 {
    let deleted = deleted_at(trashed);
    insert(
        ctx,
        &format!(
            "INSERT INTO events (title, description, color, starts_at, ends_at, deleted_at) VALUES \
             ('{title}', '{description}', '#1e88e5', '2026-12-14 08:00:00 Europe/Budapest', \
             '2026-12-14 09:00:00 Europe/Budapest', {deleted}) RETURNING id"
        ),
    )
    .await
}

/// Stores one record of every kind that only links to the file at `address`,
/// live and in the trash: a menu item, a notice, a partner banner by the link
/// behind it and an event. The menu item and the banner get the 0-based
/// `position`, which no other live one may have.
pub(super) async fn linking_records(ctx: &AppContext, address: &str, position: i32) {
    for trashed in [false, true] {
        menu_item(ctx, "Logó", address, position, trashed).await;
        notice(ctx, "Megjelent a logó", address, trashed).await;
        linked_banner(ctx, "Minta Bt.", address, position, trashed).await;
        event(ctx, "Logópályázat", &format!("A logó: {address}."), trashed).await;
    }
}

/// Checks that a rename, a move and a delete of `target` are each refused
/// for the records of the kind `keeper` that `labels` name, and change
/// nothing: no entry of the volume, no trash, no activity entry.
async fn assert_stays(
    ctx: &AppContext,
    volume: &TempMedia,
    target: &str,
    keeper: Keeper,
    (ids, labels): (&[i64], &[&str]),
) {
    let settings = volume.settings();
    let before = tree(&settings.root);
    // A file keeps its extension, which is checked before the records.
    let new_name = match target.rsplit_once('.') {
        Some((_, extension)) => format!("új.{extension}"),
        None => "új".to_owned(),
    };
    let new_name = FolderName::parse(&new_name).expect("a name");
    let renamed = rename(
        &ctx.db,
        Actor::System,
        None,
        settings,
        &path(target),
        &new_name,
    )
    .await;
    let moved = move_entry(
        &ctx.db,
        Actor::System,
        None,
        settings,
        &path(target),
        &path("uploads/üres"),
    )
    .await;
    let deleted = delete(&ctx.db, Actor::System, None, settings, &path(target)).await;
    let refusals: Vec<InUse> = [renamed, moved]
        .into_iter()
        .map(|step| match step {
            Err(RelocateError::InUse(records)) => records,
            other => panic!("{target}: {other:?}"),
        })
        .chain([match deleted {
            Err(TrashError::InUse(records)) => records,
            other => panic!("{target}: {other:?}"),
        }])
        .collect();
    for refused in refusals {
        assert_eq!(refused.keeper, keeper, "{target}");
        assert_eq!(refused.ids, ids, "{target}");
        assert_eq!(refused.records.names, labels, "{target}");
        assert_eq!(
            refused.records.total,
            i64::try_from(labels.len()).expect("few")
        );
    }
    assert_eq!(tree(&settings.root), before, "{target}");
    assert_eq!(list(&ctx.db).await.expect("list").len(), 0, "{target}");
    let entries = activity_log::Entity::find().count(&ctx.db).await;
    assert_eq!(entries.expect("count"), 0, "{target}");
}

#[tokio::test]
async fn an_issues_pdf_and_cover_stay_where_they_are_with_their_folders() {
    with_app(|_router, ctx| async move {
        let (volume, _uploads) = volume_with_named_files();
        let keeper = Keeper::DiaktollIssue;
        let label = "2026. 12. 14. „Téli szám”";
        let (pdf, elsewhere) = (
            "uploads/diaktoll/régi/szám.pdf",
            "uploads/diaktoll/másik.pdf",
        );
        for trashed in [false, true] {
            let id = issue(&ctx, "Téli szám", pdf, "", trashed).await;
            for target in [pdf, "uploads/diaktoll/régi"] {
                assert_stays(&ctx, &volume, target, keeper, (&[id], &[label])).await;
            }
            run(&ctx, "DELETE FROM diaktoll_issues").await;
            // The cover may lie anywhere in the library.
            let cover = "uploads/logók/a_b.png";
            let id = issue(&ctx, "Téli szám", elsewhere, cover, trashed).await;
            for target in [cover, "uploads/logók"] {
                assert_stays(&ctx, &volume, target, keeper, (&[id], &[label])).await;
            }
            run(&ctx, "DELETE FROM diaktoll_issues").await;
        }
    })
    .await;
}

#[tokio::test]
async fn a_banners_image_stays_where_it_is_with_its_folder() {
    with_app(|_router, ctx| async move {
        let (volume, _uploads) = volume_with_named_files();
        let (keeper, image) = (Keeper::Banner, "uploads/logók/a_b.png");
        let live = banner(&ctx, "Példa Kft.", image, 1, false).await;
        // A trashed one keeps a position that a live one may have by now.
        let trashed = banner(&ctx, "Minta Bt.", image, 1, true).await;
        for target in [image, "uploads/logók"] {
            let labels = ["2. „Példa Kft.”", "„Minta Bt.”"];
            assert_stays(&ctx, &volume, target, keeper, (&[live, trashed], &labels)).await;
        }
        // An issue that names the file too is answered first.
        let cover = issue(&ctx, "Szám", "uploads/diaktoll/a.pdf", image, false).await;
        let label = "2026. 12. 14. „Szám”";
        let issues = Keeper::DiaktollIssue;
        assert_stays(&ctx, &volume, image, issues, (&[cover], &[label])).await;
        run(
            &ctx,
            "DELETE FROM diaktoll_issues; DELETE FROM banners WHERE deleted_at IS NULL",
        )
        .await;
        assert_stays(&ctx, &volume, image, keeper, (&[trashed], &["„Minta Bt.”"])).await;
    })
    .await;
}

#[tokio::test]
async fn records_of_other_files_and_every_kind_of_link_refuse_nothing() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume_with_named_files();
        let settings = volume.settings();
        // `_` is no wildcard, and a name that only starts alike is another
        // file's or folder's.
        for (place, image) in [
            "uploads/logók/aXb.png",
            "uploads/logók/a_b.png2",
            "uploads/logók2/a_b.png",
            "uploads/logó",
        ]
        .into_iter()
        .enumerate()
        {
            let place = i32::try_from(place).expect("few");
            banner(&ctx, "Másik", image, place, false).await;
        }
        // Every link names the entry at each of its places below.
        for (address, place) in [
            ("logók/a_b.png", 10),
            ("logók/c.png", 11),
            ("üres/c.png", 12),
        ] {
            linking_records(&ctx, &format!("/storage/uploads/{address}"), place).await;
        }
        let named = async |target: &str| {
            references_of(&ctx.db, settings, &path(target))
                .await
                .expect("read")
        };
        let renamed = rename(
            &ctx.db,
            Actor::System,
            None,
            settings,
            &path("uploads/logók/a_b.png"),
            &FolderName::parse("c.png").expect("a name"),
        )
        .await
        .expect("renamed");
        assert_eq!(renamed.path.as_str(), "uploads/logók/c.png");
        assert_eq!(named("uploads/logók/c.png").await.len(), 8);
        let moved = move_entry(
            &ctx.db,
            Actor::System,
            None,
            settings,
            &path("uploads/logók/c.png"),
            &path("uploads/üres"),
        )
        .await
        .expect("moved");
        assert_eq!(moved.path.as_str(), "uploads/üres/c.png");
        // The folder whole: a link to a file in it refuses nothing either.
        assert_eq!(named("uploads/üres").await.len(), 8);
        let folder = delete(
            &ctx.db,
            Actor::System,
            None,
            settings,
            &path("uploads/üres"),
        )
        .await
        .expect("deleted");
        assert!(!uploads.join("üres").exists());
        purge(&ctx.db, Actor::System, None, settings, folder)
            .await
            .expect("purged");
    })
    .await;
}

/// Why the item `id` was not deleted for good.
async fn purge_refused(ctx: &AppContext, settings: &MediaSettings, id: i64) -> InUse {
    match purge(&ctx.db, Actor::System, None, settings, id).await {
        Err(TrashError::InUse(records)) => records,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn an_item_that_a_record_still_needs_is_not_deleted_for_good() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume_with_named_files();
        let settings = volume.settings();
        let trash = |target: &'static str| {
            let db = &ctx.db;
            async move {
                delete(db, Actor::System, None, settings, &path(target))
                    .await
                    .expect(target)
            }
        };
        // Saved after the delete, as a banner whose image is missing may be.
        let folder = trash("uploads/logók").await;
        let image = "uploads/logók/a_b.png";
        let needs = banner(&ctx, "Példa Kft.", image, 0, false).await;
        let refused = purge_refused(&ctx, settings, folder).await;
        assert_eq!(
            (refused.keeper, &refused.ids[..], refused.records.total),
            (Keeper::Banner, &[needs][..], 1)
        );
        assert_eq!(refused.records.names, ["1. „Példa Kft.”"]);
        let item = settings.trash_dir.join(folder.to_string());
        assert!(item.join("a_b.png").is_file(), "the item is whole");
        // In the trash it needs the file still, for its restore; and a new
        // folder without the file does not serve it.
        run(&ctx, "UPDATE banners SET deleted_at = CURRENT_TIMESTAMP").await;
        fs::create_dir(uploads.join("logók")).expect("create");
        let refused = purge_refused(&ctx, settings, folder).await;
        assert_eq!(refused.records.names, ["„Példa Kft.”"]);
        // Once the library has the file at that path again, the record shows
        // that one, and the item is nobody's.
        fs::write(uploads.join("logók/a_b.png"), "új").expect("write");
        purge(&ctx.db, Actor::System, None, settings, folder)
            .await
            .expect("purged");
        assert!(!item.exists());

        // An issue whose PDF is live, but whose cover is in the trash.
        run(&ctx, "DELETE FROM banners").await;
        let cover = trash(image).await;
        let pdf = "uploads/diaktoll/régi/szám.pdf";
        issue(&ctx, "Téli szám", pdf, image, false).await;
        let refused = purge_refused(&ctx, settings, cover).await;
        assert_eq!(refused.keeper, Keeper::DiaktollIssue);
        assert_eq!(refused.records.names, ["2026. 12. 14. „Téli szám”"]);
        run(&ctx, "UPDATE diaktoll_issues SET cover_image = NULL").await;
        // What only links to it refuses nothing.
        linking_records(&ctx, "/storage/uploads/logók/a_b.png", 0).await;
        purge(&ctx.db, Actor::System, None, settings, cover)
            .await
            .expect("purged");
    })
    .await;
}

#[tokio::test]
async fn an_issue_needs_an_item_only_for_its_files_that_the_item_holds() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume_with_named_files();
        let settings = volume.settings();
        let trash = |target: &'static str| {
            let db = &ctx.db;
            async move {
                delete(db, Actor::System, None, settings, &path(target))
                    .await
                    .expect(target)
            }
        };
        // The cover has a new file at its path, and the issue's PDF, at a
        // path that is none of the item's, is missing: the old cover goes.
        let cover = "uploads/logók/a_b.png";
        let old = trash(cover).await;
        fs::write(uploads.join("logók/a_b.png"), "új").expect("write");
        issue(
            &ctx,
            "Téli szám",
            "uploads/diaktoll/nincs.pdf",
            cover,
            false,
        )
        .await;
        purge(&ctx.db, Actor::System, None, settings, old)
            .await
            .expect("purged");

        // A folder that holds both files of an issue: it is named once.
        run(&ctx, "DELETE FROM diaktoll_issues").await;
        let pdf = "uploads/diaktoll/régi/szám.pdf";
        let cover = "uploads/diaktoll/régi/borító.png";
        fs::write(uploads.join("diaktoll/régi/borító.png"), "borító").expect("write");
        let folder = trash("uploads/diaktoll/régi").await;
        let both = issue(&ctx, "Téli szám", pdf, cover, false).await;
        let refused = purge_refused(&ctx, settings, folder).await;
        assert_eq!(refused.keeper, Keeper::DiaktollIssue);
        assert_eq!((&refused.ids[..], refused.records.total), (&[both][..], 1));
        assert_eq!(refused.records.names, ["2026. 12. 14. „Téli szám”"]);
        // One of them at its path again is not enough.
        fs::create_dir(uploads.join("diaktoll/régi")).expect("create");
        fs::write(uploads.join("diaktoll/régi/szám.pdf"), "új").expect("write");
        let refused = purge_refused(&ctx, settings, folder).await;
        assert_eq!((&refused.ids[..], refused.records.total), (&[both][..], 1));
    })
    .await;
}

/// A trashed folder is kept only for a file that it holds: the former path
/// alone would keep it for a file that was deleted before it, whose own item
/// has it.
#[tokio::test]
async fn a_trashed_folder_is_not_kept_for_a_file_that_it_never_held() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume_with_named_files();
        let settings = volume.settings();
        let trash = |target: &'static str| {
            let db = &ctx.db;
            async move {
                delete(db, Actor::System, None, settings, &path(target))
                    .await
                    .expect(target)
            }
        };
        let file = trash("uploads/logók/a_b.png").await;
        // What lies at the names on the way in the folder is no such file:
        // a link to one, a folder and a file above it.
        let logos = uploads.join("logók");
        symlink("../a.pdf", logos.join("link.png")).expect("link");
        fs::create_dir(logos.join("mappa.png")).expect("create");
        fs::write(logos.join("fájl"), "fájl").expect("write");
        let folder = trash("uploads/logók").await;
        for (place, image) in ["a_b.png", "link.png", "mappa.png", "fájl/a.png"]
            .into_iter()
            .enumerate()
        {
            let place = i32::try_from(place).expect("few");
            banner(
                &ctx,
                "Példa Kft.",
                &format!("uploads/logók/{image}"),
                place,
                false,
            )
            .await;
        }
        let refused = purge_refused(&ctx, settings, file).await;
        assert_eq!((refused.keeper, refused.records.total), (Keeper::Banner, 1));
        assert_eq!(refused.records.names, ["1. „Példa Kft.”"]);
        purge(&ctx.db, Actor::System, None, settings, folder)
            .await
            .expect("purged");
    })
    .await;
}

/// A listed row whose item is gone, as after a removal by hand, is answered
/// as gone (ADR 0111 §2): no record has to change for it.
#[tokio::test]
async fn an_item_that_is_gone_is_not_found_whatever_a_record_names() {
    with_app(|_router, ctx| async move {
        let (volume, _uploads) = volume_with_named_files();
        let settings = volume.settings();
        let image = "uploads/logók/a_b.png";
        let id = delete(&ctx.db, Actor::System, None, settings, &path(image))
            .await
            .expect("deleted");
        banner(&ctx, "Példa Kft.", image, 0, false).await;
        fs::remove_file(settings.trash_dir.join(id.to_string())).expect("remove");
        let refused = purge(&ctx.db, Actor::System, None, settings, id).await;
        assert!(
            matches!(refused, Err(TrashError::Library(LibraryError::NotFound))),
            "{refused:?}"
        );
        assert_eq!(list(&ctx.db).await.expect("list").len(), 1);
    })
    .await;
}

/// Holds back every read of the banners, and so a step between its first
/// look at the volume and its rename, until the returned transaction ends.
async fn lock_banners(ctx: &AppContext) -> DatabaseTransaction {
    let lock = ctx.db.begin().await.expect("begin");
    lock.execute_unprepared("LOCK TABLE banners IN ACCESS EXCLUSIVE MODE")
        .await
        .expect("lock");
    lock
}

/// While a step reads the records, another request takes its entry away and
/// puts a file of its own in its place, as „Csere” does: the step answers
/// that its entry is gone, and the other file stays where it is.
#[tokio::test]
async fn a_step_leaves_a_file_that_took_its_entrys_place_during_the_check() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        let settings = volume.settings();
        let (target, new_name) = (
            path("uploads/a.pdf"),
            FolderName::parse("b.pdf").expect("a name"),
        );
        let folder = path("uploads/üres");
        let replace = |at: PathBuf| {
            fs::rename(&at, volume.base().join("elvitt")).expect("take it away");
            fs::write(&at, "más").expect("write another");
        };

        let lock = lock_banners(&ctx).await;
        let mut renamed = Box::pin(rename(
            &ctx.db,
            Actor::System,
            None,
            settings,
            &target,
            &new_name,
        ));
        run_into_table_lock(&mut renamed, &lock, "banners").await;
        replace(uploads.join("a.pdf"));
        lock.rollback().await.expect("rollback");
        let refused = renamed.await;
        assert!(
            matches!(refused, Err(RelocateError::Library(LibraryError::NotFound))),
            "{refused:?}"
        );

        let lock = lock_banners(&ctx).await;
        let mut moved = Box::pin(move_entry(
            &ctx.db,
            Actor::System,
            None,
            settings,
            &target,
            &folder,
        ));
        run_into_table_lock(&mut moved, &lock, "banners").await;
        replace(uploads.join("a.pdf"));
        lock.rollback().await.expect("rollback");
        let refused = moved.await;
        assert!(
            matches!(refused, Err(RelocateError::Library(LibraryError::NotFound))),
            "{refused:?}"
        );

        let lock = lock_banners(&ctx).await;
        let mut deleted = Box::pin(delete(&ctx.db, Actor::System, None, settings, &target));
        run_into_table_lock(&mut deleted, &lock, "banners").await;
        replace(uploads.join("a.pdf"));
        lock.rollback().await.expect("rollback");
        let refused = deleted.await;
        assert!(
            matches!(refused, Err(TrashError::Library(LibraryError::NotFound))),
            "{refused:?}"
        );
        assert_eq!(
            fs::read_to_string(uploads.join("a.pdf")).expect("read"),
            "más"
        );
        assert_eq!(list(&ctx.db).await.expect("list").len(), 0);

        // The item of a purge, likewise.
        let id = delete(&ctx.db, Actor::System, None, settings, &target)
            .await
            .expect("deleted");
        let item = settings.trash_dir.join(id.to_string());
        let lock = lock_banners(&ctx).await;
        let mut purged = Box::pin(purge(&ctx.db, Actor::System, None, settings, id));
        run_into_table_lock(&mut purged, &lock, "banners").await;
        replace(item.clone());
        lock.rollback().await.expect("rollback");
        let refused = purged.await;
        assert!(
            matches!(refused, Err(TrashError::Library(LibraryError::NotFound))),
            "{refused:?}"
        );
        assert_eq!(fs::read_to_string(&item).expect("read"), "más");
        let entries = activity_log::Entity::find().count(&ctx.db).await;
        assert_eq!(entries.expect("count"), 1, "only the last delete's");
    })
    .await;
}

/// A name of the other Unicode form that appears while the step reads the
/// records is found all the same: the new name is looked up again before the
/// rename, which would take it for another name.
#[tokio::test]
async fn a_twin_name_that_appears_during_the_check_is_taken() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        let settings = volume.settings();
        let target = path("uploads/a.pdf");
        let new_name = FolderName::parse("k\u{e9}p.pdf").expect("a name");
        let lock = lock_banners(&ctx).await;
        let mut renamed = Box::pin(rename(
            &ctx.db,
            Actor::System,
            None,
            settings,
            &target,
            &new_name,
        ));
        run_into_table_lock(&mut renamed, &lock, "banners").await;
        fs::write(uploads.join("ke\u{301}p.pdf"), "más").expect("write");
        let before = tree(&uploads);
        lock.rollback().await.expect("rollback");
        let refused = renamed.await;
        assert!(
            matches!(
                refused,
                Err(RelocateError::Library(LibraryError::NameTaken))
            ),
            "{refused:?}"
        );
        assert_eq!(tree(&uploads), before);
    })
    .await;
}

#[tokio::test]
async fn the_list_has_what_refuses_first_and_menu_links_in_every_spelling() {
    with_app(|_router, ctx| async move {
        let (volume, _uploads) = volume_with_named_files();
        let settings = volume.settings();
        let file = "uploads/logók/a_b.png";
        let links = [
            ("Nyers", "/storage/uploads/logók/a_b.png"),
            ("Kódolt", "/storage/uploads/log%C3%B3k/a_b.png"),
            ("Kisbetűs", "/storage/uploads/log%c3%b3k/a_b.png?v=2"),
            (
                "Abszolút",
                "https://verseghy-gimnazium.net/storage/uploads/log%C3%B3k/a_b.png#x",
            ),
        ];
        let mut expected = Vec::new();
        for (place, (name, link)) in links.into_iter().enumerate() {
            let trashed = place == 1;
            let place = i32::try_from(place).expect("few");
            expected.push(Reference {
                table: ReferenceTable::MenuItems,
                id: menu_item(&ctx, name, link, place, trashed).await,
                title: name.to_owned(),
                date: None,
                place: None,
                trashed,
                blocks: false,
            });
        }
        for (place, link) in [
            "/storage/uploads/logók/a_b.png2",
            "/storage/uploads/logók/aXb.png",
            "/logók/a_b.png",
        ]
        .into_iter()
        .enumerate()
        {
            menu_item(
                &ctx,
                "Másik",
                link,
                i32::try_from(place + 10).expect("few"),
                false,
            )
            .await;
        }
        let pdf = "uploads/diaktoll/a.pdf";
        let blocking = [
            Reference {
                table: ReferenceTable::DiaktollIssues,
                id: issue(&ctx, "Téli szám", pdf, file, true).await,
                title: "Téli szám".to_owned(),
                date: chrono::NaiveDate::from_ymd_opt(2026, 12, 14),
                place: None,
                trashed: true,
                blocks: true,
            },
            Reference {
                table: ReferenceTable::Banners,
                id: banner(&ctx, "Példa Kft.", file, 0, false).await,
                title: "Példa Kft.".to_owned(),
                date: None,
                place: Some(1),
                trashed: false,
                blocks: true,
            },
            Reference {
                table: ReferenceTable::Banners,
                id: banner(&ctx, "Minta Bt.", file, 0, true).await,
                title: "Minta Bt.".to_owned(),
                date: None,
                place: None,
                trashed: true,
                blocks: true,
            },
        ];
        let expected: Vec<Reference> = blocking.into_iter().chain(expected).collect();
        let found = references_of(&ctx.db, settings, &path(file))
            .await
            .expect("read");
        assert_eq!(found, expected);
        // The folder is named by the same records, and by the menu items of
        // the other files in it.
        let found = references_of(&ctx.db, settings, &path("uploads/logók"))
            .await
            .expect("read");
        assert_eq!(found[..3], expected[..3]);
        assert_eq!(found.len(), expected.len() + 2);
    })
    .await;
}

/// The spellings of the address of `uploads/logók/a_b.png` that a link or a
/// plain text may hold, each with whether the record that holds it below is
/// in the trash.
const SPELLINGS: [(&str, bool); 5] = [
    ("/storage/uploads/logók/a_b.png", false),
    ("/storage/uploads/log%C3%B3k/a_b.png", true),
    ("/storage/uploads/log%c3%b3k/a_b.png?v=2", false),
    (
        "https://verseghy-gimnazium.net/storage/uploads/log%C3%B3k/a_b.png#x",
        true,
    ),
    (
        "https://verseghy-gimnazium.net/storage/uploads/logók/a_b.png",
        false,
    ),
];

/// Addresses that lead elsewhere than to `uploads/logók/a_b.png`; the first
/// two lead to another file of its folder.
const OTHER_ADDRESSES: [&str; 4] = [
    "/storage/uploads/logók/a_b.png2",
    "/storage/uploads/logók/aXb.png",
    "/storage/uploads/logók2/a_b.png",
    "/logók/a_b.png",
];

#[tokio::test]
async fn notices_banner_links_and_events_are_listed_in_every_spelling() {
    with_app(|_router, ctx| async move {
        let (volume, _uploads) = volume_with_named_files();
        let settings = volume.settings();
        let reference = |table, id, title: &str, trashed| Reference {
            table,
            id,
            title: title.to_owned(),
            date: None,
            place: None,
            trashed,
            blocks: false,
        };
        let (mut notices, mut banners, mut events) = (Vec::new(), Vec::new(), Vec::new());
        for (place, (address, trashed)) in SPELLINGS.into_iter().enumerate() {
            let position = i32::try_from(place).expect("few");
            let id = notice(&ctx, "Új szabályzat", address, trashed).await;
            notices.push(reference(
                ReferenceTable::Notices,
                id,
                "Új szabályzat",
                trashed,
            ));
            let id = linked_banner(&ctx, "Példa Kft.", address, position, trashed).await;
            banners.push(Reference {
                place: (!trashed).then(|| i64::from(position) + 1),
                ..reference(ReferenceTable::Banners, id, "Példa Kft.", trashed)
            });
            // Among words, at the end of the text, and before an ellipsis
            // typed as full stops in a quotation.
            for text in [
                format!("Jelentkezés (lásd: {address}), péntekig."),
                format!("Jelentkezés:\n{address}"),
                format!("A felhívás: „Jelentkezés itt: {address}...“"),
            ] {
                let id = event(&ctx, "Nyílt nap", &text, trashed).await;
                events.push(reference(ReferenceTable::Events, id, "Nyílt nap", trashed));
            }
        }
        for (place, address) in OTHER_ADDRESSES.into_iter().enumerate() {
            let position = i32::try_from(place + 10).expect("few");
            notice(&ctx, "Más", address, false).await;
            linked_banner(&ctx, "Más", address, position, false).await;
            event(&ctx, "Más", &format!("Lásd: {address}."), false).await;
        }
        // Without a link or a description there is nothing to read.
        run(
            &ctx,
            "INSERT INTO notices (message, priority) VALUES ('Link nélkül', 'low'); \
             INSERT INTO events (title, color, starts_at, ends_at) VALUES \
             ('Leírás nélkül', '#1e88e5', CURRENT_TIMESTAMP(0), CURRENT_TIMESTAMP(0))",
        )
        .await;

        let expected: Vec<Reference> = [notices, banners, events].concat();
        let found = references_of(&ctx.db, settings, &path("uploads/logók/a_b.png"))
            .await
            .expect("read");
        assert_eq!(found, expected);
        // The folder is named by the same records, and by those that link to
        // its other files.
        let found = references_of(&ctx.db, settings, &path("uploads/logók"))
            .await
            .expect("read");
        assert_eq!(found.len(), expected.len() + 2 * 3);
        assert!(expected.iter().all(|reference| found.contains(reference)));
        assert!(found.iter().all(|reference| !reference.blocks));
    })
    .await;
}

#[tokio::test]
async fn a_banner_whose_image_and_link_name_the_file_is_listed_for_both() {
    with_app(|_router, ctx| async move {
        let (volume, _uploads) = volume_with_named_files();
        let settings = volume.settings();
        let file = "uploads/logók/a_b.png";
        let id = banner(&ctx, "Példa Kft.", file, 0, false).await;
        run(
            &ctx,
            "UPDATE banners SET link = '/storage/uploads/log%C3%B3k/a_b.png'",
        )
        .await;
        let named = |blocks| Reference {
            table: ReferenceTable::Banners,
            id,
            title: "Példa Kft.".to_owned(),
            date: None,
            place: Some(1),
            trashed: false,
            blocks,
        };
        for target in [file, "uploads/logók"] {
            let found = references_of(&ctx.db, settings, &path(target))
                .await
                .expect("read");
            assert_eq!(found, [named(true), named(false)], "{target}");
            // The refusal names it once, for its image.
            let labels = ["1. „Példa Kft.”"];
            assert_stays(&ctx, &volume, target, Keeper::Banner, (&[id], &labels)).await;
        }
        // With another image its link alone refuses nothing.
        run(&ctx, "UPDATE banners SET image = 'uploads/más.png'").await;
        let found = references_of(&ctx.db, settings, &path(file))
            .await
            .expect("read");
        assert_eq!(found, [named(false)]);
        delete(&ctx.db, Actor::System, None, settings, &path(file))
            .await
            .expect("deleted");
    })
    .await;
}
