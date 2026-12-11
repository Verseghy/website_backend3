//! The trash of the `users` model (parity RBAC-02, NEW-05; ADR 0006 §2, §7;
//! ADR 0011 §3, §6): `ActiveModel::move_to_trash` and `restore` pass every
//! delete and restore check of the trash helper (`tests/support/trash.rs`)
//! for a user and for the system, with entries that have no label, and change
//! only `active` and `token_version` beside the trash's own columns: a delete
//! deactivates the account and ends its sessions, and a restore brings back
//! the `active` of its latest revision, so a deactivated account comes back
//! deactivated, and one without a revision too. An anonymised account keeps
//! its `deleted_at` but is in no trash: neither list shows it, and neither
//! the finder nor the restore reaches it. An account's purge is its
//! anonymisation, which has checks of its own (`users_anonymise.rs`). Every
//! account is invented.

use backend3::{
    domain::{
        activity::Actor, authz::Role, list_query::parse, trash::LIST as TRASH_LIST, users::LIST,
    },
    models::{
        activity_log::RequestContext,
        global_trash::{page, trashed_rows},
        trash::TrashError,
        users::{ActiveModel, Entity, Model},
    },
};
use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{
    ActiveValue, ConnectionTrait, DatabaseConnection, DatabaseTransaction, TransactionTrait,
};

use super::users_write::{UserSaves, create, stored};
use crate::support::{
    admin_probe::account_with,
    trash::{TrashEntity, assert_delete_and_restore},
    with_app,
};

/// Account `id` as an active model that holds nothing but the id, so that the
/// step's own condition decides, not a finder's.
fn account(id: i64) -> ActiveModel {
    ActiveModel {
        id: ActiveValue::Unchanged(id),
        ..Default::default()
    }
}

impl TrashEntity for UserSaves {
    async fn move_to_trash(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
    ) -> ModelResult<()> {
        account(id)
            .move_to_trash(txn, actor, None)
            .await
            .map(|_| ())
    }

    async fn restore(&self, txn: &DatabaseTransaction, actor: Actor, id: i64) -> ModelResult<()> {
        account(id).restore(txn, actor, None).await.map(|_| ())
    }

    fn other_changed_columns(&self) -> &'static [&'static str] {
        // ADR 0006 §2, §7: a trashed account is deactivated and its sessions
        // end; a restored one is as active as it was.
        &["active", "token_version"]
    }
}

/// Runs `step` in a transaction of its own on `db`, commits it when it
/// succeeds and rolls it back otherwise, and returns its outcome.
async fn run<T, F>(db: &DatabaseConnection, step: F) -> ModelResult<T>
where
    F: AsyncFnOnce(&DatabaseTransaction) -> ModelResult<T>,
{
    let txn = db.begin().await.expect("begin");
    let outcome = step(&txn).await;
    let ended = match outcome {
        Ok(_) => txn.commit().await,
        Err(_) => txn.rollback().await,
    };
    ended.expect("end the transaction");
    outcome
}

/// Moves account `id` to the trash as the system.
async fn delete(db: &DatabaseConnection, id: i64) -> ModelResult<Model> {
    run(db, async |txn| {
        account(id).move_to_trash(txn, Actor::System, None).await
    })
    .await
}

/// Restores account `id` as the system.
async fn restore(db: &DatabaseConnection, id: i64) -> ModelResult<Model> {
    run(db, async |txn| {
        account(id).restore(txn, Actor::System, None).await
    })
    .await
}

/// Deactivates or activates account `id` as the system, which writes a
/// revision.
async fn set_active(db: &DatabaseConnection, id: i64, active: bool) {
    run(db, async |txn| {
        let locked = Model::lock_live_by_id(txn, id).await?;
        let request = RequestContext::default();
        locked.set_active(txn, Actor::System, active, request).await
    })
    .await
    .unwrap_or_else(|error| panic!("set account {id} to {active}: {error}"));
}

#[tokio::test]
async fn the_account_trash_meets_every_check_for_a_user_and_for_the_system() {
    with_app(|_router, ctx| async move {
        let editor = account_with(&ctx, "fiokok@example.test", &[Role::Admin], &[], |_| {}).await;
        let editor = Actor::User(editor.id);
        assert_delete_and_restore(&ctx.db, &UserSaves, Actor::System, editor).await;
        assert_delete_and_restore(&ctx.db, &UserSaves, editor, Actor::System).await;
    })
    .await;
}

