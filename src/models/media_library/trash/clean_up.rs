//! The 30-day clean-up of the media trash (ADR 0015 §5, ADR 0016 §3, ADR
//! 0111 §2 and its Follow-up work): one run deletes for good what has waited
//! longer than `media_trash::KEPT_FOR`, and settles what a crash or a failed
//! removal left behind. The `PurgeMediaTrash` worker runs it once a day
//! (`crate::workers::purge_media_trash`).
//!
//! **An item that is due** is deleted by the permanent delete's own steps
//! ([`super::purge`]), so everything that holds for the delete by hand holds
//! here: the reference check, the rename out of a restore's reach, one
//! `media_purge` entry, by the system, and only then the removal. An item
//! that a Diáktoll issue or a partner banner still needs is kept, reported,
//! and due again on the next run ("Keep it until no record needs it",
//! research: DECISIONS R81 (D367)). The time of the `media_delete` entry
//! counts, not the volume's.
//!
//! **What a cut-off or failed step left** is told by the log and by the age
//! of the entry on the volume (`media_trash::leftover_step`), and nothing is
//! ever removed without a `media_purge` entry:
//!
//! - an item under its purging name whose purge has its entry is removed, at
//!   once;
//! - one that is still listed goes back to its trash name after a day, as the
//!   purge's own undo would have put it: it can be restored again, and is
//!   deleted in the same run when it is due;
//! - an item that no entry lists is deleted 30 days after it was moved, with
//!   an entry, and never before the cut-over import has run
//!   (`media_trash::leftover_step` says why). Its purge is never undone: the
//!   rename back would start its 30 days again, since the volume tells its
//!   age by the last rename. It keeps its purging name instead, by which the
//!   next run takes the purge up where it stopped, whether a crash or an
//!   error stopped it;
//! - a listed row whose item is gone is taken off the list once it is due:
//!   with a `media_restore` entry when the library has the item at its former
//!   path again (its restore was cut off before its entry), and otherwise
//!   with a `media_purge` entry.
//!
//! So an item that a run failed on is due again on the next run, however soon
//! that is, which `jobs retry` relies on. The one exception is a listed item
//! whose purge failed and could not be undone either: it waits its day, and
//! the failed undo is in the log.
//!
//! **An item that no entry lists may be one that a record needs.** The
//! records name a file by its path, and only a `media_delete` entry tells the
//! path of an item. When an earlier one does (the item's restore was cut
//! off), the records are asked as for any item. When none does (its delete
//! was cut off before its entry), nobody can be asked, and the item goes
//! after its 30 days: [`CleanUp::unchecked`] names it.
//!
//! **Steps that are under way** look like cut-off ones for a moment, because
//! each renames first and commits its entry after. So a listed item under its
//! purging name, and an item found back at its former path, are left alone
//! until nothing has changed them for `media_trash::LEFTOVER_GRACE`. A purge
//! and a restore at the same time as a run, and two runs at once, are decided
//! as any two steps are, by the rename that only one of them can make. Two
//! steps have no such rename, and a lock in the database lets one entry
//! through: the row of a missing item is locked while it is cleared, and the
//! purge of an item that no entry lists takes
//! `media_trash::UNLISTED_PURGE_LOCK`. Two runs may remove one item together.
//!
//! **Nothing else is touched.** An entry of the trash folder that has no
//! name of backend3's (`media_trash::TrashFile`), or is no file or folder,
//! such as a symbolic link, stays and is reported.
//!
//! **A missing volume deletes nothing.** Without `media.root` the run stops
//! before it changes anything. A missing trash folder is that of a volume on
//! which nothing was deleted yet, unless items in it are due: then the run
//! stops too, because their rows would otherwise all be cleared as gone.
//!
//! **One bad item does not stop the others**: it is reported with its reason,
//! and the run goes on. A run settles at most as many items as its caller
//! says, and the next one takes the rest. A run that was cut off at any step
//! leaves what a crash of that step leaves, which a later run settles.

use std::{
    collections::BTreeSet,
    os::fd::OwnedFd,
    path::{Path, PathBuf},
};

