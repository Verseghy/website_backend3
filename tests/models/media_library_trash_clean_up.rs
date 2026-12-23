//! The 30-day clean-up of the media trash
//! (`src/models/media_library/trash/clean_up.rs`, ADR 0015 §5, ADR 0111 §2;
//! parity NEW-05, PLT-22): what is due goes for good, each item once and
//! with one entry; what a record still needs stays (research: DECISIONS R81
//! (D367)); what a crash left is settled by the log and never while a step
//! may still be working on it; and nothing else in the trash folder, or
//! behind a link in it, is touched.
//!
//! A run takes "now" as an argument, so the tests delete their items now and
//! run a month later: the `media_delete` entry's time comes from PostgreSQL's
//! clock and an entry's age on the volume from the kernel's, and each test
//! counts from the one that it is about. A cut-off step is played by the
//! state that it leaves, or by a run that is dropped while it waits for its
//! entry. Every test has a volume of its own.

use std::{
    collections::BTreeSet,
    ffi::OsStr,
    fs::{self, File, Permissions},
    os::unix::{
        ffi::OsStrExt as _,
        fs::{FileTypeExt as _, MetadataExt as _, PermissionsExt as _, symlink},
    },
    path::Path,
};

use backend3::{
    domain::{
        activity::{Action, Actor, media_details},
        media_paths::UploadsPath,
        media_trash::{KEPT_FOR, LEFTOVER_GRACE, MAX_ITEMS_PER_RUN},
    },
    models::{
        activity_log::{self, EntityRef},
        media_library::{
            references::Keeper,
            trash::{
                clean_up::{CleanUp, FailedItem, clean_up_trash},
                delete, list, purge, restore,
            },
        },
    },
};
use chrono::{DateTime, TimeDelta, Utc};
use loco_rs::app::AppContext;
use rustix::fs::{self as at, FileType, Mode};
use sea_orm::{ColumnTrait as _, ConnectionTrait, EntityTrait as _, QueryFilter as _, Statement};
use serde_json::{Value, json};

use super::{
    media_library_references::{banner, issue, linking_records},
    media_library_relocate::{tree, volume},
    media_library_trash::{entries, lock_inserts, logged, trash, trash_items},
    media_library_upload::run_into_lock,
};
use crate::support::{
    LockRequest, TempMedia,
    concurrent::{default_isolation_level, until_one_waits, with_second_pool},
    wait_for_lock_request, with_app,
};

/// The shortest time that both clocks store: PostgreSQL keeps microseconds.
const LEAST: TimeDelta = TimeDelta::microseconds(1);

/// The names in an empty trash folder.
const NO_ITEMS: [String; 0] = [];

/// Deletes `uploads/<name>` into the trash, by the system, and returns its
/// trash id.
async fn deleted(ctx: &AppContext, volume: &TempMedia, name: &str) -> i64 {
    let path = UploadsPath::parse(&format!("uploads/{name}")).expect(name);
    delete(&ctx.db, Actor::System, None, volume.settings(), &path)
        .await
        .expect("deleted")
}

/// When the item with the trash id `id` was deleted, as its entry says.
async fn deleted_at(ctx: &AppContext, id: i64) -> DateTime<Utc> {
    activity_log::Entity::find()
        .filter(activity_log::Column::EntityId.eq(id))
        .filter(activity_log::Column::Action.eq("media_delete"))
        .one(&ctx.db)
        .await
        .expect("read")
        .expect("its entry")
        .occurred_at
        .to_utc()
}

/// When the entry at `path` was last changed or renamed, by the kernel.
fn changed_at(path: &Path) -> DateTime<Utc> {
    let stat = fs::symlink_metadata(path).expect("stat");
    let nanoseconds = u32::try_from(stat.ctime_nsec()).expect("nanoseconds");
    DateTime::from_timestamp(stat.ctime(), nanoseconds).expect("an instant")
}

/// One run at `now`, with the worker's limit.
async fn run_at(ctx: &AppContext, volume: &TempMedia, now: DateTime<Utc>) -> CleanUp {
    clean_up_trash(&ctx.db, volume.settings(), now, MAX_ITEMS_PER_RUN).await
}

/// A run far enough ahead that every item deleted so far is due and nothing
/// on the volume is young.
async fn run_later(ctx: &AppContext, volume: &TempMedia) -> CleanUp {
    run_at(ctx, volume, later(ctx).await).await
}

/// "Now" of [`run_later`]: a day after everything that exists is due.
async fn later(ctx: &AppContext) -> DateTime<Utc> {
    real_now(ctx).await + KEPT_FOR + TimeDelta::days(1)
}

/// The real time, by PostgreSQL's clock: for a run at which what was only
/// just renamed is young.
async fn real_now(ctx: &AppContext) -> DateTime<Utc> {
    let row = ctx
        .db
        .query_one_raw(Statement::from_string(
            ctx.db.get_database_backend(),
            "SELECT clock_timestamp() AS now",
        ))
        .await
        .expect("query")
        .expect("a row");
    row.try_get("", "now").expect("now")
}

/// Writes an entry about the trash id `id`, as a step does, on `db`.
async fn record(db: &impl ConnectionTrait, action: Action, id: i64, details: Value) {
    let Value::Object(details) = details else {
        panic!("an object: {details}");
    };
    let entry = activity_log::Entry {
        entity: Some(EntityRef::record("media", id)),
        details: Some(details),
        ..activity_log::Entry::new(action)
    };
    activity_log::record(db, Actor::System, entry)
        .await
        .expect("recorded");
}

/// Writes an entry of the cut-over import, before which the clean-up deletes
/// no item that no entry lists.
async fn import_ran(ctx: &AppContext) {
    let entry = activity_log::Entry {
        entity: Some(EntityRef::table("posts")),
        details: Some(serde_json::Map::new()),
        ..activity_log::Entry::new(Action::Import)
    };
    activity_log::record(&ctx.db, Actor::Import, entry)
        .await
        .expect("recorded");
}

/// The details of the `media_purge` entry of an item whose former path no
/// entry tells.
fn gone_from_nowhere(size: Option<u64>) -> Value {
    Value::Object(media_details(None, None, size))
}

/// Gives the item `id` its purging name, as a purge does before its entry.
fn take_out_of_reach(volume: &TempMedia, id: i64) {
    let dir = &volume.settings().trash_dir;
    fs::rename(dir.join(id.to_string()), dir.join(format!("{id}.purge"))).expect("rename");
}

/// Moves `uploads/<name>` into the trash as the item `id`, without an entry:
/// a delete that was cut off.
fn unlisted(volume: &TempMedia, name: &str, id: i64) {
    let settings = volume.settings();
    fs::create_dir_all(&settings.trash_dir).expect("create");
    fs::rename(
        settings.root.join("uploads").join(name),
        settings.trash_dir.join(id.to_string()),
    )
    .expect("rename");
}

/// The trash ids of the `media_purge` entries, in their order.
async fn purge_entries(ctx: &AppContext) -> Vec<Option<i64>> {
    entries(ctx)
        .await
        .into_iter()
        .filter(|(action, ..)| action == "media_purge")
        .map(|(_, _, id, _)| id)
        .collect()
}

