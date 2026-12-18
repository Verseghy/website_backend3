//! The order of the partner banners, „Fel” and „Le” (parity NEW-02; ADR
//! 0011 §4, §5, ADR 0080, ADR 0082): `ActiveModel::move_to` gives the live
//! banners the positions `0..n-1` in their new order, with the banner at the
//! index, clamped; one `reorder` entry names the banner, and no revision or
//! audit column changes; a move to the banner's own place writes nothing; a
//! move closes a gap and leaves a trashed banner's place; a missing or
//! trashed banner and an active model without an id are refused and write
//! nothing; a refused entry rolls the move back. A delete closes the gap that
//! it leaves, without a revision or an audit column of the others, and a
//! restore puts the banner last. A reorder's transaction is `READ COMMITTED`
//! whatever the database's default; two moves at the same moment both count,
//! the second after the first; a move waits for an edit of the banner and
//! labels its entry with the saved text; and a create that holds the table
//! while a move or a delete waits leaves the positions dense. Every value is
//! invented.

use backend3::{
    domain::activity::{Action, Actor},
    models::{
        activity_log,
        banners::{ActiveModel, BannerWriteError, Column, Entity, Model, begin_reorder},
        revisions,
        stale_save::{BasedOn, lock_and_check},
    },
};
use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder,
    TransactionTrait,
};

use super::banners::{banner, count, create, input, run};
use crate::support::{
    concurrent::{
        backend_pid, default_isolation_level, isolation_level, until_blocked_by, with_second_pool,
    },
    with_app,
};

/// The banners of the tests, in the order of their creates.
struct Banners {
    elso: i64,
    masodik: i64,
    harmadik: i64,
}

/// Creates [`Banners`]: Első, Második and Harmadik, at 0, 1 and 2.
async fn banners(db: &DatabaseConnection) -> Banners {
    Banners {
        elso: create(db, Actor::System, "Első").await.id,
        masodik: create(db, Actor::System, "Második").await.id,
        harmadik: create(db, Actor::System, "Harmadik").await.id,
    }
}

/// Moves banner `id` to `index` as `actor` in a reorder's transaction of
/// its own, which commits when the move is accepted and rolls back
/// otherwise, and returns its outcome.
async fn move_banner(
    db: &DatabaseConnection,
    actor: Actor,
    id: i64,
    index: i64,
) -> ModelResult<Model> {
    let txn = begin_reorder(db).await.expect("begin the move");
    let outcome = banner(id)
        .move_to(&txn, actor, index, Some("banner-move".to_owned()))
        .await;
    if outcome.is_ok() {
        txn.commit().await.expect("commit the move");
    } else {
        txn.rollback().await.expect("roll the move back");
    }
    outcome
}

/// Moves banner `id` to the trash as the system in a reorder's transaction
/// of its own, and commits.
async fn delete(db: &DatabaseConnection, id: i64) {
    let txn = begin_reorder(db).await.expect("begin the delete");
    banner(id)
        .move_to_trash(&txn, Actor::System, None)
        .await
        .expect("trashed");
    txn.commit().await.expect("commit the delete");
}

/// The ids of the live banners in their positions' order, with the
/// positions.
async fn list(db: &DatabaseConnection) -> Vec<(i64, i32)> {
    Model::find_live()
        .order_by_asc(Column::Position)
        .all(db)
        .await
        .expect("read the list")
        .into_iter()
        .map(|banner| (banner.id, banner.position))
        .collect()
}

/// Every banner, trashed ones included, by id: what a refused or a no-op
/// move must leave as it was, audit columns included.
async fn rows(db: &DatabaseConnection) -> Vec<Model> {
    Entity::find()
        .order_by_asc(Column::Id)
        .all(db)
        .await
        .expect("read the banners")
}

/// The `reorder` entries, oldest first.
async fn reorder_entries(db: &DatabaseConnection) -> Vec<activity_log::Model> {
    activity_log::Entity::find()
        .filter(activity_log::Column::Action.eq(Action::Reorder.as_str()))
        .order_by_asc(activity_log::Column::Id)
        .all(db)
        .await
        .expect("read the entries")
}

/// Asserts that `after` holds the rows of `before` with the same audit
/// columns: a reorder leaves them (ADR 0082, as ADR 0080 §2).
fn assert_same_audit_columns(after: &[Model], before: &[Model]) {
    assert_eq!(after.len(), before.len());
    for (after, before) in after.iter().zip(before) {
        assert_eq!(
            (
                after.updated_at,
                after.updated_by,
                after.created_at,
                after.created_by
            ),
            (
                before.updated_at,
                before.updated_by,
                before.created_at,
                before.created_by
            ),
            "{}",
            after.alt
        );
    }
}

