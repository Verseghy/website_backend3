//! The daily scan of the uploads volume and the figures it leaves for the
//! dashboard's section "Media storage" (ADR 0019 §6; parity NEW-12): a model
//! module without an entity, over the two tables of the migration
//! `m20261226_050000_media_storage`.
//!
//! - [`scan`] measures the volume (`walk`) and stores the figures. The worker
//!   `crate::workers::scan_media_storage` is its only caller, in the process
//!   that mounts the volume; a `CronJob` pod never does (ADR 0015 §3).
//! - [`read_media_storage`] gives the dashboard what is stored.
//!
//! What counts, and how the page orders it, is `crate::domain::media_storage`.
//!
//! **A reader never sees half a scan.** The figures of a whole scan replace
//! the last ones in one transaction, together with the time they are from, and
//! [`read_media_storage`] reads the two tables in one snapshot.
//!
//! **A failed scan keeps the last good figures.** It writes only when it began
//! (`failed_at`), so the page goes on showing the figures with their own time,
//! and says that a later scan failed. A failure stores nothing of what it had
//! counted: a sum without a part of the volume would look like a smaller
//! volume.
//!
//! **Several scans.** One process scans once at a time ([`MediaScan`]): a
//! second job waits for the first, within its own time bound. Two processes,
//! which run side by side during a rolling update, may scan at the same time;
//! each reads the whole volume, and the row of `media_storage_scans` puts
//! their ends in order. A scan never replaces the figures of one that began
//! after it, however long it took, so one good result stays.
//!
//! **Room for the other work.** The walk runs on the pool for blocking calls,
//! pauses after each 256 steps for as long as they took, at most a second
//! (`pause_after`), and ends within `SCAN_LIMIT` or fails. So it uses the disk
//! for half of the time, and for more of it only when those steps take longer
//! than a second. When the scan is given up, by the bound or because
//! the process stops, the walk ends at its next step, a second later at most.
//! Only a call that the file system itself does not answer holds its thread for
//! longer, and the permit with it; the scans after it then fail at their bound.
//!
//! **Every time is the database's**, read when a scan begins, so that the
//! scans of two processes can be compared.

pub mod walk;