use chrono::{DateTime, Utc};
use loco_rs::model::ModelError;
use rustix::{
    fs::{self as at, Dir, RenameFlags, Stat},
    io::Errno,
};
use sea_orm::{
    ColumnTrait as _, ConnectionTrait as _, DatabaseConnection, DatabaseTransaction, DbBackend,
    EntityTrait as _, IsolationLevel, QueryFilter as _, QueryOrder as _, QuerySelect as _,
    Statement, TransactionTrait as _, sea_query::LockType,
};

use super::{
    HeldItem, Removal, TrashError, Undo, find_trashed_path, in_trash, is_item, listed_item,
    open_trash, purge_entry, purge_listed, remove_held, remove_purged, size_of, still_in_trash,
    take_unneeded, trash_failed,
};
use crate::{
    domain::{
        activity::{Action, Actor, media_details},
        history::RecordState,
        media_trash::{
            LeftoverStep, TRASH_ENTITY_TYPE, TrashFile, TrashedPath, UNLISTED_PURGE_LOCK,
            due_before, is_settled, left_alone_since, leftover_step, purging_name, trash_name,
            trashed_path,
        },
    },
    models::{
        _entities::activity_log as log,
        activity_log::{self, EntityRef},
        history,
        media_library::{
            LibraryError, Volume, pin_entry, references::InUse, relocate::open_entry,
            trash::blocking_trash,
        },
    },
    settings::MediaSettings,
};

/// How many rows one query of the run reads, or how many items it asks the
/// log about.
const ROWS_PER_QUERY: usize = 200;

/// What one run of the clean-up did, by trash ids.
#[derive(Debug, Default)]
pub struct CleanUp {
    /// The items deleted for good, each with its `media_purge` entry.
    pub purged: Vec<i64>,
    /// The items that no entry lists and whose former path no entry tells,
    /// once their `media_purge` entries stood: no record could be asked
    /// whether it needs a file of them (module documentation). Each is also
    /// in `purged`, or in `failed` when its removal failed.
    pub unchecked: Vec<i64>,
    /// The items whose `media_purge` entry another purge had written, removed
    /// now: one that failed, was cut off, or is still at it.
    pub removed: Vec<i64>,
    /// The items whose purge was cut off before its entry, back under their
    /// trash names.
    pub put_back: Vec<i64>,
    /// The items that were listed but gone from the trash folder, taken off
    /// the list with an entry.
    pub cleared: Vec<i64>,
    /// The items that are due and that a record still needs.
    pub kept: Vec<KeptItem>,
    /// The leftovers that a later run settles: a step may still be working
    /// on them, they have not waited 30 days, or the import has not run. A
    /// set, because the volume and the log can each show the same one.
    pub waiting: BTreeSet<i64>,
    /// The names in the trash folder, in lossy form, that are no items and
    /// were left alone.
    pub foreign: Vec<String>,
    /// What could not be settled; the next run tries again.
    pub failed: Vec<FailedItem>,
    /// Whether the run ended at its limit with items left for the next one.
    pub more: bool,
    /// Why the run stopped before it had looked at everything, if it did:
    /// the volume, the trash folder or the log could not be read. What the
    /// other members say was done.
    pub stopped: Option<TrashError>,
}

impl CleanUp {
    /// Whether the run settled everything that it could: no item failed, and
    /// nothing stopped it. Kept and waiting items, and an end at the limit,
    /// are no failure.
    #[must_use]
    pub const fn is_complete(&self) -> bool {
        self.failed.is_empty() && self.stopped.is_none()
    }

    /// How many items count towards the limit of the run: every one that it
    /// changed or failed on (`media_trash::MAX_ITEMS_PER_RUN` says why the
    /// kept ones do not).
    const fn settled(&self) -> usize {
        self.purged.len()
            + self.removed.len()
            + self.put_back.len()
            + self.cleared.len()
            + self.failed.len()
    }
}

/// An item that is due and stays, because a record still needs a file of it
/// (`super::super::references::check_item_unneeded`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptItem {
    /// Its trash id.
    pub id: i64,
    /// The records.
    pub needed_by: InUse,
}

/// An item that could not be settled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedItem {
    /// Its name in the trash folder.
    pub name: String,
    /// Why, for the operator.
    pub reason: String,
}

