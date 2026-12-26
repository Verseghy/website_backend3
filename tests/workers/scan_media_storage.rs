//! The `ScanMediaStorage` worker (ADR 0019 §6, ADR 0016 §3): the figures it
//! leaves for the dashboard, that a failed scan keeps the last good ones, and
//! that of several scans one whole result stays.
//!
//! `config/test.yaml` runs jobs inline, so `perform_later` returns the job's
//! own outcome. Each test gives the worker a volume of its own. What the walk
//! does with every kind of entry, and with one that changes under it, is
//! tested beside it (`src/models/media_storage/walk.rs`), and what counts in
//! `src/domain/media_storage.rs`. Every name is invented.

use std::{fs, path::Path, time::Duration};

use backend3::{
    domain::media_storage::{Measurement, MediaStorage, PlaceFigures, PlaceKind},
    models::media_storage::{MediaScan, ScanError, read_media_storage, scan},
    workers::scan_media_storage::{Worker, WorkerArgs},
};
use chrono::{DateTime, Utc};
use loco_rs::{app::AppContext, bgworker::BackgroundWorker};
use sea_orm::{ConnectOptions, ConnectionTrait, DatabaseConnection, TransactionTrait as _};
use serde_json::{Value, json};
use tokio::time::timeout;

use crate::{
    requests::request_log::Log,
    support::{
        TempMedia,
        concurrent::{
            backend_pid, database_default, until_blocked_by, with_pool, with_second_pool,
        },
        time_limit, with_app,
    },
};

/// A volume of the test's own, given to the worker.
fn volume(ctx: &AppContext) -> TempMedia {
    let volume = TempMedia::new();
    ctx.shared_store.insert(MediaScan::new(volume.settings()));
    volume
}

/// Writes a file of `size` bytes, and the folders on its way.
fn write(volume: &TempMedia, path: &str, size: usize) {
    let path = volume.base().join(path);
    fs::create_dir_all(path.parent().expect("a folder")).expect("create the folder");
    fs::write(path, vec![0; size]).expect("write the file");
}

/// Runs one job, inline.
async fn run(ctx: &AppContext) -> loco_rs::Result<String> {
    Worker::perform_later(ctx, WorkerArgs {}).await
}

/// What the dashboard reads.
async fn stored(db: &DatabaseConnection) -> MediaStorage {
    read_media_storage(db).await.expect("the media storage")
}

/// The figures that are stored.
async fn figures(db: &DatabaseConnection) -> Measurement {
    stored(db).await.measurement.expect("figures")
}

/// The places of a measurement, as what a test compares.
fn places(measurement: &Measurement) -> Vec<(PlaceKind, &str, i64, i64)> {
    measurement
        .places
        .iter()
        .map(|place| {
            let PlaceFigures {
                kind,
                name,
                bytes,
                files,
            } = place;
            (*kind, name.as_str(), *bytes, *files)
        })
        .collect()
}

/// The one line that the worker logged, as its level and fields.
fn line(log: &Log) -> (String, Value) {
    let lines: Vec<_> = log
        .take()
        .into_iter()
        .filter(|(text, _)| text.contains("ScanMediaStorage"))
        .collect();
    let [(_, line)] = lines.as_slice() else {
        panic!("one line of the worker: {lines:?}");
    };
    (
        line["level"].as_str().expect("a level").to_owned(),
        line["fields"].clone(),
    )
}

/// A volume with one file in every kind of place.
fn filled(ctx: &AppContext) -> TempMedia {
    let volume = volume(ctx);
    write(&volume, "public/uploads/2026/a.pdf", 700);
    write(&volume, "public/posts_images/b.jpg", 30);
    write(&volume, "public/sitemap.xml", 5);
    write(&volume, "public/.gitignore", 1);
    write(&volume, "trash/17/c.jpg", 9);
    write(&volume, "tmp/d.part", 1000);
    volume
}

