//! The trash of the `posts` model (parity POS-H01, POS-H10, NEW-05, SHR-15,
//! MEDIA-01; ADR 0011 §3, §5, §6): `ActiveModel::move_to_trash`, `restore`
//! and `purge` pass every check of the trash helper (`tests/support/trash.rs`)
//! for a user and for the system, with entries labelled with the title; each
//! finder reads only its own side of the trash; a post in the trash keeps its
//! author, its labels, the link of a label in the trash and its flags, and a
//! restore brings them back; a restore is refused while the post's author is
//! in the trash, and names the author; a restore and a delete of the author
//! that meet each other see each other, whichever comes first; and a purge
//! removes the post's links to labels and its revisions, not the labels, and
//! returns the files of every index and gallery image that the post ever had.
//! Every post, author and label is invented.

use std::collections::BTreeSet;

use backend3::{
    domain::{
        activity::{Action, Actor},
        authz::Role,
        owned_files::{FILE_OWNERS, OwnedPath},
        posts::{GALLERY_OWNER, INDEX_IMAGE_OWNER, PostFlags},
        trash::Dependents,
    },
    models::{
        authors, post_labels,
        posts::{ActiveModel, AuthorInTrash, EditPostError, Model, author_in_trash},
    },
};
use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{
    ActiveValue, ConnectionTrait, DatabaseConnection, DatabaseTransaction, IntoActiveModel,
    TransactionTrait,
};

use super::posts_write::{
    IMAGE, PostSaves, create, edit_gallery, flagged, insert_links, label_ids, latest_entry, links,
    scalar, stored,
};
use crate::support::{
    admin_probe::account_with,
    concurrent::{commit_once_one_waits, with_second_pool},
    trash::{PurgeEntity, TrashEntity, assert_trash},
    with_app,
};

/// Post `id` as an active model that holds nothing but the id, so that the
/// step's own condition decides, not a finder's.
fn post(id: i64) -> ActiveModel {
    ActiveModel {
        id: ActiveValue::Unchanged(id),
        ..Default::default()
    }
}

/// Author `id` as an active model that holds nothing but the id.
fn author(id: i64) -> authors::ActiveModel {
    authors::ActiveModel {
        id: ActiveValue::Unchanged(id),
        ..Default::default()
    }
}

impl TrashEntity for PostSaves {
    async fn move_to_trash(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
    ) -> ModelResult<()> {
        post(id).move_to_trash(txn, actor, None).await.map(|_| ())
    }

    async fn restore(&self, txn: &DatabaseTransaction, actor: Actor, id: i64) -> ModelResult<()> {
        post(id).restore(txn, actor, None).await.map(|_| ())
    }
}