/// Runs the clean-up of the media trash once (module documentation).
///
/// - `db`: the database: the activity log, and the records that may need an
///   item.
/// - `media`: the media settings; `trash_dir` is cleaned, and `root` is read.
/// - `now`: the instant of the run, from the app clock.
/// - `max_items`: how many items the run settles at most
///   (`media_trash::MAX_ITEMS_PER_RUN`).
///
/// Never fails as a whole: [`CleanUp::failed`] and [`CleanUp::stopped`] say
/// what went wrong beside what was done.
pub async fn clean_up_trash(
    db: &DatabaseConnection,
    media: &MediaSettings,
    now: DateTime<Utc>,
    max_items: usize,
) -> CleanUp {
    let mut run = Run {
        db,
        media,
        now,
        max_items,
        report: CleanUp::default(),
    };
    let stopped = run.everything().await.err();
    CleanUp {
        stopped,
        ..run.report
    }
}

/// One run: its arguments ([`clean_up_trash`]) and what it did so far.
struct Run<'a> {
    db: &'a DatabaseConnection,
    media: &'a MediaSettings,
    now: DateTime<Utc>,
    max_items: usize,
    report: CleanUp,
}

impl Run<'_> {
    /// The leftovers first, so that an item that goes back to its trash name
    /// is deleted by the same run when it is due; then the items due.
    ///
    /// # Errors
    ///
    /// What stops the run ([`CleanUp::stopped`]).
    async fn everything(&mut self) -> Result<(), TrashError> {
        let volume = self.volume();
        let trash_dir = self.media.trash_dir.clone();
        let names = blocking_trash(move || {
            // Without the media root the volume is not mounted, and what the
            // trash folder holds, or lacks, says nothing.
            volume.open_root()?;
            open_trash(&trash_dir)?
                .map(|trash| read_names(&trash, &trash_dir))
                .transpose()
        })
        .await?;
        let Some(names) = names else {
            if self.due_rows(0, 1).await?.is_empty() {
                return Ok(());
            }
            return Err(folder_missing(&self.media.trash_dir));
        };
        self.report.foreign = names.foreign;
        self.leftovers(&names.files).await?;
        self.due_items().await
    }

    /// Settles the items in the trash folder that no row lists there: those
    /// under a purging name, and those under a trash name that the log does
    /// not count as in the trash.
    ///
    /// - `files`: the items' names.
    ///
    /// # Errors
    ///
    /// [`TrashError::Query`] when the log cannot be read.
    async fn leftovers(&mut self, files: &[TrashFile]) -> Result<(), TrashError> {
        let imported = activity_log::has_import_entry(self.db)
            .await
            .map_err(TrashError::Query)?;
        for files in files.chunks(ROWS_PER_QUERY) {
            let record = |file: TrashFile| (TRASH_ENTITY_TYPE.to_owned(), file.id());
            let states =
                history::record_states(self.db, files.iter().copied().map(record).collect())
                    .await
                    .map_err(TrashError::Query)?;
            for file in files.iter().copied() {
                // Never missing: the answer has every record asked for.
                let state = states
                    .get(&record(file))
                    .copied()
                    .unwrap_or(RecordState::Live);
                // Listed, so its row says when it is due. Most of the folder
                // is, and needs no look at the volume here.
                if matches!((file, state), (TrashFile::Item(_), RecordState::Trashed)) {
                    continue;
                }
                if let Err(error) = self.leftover(file, state, imported).await {
                    self.failed(file.name(), &error);
                }
                if self.report.more {
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    /// Settles one leftover, or leaves it alone.
    ///
    /// - `file`: its name.
    /// - `state`: where the log says that it is.
    /// - `imported`: whether the cut-over import has run.
    ///
    /// # Errors
    ///
    /// Why it could not be settled.
    async fn leftover(
        &mut self,
        file: TrashFile,
        state: RecordState,
        imported: bool,
    ) -> Result<(), TrashError> {
        let trash_dir = self.media.trash_dir.clone();
        let look = blocking_trash(move || look(trash_dir, file.name())).await?;
        let (item, size, since) = match look {
            Look::Item { item, size, since } => (item, size, since),
            Look::Foreign => {
                self.report.foreign.push(file.name());
                return Ok(());
            }
            // Another request or run took it since the folder was read.
            Look::Nothing => return Ok(()),
        };
        let step = leftover_step(file, state, since, imported, self.now);
        let id = file.id();
        match step {
            LeftoverStep::Listed => {}
            LeftoverStep::Wait => {
                self.report.waiting.insert(id);
            }
            // The other three change something, so they count.
            _ if self.is_full() => {}
            LeftoverStep::PutBack => match blocking_trash(move || put_back(&item, id)).await {
                Ok(()) => self.report.put_back.push(id),
                Err(TrashError::Library(LibraryError::NotFound)) => {}
                Err(error) => return Err(error),
            },
            LeftoverStep::Remove => {
                blocking_trash(move || remove_leftover(&item)).await?;
                self.report.removed.push(id);
            }
            LeftoverStep::Purge => self.purge_unlisted(file, item, size).await?,
        }
        Ok(())
    }

    /// Deletes for good an item that no entry lists, by the steps of
    /// [`purge_listed`], but without its undo (module documentation).
    ///
    /// - `file`: the item's name: its trash name, or its purging name when an
    ///   earlier run's purge stopped before its entry.
    /// - `item`: the item, held open.
    /// - `size`: a file's size, for the entry; `None` for a folder.
    ///
    /// # Errors
    ///
    /// [`TrashError::Query`] when the log cannot be read. What fails after
    /// that is reported here, under the name that the item has then.
    async fn purge_unlisted(
        &mut self,
        file: TrashFile,
        item: HeldItem,
        size: Option<u64>,
    ) -> Result<(), TrashError> {
        let id = file.id();
        let former = last_former_path(self.db, id).await?;
        let path = former.as_ref().map(|former| &former.path);
        let taken = take_unneeded(self.db, self.media, item, id, path, Undo::Leaves).await;
        let purging = match taken {
            Ok(purging) => purging,
            Err(error) => {
                // An item that is gone by now was another run's to delete.
                self.purged(file, Err(error));
                return Ok(());
            }
        };
        let details = match &former {
            Some(former) => media_details(Some(former.path.as_str()), None, former.size),
            None => media_details(None, None, size),
        };
        let file = TrashFile::Purging(id);
        match write_unlisted_purge(self.db, id, purge_entry(id, details, None)).await {
            Ok(written) => {
                if written && former.is_none() {
                    self.report.unchecked.push(id);
                }
                let removal = remove_purged(self.media, purging).await;
                if written || removal != Removal::Done {
                    self.purged(file, Ok(removal));
                } else {
                    self.report.removed.push(id);
                }
            }
            Err(error) => self.failed(file.name(), &error),
        }
        Ok(())
    }

    /// Deletes for good every item that is due, the oldest first.
    ///
    /// # Errors
    ///
    /// [`TrashError::Query`] when the log cannot be read.
    async fn due_items(&mut self) -> Result<(), TrashError> {
        let mut after = 0;
        loop {
            let rows = self.due_rows(after, ROWS_PER_QUERY).await?;
            let Some(last) = rows.last() else {
                return Ok(());
            };
            // On past every row, whatever becomes of it: a kept or a failed
            // item stays listed, and is due again only on the next run.
            after = last.id;
            for row in &rows {
                let Some((id, former)) = listed_item(row) else {
                    continue;
                };
                if self.is_full() {
                    return Ok(());
                }
                let purged = purge_listed(self.db, Actor::System, None, self.media, id).await;
                if self.purged(TrashFile::Item(id), purged) {
                    continue;
                }
                match self.clear_missing(row.id, id, former).await {
                    Ok(Missing::Cleared) => self.report.cleared.push(id),
                    Ok(Missing::Waits) => {
                        self.report.waiting.insert(id);
                    }
                    Ok(Missing::Taken) => {}
                    Err(error) => self.failed(trash_name(id), &error),
                }
            }
        }
    }

    /// The next `media_delete` entries of items that are in the trash and
    /// due, the oldest first.
    ///
    /// - `after`: the id of the last entry read so far, 0 for none.
    /// - `limit`: how many to read at most.
    ///
    /// # Errors
    ///
    /// [`TrashError::Query`] when the query fails.
    async fn due_rows(&self, after: i64, limit: usize) -> Result<Vec<log::Model>, TrashError> {
        Ok(log::Entity::find()
            .filter(in_trash())
            .filter(log::Column::OccurredAt.lt(due_before(self.now)))
            .filter(log::Column::Id.gt(after))
            .order_by_asc(log::Column::Id)
            .limit(u64::try_from(limit).unwrap_or(u64::MAX))
            .all(self.db)
            .await?)
    }

    /// Records the end of an item's purge; `false` when the item was not
    /// there, which the caller settles.
    ///
    /// - `file`: the item, by the name under which its purge found it.
    /// - `purged`: what its purge answered.
    fn purged(&mut self, file: TrashFile, purged: Result<Removal, TrashError>) -> bool {
        let id = file.id();
        match purged {
            Ok(Removal::Done) => self.report.purged.push(id),
            // Its entry stands, so it is a leftover from here on.
            Ok(Removal::Failed(reason)) => self.report.failed.push(FailedItem {
                name: purging_name(id),
                reason,
            }),
            Err(TrashError::InUse(needed_by)) => {
                self.report.kept.push(KeptItem { id, needed_by });
            }
            Err(TrashError::Library(LibraryError::NotFound)) => return false,
            Err(error) => self.failed(file.name(), &error),
        }
        true
    }

    /// Takes a row off the trash's list whose item is not in the trash
    /// folder, with the entry of the step that must have taken it out, unless
    /// that step may still be under way.
    ///
    /// - `entry`: the id of the row, the item's `media_delete` entry.
    /// - `id`: the item's trash id.
    /// - `former`: its former path and its size, as that entry has them.
    ///
    /// # Errors
    ///
    /// [`TrashError::Library`] and [`TrashError::Storage`] when the volume
    /// cannot be read, a trash folder that is missing by now included,
    /// [`TrashError::Query`] when the log cannot, and
    /// [`LibraryError::Entry`] when the entry cannot be written.
    async fn clear_missing(
        &self,
        entry: i64,
        id: i64,
        former: TrashedPath,
    ) -> Result<Missing, TrashError> {
        let volume = self.volume();
        let trash_dir = self.media.trash_dir.clone();
        let item = former.clone();
        let found = blocking_trash(move || find_missing(&volume, &trash_dir, id, &item)).await?;
        let path = Some(former.path.as_str());
        let (action, details) = match found {
            Whereabouts::InTrash => return Ok(Missing::Waits),
            Whereabouts::InLibrary { since } if !is_settled(since, self.now) => {
                return Ok(Missing::Waits);
            }
            Whereabouts::InLibrary { .. } => {
                (Action::MediaRestore, media_details(None, path, former.size))
            }
            Whereabouts::Nowhere => (Action::MediaPurge, media_details(path, None, former.size)),
        };
        let txn = begin_entry(self.db).await?;
        // The lock and the question are two statements on purpose: a query
        // that waits for a row lock answers from the snapshot that it began
        // with, so in one statement a second run would not see the entry for
        // which it has just waited.
        log::Entity::find_by_id(entry)
            .lock(LockType::NoKeyUpdate)
            .one(&txn)
            .await?;
        if find_trashed_path(&txn, id).await?.is_none() {
            txn.rollback().await?;
            return Ok(Missing::Taken);
        }
        let step = activity_log::Entry {
            entity: Some(EntityRef::record(TRASH_ENTITY_TYPE, id)),
            details: Some(details),
            ..activity_log::Entry::new(action)
        };
        commit_system_entry(txn, step).await?;
        Ok(Missing::Cleared)
    }

    /// Whether the run has settled as many items as it may, asked when
    /// another one is at hand; the report says so then.
    fn is_full(&mut self) -> bool {
        self.report.more = self.report.settled() >= self.max_items;
        self.report.more
    }

    /// Reports an item that could not be settled.
    ///
    /// - `name`: its name in the trash folder.
    /// - `error`: why.
    fn failed(&mut self, name: String, error: &TrashError) {
        self.report.failed.push(FailedItem {
            name,
            reason: error.to_string(),
        });
    }

    /// The media root.
    fn volume(&self) -> Volume {
        Volume {
            root: self.media.root.clone(),
        }
    }
}

/// Begins the transaction of an entry that a lock in the database decides
/// between two runs, under `READ COMMITTED`, whatever the
/// `default_transaction_isolation` of the server, the database or the role:
/// the run that waited for the lock must then see the entry that the other
/// one committed, and under a stricter level its snapshot would be the one
/// from before the wait.
///
/// - `db`: the pool.
///
/// # Errors
///
/// [`TrashError::Query`] when the transaction cannot begin.
async fn begin_entry(db: &DatabaseConnection) -> Result<DatabaseTransaction, TrashError> {
    Ok(db
        .begin_with_config(Some(IsolationLevel::ReadCommitted), None)
        .await?)
}

/// Writes the `media_purge` entry of an item that no entry lists, unless one
/// is its last step already; whether it wrote it. Another run may have taken
/// the item up from its purging name at the same time, or a purge whose commit
/// was reported as failed went through all the same.
///
/// - `db`: the pool.
/// - `id`: the item's trash id.
/// - `entry`: the entry.
///
/// # Errors
///
/// [`TrashError::Query`] when the log cannot be read or locked, and
/// [`LibraryError::Entry`] when the entry cannot be written.
async fn write_unlisted_purge(
    db: &DatabaseConnection,
    id: i64,
    entry: activity_log::Entry,
) -> Result<bool, TrashError> {
    let txn = begin_entry(db).await?;
    let (class, key) = UNLISTED_PURGE_LOCK;
    txn.execute_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT pg_advisory_xact_lock($1, $2)",
        [class.into(), key.into()],
    ))
    .await?;
    // A statement of its own after the lock's, so that it sees the entry for
    // which this one may have waited.
    let record = (TRASH_ENTITY_TYPE.to_owned(), id);
    let states = history::record_states(&txn, BTreeSet::from([record.clone()]))
        .await
        .map_err(TrashError::Query)?;
    if states.get(&record) == Some(&RecordState::Purged) {
        txn.rollback().await?;
        return Ok(false);
    }
    commit_system_entry(txn, entry).await?;
    Ok(true)
}

/// Writes an entry by the system on `txn` and commits it.
///
/// - `txn`: the transaction, which holds the lock of its step.
/// - `entry`: the entry.
///
/// # Errors
///
/// [`LibraryError::Entry`] when the entry cannot be written.
async fn commit_system_entry(
    txn: DatabaseTransaction,
    entry: activity_log::Entry,
) -> Result<(), LibraryError> {
    activity_log::record(&txn, Actor::System, entry).await?;
    txn.commit().await.map_err(ModelError::from)?;
    Ok(())
}

/// What became of a listed row whose item was not in the trash folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Missing {
    /// It has its entry now.
    Cleared,
    /// A step may be working on the item: a later run looks again.
    Waits,
    /// Another request or run has written an entry meanwhile.
    Taken,
}

