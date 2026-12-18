//! The trash of the `events` model (parity EVT-01, EVT-04, NEW-05, SHR-12;
//! ADR 0011 §3, §5, §6, §8): `ActiveModel::move_to_trash`, `restore` and
//! `purge` pass every check of the trash helper (`tests/support/trash.rs`)
//! for a user and for the system; each finder reads only its own side of the
//! trash; a restore brings back the event as it was, its stored instants
//! included; of two steps or saves of one event at the same time, the second
//! waits for the first and then sees what it left; and a page of the trash
//! says when and by whom each event was deleted, in the live list's order and
//! with its search (§8). Events are written through the model, so the
//! identity hands out the ids; every title is invented.

use backend3::{
    domain::{
        activity::{Action, Actor},
        authz::Role,
        events::LIST,
        history::ShownActor,
        list_query,
    },
    models::{
        events::{ActiveModel, Entity, Model},
        revisions,
    },
};
use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{
    ActiveValue, DatabaseConnection, DatabaseTransaction, EntityTrait, IntoActiveModel,
    TransactionTrait,
};

use super::events_write::{EventSaves, create, input, totals};
use crate::support::{
    admin_probe::account_with,
    concurrent::{commit_once_one_waits, with_second_pool},
    safety_net::entries_of,
    trash::{PurgeEntity, TrashEntity, assert_trash},
    with_app,
};

/// Event `id` as an active model that holds nothing but the id, so that the
/// step's own condition decides, not a finder's.
fn event(id: i64) -> ActiveModel {
    ActiveModel {
        id: ActiveValue::Unchanged(id),
        ..Default::default()
    }
}

impl TrashEntity for EventSaves {
    async fn move_to_trash(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
    ) -> ModelResult<()> {
        event(id).move_to_trash(txn, actor, None).await.map(|_| ())
    }

    async fn restore(&self, txn: &DatabaseTransaction, actor: Actor, id: i64) -> ModelResult<()> {
        event(id).restore(txn, actor, None).await.map(|_| ())
    }
}

impl PurgeEntity for EventSaves {
    async fn purge(&self, txn: &DatabaseTransaction, actor: Actor, id: i64) -> ModelResult<()> {
        event(id).purge(txn, actor, None).await.map(|_| ())
    }
}

/// Creates and commits an event as the system, from 08:00 to 09:30 of the
/// Budapest day `day` (`YYYY-MM-DD`), and returns its id.
async fn create_on(db: &DatabaseConnection, title: &str, day: &str) -> i64 {
    let fields = input(
        title,
        Some("Leírás"),
        "#336699",
        &format!("{day} 08:00:00"),
        &format!("{day} 09:30:00"),
    );
    create(db, Actor::System, &fields).await.id
}

/// Moves event `id` to the trash as `actor` and commits.
async fn trash(db: &DatabaseConnection, actor: Actor, id: i64) {
    let txn = db.begin().await.expect("begin");
    event(id)
        .move_to_trash(&txn, actor, None)
        .await
        .expect("trashed");
    txn.commit().await.expect("commit");
}

/// Runs `write` in a transaction of its own on `db`, commits it when it
/// succeeds and rolls it back otherwise, and returns its outcome.
async fn run<F>(db: &DatabaseConnection, write: F) -> ModelResult<Model>
where
    F: AsyncFnOnce(&DatabaseTransaction) -> ModelResult<Model>,
{
    let txn = db.begin().await.expect("begin");
    let outcome = write(&txn).await;
    let ended = match outcome {
        Ok(_) => txn.commit().await,
        Err(_) => txn.rollback().await,
    };
    ended.expect("end the transaction");
    outcome
}

#[tokio::test]
async fn the_event_trash_meets_every_check_for_a_user_and_for_the_system() {
    with_app(|_router, ctx| async move {
        let secretary =
            account_with(&ctx, "titkar@example.test", &[Role::Secretary], &[], |_| {}).await;
        let secretary = Actor::User(secretary.id);
        assert_trash(&ctx.db, &EventSaves, Actor::System, secretary).await;
        assert_trash(&ctx.db, &EventSaves, secretary, Actor::System).await;
    })
    .await;
}