#[tokio::test]
async fn a_move_renumbers_the_list_and_writes_one_reorder_entry_and_no_revision() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let b = banners(db).await;
        let before = rows(db).await;
        let revisions_before = count(db, "revisions").await;
        // „Fel” on Harmadik: from 2 to 1, Második from 1 to 2.
        let moved = move_banner(db, Actor::System, b.harmadik, 1)
            .await
            .expect("the move");
        assert_eq!((moved.id, moved.position), (b.harmadik, 1));
        assert_eq!(
            list(db).await,
            [(b.elso, 0), (b.harmadik, 1), (b.masodik, 2)]
        );
        assert_eq!(count(db, "revisions").await, revisions_before);
        assert_same_audit_columns(&rows(db).await, &before);
        let entries = reorder_entries(db).await;
        assert_eq!(entries.len(), 1);
        let entry = &entries[0];
        assert_eq!(
            (entry.entity_type.as_deref(), entry.entity_id),
            (Some("banners"), Some(b.harmadik))
        );
        assert_eq!(entry.label.as_deref(), Some("Harmadik"));
        assert_eq!(
            (entry.actor_id, entry.revision_id, entry.details.as_ref()),
            (None, None, None)
        );
        assert_eq!(entry.request_id.as_deref(), Some("banner-move"));

        // „Le” on Első.
        move_banner(db, Actor::System, b.elso, 1)
            .await
            .expect("the move");
        assert_eq!(
            list(db).await,
            [(b.harmadik, 0), (b.elso, 1), (b.masodik, 2)]
        );
        assert_eq!(reorder_entries(db).await.len(), 2);
    })
    .await;
}

#[tokio::test]
async fn the_index_is_clamped_to_the_list() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let b = banners(db).await;
        move_banner(db, Actor::System, b.elso, 99)
            .await
            .expect("last");
        assert_eq!(
            list(db).await,
            [(b.masodik, 0), (b.harmadik, 1), (b.elso, 2)]
        );
        move_banner(db, Actor::System, b.elso, i64::MIN)
            .await
            .expect("first");
        assert_eq!(
            list(db).await,
            [(b.elso, 0), (b.masodik, 1), (b.harmadik, 2)]
        );
        assert_eq!(reorder_entries(db).await.len(), 2);
    })
    .await;
}

#[tokio::test]
async fn a_move_to_the_banners_own_place_writes_nothing() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let b = banners(db).await;
        let before = rows(db).await;
        let entries = count(db, "activity_log").await;
        // In place, and „Fel” on the first and „Le” on the last, clamped.
        for (id, index) in [(b.masodik, 1), (b.elso, -1), (b.harmadik, 3)] {
            let stayed = move_banner(db, Actor::System, id, index)
                .await
                .expect("accepted");
            assert_eq!(stayed.id, id);
        }
        assert_eq!(rows(db).await, before);
        assert_eq!(count(db, "activity_log").await, entries);
    })
    .await;
}

#[tokio::test]
async fn a_move_closes_a_gap_and_leaves_a_trashed_banners_place() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let b = banners(db).await;
        // Második goes to the trash at 1 behind the model's back, and the
        // live ones keep 0 and 2. The index counts live banners only, so a
        // live banner may take the trashed one's place.
        db.execute_unprepared(&format!(
            "UPDATE banners SET deleted_at = now() WHERE id = {}",
            b.masodik
        ))
        .await
        .expect("trash Második");
        move_banner(db, Actor::System, b.harmadik, 0)
            .await
            .expect("the move");
        assert_eq!(list(db).await, [(b.harmadik, 0), (b.elso, 1)]);
        let trashed = Entity::find_by_id(b.masodik)
            .one(db)
            .await
            .expect("read")
            .expect("Második");
        assert_eq!(trashed.position, 1);
        // A move in place still closes a gap.
        db.execute_unprepared(&format!(
            "UPDATE banners SET position = 7 WHERE id = {}",
            b.elso
        ))
        .await
        .expect("a gap");
        move_banner(db, Actor::System, b.harmadik, 0)
            .await
            .expect("the move");
        assert_eq!(list(db).await, [(b.harmadik, 0), (b.elso, 1)]);
        assert_eq!(reorder_entries(db).await.len(), 2);
    })
    .await;
}

#[tokio::test]
async fn a_move_of_a_missing_or_trashed_banner_or_without_an_id_is_refused() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let b = banners(db).await;
        delete(db, b.harmadik).await;
        let before = rows(db).await;
        let entries = count(db, "activity_log").await;
        for id in [999_999, b.harmadik] {
            let error = move_banner(db, Actor::System, id, 0)
                .await
                .expect_err("not found");
            assert!(
                matches!(error, ModelError::EntityNotFound),
                "{id}: {error:?}"
            );
        }
        let txn = begin_reorder(db).await.expect("begin");
        let error = ActiveModel::default()
            .move_to(&txn, Actor::System, 0, None)
            .await
            .expect_err("no id");
        txn.rollback().await.expect("roll back");
        assert_eq!(error.to_string(), BannerWriteError::NoId.to_string());
        assert_eq!(rows(db).await, before);
        assert_eq!(count(db, "activity_log").await, entries);
    })
    .await;
}