impl PurgeEntity for PostSaves {
    async fn purge(&self, txn: &DatabaseTransaction, actor: Actor, id: i64) -> ModelResult<()> {
        post(id)
            .purge(txn, actor, FILE_OWNERS, None)
            .await
            .map(|_| ())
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

/// Moves post `id` to the trash as the system.
async fn delete(db: &DatabaseConnection, id: i64) -> ModelResult<Model> {
    run(db, async |txn| {
        post(id).move_to_trash(txn, Actor::System, None).await
    })
    .await
}

/// Restores post `id` as the system.
async fn restore(db: &DatabaseConnection, id: i64) -> ModelResult<Model> {
    run(db, async |txn| {
        post(id).restore(txn, Actor::System, None).await
    })
    .await
}

/// Deletes post `id` for good as the system, and returns its files.
async fn purge(db: &DatabaseConnection, id: i64) -> ModelResult<Vec<OwnedPath>> {
    run(db, async |txn| {
        let purged = post(id).purge(txn, Actor::System, FILE_OWNERS, None);
        purged.await.map(|(_, files)| files)
    })
    .await
}

/// Moves author `id` to the trash as the system.
async fn delete_author(db: &DatabaseConnection, id: i64) -> ModelResult<authors::Model> {
    run(db, async |txn| {
        author(id).move_to_trash(txn, Actor::System, None).await
    })
    .await
}

/// The author in the trash that `outcome` was refused for.
fn trashed_author<T: std::fmt::Debug>(outcome: ModelResult<T>) -> AuthorInTrash {
    let error = outcome.expect_err("the author is in the trash");
    author_in_trash(&error)
        .unwrap_or_else(|| panic!("another error: {error}"))
        .clone()
}

/// How many activity entries name post `id` with `action`.
async fn entries(db: &DatabaseConnection, id: i64, action: Action) -> i64 {
    scalar(
        db,
        &format!(
            "SELECT count(*) FROM activity_log WHERE entity_type = 'posts' \
             AND entity_id = {id} AND action = '{}'",
            action.as_str()
        ),
    )
    .await
}

#[tokio::test]
async fn the_post_trash_meets_every_check_for_a_user_and_for_the_system() {
    with_app(|_router, ctx| async move {
        insert_links(&ctx.db).await;
        let editor = account_with(&ctx, "iro@example.test", &[Role::Writer], &[], |_| {}).await;
        let editor = Actor::User(editor.id);
        assert_trash(&ctx.db, &PostSaves, Actor::System, editor).await;
        assert_trash(&ctx.db, &PostSaves, editor, Actor::System).await;
        // The entries keep the title, which outlives the purged row (ADR 0011
        // §5).
        let labelled = scalar(
            &ctx.db,
            "SELECT count(*) FROM activity_log WHERE entity_type = 'posts' \
             AND action IN ('delete', 'restore', 'purge') AND label LIKE 'Hír%'",
        )
        .await;
        assert!(labelled >= 6, "{labelled} labelled trash entries");
    })
    .await;
}

#[tokio::test]
async fn each_finder_reads_only_its_own_side_of_the_trash_and_a_step_needs_an_id() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_links(db).await;
        let id = create(db, &links(&[2], Some(7))).await.id;
        let trashed = Model::find_trashed_by_id(db, id).await;
        assert!(matches!(trashed, Err(ModelError::EntityNotFound)));
        let row = Model::find_trashed_row_by_id(db, id).await;
        assert!(matches!(row, Err(ModelError::EntityNotFound)));
        let locked = run(db, async |txn| Model::lock_trashed_by_id(txn, id).await).await;
        assert!(matches!(locked, Err(ModelError::EntityNotFound)));

        let deleted = delete(db, id).await.expect("trashed");
        assert_eq!(
            Model::find_trashed_by_id(db, id).await.expect("trashed"),
            deleted
        );
        let row = Model::find_trashed_row_by_id(db, id).await.expect("a row");
        assert_eq!(
            (
                row.title.as_str(),
                row.label_ids.as_slice(),
                row.author_name.as_deref()
            ),
            ("Hír", [2].as_slice(), Some("Próba szakkör"))
        );
        let locked = run(db, async |txn| Model::lock_trashed_by_id(txn, id).await).await;
        assert_eq!(locked.expect("trashed"), deleted);
        let live = Model::find_live_by_id(db, id).await;
        assert!(matches!(live, Err(ModelError::EntityNotFound)));
        let live = Model::find_live_row_by_id(db, id).await;
        assert!(matches!(live, Err(ModelError::EntityNotFound)));

        let restored = run(db, async |txn| {
            ActiveModel::default()
                .restore(txn, Actor::System, None)
                .await
        })
        .await;
        let purged = run(db, async |txn| {
            let nobody = ActiveModel::default();
            nobody.purge(txn, Actor::System, FILE_OWNERS, None).await
        })
        .await;
        for error in [restored.expect_err("no id"), purged.expect_err("no id")] {
            assert_eq!(error.to_string(), EditPostError::NoId.to_string());
            assert_eq!(author_in_trash(&error), None);
        }
    })
    .await;
}