use std::{
    ops::ControlFlow,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{
    ActiveValue::Set, ConnectionTrait, DatabaseConnection, DbBackend, EntityTrait, Statement,
    TransactionTrait as _, prelude::DateTimeWithTimeZone,
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use super::{list_page, media_storage_folders, media_storage_scans};
use crate::{
    domain::media_storage::{
        MediaStorage, PlaceFigures, PlaceKind, SCAN_LIMIT, STEPS_PER_PAUSE, Tally, pause_after,
    },
    settings::MediaSettings,
};
use walk::{Measured, OnStep, WalkError};

/// How many folders one `INSERT` stores: far more than a served tree has, and
/// far below the parameters that one statement can bind.
const FOLDERS_PER_INSERT: usize = 1000;

/// What a scan needs besides the database: the volume, the time it may take,
/// and the process's one permit to scan.
///
/// `App::after_context` creates one per process and puts it into the shared
/// store, where the worker finds it. Clones share the permit.
#[derive(Debug, Clone)]
pub struct MediaScan {
    /// `settings.media`; `root` and `trash_dir` are used.
    media: MediaSettings,
    /// How long a scan may take, its wait for the permit included.
    limit: Duration,
    /// The permit.
    gate: Arc<Semaphore>,
}

impl MediaScan {
    /// The handle of the process, with the time bound `SCAN_LIMIT`.
    ///
    /// - `media`: the validated media settings of the process.
    #[must_use]
    pub fn new(media: &MediaSettings) -> Self {
        Self::with_limit(media, SCAN_LIMIT)
    }

    /// A handle with another time bound, for the tests.
    ///
    /// - `media`: the media settings.
    /// - `limit`: how long a scan may take.
    #[must_use]
    pub fn with_limit(media: &MediaSettings, limit: Duration) -> Self {
        Self {
            media: media.clone(),
            limit,
            gate: Arc::new(Semaphore::new(1)),
        }
    }

    /// Waits for the permit and returns it; it is free again when the returned
    /// value is dropped. [`scan`] takes it itself; the tests take it to hold a
    /// scan back.
    ///
    /// # Errors
    ///
    /// [`ScanError::Interrupted`] if the semaphore was closed, which nothing
    /// in backend3 does.
    pub async fn hold(&self) -> Result<OwnedSemaphorePermit, ScanError> {
        Arc::clone(&self.gate)
            .acquire_owned()
            .await
            .map_err(|error| ScanError::Interrupted(error.to_string()))
    }
}

/// Why a scan left no figures. The last good ones stay.
#[derive(Debug, thiserror::Error)]
pub enum ScanError {
    /// The volume could not be measured whole.
    #[error(transparent)]
    Walk(#[from] WalkError),
    /// The scan did not end within its bound.
    #[error(
        "the scan did not end within {} seconds, the wait for another one included",
        .0.as_secs()
    )]
    TimeLimit(Duration),
    /// The blocking work did not finish: it panicked.
    #[error("the file-system work of the scan did not finish: {0}")]
    Interrupted(String),
    /// The database could not say the time, or could not store the figures.
    #[error("the database failed: {0}")]
    Database(#[from] ModelError),
}

/// What a scan that ended well did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scan {
    /// Everything it counted.
    pub total: Tally,
    /// How many entries it passed over ([`Measured::left_out`]).
    pub left_out: u64,
    /// Whether its figures are the stored ones now. `false` when a scan that
    /// began later, in another process, ended before it: that one's stay.
    pub stored: bool,
}

/// Ends the walk when the scan that waits for it is given up: it is dropped
/// with the scan's future, by the time bound and by the end of the process
/// alike, and the thread sees the flag at its next step.
struct StopOnDrop(Arc<AtomicBool>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// The pace of a walk: it stops when nobody waits for it any more, and pauses
/// after every [`STEPS_PER_PAUSE`] steps.
struct Pace {
    /// Set when the scan was given up.
    stopped: Arc<AtomicBool>,
    /// The steps since the last pause.
    steps: u32,
    /// When the last pause ended.
    since: Instant,
}

impl Pace {
    /// A pace that starts now.
    ///
    /// - `stopped`: the flag that ends the walk.
    fn new(stopped: Arc<AtomicBool>) -> Self {
        Self {
            stopped,
            steps: 0,
            since: Instant::now(),
        }
    }

    /// Before each step of the walk: a pause when one is due, and whether to
    /// go on.
    fn step(&mut self) -> ControlFlow<()> {
        if self.steps == STEPS_PER_PAUSE {
            std::thread::sleep(pause_after(self.since.elapsed()));
            self.steps = 0;
            self.since = Instant::now();
        }
        self.steps += 1;
        if self.stopped.load(Ordering::Relaxed) {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }
}

/// Measures the volume on a blocking thread, one scan at a time and within the
/// bound of `handle`.
///
/// - `handle`: the volume, the bound and the permit.
/// - `walk`: the blocking work, which is [`walk::measure`]. It is an argument
///   so that a test can hold it until the scan is given up, which no volume
///   does on demand.
async fn measure<F>(handle: &MediaScan, walk: F) -> Result<Measured, ScanError>
where
    F: FnOnce(&MediaSettings, OnStep<'_>) -> Result<Measured, WalkError> + Send + 'static,
{
    let stop = StopOnDrop(Arc::default());
    let measured = async {
        let permit = handle.hold().await?;
        let mut pace = Pace::new(Arc::clone(&stop.0));
        let media = handle.media.clone();
        tokio::task::spawn_blocking(move || {
            // With the thread and not with the future: a walk that is given up
            // still uses the disk until its next step.
            let _permit = permit;
            walk(&media, &mut |_| pace.step())
        })
        .await
        .map_err(|error| ScanError::Interrupted(error.to_string()))?
        .map_err(ScanError::from)
    };
    tokio::time::timeout(handle.limit, measured)
        .await
        .unwrap_or(Err(ScanError::TimeLimit(handle.limit)))
}

/// Scans the volume once: measures it and stores the figures, or stores that
/// the scan failed.
///
/// - `db`: the pool. No connection is held while the volume is read.
/// - `handle`: the process's handle.
///
/// # Errors
///
/// Every [`ScanError`]. The last good figures are unchanged then, and
/// `failed_at` says when this scan began, unless the database refuses that
/// write too, which is logged as a warning: the dashboard then goes on as if
/// this scan had never run.
pub async fn scan(db: &DatabaseConnection, handle: &MediaScan) -> Result<Scan, ScanError> {
    let began = database_time(db).await?;
    let scanned = async {
        let measured = measure(handle, walk::measure).await?;
        let scan = Scan {
            total: measured.figures.total(),
            left_out: measured.left_out,
            stored: false,
        };
        let stored = store(db, began, measured.figures.into_places()).await?;
        Ok(Scan { stored, ..scan })
    }
    .await;
    if scanned.is_err()
        && let Err(error) = store_failure(db, began).await
    {
        tracing::warn!(
            error = %error,
            "the failure of a media storage scan could not be stored; the dashboard does not \
             show it"
        );
    }
    scanned
}

/// The database's time (module documentation, "Every time is the
/// database's").
async fn database_time(db: &impl ConnectionTrait) -> ModelResult<DateTimeWithTimeZone> {
    let row = db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT CURRENT_TIMESTAMP",
        ))
        .await?
        .ok_or_else(|| ModelError::msg("SELECT CURRENT_TIMESTAMP returned no row"))?;
    Ok(row.try_get_by_index(0)?)
}

/// Sets `measured_at`, unless the stored figures are of a scan that began at
/// `$1` or later. The row that it writes stays locked until the transaction
/// ends, so of two scans that end together the second waits here.
const STORE_SCAN: &str = "\
    INSERT INTO media_storage_scans AS stored (id, measured_at) VALUES (1, $1) \
    ON CONFLICT (id) DO UPDATE SET measured_at = excluded.measured_at \
    WHERE stored.measured_at IS NULL OR stored.measured_at < excluded.measured_at";

/// Sets `failed_at`, unless a scan that began later has failed already.
/// `GREATEST` ignores a NULL.
const STORE_FAILURE: &str = "\
    INSERT INTO media_storage_scans AS stored (id, failed_at) VALUES (1, $1) \
    ON CONFLICT (id) DO UPDATE SET failed_at = GREATEST(stored.failed_at, excluded.failed_at)";

/// Replaces the stored figures, and returns whether it did: figures of a later
/// scan stay.
///
/// - `db`: the pool.
/// - `began`: when the scan began.
/// - `places`: what it measured.
async fn store(
    db: &DatabaseConnection,
    began: DateTimeWithTimeZone,
    places: Vec<PlaceFigures>,
) -> ModelResult<bool> {
    let txn = db.begin().await?;
    let statement = Statement::from_sql_and_values(DbBackend::Postgres, STORE_SCAN, [began.into()]);
    if txn.execute_raw(statement).await?.rows_affected() == 0 {
        txn.rollback().await?;
        return Ok(false);
    }
    media_storage_folders::Entity::delete_many()
        .exec(&txn)
        .await?;
    for places in places.chunks(FOLDERS_PER_INSERT) {
        let rows = places
            .iter()
            .map(|place| media_storage_folders::ActiveModel {
                kind: Set(place.kind.code().to_owned()),
                name: Set(place.name.clone()),
                bytes: Set(place.bytes),
                files: Set(place.files),
            });
        media_storage_folders::Entity::insert_many(rows)
            .exec_without_returning(&txn)
            .await?;
    }
    txn.commit().await?;
    Ok(true)
}

/// Stores that a scan failed, and nothing else.
///
/// - `db`: the pool.
/// - `began`: when the scan began.
async fn store_failure(db: &DatabaseConnection, began: DateTimeWithTimeZone) -> ModelResult<()> {
    let statement =
        Statement::from_sql_and_values(DbBackend::Postgres, STORE_FAILURE, [began.into()]);
    db.execute_raw(statement).await?;
    Ok(())
}

/// What the scans have left: the last good figures, and whether a later scan
/// failed. Before the first scan neither.
///
/// Not a plain `read`: `tests/architecture.rs` refuses every call in the public
/// API of a method that has the name of a function like this one, and other
/// types have a method `read`.
///
/// - `db`: the pool; the two tables are read in one snapshot, so that the
///   figures and their time are of the same scan.
///
/// # Errors
///
/// A database error.
pub async fn read_media_storage(db: &DatabaseConnection) -> ModelResult<MediaStorage> {
    let txn = list_page::begin_snapshot(db).await?;
    let scan = media_storage_scans::Entity::find().one(&txn).await?;
    let places = media_storage_folders::Entity::find()
        .all(&txn)
        .await?
        .into_iter()
        .map(|row| {
            let kind = PlaceKind::from_code(&row.kind).ok_or_else(|| {
                ModelError::Message(format!(
                    "media_storage_folders has a row of the unknown kind {:?}",
                    row.kind
                ))
            })?;
            Ok(PlaceFigures {
                kind,
                name: row.name,
                bytes: row.bytes,
                files: row.files,
            })
        })
        .collect::<ModelResult<Vec<_>>>()?;
    // A read-only transaction has nothing to keep; the commit ends it.
    txn.commit().await?;
    let (measured_at, failed_at) =
        scan.map_or((None, None), |scan| (scan.measured_at, scan.failed_at));
    Ok(MediaStorage::new(
        measured_at.map(Into::into),
        failed_at.map(Into::into),
        places,
    ))
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use tokio::{sync::oneshot, time::timeout};

    use super::*;
    use crate::domain::base_url::BaseUrl;

    /// Ends a test that would hang; no passing test waits this long.
    const HANG: Duration = Duration::from_secs(60);

    /// A handle with the time bound `limit`, for work that opens no volume.
    fn handle(limit: Duration) -> MediaScan {
        let media = MediaSettings {
            root: "no/public".into(),
            tmp_dir: "no/tmp".into(),
            trash_dir: "no/trash".into(),
            min_free_bytes: 0,
            public_base_url: BaseUrl::parse("http://localhost/storage").expect("a base URL"),
            serve_storage: false,
        };
        MediaScan::with_limit(&media, limit)
    }

    /// The thread of a walk outlives the scan that is given up, until its next
    /// step or for as long as the file system keeps it waiting. A scan beside
    /// it would read the same volume a second time.
    #[tokio::test]
    async fn a_scan_that_is_given_up_ends_its_walk_and_keeps_the_permit_until_then() {
        let handle = handle(Duration::from_millis(50));
        let (seen, was_told) = oneshot::channel();
        let (release, released) = mpsc::channel::<()>();
        let walk = move |_: &MediaSettings, on_step: OnStep<'_>| {
            // A volume without an end. The loop ends by itself only after
            // `HANG`, so that a scan that never tells it to stop fails the
            // test instead of holding it.
            let began = Instant::now();
            let mut told = false;
            while !told && began.elapsed() < HANG {
                std::thread::sleep(Duration::from_millis(1));
                told = on_step(c"a.pdf").is_break();
            }
            // Neither channel has its other end any more once the test has
            // failed, and then there is nothing left to do.
            let _ = seen.send(told);
            let _ = released.recv_timeout(HANG);
            Err(WalkError::Stopped)
        };

        let error = measure(&handle, walk).await.expect_err("the bound");
        assert!(matches!(error, ScanError::TimeLimit(_)), "{error}");
        assert!(was_told.await.expect("the walk ran"), "it was told to stop");
        // It has seen that, and its thread is still there.
        assert_eq!(handle.gate.available_permits(), 0);
        release.send(()).expect("the walk waits");
        let _permit = timeout(HANG, handle.hold())
            .await
            .expect("free once the walk has ended")
            .expect("the permit");
    }

    #[tokio::test]
    async fn a_walk_that_panics_is_an_error_and_frees_the_permit() {
        let handle = handle(HANG);
        let error = measure(&handle, |_, _| panic!("a defect in the walk"))
            .await
            .expect_err("it panicked");
        assert!(matches!(error, ScanError::Interrupted(_)), "{error}");
        assert_eq!(handle.gate.available_permits(), 1);
    }

    #[test]
    fn a_walk_that_nobody_waits_for_stops_at_its_next_step() {
        let stop = StopOnDrop(Arc::default());
        let mut pace = Pace::new(Arc::clone(&stop.0));
        assert_eq!(pace.step(), ControlFlow::Continue(()));
        drop(stop);
        assert_eq!(pace.step(), ControlFlow::Break(()));
    }

    #[test]
    fn the_walk_pauses_after_every_batch_for_as_long_as_it_worked() {
        let mut pace = Pace::new(Arc::default());
        let work = Duration::from_millis(30);
        for _ in 0..STEPS_PER_PAUSE {
            assert_eq!(pace.step(), ControlFlow::Continue(()));
        }
        assert_eq!(pace.steps, STEPS_PER_PAUSE, "no pause within the batch");
        std::thread::sleep(work);
        let before = Instant::now();
        assert_eq!(pace.step(), ControlFlow::Continue(()));
        assert!(before.elapsed() >= work, "it worked for that long at least");
        assert_eq!(pace.steps, 1, "the next batch has begun");
    }
}