/// Where an item is that was not found under its trash name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Whereabouts {
    /// Under its purging name, or under its trash name again.
    InTrash,
    /// At its former path, or something like it there.
    InLibrary {
        /// `media_trash::left_alone_since`.
        since: Option<DateTime<Utc>>,
    },
    /// In neither place.
    Nowhere,
}

/// Looks for an item that was not found under its trash name.
///
/// - `volume`: the media root.
/// - `trash_dir`: `media.trash_dir`.
/// - `id`: the item's trash id.
/// - `former`: its former path and its size.
///
/// # Errors
///
/// [`TrashError::Storage`] when the trash folder is missing or cannot be
/// read, and [`TrashError::Library`] when the media root cannot.
fn find_missing(
    volume: &Volume,
    trash_dir: &Path,
    id: i64,
    former: &TrashedPath,
) -> Result<Whereabouts, TrashError> {
    let trash = open_trash(trash_dir)?.ok_or_else(|| folder_missing(trash_dir))?;
    let holds = |name: String| match pin_entry(&trash, &name) {
        Ok((_, stat)) => Ok(is_item(&stat)),
        Err(Errno::NOENT) => Ok(false),
        Err(errno) => Err(unreadable(trash_dir, &name, errno)),
    };
    if holds(trash_name(id))? || holds(purging_name(id))? {
        return Ok(Whereabouts::InTrash);
    }
    let elsewhere = back_in_library(volume, former)?;
    // Again, at the end: a step that is undone between the looks above
    // renames the item back to this name, behind them.
    if holds(trash_name(id))? {
        return Ok(Whereabouts::InTrash);
    }
    Ok(elsewhere)
}