#[tokio::test]
async fn a_post_in_the_trash_keeps_its_author_labels_and_flags_and_a_restore_brings_them_back() {
    // POS-H10: the trash keeps the author and the labels, and the link of a
    // label in the trash (research: DECISIONS R48 (D208)).
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_links(db).await;
        let id = create(db, &flagged(Some(7), PostFlags::default())).await.id;
        db.execute_unprepared(&format!(
            "UPDATE posts SET published = true, featured = true WHERE id = {id}; \
             INSERT INTO post_labels (post_id, label_id) VALUES ({id}, 2), ({id}, 3); \
             UPDATE labels SET deleted_at = now() WHERE id = 3"
        ))
        .await
        .expect("a published, featured post with a label in the trash");
        let before = stored(db, id).await;
        assert_eq!((before.published, before.featured), (true, true));

        let deleted = delete(db, id).await.expect("trashed");
        assert_eq!(
            Model {
                deleted_at: deleted.deleted_at,
                deleted_by: None,
                ..before.clone()
            },
            deleted
        );
        assert_eq!(label_ids(db, id).await, [2, 3]);

        let restored = restore(db, id).await.expect("restored");
        assert_eq!(
            (
                restored.author_id,
                restored.published,
                restored.featured,
                restored.deleted_at
            ),
            (Some(7), true, true, None)
        );
        assert_eq!(label_ids(db, id).await, [2, 3]);
        assert_eq!(entries(db, id, Action::Restore).await, 1);
    })
    .await;
}

#[tokio::test]
async fn a_restore_is_refused_while_the_author_is_in_the_trash_and_names_it() {
    // ADR 0011 §3: a row that the post depends on is in the trash.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_links(db).await;
        let draft = create(db, &links(&[], Some(7))).await.id;
        let without_author = create(db, &links(&[2], None)).await.id;
        for id in [draft, without_author] {
            delete(db, id).await.expect("trashed");
        }
        // Its only post is in the trash, so the author may go too.
        delete_author(db, 7).await.expect("the author is trashed");

        let refused = trashed_author(restore(db, draft).await);
        assert_eq!(
            refused,
            AuthorInTrash {
                author_id: 7,
                name: "Próba szakkör".to_owned(),
            }
        );
        // Nothing was written.
        Model::find_trashed_by_id(db, draft)
            .await
            .expect("still in the trash");
        assert_eq!(entries(db, draft, Action::Restore).await, 0);
        // A post without an author has nothing in its way.
        restore(db, without_author).await.expect("restored");

        run(db, async |txn| {
            author(7).restore(txn, Actor::System, None).await
        })
        .await
        .expect("the author is back");
        let restored = restore(db, draft).await.expect("restored");
        assert_eq!(restored.author_id, Some(7));
    })
    .await;
}

#[tokio::test]
async fn a_restore_that_waited_for_a_delete_of_the_author_is_refused() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_links(db).await;
        let id = create(db, &links(&[], Some(7))).await.id;
        delete(db, id).await.expect("trashed");
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let first = pool.begin().await.expect("begin the author's delete");
            author(7)
                .move_to_trash(&first, Actor::System, None)
                .await
                .expect("no live post has the author");
            let (outcome, ()) = tokio::join!(restore(&pool, id), commit_once_one_waits(db, first));
            assert_eq!(trashed_author(outcome).author_id, 7);
        })
        .await;
        Model::find_trashed_by_id(db, id)
            .await
            .expect("still in the trash");
    })
    .await;
}