#[tokio::test]
async fn each_finder_reads_only_its_own_side_of_the_trash_and_a_step_needs_an_id() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = create_on(db, "Tanévnyitó", "2026-09-01").await;
        assert!(matches!(
            Model::find_trashed_by_id(db, id).await,
            Err(ModelError::EntityNotFound)
        ));
        trash(db, Actor::System, id).await;
        assert_eq!(
            Model::find_trashed_by_id(db, id).await.expect("trashed").id,
            id
        );
        assert!(matches!(
            Model::find_live_by_id(db, id).await,
            Err(ModelError::EntityNotFound)
        ));
        let query = list_query::parse(&LIST, None).expect("valid");
        let live = Model::list_live_page(db, &query).await.expect("a page");
        assert_eq!(live.total, 0, "the live list never shows the trash");
        // A step needs the record's id, and writes nothing without it.
        let before = totals(db).await;
        let txn = db.begin().await.expect("begin");
        let refused = ActiveModel::default()
            .restore(&txn, Actor::System, None)
            .await;
        txn.rollback().await.expect("roll back");
        assert!(matches!(refused, Err(ModelError::Any(_))), "{refused:?}");
        assert_eq!(totals(db).await, before);
    })
    .await;
}

#[tokio::test]
async fn a_restore_brings_back_the_event_as_it_was_its_instants_included() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // The repeated autumn hour: the first instant, summer time.
        let stored = create(
            db,
            Actor::System,
            &input(
                "Óraátállítás",
                None,
                "#1E88E5",
                "2026-10-25 02:30:00",
                "2026-10-25 02:45:00",
            ),
        )
        .await;
        let id = stored.id;
        trash(db, Actor::System, id).await;
        let restored = run(db, async |txn| {
            event(id).restore(txn, Actor::System, None).await
        })
        .await
        .expect("restored");
        assert_eq!(
            (
                restored.title,
                restored.description,
                restored.color,
                restored.starts_at,
                restored.ends_at,
            ),
            (
                stored.title,
                stored.description,
                stored.color,
                stored.starts_at,
                stored.ends_at,
            )
        );
        assert_eq!((restored.deleted_at, restored.deleted_by), (None, None));
    })
    .await;
}

#[tokio::test]
async fn a_page_of_the_trash_says_when_and_by_whom_each_event_was_deleted() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let secretary =
            account_with(&ctx, "titkar@example.test", &[Role::Secretary], &[], |_| {}).await;
        let live = create_on(db, "Élő esemény", "2026-11-01").await;
        let earlier = create_on(db, "Őszi kirándulás", "2026-10-10").await;
        let later = create_on(db, "Téli koncert", "2026-12-18").await;
        trash(db, Actor::User(secretary.id), earlier).await;
        trash(db, Actor::System, later).await;
        let page = async |params: &str| {
            let query = list_query::parse(&LIST, Some(params)).expect("valid");
            let live = Model::list_live_page(db, &query).await.expect("a page");
            assert!(live.rows.iter().all(|row| row.deleted_at.is_none()));
            Model::list_trashed_page(db, &query).await.expect("a page")
        };

        // The latest start first, as the live list orders them.
        let trashed = page("trashed=true").await;
        assert_eq!(trashed.total, 2);
        let rows: Vec<_> = trashed
            .rows
            .iter()
            .map(|(row, deletion)| (row.id, deletion.by.clone()))
            .collect();
        let by_secretary = ShownActor::User {
            name: secretary.name.clone(),
            active: true,
        };
        assert_eq!(rows, [(later, ShownActor::System), (earlier, by_secretary)]);
        for (row, deletion) in &trashed.rows {
            assert_eq!(row.deleted_at, Some(deletion.at), "{}", row.title);
        }
        assert!(trashed.rows.iter().all(|(row, _)| row.id != live));

        // The search and the sorts of the live list.
        let searched = page("trashed=true&q=kirandulas").await;
        let ids: Vec<_> = searched.rows.iter().map(|(row, _)| row.id).collect();
        assert_eq!((ids, searched.total), (vec![earlier], 1));
        let ascending = page("trashed=true&sort=starts_at&order=ASC").await;
        let ids: Vec<_> = ascending.rows.iter().map(|(row, _)| row.id).collect();
        assert_eq!(ids, [earlier, later]);
    })
    .await;
}

#[tokio::test]
async fn of_a_restore_and_a_purge_at_the_same_time_only_the_first_happens() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let restored = create_on(db, "Visszaállított", "2026-09-01").await;
        let purged = create_on(db, "Törölt", "2026-09-02").await;
        trash(db, Actor::System, restored).await;
        trash(db, Actor::System, purged).await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let first = pool.begin().await.expect("begin the restore");
            event(restored)
                .restore(&first, Actor::System, None)
                .await
                .expect("restored");
            let purge = run(&pool, async |txn| {
                event(restored).purge(txn, Actor::System, None).await
            });
            let (outcome, ()) = tokio::join!(purge, commit_once_one_waits(db, first));
            assert!(
                matches!(outcome, Err(ModelError::EntityNotFound)),
                "a purge after the restore: {outcome:?}"
            );

            let first = pool.begin().await.expect("begin the purge");
            event(purged)
                .purge(&first, Actor::System, None)
                .await
                .expect("purged");
            let restore = run(&pool, async |txn| {
                event(purged).restore(txn, Actor::System, None).await
            });
            let (outcome, ()) = tokio::join!(restore, commit_once_one_waits(db, first));
            assert!(
                matches!(outcome, Err(ModelError::EntityNotFound)),
                "a restore after the purge: {outcome:?}"
            );
        })
        .await;
        // The restored event kept its history, the purged one has none, and
        // its row is gone.
        Model::find_live_by_id(db, restored).await.expect("live");
        for (id, expected) in [(restored, 1), (purged, 0)] {
            let left = revisions::Model::for_record(db, "events", id)
                .await
                .expect("revisions");
            assert_eq!(left.len(), expected, "{id}");
        }
        let row = Entity::find_by_id(purged).one(db).await.expect("a query");
        assert_eq!(row, None);
    })
    .await;
}

