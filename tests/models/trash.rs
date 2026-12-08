//! The trash convention of `models::trash`, and the trash helper of
//! `tests/support/trash.rs`, proven on the test-only `probe_notes` entity
//! (`tests/support/probe_notes.rs`): the probe, which joins the convention as
//! recipe 13 of the project skill says, passes every check, and each broken
//! variant below fails the check that is there to catch its mistake.

use backend3::{
    domain::{
        activity::{Action, Actor},
        revision::Reason,
    },
    models::{
        activity_log::{self, EntityRef, Entry},
        revisions,
    },
};
use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{ConnectionTrait, DatabaseConnection, DatabaseTransaction, TransactionTrait};

use crate::support::{
    admin_probe::account_with,
    probe_notes::{self, ProbeNoteRevision, ProbeNotes, snapshot_of},
    safety_net::{SafetyNetEntity, assert_create},
    trash::{PurgeEntity, TrashEntity, assert_trash},
    with_app,
};

#[tokio::test]
async fn the_probe_entity_meets_every_check_for_a_user_and_for_the_system() {
    with_app(|_router, ctx| async move {
        probe_notes::create_table(&ctx.db).await;
        let user = account_with(&ctx, "lomtar@example.test", &[], &[], |_| {}).await;
        let user = Actor::User(user.id);
        assert_trash(&ctx.db, &ProbeNotes, Actor::System, user).await;
        assert_trash(&ctx.db, &ProbeNotes, user, Actor::System).await;
    })
    .await;
}

/// One mistake in the probe's trash steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mistake {
    /// The delete also moves `updated_at`.
    DeleteUpdates,
    /// The delete writes a revision.
    DeleteWritesARevision,
    /// The delete writes its entry on the pool, outside its transaction.
    EntryOnThePool,
    /// The restore leaves `updated_by` alone.
    RestoreKeepsUpdatedBy,
    /// The purge takes a live record too.
    PurgeOfALiveRecord,
    /// The purge leaves the record's revisions behind.
    PurgeKeepsRevisions,
    /// The purge's entry has no label.
    PurgeWithoutALabel,
}

/// The probe entity with one mistake.
struct Broken {
    mistake: Mistake,
    pool: DatabaseConnection,
}

impl Broken {
    /// Runs `sql`, in which `{id}` and `{by}` stand for the record and the
    /// actor's user id; a statement that matches no row is
    /// `EntityNotFound`.
    async fn write(txn: &DatabaseTransaction, actor: Actor, id: i64, sql: &str) -> ModelResult<()> {
        let by = actor
            .user_id()
            .map_or_else(|| "NULL".to_owned(), |by| by.to_string());
        let sql = sql.replace("{id}", &id.to_string()).replace("{by}", &by);
        if txn.execute_unprepared(&sql).await?.rows_affected() == 0 {
            return Err(ModelError::EntityNotFound);
        }
        Ok(())
    }
}

/// The entry of `action` about note `id`.
fn entry(action: Action, id: i64, label: Option<String>) -> Entry {
    Entry {
        entity: Some(EntityRef::record("probe_notes", id)),
        label,
        ..Entry::new(action)
    }
}

impl SafetyNetEntity for Broken {
    type Snapshot = ProbeNoteRevision;

    async fn create(&self, txn: &DatabaseTransaction, actor: Actor) -> ModelResult<i64> {
        ProbeNotes.create(txn, actor).await
    }

    async fn update(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
        revert_of: Option<i32>,
    ) -> ModelResult<()> {
        ProbeNotes.update(txn, actor, id, revert_of).await
    }

    fn changed_fields(&self) -> Vec<String> {
        ProbeNotes.changed_fields()
    }

    async fn snapshot(&self, db: &DatabaseConnection, id: i64) -> ProbeNoteRevision {
        snapshot_of(db, id).await
    }

    fn label(&self, snapshot: &ProbeNoteRevision) -> Option<String> {
        ProbeNotes.label(snapshot)
    }
}

impl TrashEntity for Broken {
    async fn move_to_trash(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
    ) -> ModelResult<()> {
        if self.mistake == Mistake::EntryOnThePool {
            let sql = "UPDATE probe_notes SET deleted_at = CURRENT_TIMESTAMP, deleted_by = {by} \
                       WHERE id = {id} AND deleted_at IS NULL";
            Self::write(txn, actor, id, sql).await?;
            let title = snapshot_of(txn, id).await.title;
            activity_log::record(&self.pool, actor, entry(Action::Delete, id, Some(title))).await?;
            return Ok(());
        }
        ProbeNotes.move_to_trash(txn, actor, id).await?;
        match self.mistake {
            Mistake::DeleteUpdates => {
                let sql = "UPDATE probe_notes SET updated_at = clock_timestamp() WHERE id = {id}";
                Self::write(txn, actor, id, sql).await
            }
            Mistake::DeleteWritesARevision => {
                let note = snapshot_of(txn, id).await;
                revisions::append(txn, actor, id, Reason::Update, &note, None)
                    .await
                    .map(|_| ())
            }
            _ => Ok(()),
        }
    }