#[tokio::test]
async fn a_scan_stores_the_figures_of_each_place() {
    with_app(|_router, ctx| async move {
        let _volume = filled(&ctx);
        assert_eq!(stored(&ctx.db).await, MediaStorage::default());
        let before = Utc::now();
        let (log, guard) = Log::capture();
        run(&ctx).await.expect("measured");
        drop(guard);
        let section = stored(&ctx.db).await;
        assert_eq!(section.failed_at, None);
        let measurement = section.measurement.expect("figures");
        assert_eq!(
            places(&measurement),
            [
                (PlaceKind::Folder, "uploads", 700, 1),
                (PlaceKind::Folder, "posts_images", 30, 1),
                (PlaceKind::Root, "", 5, 1),
                (PlaceKind::Trash, "", 9, 1),
            ]
        );
        assert_eq!((measurement.total_bytes, measurement.total_files), (744, 4));
        // The database's clock is the machine's own here.
        let age = measurement.measured_at - before;
        assert!(age.abs() < chrono::TimeDelta::minutes(5), "{age}");
        let (level, fields) = line(&log);
        assert_eq!(level, "INFO");
        assert_eq!(
            fields,
            json!({
                "message": "ScanMediaStorage: measured the uploads volume",
                "bytes": 744,
                "files": 4,
                "left_out": 1,
                "stored": true,
            })
        );
    })
    .await;
}