#[tokio::test]
async fn a_delete_ends_the_sessions_and_a_restore_brings_back_the_state_of_the_latest_revision() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // Created active, with revision 1.
        let user = create(db, "anna@example.test").await;
        let deleted = delete(db, user.id).await.expect("delete");
        assert_eq!(deleted, stored(db, user.id).await);
        assert!(deleted.deleted_at.is_some());
        assert_eq!((deleted.active, deleted.token_version), (false, 1));
        // Not the save's columns: a delete is no content update (ADR 0011 §2).
        assert_eq!(
            (deleted.updated_at, deleted.updated_by),
            (user.updated_at, user.updated_by)
        );

        let restored = restore(db, user.id).await.expect("restore");
        assert_eq!(restored, stored(db, user.id).await);
        assert_eq!(restored.deleted_at, None);
        // The sessions that the delete ended stay ended.
        assert_eq!((restored.active, restored.token_version), (true, 1));

        // A deactivated account comes back deactivated.
        set_active(db, user.id, false).await;
        let deleted = delete(db, user.id).await.expect("delete the deactivated");
        assert_eq!((deleted.active, deleted.token_version), (false, 3));
        let restored = restore(db, user.id).await.expect("restore the deactivated");
        assert_eq!((restored.active, restored.token_version), (false, 3));

        // And an activated one active again.
        set_active(db, user.id, true).await;
        delete(db, user.id).await.expect("delete the activated");
        let restored = restore(db, user.id).await.expect("restore the activated");
        assert_eq!((restored.active, restored.token_version), (true, 4));
    })
    .await;
}

#[tokio::test]
async fn an_account_without_a_revision_comes_back_deactivated() {
    // Only a seed or a test writes an account without one; nothing tells
    // what it was before the delete, so it stays shut.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let user = account_with(&ctx, "seed@example.test", &[], &[], |_| {}).await;
        assert!(user.active);
        delete(db, user.id).await.expect("delete");
        let restored = restore(db, user.id).await.expect("restore");
        assert_eq!((restored.active, restored.deleted_at), (false, None));
    })
    .await;
}

#[tokio::test]
async fn each_finder_reads_only_its_own_side_of_the_trash_and_a_step_needs_an_id() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let live = create(db, "elo@example.test").await;
        let trashed = create(db, "lomtar@example.test").await;
        delete(db, trashed.id).await.expect("delete");
        let locked = run(db, async |txn| {
            Model::lock_trashed_by_id(txn, trashed.id).await
        });
        assert_eq!(locked.await.expect("in the trash").id, trashed.id);
        for id in [live.id, 999_999] {
            let locked = run(db, async |txn| Model::lock_trashed_by_id(txn, id).await).await;
            assert!(matches!(locked, Err(ModelError::EntityNotFound)), "{id}");
        }
        let live_one = run(db, async |txn| {
            Model::lock_live_by_id(txn, trashed.id).await
        })
        .await;
        assert!(matches!(live_one, Err(ModelError::EntityNotFound)));

        // Both steps refuse a model without an id before any query.
        let no_id = TrashError::NoId {
            entity_type: "users",
        }
        .to_string();
        let restored = run(db, async |txn| {
            ActiveModel::default()
                .restore(txn, Actor::System, None)
                .await
        });
        assert_eq!(restored.await.expect_err("no id").to_string(), no_id);
        let deleted = run(db, async |txn| {
            ActiveModel::default()
                .move_to_trash(txn, Actor::System, None)
                .await
        });
        assert_eq!(deleted.await.expect_err("no id").to_string(), no_id);
    })
    .await;
}

#[tokio::test]
async fn an_anonymised_account_is_in_no_trash_and_never_comes_back() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let trashed = create(db, "lomtar@example.test").await;
        delete(db, trashed.id).await.expect("delete");
        // The shape that the anonymisation leaves (ADR 0006 §7, ADR 0011 §6).
        let anonymised = create(db, "anonim@example.test").await;
        delete(db, anonymised.id).await.expect("delete");
        db.execute_unprepared(&format!(
            "UPDATE users SET email = NULL, anonymised_at = CURRENT_TIMESTAMP, \
             name = 'Törölt felhasználó #{id}' WHERE id = {id}",
            id = anonymised.id
        ))
        .await
        .expect("anonymise");
        let before = stored(db, anonymised.id).await;

        let listed = parse(&LIST, Some("trashed=true")).expect("the trash filter");
        let page_ids = |rows: Vec<(Model, _)>| rows.into_iter().map(|(user, _)| user.id);
        let trash = Model::list_trashed_page(db, &listed)
            .await
            .expect("the page");
        assert_eq!(trash.total, 1);
        assert_eq!(page_ids(trash.rows).collect::<Vec<_>>(), [trashed.id]);
        let everything = parse(&TRASH_LIST, None).expect("the global trash");
        let rows = trashed_rows::<Entity>("users").expect("the accounts have a trash");
        let global = page(db, vec![rows], &everything).await.expect("the page");
        let ids: Vec<_> = global.rows.iter().map(|record| record.id).collect();
        assert_eq!((global.total, ids), (1, vec![trashed.id]));
        assert_eq!(global.rows[0].label, None, "an account has no label");

        let locked = run(db, async |txn| {
            Model::lock_trashed_by_id(txn, anonymised.id).await
        })
        .await;
        assert!(matches!(locked, Err(ModelError::EntityNotFound)));
        let refused = restore(db, anonymised.id).await;
        assert!(matches!(refused, Err(ModelError::EntityNotFound)));
        assert_eq!(stored(db, anonymised.id).await, before, "nothing written");
    })
    .await;
}