/// Whether the library has an entry at the item's former path that can be
/// the item, a folder for a folder and a file of its size for a file: the
/// log keeps no more of an item by which to know it. Never
/// [`Whereabouts::InTrash`].
///
/// - `volume`: the media root.
/// - `former`: the item's former path and its size.
///
/// # Errors
///
/// [`LibraryError::Storage`] when the media root cannot be read.
fn back_in_library(volume: &Volume, former: &TrashedPath) -> Result<Whereabouts, LibraryError> {
    // Only `uploads` has no folder, and it is never deleted.
    let Some(folder) = former.path.parent() else {
        return Ok(Whereabouts::Nowhere);
    };
    let found = volume
        .open(volume.open_root()?, &folder)
        .and_then(|dir| open_entry(volume, &dir, &former.path));
    match found {
        Ok((_, stat)) if size_of(&stat) == former.size => Ok(Whereabouts::InLibrary {
            since: since(&stat),
        }),
        Ok(_) | Err(LibraryError::NotFound) => Ok(Whereabouts::Nowhere),
        Err(error) => Err(error),
    }
}

/// The former path and the size that the last `media_delete` entry about the
/// trash id `id` gives, also when a later step took the item off the list:
/// for an item in the trash folder that the log does not count as there.
/// `None` when its delete was cut off before its entry.
///
/// - `db`: the database.
/// - `id`: the item's trash id.
///
/// # Errors
///
/// [`TrashError::Query`] when the query fails.
async fn last_former_path(
    db: &DatabaseConnection,
    id: i64,
) -> Result<Option<TrashedPath>, TrashError> {
    let entry = log::Entity::find()
        .filter(log::Column::EntityType.eq(TRASH_ENTITY_TYPE))
        .filter(log::Column::EntityId.eq(id))
        .filter(log::Column::Action.eq(Action::MediaDelete.as_str()))
        .order_by_desc(log::Column::Id)
        .one(db)
        .await?;
    Ok(entry.and_then(|entry| trashed_path(Action::MediaDelete, entry.details.as_ref())))
}