#[tokio::test]
async fn a_refused_entry_rolls_the_move_back() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let b = banners(db).await;
        let before = rows(db).await;
        // The entry names an actor that no account is: its foreign key
        // refuses it after both steps were written.
        let error = move_banner(db, Actor::User(999_999), b.harmadik, 0)
            .await
            .expect_err("the entry is refused");
        assert!(matches!(error, ModelError::DbErr(_)), "{error:?}");
        assert_eq!(rows(db).await, before);
        assert_eq!(reorder_entries(db).await.len(), 0);
    })
    .await;
}

#[tokio::test]
async fn a_delete_closes_its_gap_and_leaves_the_others_history_alone() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let b = banners(db).await;
        let fourth = create(db, Actor::System, "Negyedik").await.id;
        let before = rows(db).await;
        let revisions_before = count(db, "revisions").await;
        delete(db, b.masodik).await;
        assert_eq!(list(db).await, [(b.elso, 0), (b.harmadik, 1), (fourth, 2)]);
        // The trashed banner keeps its stored place.
        let trashed = Model::find_trashed_by_id(db, b.masodik)
            .await
            .expect("trashed");
        assert_eq!(trashed.position, 1);
        // No revision, no entry but the delete's, and the others' audit
        // columns stay: a place is no field (ADR 0082).
        assert_eq!(count(db, "revisions").await, revisions_before);
        assert_eq!(reorder_entries(db).await.len(), 0);
        let after: Vec<Model> = rows(db)
            .await
            .into_iter()
            .filter(|row| row.id != b.masodik)
            .collect();
        let before: Vec<Model> = before
            .into_iter()
            .filter(|row| row.id != b.masodik)
            .collect();
        assert_same_audit_columns(&after, &before);
    })
    .await;
}

#[tokio::test]
async fn a_restore_puts_the_banner_last() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let b = banners(db).await;
        delete(db, b.elso).await;
        assert_eq!(list(db).await, [(b.masodik, 0), (b.harmadik, 1)]);
        let restored = run(db, async |txn| {
            banner(b.elso).restore(txn, Actor::System, None).await
        })
        .await
        .expect("restored");
        assert_eq!(restored.position, 2);
        assert_eq!(
            list(db).await,
            [(b.masodik, 0), (b.harmadik, 1), (b.elso, 2)]
        );
        // The first banner of an empty list goes to 0.
        for id in [b.masodik, b.harmadik, b.elso] {
            delete(db, id).await;
        }
        let restored = run(db, async |txn| {
            banner(b.harmadik).restore(txn, Actor::System, None).await
        })
        .await
        .expect("restored");
        assert_eq!(restored.position, 0);
    })
    .await;
}

#[tokio::test]
async fn two_moves_at_the_same_moment_both_count() {
    // The second move waits for the first one's row locks, then reads the
    // positions that the first committed and moves on from there. The
    // sessions start under `REPEATABLE READ`, under which the second would
    // fail; the reorder's own `READ COMMITTED` lets it go on.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let b = banners(db).await;
        default_isolation_level(db, "repeatable read").await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let first = begin_reorder(&pool).await.expect("begin the first move");
            assert_eq!(isolation_level(&first).await, "read committed");
            // Harmadik first: Harmadik, Első, Második.
            banner(b.harmadik)
                .move_to(&first, Actor::System, 0, None)
                .await
                .expect("the first move");
            let first_pid = backend_pid(&first).await;
            let second = async {
                let txn = begin_reorder(&pool).await.expect("begin the second move");
                // Második first, in the list that the first move leaves.
                let moved = banner(b.masodik)
                    .move_to(&txn, Actor::System, 0, None)
                    .await
                    .expect("the second move");
                txn.commit().await.expect("commit the second move");
                moved
            };
            let end_first = async {
                until_blocked_by(db, first_pid).await;
                first.commit().await.expect("commit the first move");
            };
            let (moved, ()) = tokio::join!(second, end_first);
            assert_eq!(moved.position, 0);
        })
        .await;
        assert_eq!(
            list(db).await,
            [(b.masodik, 0), (b.harmadik, 1), (b.elso, 2)]
        );
        assert_eq!(
            reorder_entries(db)
                .await
                .iter()
                .map(|entry| entry.entity_id)
                .collect::<Vec<_>>(),
            [Some(b.harmadik), Some(b.masodik)]
        );
    })
    .await;
}