/// The names of the failed items of `report`.
fn failed_names(report: &CleanUp) -> Vec<&str> {
    report
        .failed
        .iter()
        .map(|item| item.name.as_str())
        .collect()
}

/// The details of a `media_delete` or a `media_purge` entry.
fn gone(path: &str, size: Option<u64>) -> Value {
    Value::Object(media_details(Some(path), None, size))
}

/// The entries after the first `skip`, sorted by trash id, action and
/// details: a run writes them in the order of its items' random ids, or of
/// their deletion.
async fn new_entries(ctx: &AppContext, skip: usize) -> Vec<super::media_library_trash::Logged> {
    let mut new = entries(ctx).await.split_off(skip);
    new.sort_by_key(|(action, _, id, details)| (*id, action.clone(), details.to_string()));
    new
}

/// `ids`, sorted.
fn sorted(ids: &[i64]) -> Vec<i64> {
    let mut ids = ids.to_vec();
    ids.sort_unstable();
    ids
}

/// Asserts that `report` settled nothing, kept nothing and failed on
/// nothing.
fn assert_nothing_done(report: &CleanUp) {
    let CleanUp {
        purged,
        unchecked,
        removed,
        put_back,
        cleared,
        kept,
        waiting: _,
        foreign: _,
        failed,
        more,
        stopped,
    } = report;
    assert_eq!(
        [purged, unchecked, removed, put_back, cleared].map(Vec::len),
        [0; 5],
        "{report:?}"
    );
    assert!(kept.is_empty() && failed.is_empty(), "{report:?}");
    assert!(!more && stopped.is_none(), "{report:?}");
}

#[tokio::test]
async fn only_items_older_than_thirty_days_go_and_a_second_run_does_nothing_more() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        let file = deleted(&ctx, &volume, "a.pdf").await;
        let folder = deleted(&ctx, &volume, "docs").await;
        let last = deleted(&ctx, &volume, "README").await;
        let library = tree(&uploads);
        // The instant at which the last item is exactly 30 days old, and
        // the two before it a little older.
        let now = deleted_at(&ctx, last).await + KEPT_FOR;
        assert!(deleted_at(&ctx, folder).await + KEPT_FOR < now);

        let report = run_at(&ctx, &volume, now).await;
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(report.purged, [file, folder]);
        assert_eq!(trash_items(&volume), [last.to_string()]);
        assert_eq!(tree(&uploads), library);
        // One entry each, by the system, with the former path and the size.
        let mut purges = vec![
            logged("media_purge", file, gone("uploads/a.pdf", Some(1))),
            logged("media_purge", folder, gone("uploads/docs", None)),
        ];
        purges.sort_by_key(|entry| entry.2);
        assert_eq!(new_entries(&ctx, 3).await, purges);
        let actors: Vec<Option<i64>> = activity_log::Entity::find()
            .filter(activity_log::Column::Action.eq("media_purge"))
            .all(&ctx.db)
            .await
            .expect("read")
            .into_iter()
            .map(|entry| entry.actor_id)
            .collect();
        assert_eq!(actors, [None, None]);

        // Idempotent (ADR 0016 §3): nothing more goes, and nothing fails on
        // what the first run removed.
        let report = run_at(&ctx, &volume, now).await;
        assert_nothing_done(&report);
        assert!(report.waiting.is_empty(), "{report:?}");
        assert_eq!(entries(&ctx).await.len(), 5);

        let report = run_at(&ctx, &volume, now + LEAST).await;
        assert_eq!(report.purged, [last]);
        assert_eq!(trash_items(&volume), NO_ITEMS);
        assert!(list(&ctx.db).await.expect("listed").is_empty());
        assert_eq!(entries(&ctx).await.len(), 6);
    })
    .await;
}

#[tokio::test]
async fn an_item_that_a_record_still_needs_stays_until_none_does() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        // The needed ones first: they are the oldest, and must not keep the
        // others from their turn.
        fs::create_dir(uploads.join("diaktoll")).expect("create");
        fs::write(uploads.join("diaktoll/szám.pdf"), "a").expect("write");
        let pdf = deleted(&ctx, &volume, "diaktoll/szám.pdf").await;
        let docs = deleted(&ctx, &volume, "docs").await;
        let other = deleted(&ctx, &volume, "README").await;
        let of_issue = issue(&ctx, "Az őszi szám", "uploads/diaktoll/szám.pdf", "", false).await;
        let of_banner = banner(&ctx, "Partner", "uploads/docs/belső/b.pdf", 0, true).await;
        // What only links to an item keeps none: this one goes at once, and
        // the folder as soon as the banner's image is another.
        linking_records(&ctx, "/storage/uploads/README", 1).await;
        linking_records(&ctx, "/storage/uploads/docs/bels%C5%91/b.pdf", 2).await;
        let now = later(&ctx).await;

        for purged in [vec![other], Vec::new()] {
            // A limit of one: the kept items do not use it up.
            let report = clean_up_trash(&ctx.db, volume.settings(), now, 1).await;
            assert!(report.is_complete(), "{report:?}");
            let kept: Vec<_> = report
                .kept
                .iter()
                .map(|item| (item.id, item.needed_by.keeper, item.needed_by.ids.clone()))
                .collect();
            assert_eq!(
                kept,
                [
                    (pdf, Keeper::DiaktollIssue, vec![of_issue]),
                    (docs, Keeper::Banner, vec![of_banner]),
                ]
            );
            assert_eq!(report.purged, purged);
        }
        // They are still listed, and can still come back.
        assert_eq!(list(&ctx.db).await.expect("listed").len(), 2);
        assert_eq!(entries(&ctx).await.len(), 4);

        // The banner no longer names it, and the library has another file
        // where the issue's was (D365).
        ctx.db
            .execute_unprepared("UPDATE banners SET image = 'uploads/üres/logó.png'")
            .await
            .expect("update");
        fs::write(uploads.join("diaktoll/szám.pdf"), "új").expect("write");
        let report = run_at(&ctx, &volume, now).await;
        assert_eq!(report.purged, [pdf, docs]);
        assert!(report.kept.is_empty() && report.is_complete(), "{report:?}");
        assert_eq!(trash_items(&volume), NO_ITEMS);
        assert_eq!(
            fs::read_to_string(uploads.join("diaktoll/szám.pdf")).expect("read"),
            "új"
        );
    })
    .await;
}