/// The names in the trash folder.
#[derive(Debug, Default)]
struct Names {
    /// Those of items, by trash id, whatever has them.
    files: Vec<TrashFile>,
    /// The others, in lossy form.
    foreign: Vec<String>,
}

/// Reads the names in the trash folder, but not what has them.
///
/// - `trash`: the open trash folder.
/// - `trash_dir`: `media.trash_dir`, for messages.
///
/// # Errors
///
/// [`TrashError::Storage`] when the folder cannot be read.
fn read_names(trash: &OwnedFd, trash_dir: &Path) -> Result<Names, TrashError> {
    let failed = |errno| trash_failed("cannot read the media trash folder", trash_dir, errno);
    let mut names = Names::default();
    for entry in Dir::read_from(trash).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        let name = entry.file_name();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        match name.to_str().ok().and_then(TrashFile::parse) {
            Some(file) => names.files.push(file),
            None => names.foreign.push(name.to_string_lossy().into_owned()),
        }
    }
    // The folder's own order says nothing, and a run at its limit should
    // leave the same items to the next one every time.
    names.files.sort_unstable_by_key(|file| file.id());
    names.foreign.sort_unstable();
    Ok(names)
}

/// What a name of the trash folder holds.
#[derive(Debug)]
enum Look {
    /// A file or a folder.
    Item {
        /// It, held open from this look on.
        item: HeldItem,
        /// A file's size in bytes; `None` for a folder.
        size: Option<u64>,
        /// `media_trash::left_alone_since`.
        since: Option<DateTime<Utc>>,
    },
    /// Neither, such as a symbolic link.
    Foreign,
    /// No entry any more.
    Nothing,
}