#[tokio::test]
async fn a_delete_of_the_author_that_waited_for_a_restore_finds_the_post() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_links(db).await;
        let id = create(db, &links(&[], Some(7))).await.id;
        delete(db, id).await.expect("trashed");
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let first = pool.begin().await.expect("begin the restore");
            post(id)
                .restore(&first, Actor::System, None)
                .await
                .expect("the author is live");
            let (outcome, ()) =
                tokio::join!(delete_author(&pool, 7), commit_once_one_waits(db, first));
            let error = outcome.expect_err("the restored post has the author");
            assert_eq!(
                authors::posts_in_the_way(&error),
                Some(&Dependents {
                    total: 1,
                    names: vec!["Hír".to_owned()],
                }),
                "{error}"
            );
        })
        .await;
        Model::find_live_by_id(db, id).await.expect("restored");
    })
    .await;
}

#[tokio::test]
async fn a_purge_removes_the_links_and_revisions_and_returns_every_file_the_post_had() {
    // ADR 0011 §6: the row, its `post_labels` rows and its revisions; then the
    // owned files, the index image and the gallery, also those that only a
    // revision still names.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_links(db).await;
        let next = links(&[2, 3], Some(7));
        let created = create(db, &next).await;
        let id = created.id;
        let other = create(db, &links(&[2], None)).await.id;
        let replaced = "index/2a3b.png".to_owned();
        run(db, async |txn| {
            let saved = Model::find_live_by_id(txn, id)
                .await?
                .into_active_model()
                .set_index_image(txn, Actor::System, replaced.clone(), None)
                .await?;
            let saved = saved
                .into_active_model()
                .add_gallery_image(txn, Actor::System, "a.jpg".to_owned(), None)
                .await?;
            saved
                .into_active_model()
                .add_gallery_image(txn, Actor::System, "b.jpg".to_owned(), None)
                .await
        })
        .await
        .expect("two images and a new index image");
        // The first index image again, and only the second gallery image: the
        // others are named by revisions alone.
        edit_gallery(db, id, &next, &["b.jpg"])
            .await
            .expect("an edit");
        assert_eq!(stored(db, id).await.index_image.as_deref(), Some(IMAGE));

        delete(db, id).await.expect("trashed");
        // The trash keeps the files and the links (POS-H10).
        assert_eq!(label_ids(db, id).await, [2, 3]);
        let files = purge(db, id).await.expect("purged");
        let paths: BTreeSet<&str> = files.iter().map(OwnedPath::path).collect();
        assert_eq!(paths.len(), files.len(), "each file once: {files:?}");
        let index = |value: &str| OwnedPath::from_stored_value(INDEX_IMAGE_OWNER.folder, value);
        let gallery = |value: &str| OwnedPath::from_stored_value(GALLERY_OWNER.folder, value);
        let expected = [
            index(IMAGE),
            index(&replaced),
            gallery("a.jpg"),
            gallery("b.jpg"),
        ]
        .map(|path| path.expect("an owned file"));
        assert_eq!(
            paths,
            expected
                .iter()
                .map(OwnedPath::path)
                .collect::<BTreeSet<_>>()
        );

        // The links went with the row; the labels and the other post stayed.
        assert_eq!(label_ids(db, id).await, Vec::<i64>::new());
        assert_eq!(label_ids(db, other).await, [2]);
        let labels = scalar(db, "SELECT count(*) FROM labels WHERE id IN (2, 3)").await;
        assert_eq!(labels, 2);
        let revisions = format!(
            "SELECT count(*) FROM revisions WHERE entity_type = 'posts' AND entity_id = {id}"
        );
        assert_eq!(scalar(db, &revisions).await, 0);
        assert_eq!(entries(db, id, Action::Purge).await, 1);
        let entry = latest_entry(db, id).await;
        assert_eq!(
            (entry.action(), entry.label.as_deref()),
            (Ok(Action::Purge), Some("Hír"))
        );
        // A live post is not found by a purge: the state is asked first.
        let live = purge(db, other).await;
        assert!(matches!(live, Err(ModelError::EntityNotFound)), "{live:?}");
        let links = post_labels::Model::label_ids(db, other).await;
        assert_eq!(links.expect("the links"), [2]);
    })
    .await;
}