/// A purge has three steps: the rename, the entry and the removal. Each cut
/// leaves one state, and after the next run every one of them is like a
/// purge that was never cut off.
#[tokio::test]
async fn a_run_cut_off_at_any_step_is_finished_by_the_next() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        let before_rename = deleted(&ctx, &volume, "a.pdf").await;
        let before_entry = deleted(&ctx, &volume, "docs").await;
        let before_removal = deleted(&ctx, &volume, "README").await;
        fs::create_dir_all(uploads.join("fél/egész")).expect("create");
        fs::write(uploads.join("fél/egész/a.pdf"), "a").expect("write");
        fs::write(uploads.join("fél/b.pdf"), "b").expect("write");
        let in_removal = deleted(&ctx, &volume, "fél").await;

        let dir = &volume.settings().trash_dir;
        take_out_of_reach(&volume, before_entry);
        take_out_of_reach(&volume, before_removal);
        record(
            &ctx.db,
            Action::MediaPurge,
            before_removal,
            gone("uploads/README", Some(6)),
        )
        .await;
        take_out_of_reach(&volume, in_removal);
        record(
            &ctx.db,
            Action::MediaPurge,
            in_removal,
            gone("uploads/fél", None),
        )
        .await;
        fs::remove_file(dir.join(format!("{in_removal}.purge/b.pdf"))).expect("remove");

        let report = run_later(&ctx, &volume).await;
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(report.put_back, [before_entry]);
        assert_eq!(report.purged, [before_rename, before_entry]);
        assert_eq!(report.removed, sorted(&[before_removal, in_removal]));
        assert_eq!(trash_items(&volume), NO_ITEMS);
        // Exactly one purge entry for each, whoever wrote it.
        let mut expected = vec![
            logged("media_purge", before_rename, gone("uploads/a.pdf", Some(1))),
            logged("media_purge", before_entry, gone("uploads/docs", None)),
            logged(
                "media_purge",
                before_removal,
                gone("uploads/README", Some(6)),
            ),
            logged("media_purge", in_removal, gone("uploads/fél", None)),
        ];
        expected.sort_by_key(|entry| entry.2);
        assert_eq!(new_entries(&ctx, 4).await, expected);
        assert_nothing_done(&run_later(&ctx, &volume).await);
    })
    .await;
}

/// The job's own future, dropped while it waits for an entry, as the
/// process's end drops it: the item it holds goes back at once.
#[tokio::test]
async fn a_run_dropped_before_an_entry_puts_its_item_back() {
    with_app(|_router, ctx| async move {
        let (volume, _uploads) = volume();
        let first = deleted(&ctx, &volume, "a.pdf").await;
        let second = deleted(&ctx, &volume, "docs").await;
        let before = trash(&volume);
        let now = later(&ctx).await;
        let lock = lock_inserts(&ctx.db).await;
        let mut run = Box::pin(run_at(&ctx, &volume, now));
        run_into_lock(&mut run, &lock).await;
        assert!(trash_items(&volume).contains(&format!("{first}.purge")));
        drop(run);
        lock.rollback().await.expect("rollback");
        assert_eq!(trash(&volume), before);
        assert_eq!(entries(&ctx).await.len(), 2);

        assert_eq!(run_at(&ctx, &volume, now).await.purged, [first, second]);
        assert_eq!(trash_items(&volume), NO_ITEMS);
        assert_eq!(entries(&ctx).await.len(), 4);
    })
    .await;
}

/// The volume and the log of a purge that is under way, before its entry, are
/// those of one that was cut off, so a listed item gets the orphan sweep's 24
/// hours. One whose entry stands may only go, so it waits for nothing.
#[tokio::test]
async fn a_listed_item_under_its_purging_name_is_left_alone_for_a_day() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        let cut_off = deleted(&ctx, &volume, "a.pdf").await;
        let unremoved = deleted(&ctx, &volume, "README").await;
        let dir = &volume.settings().trash_dir;
        take_out_of_reach(&volume, unremoved);
        record(
            &ctx.db,
            Action::MediaPurge,
            unremoved,
            gone("uploads/README", Some(6)),
        )
        .await;
        take_out_of_reach(&volume, cut_off);
        let at_purging = dir.join(format!("{cut_off}.purge"));
        let waiting = BTreeSet::from([cut_off]);

        let report = run_at(&ctx, &volume, changed_at(&at_purging)).await;
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(
            (&report.removed, &report.waiting),
            (&vec![unremoved], &waiting)
        );
        assert!(report.put_back.is_empty(), "{report:?}");
        assert_eq!(trash_items(&volume), [format!("{cut_off}.purge")]);

        let settled = changed_at(&at_purging) + LEFTOVER_GRACE;
        let report = run_at(&ctx, &volume, settled - LEAST).await;
        assert_nothing_done(&report);
        assert_eq!(report.waiting, waiting);

        // The item that was not purged is back in the trash, long before it
        // is due, and can be restored.
        let report = run_at(&ctx, &volume, settled).await;
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(report.put_back, [cut_off]);
        assert!(
            report.purged.is_empty() && report.waiting.is_empty(),
            "{report:?}"
        );
        assert_eq!(trash_items(&volume), [cut_off.to_string()]);
        restore(&ctx.db, Actor::System, None, volume.settings(), cut_off)
            .await
            .expect("restored");
        assert_eq!(
            fs::read_to_string(uploads.join("a.pdf")).expect("read"),
            "a"
        );
    })
    .await;
}

/// The folder and the log both show such an item, and it is one that waits.
#[tokio::test]
async fn a_due_item_whose_purge_was_cut_off_waits_once_and_goes_a_day_later() {
    with_app(|_router, ctx| async move {
        let (volume, _uploads) = volume();
        deleted_long_ago(&ctx, &volume, "a.pdf", 73).await;
        take_out_of_reach(&volume, 73);
        let now = real_now(&ctx).await;
        let report = run_at(&ctx, &volume, now).await;
        assert_nothing_done(&report);
        assert_eq!(report.waiting, BTreeSet::from([73]));

        let report = run_at(&ctx, &volume, now + LEFTOVER_GRACE).await;
        assert!(report.is_complete(), "{report:?}");
        assert_eq!((report.put_back, report.purged), (vec![73], vec![73]));
        assert!(report.waiting.is_empty());
        assert_eq!(purge_entries(&ctx).await, [Some(73)]);
        assert_eq!(trash_items(&volume), NO_ITEMS);
    })
    .await;
}