/// Looks at the entry `name` of the trash folder, never through a link.
///
/// - `trash_dir`: `media.trash_dir`.
/// - `name`: the name.
///
/// # Errors
///
/// [`TrashError::Storage`] when the trash folder is missing by now, or it or
/// the entry cannot be read.
fn look(trash_dir: PathBuf, name: String) -> Result<Look, TrashError> {
    let trash = open_trash(&trash_dir)?.ok_or_else(|| folder_missing(&trash_dir))?;
    match pin_entry(&trash, &name) {
        Ok((held, stat)) if is_item(&stat) => Ok(Look::Item {
            size: size_of(&stat),
            since: since(&stat),
            item: HeldItem {
                trash,
                trash_dir,
                name,
                held,
            },
        }),
        Ok(_) => Ok(Look::Foreign),
        Err(Errno::NOENT) => Ok(Look::Nothing),
        Err(errno) => Err(unreadable(&trash_dir, &name, errno)),
    }
}

/// Renames a listed item whose purge was cut off before its entry back to
/// its trash name, never over another entry: the undo that the purge could
/// not do.
///
/// - `item`: the item, held open under its purging name.
/// - `id`: its trash id.
///
/// # Errors
///
/// [`LibraryError::NotFound`] when the item has left that name meanwhile,
/// and [`TrashError::Storage`] when the file system fails, or the trash name
/// is taken.
fn put_back(item: &HeldItem, id: i64) -> Result<(), TrashError> {
    let HeldItem {
        trash,
        trash_dir,
        name,
        held,
    } = item;
    still_in_trash(trash, name, held, trash_dir)?;
    let failed = |errno| {
        trash_failed(
            "cannot give an item of the media trash, whose purge was cut off, its trash name back",
            &trash_dir.join(name),
            errno,
        )
    };
    match at::renameat_with(
        trash,
        name.as_str(),
        trash,
        trash_name(id),
        RenameFlags::NOREPLACE,
    ) {
        Ok(()) => at::fsync(trash).map_err(failed),
        Err(Errno::NOENT) => Err(LibraryError::NotFound.into()),
        Err(errno) => Err(failed(errno)),
    }
}