#[tokio::test]
async fn a_second_scan_measures_again_and_replaces_the_figures() {
    with_app(|_router, ctx| async move {
        let volume = filled(&ctx);
        run(&ctx).await.expect("the first");
        let first = figures(&ctx.db).await;

        // The same tree: the same figures, from a later time.
        run(&ctx).await.expect("the second");
        let second = figures(&ctx.db).await;
        assert_eq!(places(&second), places(&first));
        assert!(second.measured_at > first.measured_at);

        // A changed one: a folder is gone, one is new, one has grown.
        let root = &volume.settings().root;
        fs::remove_dir_all(root.join("posts_images")).expect("remove the folder");
        fs::create_dir(root.join("authors_images")).expect("create the folder");
        write(&volume, "public/uploads/e.pdf", 50);
        fs::remove_dir_all(&volume.settings().trash_dir).expect("remove the trash");
        run(&ctx).await.expect("the third");
        let third = figures(&ctx.db).await;
        assert_eq!(
            places(&third),
            [
                (PlaceKind::Folder, "uploads", 750, 2),
                (PlaceKind::Folder, "authors_images", 0, 0),
                (PlaceKind::Root, "", 5, 1),
                (PlaceKind::Trash, "", 0, 0),
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn a_failed_scan_keeps_the_last_good_figures_and_says_so() {
    with_app(|_router, ctx| async move {
        let volume = filled(&ctx);
        run(&ctx).await.expect("measured");
        let good = figures(&ctx.db).await;

        // The volume is not mounted: once its mount point is there and empty,
        // and once it is not there.
        let root = volume.settings().root.clone();
        let away = volume.base().join("away");
        fs::rename(&root, &away).expect("unmount");
        let mut last_failure: Option<DateTime<Utc>> = None;
        for (mount_point, reason) in [
            (true, "neither a folder nor a file"),
            (false, "cannot open the media root"),
        ] {
            if mount_point {
                fs::create_dir(&root).expect("a mount point");
            } else {
                fs::remove_dir(&root).expect("no mount point");
            }
            let (log, guard) = Log::capture();
            let error = run(&ctx).await.expect_err("no volume").to_string();
            drop(guard);
            assert!(error.contains(reason), "{error}");
            assert!(error.contains("jobs retry"), "{error}");
            let (level, fields) = line(&log);
            assert_eq!(level, "ERROR");
            assert!(
                fields["error"].as_str().expect("a reason").contains(reason),
                "{fields}"
            );
            let section = stored(&ctx.db).await;
            assert_eq!(section.measurement, Some(good.clone()));
            let failed_at = section.failed_at.expect("the failure");
            assert!(failed_at > good.measured_at);
            assert!(last_failure.is_none_or(|last| failed_at > last));
            last_failure = Some(failed_at);
        }

        // Mounted again: the next scan replaces the figures, and the failure
        // is over.
        fs::rename(&away, &root).expect("mount");
        run(&ctx).await.expect("measured again");
        let section = stored(&ctx.db).await;
        assert_eq!(section.failed_at, None);
        let measurement = section.measurement.expect("figures");
        assert_eq!(places(&measurement), places(&good));
        assert!(measurement.measured_at > good.measured_at);
    })
    .await;
}

#[tokio::test]
async fn a_failed_first_scan_is_no_figure_but_is_told() {
    with_app(|_router, ctx| async move {
        let _volume = volume(&ctx);
        run(&ctx).await.expect_err("an empty root is no figure");
        let section = stored(&ctx.db).await;
        assert_eq!(section.measurement, None);
        assert!(section.failed_at.is_some());
    })
    .await;
}

#[tokio::test]
async fn a_folder_that_cannot_be_read_gives_no_smaller_figure() {
    use std::os::unix::fs::PermissionsExt as _;

    with_app(|_router, ctx| async move {
        let volume = filled(&ctx);
        run(&ctx).await.expect("measured");
        let good = figures(&ctx.db).await;
        let folder = volume.settings().root.join("uploads/2026");
        let mode = |mode| {
            fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).expect("chmod");
        };
        mode(0o000);
        let failed = run(&ctx).await;
        mode(0o755);
        let error = failed.expect_err("not whole").to_string();
        assert!(error.contains("\"uploads\""), "{error}");
        assert!(!error.contains("2026"), "{error}");
        assert_eq!(stored(&ctx.db).await.measurement, Some(good));
    })
    .await;
}

#[tokio::test]
async fn a_scan_that_does_not_end_in_time_fails_and_leaves_no_figure() {
    with_app(|_router, ctx| async move {
        let volume = filled(&ctx);
        run(&ctx).await.expect("measured");
        let good = figures(&ctx.db).await;

        // Another scan of this process that does not end: the next one waits
        // for it, no longer than its bound.
        let handle = MediaScan::with_limit(volume.settings(), Duration::from_millis(50));
        ctx.shared_store.insert(handle.clone());
        let other = handle.hold().await.expect("the permit");
        let error = run(&ctx).await.expect_err("the bound").to_string();
        assert!(error.contains("did not end within"), "{error}");
        let section = stored(&ctx.db).await;
        assert_eq!(section.measurement, Some(good.clone()));
        assert!(section.failed_at.is_some());

        // Without any time of its own a scan fails too, or is done at once,
        // and the next one gets the permit. That a walk without an end is told
        // to stop, and keeps the permit until it has, is tested beside
        // `measure` (`src/models/media_storage.rs`): this small tree ends by
        // itself.
        drop(other);
        let handle = MediaScan::with_limit(volume.settings(), Duration::ZERO);
        match scan(&ctx.db, &handle).await {
            Err(ScanError::TimeLimit(_)) => {}
            // The thread may have been faster than the runtime's look at the
            // clock. Then it measured the whole tree.
            Ok(scanned) => assert_eq!(scanned.total.files, 4),
            Err(error) => panic!("{error}"),
        }
        let _permit = timeout(time_limit(Duration::from_secs(30)), handle.hold())
            .await
            .expect("the permit is free again")
            .expect("the permit");
    })
    .await;
}

/// Two processes, as during a rolling update: each has a permit of its own.
#[tokio::test]
async fn two_scans_at_once_leave_one_whole_result() {
    with_app(|_router, ctx| async move {
        let volume = filled(&ctx);
        let one = MediaScan::new(volume.settings());
        let other = MediaScan::new(volume.settings());
        with_second_pool(&ctx.config.database.uri, 2, |second| {
            let first = ctx.db.clone();
            async move {
                let (one, other) = tokio::join!(scan(&first, &one), scan(&second, &other));
                let (one, other) = (one.expect("one"), other.expect("the other"));
                assert_eq!(one.total, other.total);
                assert!(one.stored || other.stored);
            }
        })
        .await;
        let section = stored(&ctx.db).await;
        assert_eq!(section.failed_at, None);
        let measurement = section.measurement.expect("figures");
        assert_eq!(measurement.places.len(), 4, "each place once");
        assert_eq!((measurement.total_bytes, measurement.total_files), (744, 4));
    })
    .await;
}

#[tokio::test]
async fn a_scan_never_replaces_the_figures_of_one_that_began_later() {
    with_app(|_router, ctx| async move {
        let volume = filled(&ctx);
        run(&ctx).await.expect("measured");
        let later = "UPDATE media_storage_scans SET measured_at = now() + interval '1 hour', \
                     failed_at = now() + interval '2 hours'";
        ctx.db.execute_unprepared(later).await.expect("a later one");
        let before = stored(&ctx.db).await;

        write(&volume, "public/uploads/e.pdf", 50);
        let handle = MediaScan::new(volume.settings());
        let scanned = scan(&ctx.db, &handle).await.expect("measured");
        assert!(!scanned.stored);
        assert_eq!(scanned.total.bytes, 794);
        assert_eq!(stored(&ctx.db).await, before);

        // Nor does its failure count as the last one's.
        fs::remove_dir_all(&volume.settings().root).expect("no volume");
        scan(&ctx.db, &handle).await.expect_err("no volume");
        assert_eq!(stored(&ctx.db).await, before);
    })
    .await;
}

/// The transaction holds the figures together: one that breaks half way
/// leaves the last ones whole.
#[tokio::test]
async fn figures_that_cannot_be_stored_leave_the_last_ones() {
    with_app(|_router, ctx| async move {
        let volume = filled(&ctx);
        run(&ctx).await.expect("measured");
        let good = figures(&ctx.db).await;
        ctx.db
            .execute_unprepared(
                "ALTER TABLE media_storage_folders ADD CONSTRAINT no_new CHECK (name <> 'uj')",
            )
            .await
            .expect("a constraint");
        write(&volume, "public/uj/a.pdf", 1);
        let error = run(&ctx).await.expect_err("refused").to_string();
        assert!(error.contains("no_new"), "{error}");
        let section = stored(&ctx.db).await;
        assert_eq!(section.measurement, Some(good));
        assert!(section.failed_at.is_some());
    })
    .await;
}

/// The reader reads two tables, one after the other. A scan that is stored
/// between the two reads must not give it the new figures under the old time.
#[tokio::test]
async fn a_reader_gets_the_figures_and_the_time_of_one_scan() {
    with_app(|_router, ctx| async move {
        let _volume = filled(&ctx);
        run(&ctx).await.expect("measured");
        let before = stored(&ctx.db).await;
        with_second_pool(&ctx.config.database.uri, 1, |reader| {
            let db = ctx.db.clone();
            async move {
                // The lock stands in for a scan that is stored right after the
                // reader has read the time: it holds the reader at the second
                // table.
                let scan = db.begin().await.expect("begin");
                scan.execute_unprepared(
                    "LOCK TABLE media_storage_folders IN ACCESS EXCLUSIVE MODE",
                )
                .await
                .expect("lock the figures");
                let pid = backend_pid(&scan).await;
                let (read, ()) = tokio::join!(read_media_storage(&reader), async {
                    until_blocked_by(&db, pid).await;
                    scan.execute_unprepared(
                        "UPDATE media_storage_scans SET measured_at = now() + interval '1 hour'; \
                         DELETE FROM media_storage_folders; \
                         INSERT INTO media_storage_folders (kind, name, bytes, files) \
                         VALUES ('folder', 'uploads', 1, 1)",
                    )
                    .await
                    .expect("store the next scan");
                    scan.commit().await.expect("commit");
                });
                assert_eq!(read.expect("the media storage"), before);
                let after = figures(&reader).await;
                assert_eq!(places(&after), [(PlaceKind::Folder, "uploads", 1, 1)]);
                assert!(after.measured_at > before.measurement.expect("figures").measured_at);
            }
        })
        .await;
    })
    .await;
}

/// The parallel run's database is read-only (ADR 0003): the job fails and
/// changes nothing.
#[tokio::test]
async fn on_a_read_only_database_the_job_fails_without_harm() {
    with_app(|_router, ctx| async move {
        let _volume = filled(&ctx);
        run(&ctx).await.expect("measured");
        let good = stored(&ctx.db).await;
        database_default(&ctx.db, "default_transaction_read_only", "on").await;
        let mut options = ConnectOptions::new(ctx.config.database.uri.clone());
        options.max_connections(1);
        with_pool(options, |pool| {
            let mut read_only = ctx.clone();
            read_only.db = pool;
            async move {
                let error = run(&read_only).await.expect_err("read-only").to_string();
                assert!(error.contains("read-only transaction"), "{error}");
                assert_eq!(stored(&read_only.db).await, good);
            }
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_name_that_is_no_text_and_many_folders_are_stored() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt as _};

    with_app(|_router, ctx| async move {
        let volume = volume(&ctx);
        let root = &volume.settings().root;
        for number in 0..1_500 {
            fs::create_dir(root.join(format!("mappa-{number:04}"))).expect("create the folder");
        }
        let latin2 = root.join(Path::new(OsStr::from_bytes(b"k\xe9pek\n")));
        fs::create_dir(&latin2).expect("create the folder");
        fs::write(latin2.join("a.jpg"), [0; 3]).expect("write the file");
        run(&ctx).await.expect("measured");
        let measurement = figures(&ctx.db).await;
        assert_eq!(
            places(&measurement)[0],
            (PlaceKind::Folder, "k\u{fffd}pek\n", 3, 1)
        );
        assert_eq!(measurement.other_folders, 1_481);
    })
    .await;
}

#[tokio::test]
async fn a_context_without_the_handle_is_refused_with_the_reason() {
    with_app(|_router, ctx| async move {
        assert!(ctx.shared_store.remove::<MediaScan>().is_some());
        let error = run(&ctx).await.expect_err("no handle").to_string();
        assert!(error.contains("App::after_context"), "{error}");
    })
    .await;
}