/// What no view lists may be a file that an editor misses, so it gets the 30
/// days of every deleted file, from its move, and its entry.
#[tokio::test]
async fn an_item_that_no_entry_lists_goes_thirty_days_after_its_move() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        let dir = &volume.settings().trash_dir;
        fs::create_dir(dir).expect("create");
        // Two deletes cut off before their entries, and a restore that was
        // undone although its entry had committed.
        fs::rename(uploads.join("a.pdf"), dir.join("71")).expect("rename");
        fs::rename(uploads.join("docs"), dir.join("72")).expect("rename");
        record(
            &ctx.db,
            Action::MediaDelete,
            73,
            gone("uploads/README", Some(6)),
        )
        .await;
        record(
            &ctx.db,
            Action::MediaRestore,
            73,
            json!({"old_path": null, "new_path": "uploads/README", "size": 6}),
        )
        .await;
        fs::rename(uploads.join("README"), dir.join("73")).expect("rename");
        let needing = banner(&ctx, "Partner", "uploads/README", 0, false).await;

        let first_due = changed_at(&dir.join("71")) + KEPT_FOR;
        let report = run_at(&ctx, &volume, first_due).await;
        assert_nothing_done(&report);
        let all = BTreeSet::from([71, 72, 73]);
        assert_eq!(report.waiting, all);

        let all_due = changed_at(&dir.join("73")) + KEPT_FOR + LEAST;
        // However old they are, not one goes before the cut-over import: its
        // entry would be the first of the database, which the import then
        // refuses.
        for now in [all_due, all_due + KEPT_FOR * 24] {
            let report = run_at(&ctx, &volume, now).await;
            assert_nothing_done(&report);
            assert_eq!(report.waiting, all);
        }
        assert_eq!(entries(&ctx).await.len(), 2);
        import_ran(&ctx).await;
        let report = run_at(&ctx, &volume, all_due).await;
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(report.purged, [71, 72]);
        // No entry tells where these two were, so no record could be asked.
        assert_eq!(report.unchecked, [71, 72]);
        // The former path of the third is known, and a banner needs it.
        assert_eq!(report.kept.len(), 1, "{report:?}");
        assert_eq!(report.kept[0].id, 73);
        assert_eq!(report.kept[0].needed_by.ids, [needing]);
        assert_eq!(trash_items(&volume), ["73"]);

        ctx.db
            .execute_unprepared("DELETE FROM banners")
            .await
            .expect("delete");
        let report = run_at(&ctx, &volume, all_due).await;
        assert_eq!((report.purged, report.unchecked), (vec![73], Vec::new()));
        assert_eq!(trash_items(&volume), NO_ITEMS);
        assert_eq!(
            new_entries(&ctx, 3).await,
            [
                logged("media_purge", 71, gone_from_nowhere(Some(1))),
                logged("media_purge", 72, gone_from_nowhere(None)),
                logged("media_purge", 73, gone("uploads/README", Some(6))),
            ]
        );
    })
    .await;
}

/// The volume tells the age of an unlisted item by its last rename, so a purge
/// that were undone would start its 30 days again. It is taken up instead,
/// by a run at the same instant: what `jobs retry` does.
#[tokio::test]
async fn a_failed_purge_of_an_unlisted_item_is_taken_up_by_the_next_run() {
    with_app(|_router, ctx| async move {
        let (volume, _uploads) = volume();
        import_ran(&ctx).await;
        unlisted(&volume, "a.pdf", 71);
        unlisted(&volume, "docs", 72);
        let due = changed_at(&volume.settings().trash_dir.join("72")) + KEPT_FOR + LEAST;
        ctx.db
            .execute_unprepared(&REFUSE_ENTRY.replace("$id", "71"))
            .await
            .expect("create the trigger");
        for purged in [vec![72], Vec::new()] {
            let report = run_at(&ctx, &volume, due).await;
            assert_eq!(failed_names(&report), ["71.purge"], "{report:?}");
            let reason = &report.failed[0].reason;
            assert!(reason.contains("activity entry"), "{reason}");
            assert_eq!((&report.purged, &report.unchecked), (&purged, &purged));
            assert!(report.waiting.is_empty(), "{report:?}");
            assert_eq!(trash_items(&volume), ["71.purge"]);
        }

        ctx.db
            .execute_unprepared("DROP TRIGGER refuse_entry ON activity_log")
            .await
            .expect("drop the trigger");
        let report = run_at(&ctx, &volume, due).await;
        assert!(report.is_complete(), "{report:?}");
        assert_eq!((report.purged, report.unchecked), (vec![71], vec![71]));
        assert_eq!(trash_items(&volume), NO_ITEMS);
        assert_eq!(
            entries(&ctx).await.split_off(1),
            [
                logged("media_purge", 72, gone_from_nowhere(None)),
                logged("media_purge", 71, gone_from_nowhere(Some(1))),
            ]
        );
    })
    .await;
}

/// As the process's end drops the job, before the entry and, by the state
/// that it leaves, after it.
#[tokio::test]
async fn a_cut_off_purge_of_an_unlisted_item_is_taken_up_by_the_next_run() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        unlisted(&volume, "a.pdf", 71);
        let due = changed_at(&volume.settings().trash_dir.join("71")) + KEPT_FOR + LEAST;
        import_ran(&ctx).await;
        let lock = lock_inserts(&ctx.db).await;
        let mut run = Box::pin(run_at(&ctx, &volume, due));
        run_into_lock(&mut run, &lock).await;
        drop(run);
        lock.rollback().await.expect("rollback");
        // Not put back, which would make it young again.
        assert_eq!(trash_items(&volume), ["71.purge"]);
        assert_eq!(purge_entries(&ctx).await, []);

        // One whose former path is known is asked for again, and stays while
        // a record needs it.
        record(
            &ctx.db,
            Action::MediaDelete,
            73,
            gone("uploads/README", Some(6)),
        )
        .await;
        let back = json!({"old_path": null, "new_path": "uploads/README", "size": 6});
        record(&ctx.db, Action::MediaRestore, 73, back).await;
        unlisted(&volume, "README", 73);
        take_out_of_reach(&volume, 73);
        banner(&ctx, "Partner", "uploads/README", 0, false).await;

        // At the real time, long before 30 days: each was due once.
        let now = real_now(&ctx).await;
        let report = run_at(&ctx, &volume, now).await;
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(report.purged, [71]);
        let kept: Vec<i64> = report.kept.iter().map(|item| item.id).collect();
        assert_eq!(kept, [73]);
        assert_eq!(trash_items(&volume), ["73.purge"]);
        fs::write(uploads.join("README"), "új").expect("write");
        let report = run_at(&ctx, &volume, now).await;
        assert_eq!((report.purged, report.unchecked), (vec![73], Vec::new()));
        assert_eq!(purge_entries(&ctx).await, [Some(71), Some(73)]);
        assert_eq!(trash_items(&volume), NO_ITEMS);
    })
    .await;
}

/// The database of such a volume may be a new one, in which nothing is
/// listed: the rule of every unlisted item holds under a purging name too.
#[tokio::test]
async fn an_unlisted_item_under_its_purging_name_waits_for_the_import() {
    with_app(|_router, ctx| async move {
        let (volume, _uploads) = volume();
        unlisted(&volume, "a.pdf", 71);
        take_out_of_reach(&volume, 71);
        let report = run_later(&ctx, &volume).await;
        assert_nothing_done(&report);
        assert_eq!(report.waiting, BTreeSet::from([71]));
        assert_eq!(entries(&ctx).await.len(), 0);
        assert_eq!(trash_items(&volume), ["71.purge"]);

        import_ran(&ctx).await;
        assert_eq!(run_later(&ctx, &volume).await.purged, [71]);
    })
    .await;
}