#[tokio::test]
async fn a_delete_waits_for_a_running_edit_and_its_entry_has_the_new_title() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let old = create(
            db,
            Actor::System,
            &input(
                "Régi cím",
                None,
                "#336699",
                "2026-09-01 08:00:00",
                "2026-09-01 09:00:00",
            ),
        )
        .await;
        let id = old.id;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let edit = pool.begin().await.expect("begin the edit");
            let renamed = input(
                "Új cím",
                None,
                "#336699",
                "2026-09-01 08:00:00",
                "2026-09-01 09:00:00",
            );
            old.into_active_model()
                .edit(&edit, Actor::System, &renamed, None, None)
                .await
                .expect("edited");
            let delete = run(&pool, async |txn| {
                event(id).move_to_trash(txn, Actor::System, None).await
            });
            let (outcome, ()) = tokio::join!(delete, commit_once_one_waits(db, edit));
            assert_eq!(outcome.expect("trashed").title, "Új cím");
        })
        .await;
        let entry = entries_of::<EventSaves>(db, id)
            .await
            .pop()
            .expect("the delete entry");
        assert_eq!(entry.action(), Ok(Action::Delete));
        assert_eq!(entry.label.as_deref(), Some("Új cím"));
    })
    .await;
}

#[tokio::test]
async fn an_edit_that_waited_for_a_delete_finds_no_event_and_writes_nothing() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let stored = create_on(db, "Törlendő", "2026-09-01").await;
        let live = Model::find_live_by_id(db, stored).await.expect("live");
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let delete = pool.begin().await.expect("begin the delete");
            event(stored)
                .move_to_trash(&delete, Actor::System, None)
                .await
                .expect("trashed");
            let before = totals(db).await;
            let changed = input(
                "Módosított",
                None,
                "#336699",
                "2026-09-01 08:00:00",
                "2026-09-01 09:00:00",
            );
            let edit = run(&pool, async |txn| {
                live.into_active_model()
                    .edit(txn, Actor::System, &changed, None, None)
                    .await
            });
            let (outcome, ()) = tokio::join!(edit, commit_once_one_waits(db, delete));
            assert!(
                matches!(outcome, Err(ModelError::EntityNotFound)),
                "an edit after the delete: {outcome:?}"
            );
            // The delete's entry is the one row more; the edit wrote none.
            let (events, revisions, entries) = totals(db).await;
            assert_eq!(
                (events, revisions, entries),
                (before.0, before.1, before.2 + 1)
            );
        })
        .await;
        let trashed = Model::find_trashed_by_id(db, stored)
            .await
            .expect("trashed");
        assert_eq!(trashed.title, "Törlendő");
    })
    .await;
}

#[tokio::test]
async fn the_purge_leaves_the_other_events_and_their_revisions_alone() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let kept = create_on(db, "Marad", "2026-09-01").await;
        let purged = create_on(db, "Megy", "2026-09-02").await;
        trash(db, Actor::System, kept).await;
        trash(db, Actor::System, purged).await;
        let left = run(db, async |txn| {
            event(purged).purge(txn, Actor::System, None).await
        })
        .await
        .expect("purged");
        assert_eq!(left.id, purged, "the row as it was");
        Model::find_trashed_by_id(db, kept)
            .await
            .expect("still in the trash");
        let revisions = revisions::Model::for_record(db, "events", kept)
            .await
            .expect("revisions");
        assert_eq!(revisions.len(), 1, "the create's");
        // The purge's entry keeps the title, so the log stays readable.
        let entry = entries_of::<EventSaves>(db, purged)
            .await
            .pop()
            .expect("the purge entry");
        assert_eq!(entry.action(), Ok(Action::Purge));
        assert_eq!(entry.label.as_deref(), Some("Megy"));
        let row = Entity::find_by_id(purged).one(db).await.expect("a query");
        assert_eq!(row, None);
    })
    .await;
}