    async fn restore(&self, txn: &DatabaseTransaction, actor: Actor, id: i64) -> ModelResult<()> {
        if self.mistake != Mistake::RestoreKeepsUpdatedBy {
            return ProbeNotes.restore(txn, actor, id).await;
        }
        let sql = "UPDATE probe_notes SET deleted_at = NULL, deleted_by = NULL, \
                   updated_at = CURRENT_TIMESTAMP WHERE id = {id} AND deleted_at IS NOT NULL";
        Self::write(txn, actor, id, sql).await?;
        let title = snapshot_of(txn, id).await.title;
        activity_log::record(txn, actor, entry(Action::Restore, id, Some(title))).await?;
        Ok(())
    }
}

impl PurgeEntity for Broken {
    async fn purge(&self, txn: &DatabaseTransaction, actor: Actor, id: i64) -> ModelResult<()> {
        let sql = match self.mistake {
            Mistake::PurgeOfALiveRecord => "DELETE FROM probe_notes WHERE id = {id}",
            Mistake::PurgeKeepsRevisions | Mistake::PurgeWithoutALabel => {
                "DELETE FROM probe_notes WHERE id = {id} AND deleted_at IS NOT NULL"
            }
            _ => return ProbeNotes.purge(txn, actor, id).await,
        };
        let title = match self.mistake {
            Mistake::PurgeKeepsRevisions => Some(snapshot_of(txn, id).await.title),
            _ => None,
        };
        Self::write(txn, actor, id, sql).await?;
        if self.mistake != Mistake::PurgeKeepsRevisions {
            activity_log::with_permanent_delete_flag(txn).await?;
            revisions::delete_for_record::<ProbeNoteRevision>(txn, id).await?;
        }
        activity_log::record(txn, actor, entry(Action::Purge, id, title)).await?;
        Ok(())
    }
}

/// Runs the trash helper on the probe with `mistake`.
async fn check(mistake: Mistake) {
    with_app(|_router, ctx| async move {
        probe_notes::create_table(&ctx.db).await;
        let user = account_with(&ctx, "lomtar@example.test", &[], &[], |_| {}).await;
        let broken = Broken {
            mistake,
            pool: ctx.db.clone(),
        };
        assert_trash(&ctx.db, &broken, Actor::System, Actor::User(user.id)).await;
    })
    .await;
}

#[tokio::test]
#[should_panic(expected = "a delete of probe_notes changes only")]
async fn a_delete_that_moves_updated_at_fails_the_check() {
    check(Mistake::DeleteUpdates).await;
}

#[tokio::test]
#[should_panic(expected = "writes no revision and removes none")]
async fn a_delete_that_writes_a_revision_fails_the_check() {
    check(Mistake::DeleteWritesARevision).await;
}

#[tokio::test]
#[should_panic(expected = "succeeded although its activity entry was refused")]
async fn a_delete_entry_outside_the_transaction_fails_the_check() {
    check(Mistake::EntryOnThePool).await;
}

#[tokio::test]
#[should_panic(expected = "sets updated_at, to its instant, and updated_by")]
async fn a_restore_that_leaves_updated_by_alone_fails_the_check() {
    check(Mistake::RestoreKeepsUpdatedBy).await;
}

#[tokio::test]
#[should_panic(expected = "in the wrong state is EntityNotFound")]
async fn a_purge_of_a_live_record_fails_the_check() {
    check(Mistake::PurgeOfALiveRecord).await;
}

#[tokio::test]
#[should_panic(expected = "deletes all of its revisions and no other")]
async fn a_purge_that_leaves_revisions_behind_fails_the_check() {
    check(Mistake::PurgeKeepsRevisions).await;
}

#[tokio::test]
#[should_panic(expected = "carries the record's label")]
async fn a_purge_entry_without_the_label_fails_the_check() {
    check(Mistake::PurgeWithoutALabel).await;
}

#[tokio::test]
async fn the_permanent_delete_flag_ends_with_the_purge() {
    // The pool hands the purge's connection on; the next transaction on it
    // must not be able to delete revisions.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        probe_notes::create_table(db).await;
        assert_create(db, &ProbeNotes, Actor::System).await;
        let id = assert_create(db, &ProbeNotes, Actor::System).await;
        let txn = db.begin().await.expect("begin");
        ProbeNotes
            .move_to_trash(&txn, Actor::System, id)
            .await
            .expect("trashed");
        ProbeNotes
            .purge(&txn, Actor::System, id)
            .await
            .expect("purged");
        txn.commit().await.expect("commit");
        let refused = db
            .execute_unprepared("DELETE FROM revisions")
            .await
            .expect_err("outside a permanent delete");
        assert!(
            refused.to_string().contains("permanent-delete transaction"),
            "{refused}"
        );
    })
    .await;
}