/// A purge whose commit was reported as failed although it went through: the
/// entry stands, and its undo put the item back.
#[tokio::test]
async fn an_item_whose_entry_stands_already_gets_no_second_one() {
    with_app(|_router, ctx| async move {
        let (volume, _uploads) = volume();
        import_ran(&ctx).await;
        let id = deleted(&ctx, &volume, "a.pdf").await;
        record(
            &ctx.db,
            Action::MediaPurge,
            id,
            gone("uploads/a.pdf", Some(1)),
        )
        .await;
        let report = run_at(&ctx, &volume, real_now(&ctx).await).await;
        assert_nothing_done(&report);
        assert_eq!(report.waiting, BTreeSet::from([id]));

        let report = run_later(&ctx, &volume).await;
        assert!(report.is_complete(), "{report:?}");
        assert_eq!((report.removed, report.purged), (vec![id], Vec::new()));
        assert_eq!(purge_entries(&ctx).await, [Some(id)]);
        assert_eq!(trash_items(&volume), NO_ITEMS);
    })
    .await;
}

#[tokio::test]
async fn a_listed_row_whose_item_is_gone_is_cleared_with_the_entry_that_fits() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        let dir = &volume.settings().trash_dir;
        let lost = deleted(&ctx, &volume, "README").await;
        fs::remove_file(dir.join(lost.to_string())).expect("remove by hand");
        // A restore cut off before its entry, of a file and of a folder.
        let file = deleted(&ctx, &volume, "a.pdf").await;
        fs::rename(dir.join(file.to_string()), uploads.join("a.pdf")).expect("rename");
        let folder = deleted(&ctx, &volume, "docs").await;
        fs::rename(dir.join(folder.to_string()), uploads.join("docs")).expect("rename");
        // Something else has the former path: another size, and another kind.
        let replaced = deleted(&ctx, &volume, "ke\u{301}p.jpg").await;
        fs::remove_file(dir.join(replaced.to_string())).expect("remove by hand");
        fs::write(uploads.join("ke\u{301}p.jpg"), "egy másik kép").expect("write");
        let other_kind = deleted(&ctx, &volume, "üres").await;
        fs::remove_dir(dir.join(other_kind.to_string())).expect("remove by hand");
        fs::write(uploads.join("üres"), "").expect("write");
        let library = tree(&uploads);
        let ids = [lost, file, folder, replaced, other_kind];

        // Before they are due, the rows stay, as their items would.
        let report = run_at(&ctx, &volume, deleted_at(&ctx, lost).await + KEPT_FOR).await;
        assert_nothing_done(&report);

        let report = run_later(&ctx, &volume).await;
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(report.cleared, ids);
        assert!(report.purged.is_empty(), "{report:?}");
        let back =
            |path: &str, size: Option<u64>| Value::Object(media_details(None, Some(path), size));
        let mut expected = vec![
            logged("media_purge", lost, gone("uploads/README", Some(6))),
            logged("media_restore", file, back("uploads/a.pdf", Some(1))),
            logged("media_restore", folder, back("uploads/docs", None)),
            logged(
                "media_purge",
                replaced,
                gone("uploads/ke\u{301}p.jpg", Some(4)),
            ),
            logged("media_purge", other_kind, gone("uploads/üres", None)),
        ];
        expected.sort_by_key(|entry| entry.2);
        assert_eq!(new_entries(&ctx, 5).await, expected);
        assert!(list(&ctx.db).await.expect("listed").is_empty());
        assert_eq!(tree(&uploads), library);
        assert_nothing_done(&run_later(&ctx, &volume).await);
    })
    .await;
}

/// A restore renames its item back first and commits its entry after, so
/// an item found at its former path is left alone while it is young.
#[tokio::test]
async fn a_restore_that_may_be_under_way_keeps_its_row() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        let id = deleted(&ctx, &volume, "a.pdf").await;
        let now = later(&ctx).await;
        let at_former = uploads.join("a.pdf");
        fs::rename(volume.settings().trash_dir.join(id.to_string()), &at_former).expect("rename");
        let touched = |age: TimeDelta| {
            let time = now - age;
            File::options()
                .write(true)
                .open(&at_former)
                .expect("open")
                .set_modified(time.into())
                .expect("set the time");
        };
        touched(LEFTOVER_GRACE - LEAST);
        let report = run_at(&ctx, &volume, now).await;
        assert_nothing_done(&report);
        assert_eq!(report.waiting, BTreeSet::from([id]));
        assert_eq!(entries(&ctx).await.len(), 1);

        touched(LEFTOVER_GRACE);
        assert_eq!(run_at(&ctx, &volume, now).await.cleared, [id]);
        assert_eq!(entries(&ctx).await[1].0, "media_restore");
    })
    .await;
}

#[tokio::test]
async fn what_is_no_item_of_the_trash_stays_and_is_named() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        let linked = deleted(&ctx, &volume, "a.pdf").await;
        let dir = &volume.settings().trash_dir;
        let outside = volume.base().join("outside");
        fs::create_dir(&outside).expect("create");
        fs::write(outside.join("titok.pdf"), "titok").expect("write");
        // Names that are not backend3's, a folder among them, and one that
        // is not UTF-8.
        fs::write(dir.join("jegyzet.txt"), "jegyzet").expect("write");
        fs::write(dir.join("07"), "nulla hét").expect("write");
        fs::create_dir_all(dir.join("8.purge.old/mélyen")).expect("create");
        fs::write(dir.join(OsStr::from_bytes(b"\xff")), "bájt").expect("write");
        // Names of its own that hold neither a file nor a folder: links to a
        // folder and to a file, a named pipe, and a link in an item's place.
        symlink(&outside, dir.join("5")).expect("link");
        symlink(outside.join("titok.pdf"), dir.join("6.purge")).expect("link");
        let folder = File::open(dir).expect("open");
        at::mknodat(&folder, "9", FileType::Fifo, Mode::from_raw_mode(0o644), 0).expect("mkfifo");
        fs::remove_file(dir.join(linked.to_string())).expect("remove");
        symlink(outside.join("titok.pdf"), dir.join(linked.to_string())).expect("link");
        // A link inside an item goes as a link.
        fs::create_dir(uploads.join("linkek")).expect("create");
        symlink(&outside, uploads.join("linkek/kifelé")).expect("link");
        let links = deleted(&ctx, &volume, "linkek").await;

        let foreign = |extra: Option<i64>| -> BTreeSet<String> {
            [
                "jegyzet.txt",
                "07",
                "8.purge.old",
                "\u{fffd}",
                "5",
                "6.purge",
                "9",
            ]
            .map(str::to_owned)
            .into_iter()
            .chain(extra.map(|id| id.to_string()))
            .collect()
        };
        for run in 0..2 {
            let report = run_later(&ctx, &volume).await;
            assert!(report.is_complete(), "{report:?}");
            // The row of the item whose place the link has is cleared, and
            // the link is a foreign entry from then on.
            let (purged, cleared, named) = if run == 0 {
                (vec![links], vec![linked], foreign(None))
            } else {
                (Vec::new(), Vec::new(), foreign(Some(linked)))
            };
            assert_eq!(report.purged, purged);
            assert_eq!(report.cleared, cleared);
            assert_eq!(
                report.foreign.iter().cloned().collect::<BTreeSet<_>>(),
                named
            );
            assert_eq!(report.foreign.len(), named.len());
        }
        assert_eq!(
            fs::read_to_string(outside.join("titok.pdf")).expect("read"),
            "titok"
        );
        assert_eq!(
            fs::read_to_string(dir.join("07")).expect("read"),
            "nulla hét"
        );
        assert!(dir.join("8.purge.old/mélyen").is_dir());
        for link in ["5".to_owned(), "6.purge".to_owned(), linked.to_string()] {
            assert!(
                fs::symlink_metadata(dir.join(&link))
                    .expect("stat")
                    .is_symlink(),
                "{link}"
            );
        }
        assert!(
            fs::symlink_metadata(dir.join("9"))
                .expect("stat")
                .file_type()
                .is_fifo()
        );
        assert_eq!(fs::read_dir(dir).expect("read").count(), 8);
    })
    .await;
}

