//! The trash of the `labels` model (parity NEW-05, LBL-01, SHR-12; ADR 0011
//! §3, §5, §6): `ActiveModel::move_to_trash`, `restore` and `purge` pass
//! every check of the trash helper (`tests/support/trash.rs`) for a user and
//! for the system; a restore is refused as `EntityAlreadyExists` while a
//! live label has the name, whatever its case, and `find_live_by_name` names
//! that label; of two steps or saves of one label at the same time, the
//! second waits for the first and then sees what it left; and a page of the
//! trash says when and by whom each label was deleted (§8). Every name is
//! invented.

use std::collections::BTreeSet;

use backend3::{
    domain::{
        activity::{Action, Actor},
        authz::Role,
        history::ShownActor,
        labels::{LIST, LabelInput},
        list_query,
    },
    models::{
        history,
        labels::{ActiveModel, Model},
        revisions, users,
    },
};
use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{
    ActiveValue, ColumnTrait, DatabaseConnection, DatabaseTransaction, EntityTrait,
    IntoActiveModel, QueryFilter, TransactionTrait, sea_query::Expr,
};

use super::labels_write::{LabelSaves, create, input, totals};
use crate::support::{
    admin_probe::account_with,
    concurrent::{commit_once_one_waits, with_second_pool},
    safety_net::entries_of,
    trash::{PurgeEntity, TrashEntity, assert_trash},
    with_app,
};

/// Label `id` as an active model that holds nothing but the id, so that the
/// step's own condition decides, not a finder's.
fn label(id: i64) -> ActiveModel {
    ActiveModel {
        id: ActiveValue::Unchanged(id),
        ..Default::default()
    }
}

impl TrashEntity for LabelSaves {
    async fn move_to_trash(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
    ) -> ModelResult<()> {
        label(id).move_to_trash(txn, actor, None).await.map(|_| ())
    }

    async fn restore(&self, txn: &DatabaseTransaction, actor: Actor, id: i64) -> ModelResult<()> {
        label(id).restore(txn, actor, None).await.map(|_| ())
    }
}

impl PurgeEntity for LabelSaves {
    async fn purge(&self, txn: &DatabaseTransaction, actor: Actor, id: i64) -> ModelResult<()> {
        label(id).purge(txn, actor, None).await.map(|_| ())
    }
}

/// Moves label `id` to the trash and commits.
async fn trash(db: &DatabaseConnection, id: i64) {
    let txn = db.begin().await.expect("begin");
    label(id)
        .move_to_trash(&txn, Actor::System, None)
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
async fn the_label_trash_meets_every_check_for_a_user_and_for_the_system() {
    with_app(|_router, ctx| async move {
        let editor = account_with(&ctx, "cimkek@example.test", &[Role::Writer], &[], |_| {}).await;
        let editor = Actor::User(editor.id);
        let saves = LabelSaves::default();
        assert_trash(&ctx.db, &saves, Actor::System, editor).await;
        assert_trash(&ctx.db, &saves, editor, Actor::System).await;
    })
    .await;
}

#[tokio::test]
async fn each_finder_reads_only_its_own_side_of_the_trash() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = create(db, Actor::System, "Ünnepség", "#123456").await.id;
        let by_name = async |name: &str| {
            Model::find_live_by_name(db, name)
                .await
                .expect("a lookup")
                .map(|label| label.id)
        };
        assert_eq!(by_name("ÜNNEPSÉG").await, Some(id));
        assert_eq!(by_name("Ünnep").await, None);
        assert!(matches!(
            Model::find_trashed_by_id(db, id).await,
            Err(ModelError::EntityNotFound)
        ));
        trash(db, id).await;
        assert_eq!(by_name("ÜNNEPSÉG").await, None);
        assert_eq!(
            Model::find_trashed_by_id(db, id).await.expect("trashed").id,
            id
        );
        assert!(matches!(
            Model::find_live_by_id(db, id).await,
            Err(ModelError::EntityNotFound)
        ));
    })
    .await;
}

#[tokio::test]
async fn a_page_of_the_trash_says_when_and_by_whom_each_label_was_deleted() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let editor = account_with(&ctx, "cimkek@example.test", &[Role::Writer], &[], |_| {}).await;
        let live = create(db, Actor::System, "Alma", "#123456").await.id;
        let by_editor = create(db, Actor::System, "Barack", "#123456").await.id;
        let by_system = create(db, Actor::System, "Citrom", "#123456").await.id;
        run(db, async |txn| {
            label(by_editor)
                .move_to_trash(txn, Actor::User(editor.id), None)
                .await
        })
        .await
        .expect("trashed");
        trash(db, by_system).await;
        let trashed = async || {
            let query = list_query::parse(&LIST, Some("trashed=true")).expect("valid");
            let live = Model::list_live_page(db, &query).await.expect("a page");
            assert_eq!(live.total, 0, "the live finder never shows the trash");
            Model::list_trashed_page(db, &query).await.expect("a page")
        };
        let shown = |active| ShownActor::User {
            name: editor.name.clone(),
            active,
        };

        let page = trashed().await;
        assert_eq!(page.total, 2);
        let rows: Vec<_> = page
            .rows
            .iter()
            .map(|(row, deletion)| (row.id, deletion.by.clone()))
            .collect();
        assert_eq!(
            rows,
            [(by_editor, shown(true)), (by_system, ShownActor::System)]
        );
        for (row, deletion) in &page.rows {
            assert_eq!(row.deleted_at, Some(deletion.at), "{}", row.name);
        }
        assert!(page.rows.iter().all(|(row, _)| row.id != live));

        // A deactivated account keeps its name (ADR 0006 §7).
        users::Entity::update_many()
            .col_expr(users::Column::Active, Expr::value(false))
            .filter(users::Column::Id.eq(editor.id))
            .exec(db)
            .await
            .expect("deactivated");
        assert_eq!(trashed().await.rows[0].1.by, shown(false));
    })
    .await;
}