/// Removes an item whose purge has its entry and was cut off, or failed,
/// before the item was gone.
///
/// - `item`: the item, held open under its purging name.
///
/// # Errors
///
/// [`TrashError::Storage`] when it cannot be removed whole; what is left
/// keeps the purging name.
fn remove_leftover(item: &HeldItem) -> Result<(), TrashError> {
    remove_held(&item.held, &item.trash, &item.name).map_err(|errno| {
        trash_failed(
            "cannot remove what a purge left of an item of the media trash",
            &item.trash_dir.join(&item.name),
            errno,
        )
    })
}

/// Since when nothing has changed the entry of `stat`.
///
/// - `stat`: its status, read without following a link.
fn since(stat: &Stat) -> Option<DateTime<Utc>> {
    let instant = |seconds, nanoseconds| {
        u32::try_from(nanoseconds)
            .ok()
            .and_then(|nanoseconds| DateTime::from_timestamp(seconds, nanoseconds))
    };
    left_alone_since(
        instant(stat.st_mtime, stat.st_mtime_nsec),
        instant(stat.st_ctime, stat.st_ctime_nsec),
    )
}

/// The error of a trash folder that is missing although items in it are
/// listed. Their rows stay: on the right volume, the items are still there.
///
/// - `trash_dir`: `media.trash_dir`.
fn folder_missing(trash_dir: &Path) -> TrashError {
    trash_failed(
        "the media trash folder is missing, but the activity log lists items in it; mount the \
         media volume there, or create the folder if its items are gone for good, and run the \
         clean-up again",
        trash_dir,
        Errno::NOENT,
    )
}

/// The error of an entry of the trash folder that cannot be read.
///
/// - `trash_dir`: `media.trash_dir`.
/// - `name`: the entry's name.
/// - `errno`: the operating system's error.
fn unreadable(trash_dir: &Path, name: &str, errno: Errno) -> TrashError {
    trash_failed(
        "cannot read an item of the media trash",
        &trash_dir.join(name),
        errno,
    )
}