/// A volume that is not mounted looks like a trash whose items are all gone.
/// No row may be cleared for it.
#[tokio::test]
async fn without_its_volume_a_run_changes_nothing() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        let settings = volume.settings();
        // Nothing was ever deleted: no folder, and nothing to do.
        assert!(!settings.trash_dir.exists());
        assert_nothing_done(&run_later(&ctx, &volume).await);
        assert!(!settings.trash_dir.exists());

        let id = deleted(&ctx, &volume, "a.pdf").await;
        let away = |path: &Path, label: &str| {
            let to = volume.base().join(label);
            fs::rename(path, &to).expect("take it away");
            to
        };
        let stopped = |report: &CleanUp, key: &str| {
            let error = report.stopped.as_ref().expect("stopped").to_string();
            assert!(error.contains(key) && error.contains("mount"), "{error}");
            assert!(!report.is_complete());
            assert_eq!(
                report.purged.len() + report.cleared.len() + report.failed.len(),
                0
            );
        };

        let moved = away(&settings.root, "root-away");
        stopped(&run_later(&ctx, &volume).await, "settings.media.root");
        fs::rename(&moved, &settings.root).expect("mount it");

        let moved = away(&settings.trash_dir, "trash-away");
        stopped(&run_later(&ctx, &volume).await, "settings.media.trash_dir");
        // Nothing is due yet, so nothing can be told of the missing folder.
        let young = deleted_at(&ctx, id).await + KEPT_FOR;
        assert_nothing_done(&run_at(&ctx, &volume, young).await);
        // A link in the folder's place is not followed.
        symlink(&moved, &settings.trash_dir).expect("link");
        let report = run_later(&ctx, &volume).await;
        let error = report.stopped.expect("stopped").to_string();
        assert!(error.contains("not a symbolic link"), "{error}");
        fs::remove_file(&settings.trash_dir).expect("remove the link");
        fs::rename(&moved, &settings.trash_dir).expect("mount it");

        // The mode of a folder binds every account but root.
        if !rustix::process::geteuid().is_root() {
            fs::set_permissions(&settings.trash_dir, Permissions::from_mode(0o000)).expect("chmod");
            let report = run_later(&ctx, &volume).await;
            fs::set_permissions(&settings.trash_dir, Permissions::from_mode(0o755)).expect("chmod");
            let error = report.stopped.expect("stopped").to_string();
            assert!(
                error.contains("cannot open the media trash folder"),
                "{error}"
            );
        }

        assert_eq!(entries(&ctx).await.len(), 1);
        assert_eq!(list(&ctx.db).await.expect("listed").len(), 1);
        assert!(!uploads.join("a.pdf").exists());
        assert_eq!(run_later(&ctx, &volume).await.purged, [id]);
    })
    .await;
}

/// Every purge of the item `$id` fails at its entry.
const REFUSE_ENTRY: &str = "CREATE FUNCTION refuse_entry() RETURNS trigger LANGUAGE plpgsql AS \
     $$ BEGIN RAISE EXCEPTION 'an invented failure'; END $$; \
     CREATE TRIGGER refuse_entry BEFORE INSERT ON activity_log FOR EACH ROW \
     WHEN (NEW.entity_id = $id) EXECUTE FUNCTION refuse_entry()";

#[tokio::test]
async fn one_failing_item_does_not_stop_the_others() {
    with_app(|_router, ctx| async move {
        let (volume, _uploads) = volume();
        let settings = volume.settings();
        let refused = deleted(&ctx, &volume, "a.pdf").await;
        let stuck = deleted(&ctx, &volume, "docs").await;
        let last = deleted(&ctx, &volume, "README").await;
        ctx.db
            .execute_unprepared(&REFUSE_ENTRY.replace("$id", &refused.to_string()))
            .await
            .expect("create the trigger");
        // The mode of a folder binds every account but root, for whom the
        // second item goes like the third.
        let binds = !rustix::process::geteuid().is_root();
        let locked = |name: &str, mode: u32| {
            let inner = settings.trash_dir.join(name).join("belső");
            fs::set_permissions(inner, Permissions::from_mode(mode)).expect("chmod");
        };
        locked(&stuck.to_string(), 0o555);

        let now = later(&ctx).await;
        let report = run_at(&ctx, &volume, now).await;
        assert!(
            !report.is_complete() && report.stopped.is_none(),
            "{report:?}"
        );
        let failed = failed_names(&report);
        let purging = format!("{stuck}.purge");
        if binds {
            assert_eq!(failed, [refused.to_string().as_str(), purging.as_str()]);
            assert_eq!(report.purged, [last]);
        } else {
            assert_eq!(failed, [refused.to_string().as_str()]);
            assert_eq!(report.purged, [stuck, last]);
        }
        let reason = &report.failed[0].reason;
        assert!(reason.contains("activity entry"), "{reason}");
        // The refused one waits in the trash as before; the entry of the
        // stuck one stands, so only its removal is left.
        assert!(settings.trash_dir.join(refused.to_string()).exists());
        assert_eq!(list(&ctx.db).await.expect("listed").len(), 1);

        ctx.db
            .execute_unprepared("DROP TRIGGER refuse_entry ON activity_log")
            .await
            .expect("drop the trigger");
        if binds {
            // Still stuck: named again, with the reason, and only it.
            let report = run_at(&ctx, &volume, now).await;
            assert_eq!(report.purged, [refused]);
            let [FailedItem { name, reason }] = report.failed.as_slice() else {
                panic!("one failure: {report:?}");
            };
            assert_eq!(name, &purging);
            assert!(reason.contains("ermission denied"), "{reason}");
            locked(&purging, 0o755);
            let report = run_at(&ctx, &volume, now).await;
            assert!(report.is_complete(), "{report:?}");
            assert_eq!(report.removed, [stuck]);
        } else {
            assert_eq!(run_at(&ctx, &volume, now).await.purged, [refused]);
        }
        assert_eq!(trash_items(&volume), NO_ITEMS);
        assert_eq!(entries(&ctx).await.len(), 6);
    })
    .await;
}

