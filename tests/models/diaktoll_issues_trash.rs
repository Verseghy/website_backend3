//! The trash of the `diaktoll_issues` model (parity NEW-04, NEW-05; ADR 0011
//! §3, §5, §6): `ActiveModel::move_to_trash`, `restore` and `purge` pass
//! every check of the trash helper (`tests/support/trash.rs`) for a user and
//! for the system, with entries labelled with the title; a page of the trash
//! says when and by whom each issue was deleted (§8); and a purge leaves the
//! issue's files in the media library, which owns them (§6). Every title is
//! invented.

use std::fs;

use backend3::{
    domain::{
        activity::Actor, authz::Permission, diaktoll::LIST, history::ShownActor, list_query,
        owned_files::FILE_OWNERS,
    },
    models::diaktoll_issues::{ActiveModel, Model},
};
use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{ActiveValue, DatabaseConnection, DatabaseTransaction, TransactionTrait};

use super::diaktoll_issues_write::{IssueSaves, PDF, create};
use crate::support::{
    TempMedia,
    admin_probe::account_with,
    trash::{PurgeEntity, TrashEntity, assert_trash},
    with_app,
};

/// Issue `id` as an active model that holds nothing but the id, so that the
/// step's own condition decides, not a finder's.
fn issue(id: i64) -> ActiveModel {
    ActiveModel {
        id: ActiveValue::Unchanged(id),
        ..Default::default()
    }
}

impl TrashEntity for IssueSaves {
    async fn move_to_trash(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
    ) -> ModelResult<()> {
        issue(id).move_to_trash(txn, actor, None).await.map(|_| ())
    }

    async fn restore(&self, txn: &DatabaseTransaction, actor: Actor, id: i64) -> ModelResult<()> {
        issue(id).restore(txn, actor, None).await.map(|_| ())
    }
}

impl PurgeEntity for IssueSaves {
    async fn purge(&self, txn: &DatabaseTransaction, actor: Actor, id: i64) -> ModelResult<()> {
        issue(id).purge(txn, actor, None).await.map(|_| ())
    }
}

/// Runs `step` in a transaction of its own on `db`, commits it when it
/// succeeds and rolls it back otherwise, and returns its outcome.
async fn run<F>(db: &DatabaseConnection, step: F) -> ModelResult<Model>
where
    F: AsyncFnOnce(&DatabaseTransaction) -> ModelResult<Model>,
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

#[tokio::test]
async fn the_issue_trash_meets_every_check_for_a_user_and_for_the_system() {
    with_app(|_router, ctx| async move {
        let editor = account_with(
            &ctx,
            "diaktoll@example.test",
            &[],
            &[Permission::EditDiaktoll],
            |_| {},
        )
        .await;
        let editor = Actor::User(editor.id);
        assert_trash(&ctx.db, &IssueSaves, Actor::System, editor).await;
        assert_trash(&ctx.db, &IssueSaves, editor, Actor::System).await;
    })
    .await;
}

#[tokio::test]
async fn a_page_of_the_trash_says_when_and_by_whom_each_issue_was_deleted() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let editor = account_with(
            &ctx,
            "diaktoll@example.test",
            &[],
            &[Permission::EditDiaktoll],
            |_| {},
        )
        .await;
        let live = create(db, Actor::System, "Élő").await.id;
        let by_editor = create(db, Actor::System, "Törölt").await.id;
        let by_system = create(db, Actor::System, "Rendszer törölte").await.id;
        run(db, async |txn| {
            issue(by_editor)
                .move_to_trash(txn, Actor::User(editor.id), None)
                .await
        })
        .await
        .expect("trashed");
        run(db, async |txn| {
            issue(by_system)
                .move_to_trash(txn, Actor::System, None)
                .await
        })
        .await
        .expect("trashed");

        let query =
            list_query::parse(&LIST, Some("trashed=true&sort=id&order=ASC")).expect("valid");
        let page = Model::list_trashed_page(db, &query).await.expect("a page");
        assert_eq!(page.total, 2);
        let rows: Vec<_> = page
            .rows
            .iter()
            .map(|(row, deletion)| (row.id, deletion.by.clone()))
            .collect();
        assert_eq!(
            rows,
            [
                (
                    by_editor,
                    ShownActor::User {
                        name: editor.name.clone(),
                        active: true
                    }
                ),
                (by_system, ShownActor::System),
            ]
        );
        for (row, deletion) in &page.rows {
            assert_eq!(row.deleted_at, Some(deletion.at), "{}", row.title);
        }
        assert!(page.rows.iter().all(|(row, _)| row.id != live));
    })
    .await;
}

#[tokio::test]
async fn a_restore_needs_nothing_else_and_a_step_in_the_wrong_state_is_not_found() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = create(db, Actor::System, "Ősz").await.id;
        let restore = async || {
            run(db, async |txn| {
                issue(id).restore(txn, Actor::System, None).await
            })
            .await
        };
        assert!(matches!(restore().await, Err(ModelError::EntityNotFound)));
        run(db, async |txn| {
            issue(id).move_to_trash(txn, Actor::System, None).await
        })
        .await
        .expect("trashed");
        assert_eq!(restore().await.expect("restored").title, "Ősz");
    })
    .await;
}

#[tokio::test]
async fn a_purge_leaves_the_files_in_the_media_library() {
    // ADR 0011 §6: the PDF and the cover are media-library files, which no
    // record owns, so no purge removes them, and no job is queued for them.
    with_app(|_router, ctx| async move {
        let media = TempMedia::new();
        let folder = media.settings().root.join("uploads/diaktoll");
        fs::create_dir_all(&folder).expect("the folder");
        let file = media.settings().root.join(PDF);
        fs::write(&file, b"%PDF-1.7").expect("the PDF");
        let db = &ctx.db;
        let id = create(db, Actor::System, "Ősz").await.id;
        run(db, async |txn| {
            issue(id).move_to_trash(txn, Actor::System, None).await
        })
        .await
        .expect("trashed");
        run(db, async |txn| {
            issue(id).purge(txn, Actor::System, None).await
        })
        .await
        .expect("purged");
        assert!(matches!(
            Model::find_trashed_by_id(db, id).await,
            Err(ModelError::EntityNotFound)
        ));
        assert_eq!(fs::read(&file).expect("still there"), b"%PDF-1.7");
        // No column of the table is an owner of files.
        assert!(
            FILE_OWNERS
                .iter()
                .all(|owner| owner.entity != "diaktoll_issues")
        );
    })
    .await;
}