#[tokio::test]
async fn a_move_waits_for_an_edit_of_the_banner_and_labels_its_entry_with_the_saved_text() {
    // The edit holds the banner's row from its version check to its commit;
    // the move waits for it, then reads the row as the edit left it.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let b = banners(db).await;
        let stored = Model::find_live_by_id(db, b.masodik)
            .await
            .expect("Második");
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let editing = pool.begin().await.expect("begin the edit");
            lock_and_check::<Entity>(
                &editing,
                b.masodik,
                BasedOn::new(stored.updated_at.into(), false),
            )
            .await
            .expect("the stored version");
            let edit_pid = backend_pid(&editing).await;
            let moving = async {
                let txn = begin_reorder(&pool).await.expect("begin the move");
                banner(b.masodik)
                    .move_to(&txn, Actor::System, 0, None)
                    .await
                    .expect("the move");
                txn.commit().await.expect("commit the move");
            };
            let end_edit = async {
                until_blocked_by(db, edit_pid).await;
                banner(b.masodik)
                    .edit(
                        &editing,
                        Actor::System,
                        &input("Második partner", "/pages/masodik"),
                        None,
                        None,
                    )
                    .await
                    .expect("the edit");
                editing.commit().await.expect("commit the edit");
            };
            tokio::join!(moving, end_edit);
        })
        .await;
        assert_eq!(
            list(db).await,
            [(b.masodik, 0), (b.elso, 1), (b.harmadik, 2)]
        );
        let entries = reorder_entries(db).await;
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].label.as_deref(), Some("Második partner"));
        // The edit's revision is the only new one.
        let revisions = revisions::Model::for_record(db, "banners", b.masodik)
            .await
            .expect("revisions");
        assert_eq!(revisions.len(), 2);
    })
    .await;
}

/// A create that holds the table lock while `reorder` (a move or a delete,
/// in a reorder's transaction on `pool`) waits for it with its first
/// `UPDATE`, then adds its banner and commits; returns the created banner.
///
/// - `db`: the test's pool, which watches the wait.
/// - `pool`: the second pool, for both transactions.
/// - `reorder`: the step, which commits its own transaction.
async fn create_beside<F>(db: &DatabaseConnection, pool: &DatabaseConnection, reorder: F) -> Model
where
    F: AsyncFnOnce(&DatabaseConnection),
{
    let creating = pool.begin().await.expect("begin the create");
    // The create's first statement, as `Model::create` runs it.
    creating
        .execute_unprepared("LOCK TABLE banners IN SHARE ROW EXCLUSIVE MODE")
        .await
        .expect("the table lock");
    let create_pid = backend_pid(&creating).await;
    let create = async {
        until_blocked_by(db, create_pid).await;
        let created = Model::create(
            &creating,
            Actor::System,
            &input("Új partner", "/pages/uj"),
            None,
        )
        .await
        .expect("the create does not wait for the reorder");
        creating.commit().await.expect("commit the create");
        created
    };
    let ((), created) = tokio::join!(reorder(pool), create);
    created
}

#[tokio::test]
async fn a_create_while_a_move_waits_and_the_move_both_commit_densely() {
    // The move's row locks let the create's table lock through, and the
    // move's `UPDATE` waits for it; the new banner goes after the moved list.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let b = banners(db).await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let created = create_beside(db, &pool, async |pool| {
                let txn = begin_reorder(pool).await.expect("begin the move");
                banner(b.harmadik)
                    .move_to(&txn, Actor::System, 0, None)
                    .await
                    .expect("the move");
                txn.commit().await.expect("commit the move");
            })
            .await;
            assert_eq!(created.position, 3);
            assert_eq!(
                list(db).await,
                [
                    (b.harmadik, 0),
                    (b.elso, 1),
                    (b.masodik, 2),
                    (created.id, 3)
                ]
            );
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_create_while_a_delete_waits_leaves_no_gap() {
    // The delete locked the three banners before the create added the
    // fourth at 3; its `UPDATE` waited for the create's commit, and it reads
    // the list again after it, so the new banner moves up to 2.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let b = banners(db).await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let created = create_beside(db, &pool, async |pool| {
                let txn = begin_reorder(pool).await.expect("begin the delete");
                banner(b.masodik)
                    .move_to_trash(&txn, Actor::System, None)
                    .await
                    .expect("the delete");
                txn.commit().await.expect("commit the delete");
            })
            .await;
            assert_eq!(created.position, 3, "created last, beside the delete");
            assert_eq!(
                list(db).await,
                [(b.elso, 0), (b.harmadik, 1), (created.id, 2)]
            );
        })
        .await;
    })
    .await;
}