/// A removal that fails after its entry, mended and tried again at the same
/// real time, as an operator's `jobs retry` does: the item is as young as it
/// can be, and a run that let it wait would report a success over files that
/// are still there.
#[tokio::test]
async fn a_failed_removal_is_tried_again_by_the_very_next_run() {
    // The mode of a folder binds every account but root.
    if rustix::process::geteuid().is_root() {
        return;
    }
    with_app(|_router, ctx| async move {
        let (volume, _uploads) = volume();
        deleted_long_ago(&ctx, &volume, "docs", 72).await;
        let dir = &volume.settings().trash_dir;
        let mode = |name: &str, mode: u32| {
            fs::set_permissions(dir.join(name).join("belső"), Permissions::from_mode(mode))
                .expect("chmod");
        };
        mode("72", 0o555);
        let now = real_now(&ctx).await;
        for _ in 0..2 {
            let report = run_at(&ctx, &volume, now).await;
            assert_eq!(failed_names(&report), ["72.purge"], "{report:?}");
            assert!(report.waiting.is_empty(), "{report:?}");
        }
        mode("72.purge", 0o755);
        let report = run_at(&ctx, &volume, now).await;
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(report.removed, [72]);
        assert_eq!(trash_items(&volume), NO_ITEMS);
        assert_eq!(purge_entries(&ctx).await, [Some(72)]);
    })
    .await;
}

/// A large trash: more items than one query reads and than one run may
/// settle, written straight into the log and the folder.
#[tokio::test]
async fn a_large_trash_is_cleaned_up_run_by_run_the_oldest_first() {
    with_app(|_router, ctx| async move {
        let (volume, _uploads) = volume();
        let dir = &volume.settings().trash_dir;
        fs::create_dir(dir).expect("create");
        // Ids that fall while the entries' ids rise: the age decides.
        ctx.db
            .execute_unprepared(
                "INSERT INTO activity_log (actor_kind, action, entity_type, entity_id, details) \
                 SELECT 'system', 'media_delete', 'media', 1000 - n, jsonb_build_object( \
                     'old_path', 'uploads/' || n || '.pdf', 'new_path', NULL, 'size', 1) \
                 FROM generate_series(1, 230) AS n ORDER BY n",
            )
            .await
            .expect("insert");
        for n in 1..=230 {
            fs::write(dir.join((1000 - n).to_string()), "a").expect("write");
        }
        let now = later(&ctx).await;
        let ids = |from: i64, to: i64| (from..=to).map(|n| 1000 - n).collect::<Vec<i64>>();
        for (limit, purged, more) in [
            (3, ids(1, 3), true),
            (210, ids(4, 213), true),
            (17, ids(214, 230), false),
            (17, Vec::new(), false),
        ] {
            let report = clean_up_trash(&ctx.db, volume.settings(), now, limit).await;
            assert!(report.is_complete(), "{report:?}");
            assert_eq!(report.purged, purged);
            assert_eq!(report.more, more, "{limit}");
        }
        assert_eq!(trash_items(&volume), NO_ITEMS);

        // Leftovers count towards the limit too, and come first.
        import_ran(&ctx).await;
        for id in [1, 2, 3] {
            fs::write(dir.join(id.to_string()), "a").expect("write");
        }
        let now = later(&ctx).await;
        let report = clean_up_trash(&ctx.db, volume.settings(), now, 2).await;
        assert_eq!((report.purged, report.more), (vec![1, 2], true));
        let report = clean_up_trash(&ctx.db, volume.settings(), now, 2).await;
        assert_eq!((report.purged, report.more), (vec![3], false));
    })
    .await;
}

/// Puts `uploads/<name>` into the trash under the trash id `id` as a delete
/// of 31 days ago did: the entry has that time, and only the item itself,
/// renamed now, is young.
async fn deleted_long_ago(ctx: &AppContext, volume: &TempMedia, name: &str, id: i64) {
    let settings = volume.settings();
    let from = settings.root.join("uploads").join(name);
    let size = from
        .is_file()
        .then(|| fs::metadata(&from).expect("stat").len());
    fs::create_dir_all(&settings.trash_dir).expect("create");
    fs::rename(&from, settings.trash_dir.join(id.to_string())).expect("rename");
    let details = gone(&format!("uploads/{name}"), size);
    ctx.db
        .execute_unprepared(&format!(
            "INSERT INTO activity_log \
             (actor_kind, action, entity_type, entity_id, details, occurred_at) VALUES \
             ('system', 'media_delete', 'media', {id}, '{details}', now() - interval '31 days')"
        ))
        .await
        .expect("insert");
}

/// Two jobs of two days, or one that the queue handed out twice, at the real
/// time, so that what one run has under way is young for the other.
#[tokio::test]
async fn two_runs_at_once_settle_each_item_once() {
    with_app(|_router, ctx| async move {
        let uri = ctx.config.database.uri.clone();
        with_second_pool(&uri, 6, |pool| async move {
            for round in 0..10 {
                let (volume, uploads) = volume();
                let settings = volume.settings();
                let before = entries(&ctx).await.len();
                let ids: Vec<i64> = (1..=5).map(|n| round * 10 + n).collect();
                for (id, name) in
                    ids.iter()
                        .zip(["a.pdf", "docs", "README", "üres", "ke\u{301}p.jpg"])
                {
                    deleted_long_ago(&ctx, &volume, name, *id).await;
                }
                // The last row has lost its item.
                fs::remove_file(settings.trash_dir.join(ids[4].to_string())).expect("remove");
                let now = real_now(&ctx).await;

                let (first, second) = tokio::join!(
                    clean_up_trash(&pool, settings, now, MAX_ITEMS_PER_RUN),
                    clean_up_trash(&pool, settings, now, MAX_ITEMS_PER_RUN),
                );
                for report in [&first, &second] {
                    assert!(report.is_complete(), "round {round}: {report:?}");
                    assert!(report.put_back.is_empty(), "round {round}: {report:?}");
                }
                let purged = sorted(&[first.purged, second.purged].concat());
                assert_eq!(purged, ids[..4], "round {round}");
                assert_eq!([first.cleared, second.cleared].concat(), [ids[4]]);
                assert_eq!(trash_items(&volume), NO_ITEMS, "round {round}");
                assert_eq!(fs::read_dir(&uploads).expect("read").count(), 0);
                // Five deletes, and one purge for each of the five.
                let written = entries(&ctx).await.split_off(before);
                assert_eq!(written.len(), 10, "round {round}: {written:?}");
                let once: BTreeSet<Option<i64>> = written
                    .iter()
                    .filter(|entry| entry.0 == "media_purge")
                    .map(|entry| entry.2)
                    .collect();
                assert_eq!(once.len(), 5, "round {round}");
            }
        })
        .await;
    })
    .await;
}