#[tokio::test]
async fn an_account_that_does_not_exist_is_an_error_and_no_id_reads_nothing() {
    // The foreign keys rule the first out; a wrong name would be worse.
    with_app(|_router, ctx| async move {
        let error = history::shown_accounts(&ctx.db, &BTreeSet::from([404]))
            .await
            .expect_err("no such account");
        assert!(error.to_string().contains("account 404"), "{error}");
        let none = history::shown_accounts(&ctx.db, &BTreeSet::new()).await;
        assert!(none.expect("nothing to read").is_empty());
    })
    .await;
}

#[tokio::test]
async fn a_restore_is_refused_while_a_live_label_has_the_name() {
    // ADR 0011 §3: the live-name index decides, whatever the case.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let first = create(db, Actor::System, "Ünnepség", "#123456").await.id;
        trash(db, first).await;
        let holder = create(db, Actor::System, "ÜNNEPSÉG", "#654321").await.id;
        let before = totals(db).await;
        let restore = async || {
            run(db, async |txn| {
                label(first).restore(txn, Actor::System, None).await
            })
            .await
        };
        let refused = restore().await;
        assert!(
            matches!(refused, Err(ModelError::EntityAlreadyExists)),
            "{refused:?}"
        );
        assert_eq!(totals(db).await, before, "a refused restore writes nothing");
        Model::find_trashed_by_id(db, first)
            .await
            .expect("still in the trash");
        // Once the holder is in the trash too, the name is free.
        trash(db, holder).await;
        assert_eq!(restore().await.expect("restored").name, "Ünnepség");
    })
    .await;
}

#[tokio::test]
async fn a_restore_that_meets_an_uncommitted_name_waits_and_is_then_refused() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = create(db, Actor::System, "Közös", "#123456").await.id;
        trash(db, id).await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let first = pool.begin().await.expect("begin the create");
            Model::create(&first, Actor::System, &input("KÖZÖS", "#000000"), None)
                .await
                .expect("the name is free");
            let restore = run(&pool, async |txn| {
                label(id).restore(txn, Actor::System, None).await
            });
            let (outcome, ()) = tokio::join!(restore, commit_once_one_waits(db, first));
            assert!(
                matches!(outcome, Err(ModelError::EntityAlreadyExists)),
                "{outcome:?}"
            );
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn of_a_restore_and_a_purge_at_the_same_time_only_the_first_happens() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let restored = create(db, Actor::System, "Visszaállított", "#123456")
            .await
            .id;
        let purged = create(db, Actor::System, "Törölt", "#123456").await.id;
        trash(db, restored).await;
        trash(db, purged).await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let first = pool.begin().await.expect("begin the restore");
            label(restored)
                .restore(&first, Actor::System, None)
                .await
                .expect("restored");
            let purge = run(&pool, async |txn| {
                label(restored).purge(txn, Actor::System, None).await
            });
            let (outcome, ()) = tokio::join!(purge, commit_once_one_waits(db, first));
            assert!(
                matches!(outcome, Err(ModelError::EntityNotFound)),
                "a purge after the restore: {outcome:?}"
            );

            let first = pool.begin().await.expect("begin the purge");
            label(purged)
                .purge(&first, Actor::System, None)
                .await
                .expect("purged");
            let restore = run(&pool, async |txn| {
                label(purged).restore(txn, Actor::System, None).await
            });
            let (outcome, ()) = tokio::join!(restore, commit_once_one_waits(db, first));
            assert!(
                matches!(outcome, Err(ModelError::EntityNotFound)),
                "a restore after the purge: {outcome:?}"
            );
        })
        .await;
        // The restored label kept its history, the purged one has none.
        Model::find_live_by_id(db, restored).await.expect("live");
        for (id, expected) in [(restored, 1), (purged, 0)] {
            let left = revisions::Model::for_record(db, "labels", id)
                .await
                .expect("revisions");
            assert_eq!(left.len(), expected, "{id}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_delete_waits_for_a_running_edit_and_its_entry_has_the_new_name() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let old = create(db, Actor::System, "Régi név", "#123456").await;
        let id = old.id;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let edit = pool.begin().await.expect("begin the edit");
            let renamed: LabelInput = input("Új név", "#123456");
            old.into_active_model()
                .edit(&edit, Actor::System, &renamed, None, None)
                .await
                .expect("edited");
            let delete = run(&pool, async |txn| {
                label(id).move_to_trash(txn, Actor::System, None).await
            });
            let (outcome, ()) = tokio::join!(delete, commit_once_one_waits(db, edit));
            assert_eq!(outcome.expect("trashed").name, "Új név");
        })
        .await;
        let entry = entries_of::<LabelSaves>(db, id)
            .await
            .pop()
            .expect("the delete entry");
        assert_eq!(entry.action(), Ok(Action::Delete));
        assert_eq!(entry.label.as_deref(), Some("Új név"));
    })
    .await;
}