/// Both runs find the leftover of a failed removal, and each finds entries of
/// it gone that it has just listed.
#[tokio::test]
async fn two_runs_that_remove_one_leftover_together_both_succeed() {
    with_app(|_router, ctx| async move {
        let uri = ctx.config.database.uri.clone();
        with_second_pool(&uri, 4, |pool| async move {
            for round in 0..15 {
                let (volume, uploads) = volume();
                for folder in 0..40 {
                    let folder = uploads.join(format!("nagy/{folder}/mélyen"));
                    fs::create_dir_all(&folder).expect("create");
                    fs::write(folder.join("a.pdf"), "a").expect("write");
                }
                let id = deleted(&ctx, &volume, "nagy").await;
                take_out_of_reach(&volume, id);
                let details = gone("uploads/nagy", None);
                record(&ctx.db, Action::MediaPurge, id, details).await;
                let now = real_now(&ctx).await;
                let settings = volume.settings();
                let (first, second) = tokio::join!(
                    clean_up_trash(&pool, settings, now, MAX_ITEMS_PER_RUN),
                    clean_up_trash(&pool, settings, now, MAX_ITEMS_PER_RUN),
                );
                for report in [first, second] {
                    assert!(report.is_complete(), "round {round}: {report:?}");
                }
                assert_eq!(trash_items(&volume), NO_ITEMS, "round {round}");
            }
        })
        .await;
    })
    .await;
}

/// No rename decides between two runs that take up the purge of one unlisted
/// item, so the lock does: the second waits for it, and must then see the
/// entry that it waited for.
#[tokio::test]
async fn two_runs_that_take_up_one_purge_write_one_entry() {
    with_app(|_router, ctx| async move {
        let uri = ctx.config.database.uri.clone();
        // Under this level alone, the second would not see the entry.
        default_isolation_level(&ctx.db, "repeatable read").await;
        with_second_pool(&uri, 4, |pool| async move {
            let (volume, _uploads) = volume();
            import_ran(&ctx).await;
            unlisted(&volume, "docs", 71);
            take_out_of_reach(&volume, 71);
            let now = real_now(&ctx).await;
            let lock = lock_inserts(&ctx.db).await;
            let settings = volume.settings();
            let mut first = Box::pin(clean_up_trash(&pool, settings, now, MAX_ITEMS_PER_RUN));
            run_into_lock(&mut first, &lock).await;
            let mut second = Box::pin(clean_up_trash(&pool, settings, now, MAX_ITEMS_PER_RUN));
            tokio::select! {
                ended = &mut second => panic!("not held back: {ended:?}"),
                () = wait_for_lock_request(&ctx.db, LockRequest::Advisory) => {}
            }
            lock.rollback().await.expect("rollback");
            let (first, second) = tokio::join!(first, second);
            assert!(first.is_complete() && second.is_complete());
            assert_eq!((first.purged, first.removed), (vec![71], Vec::new()));
            assert_eq!((second.purged, second.removed), (Vec::new(), vec![71]));
            assert_eq!((first.unchecked, second.unchecked), (vec![71], Vec::new()));
            assert_eq!(purge_entries(&ctx).await, [Some(71)]);
            assert_eq!(trash_items(&volume), NO_ITEMS);
        })
        .await;
    })
    .await;
}

/// The other step that no rename decides: two runs find the same row without
/// its item before either writes its entry. The second waits for the row,
/// and must then see the entry that it waited for.
#[tokio::test]
async fn two_runs_that_clear_one_row_write_one_entry() {
    with_app(|_router, ctx| async move {
        let uri = ctx.config.database.uri.clone();
        default_isolation_level(&ctx.db, "repeatable read").await;
        with_second_pool(&uri, 4, |pool| async move {
            let (volume, _uploads) = volume();
            let id = deleted(&ctx, &volume, "a.pdf").await;
            fs::remove_file(volume.settings().trash_dir.join(id.to_string())).expect("remove");
            let now = later(&ctx).await;
            // The first run holds the row and waits for its entry; the
            // second waits for the row.
            let lock = lock_inserts(&ctx.db).await;
            let settings = volume.settings();
            let mut first = Box::pin(clean_up_trash(&pool, settings, now, MAX_ITEMS_PER_RUN));
            run_into_lock(&mut first, &lock).await;
            let mut second = Box::pin(clean_up_trash(&pool, settings, now, MAX_ITEMS_PER_RUN));
            tokio::select! {
                ended = &mut second => panic!("not held back: {ended:?}"),
                () = until_one_waits(&ctx.db) => {}
            }
            lock.rollback().await.expect("rollback");
            let (first, second) = tokio::join!(first, second);
            assert!(first.is_complete() && second.is_complete());
            assert_eq!((first.cleared, second.cleared), (vec![id], Vec::new()));
            assert_eq!(entries(&ctx).await.len(), 2);
        })
        .await;
    })
    .await;
}

/// Items that a request restores or purges after the run has read that they
/// are due and before their turn.
#[tokio::test]
async fn an_item_taken_by_hand_during_a_run_is_left_to_that_request() {
    with_app(|_router, ctx| async move {
        let uri = ctx.config.database.uri.clone();
        with_second_pool(&uri, 3, |pool| async move {
            let (volume, uploads) = volume();
            let settings = volume.settings();
            let first = deleted(&ctx, &volume, "a.pdf").await;
            let restored = deleted(&ctx, &volume, "docs").await;
            let purged = deleted(&ctx, &volume, "README").await;
            let last = deleted(&ctx, &volume, "üres").await;
            let now = later(&ctx).await;

            // The run has read its four rows, and waits for the entry of the
            // first. The two requests' entries get past the lock because
            // they are written by the session that holds it.
            let lock = lock_inserts(&ctx.db).await;
            let mut run = Box::pin(clean_up_trash(&pool, settings, now, MAX_ITEMS_PER_RUN));
            run_into_lock(&mut run, &lock).await;
            fs::rename(
                settings.trash_dir.join(restored.to_string()),
                uploads.join("docs"),
            )
            .expect("restore");
            let back = Value::Object(media_details(None, Some("uploads/docs"), None));
            record(&lock, Action::MediaRestore, restored, back).await;
            fs::remove_file(settings.trash_dir.join(purged.to_string())).expect("purge");
            record(
                &lock,
                Action::MediaPurge,
                purged,
                gone("uploads/README", Some(6)),
            )
            .await;
            lock.commit().await.expect("commit");

            let report = run.await;
            assert!(report.is_complete(), "{report:?}");
            assert_eq!(report.purged, [first, last]);
            assert!(
                report.cleared.is_empty() && report.kept.is_empty(),
                "{report:?}"
            );
            assert_eq!(
                fs::read_to_string(uploads.join("docs/terv.pdf")).expect("read"),
                "terv"
            );
            assert_eq!(trash_items(&volume), NO_ITEMS);
            // Four deletes, and one step for each item.
            assert_eq!(entries(&ctx).await.len(), 8);
        })
        .await;
    })
    .await;
}

/// The delete by hand and the clean-up are one step with one rule: what the
/// one refuses, the other keeps, and what it deleted is no leftover.
#[tokio::test]
async fn an_item_deleted_for_good_by_hand_leaves_nothing_to_clean_up() {
    with_app(|_router, ctx| async move {
        let (volume, _uploads) = volume();
        let id = deleted(&ctx, &volume, "docs").await;
        purge(&ctx.db, Actor::System, None, volume.settings(), id)
            .await
            .expect("purged");
        assert_nothing_done(&run_later(&ctx, &volume).await);
        assert_eq!(entries(&ctx).await.len(), 2);
    })
    .await;
}
