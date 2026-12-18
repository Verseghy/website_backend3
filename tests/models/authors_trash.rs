//! The trash of the `authors` model (parity AUT-04, NEW-05, SHR-15; ADR 0011
//! §3, §5, §6): `ActiveModel::move_to_trash`, `restore` and `purge` pass every
//! check of the trash helper (`tests/support/trash.rs`) for a user and for the
//! system, with entries that have no label; a delete is refused while a live
//! post has the author, a draft included, and a purge while any post has it,
//! each with the newest posts by title and the number of all; a delete waits
//! for a post save that names the author and is then refused, and a post save
//! that waited for the delete is; and a purge returns the files of every image
//! that the author ever had, one that it got while the purge waited included.
//! Every author and post is invented.

use backend3::{
    domain::{
        activity::Actor,
        authors::IMAGE_OWNER,
        authz::Role,
        input::{FieldError, FieldRule},
        owned_files::{FILE_OWNERS, OwnedPath},
        posts::{AUTHOR_ID_FIELD, PostFlags, PostInput},
        trash::Dependents,
    },
    models::{
        authors::{ActiveModel, EditAuthorError, Model, posts_in_the_way},
        posts,
        revisions::refused_field,
    },
};
use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{
    ActiveValue, ConnectionTrait, DatabaseConnection, DatabaseTransaction, TransactionTrait,
};

use super::authors_write::{AuthorSaves, create, set_image};
use crate::support::{
    admin_probe::account_with,
    concurrent::{commit_once_one_waits, with_second_pool},
    trash::{PurgeEntity, TrashEntity, assert_trash},
    with_app,
};

/// Author `id` as an active model that holds nothing but the id, so that the
/// step's own condition decides, not a finder's.
fn author(id: i64) -> ActiveModel {
    ActiveModel {
        id: ActiveValue::Unchanged(id),
        ..Default::default()
    }
}

impl TrashEntity for AuthorSaves {
    async fn move_to_trash(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
    ) -> ModelResult<()> {
        author(id).move_to_trash(txn, actor, None).await.map(|_| ())
    }

    async fn restore(&self, txn: &DatabaseTransaction, actor: Actor, id: i64) -> ModelResult<()> {
        author(id).restore(txn, actor, None).await.map(|_| ())
    }
}

impl PurgeEntity for AuthorSaves {
    async fn purge(&self, txn: &DatabaseTransaction, actor: Actor, id: i64) -> ModelResult<()> {
        author(id)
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

/// Moves author `id` to the trash as the system.
async fn delete(db: &DatabaseConnection, id: i64) -> ModelResult<Model> {
    run(db, async |txn| {
        author(id).move_to_trash(txn, Actor::System, None).await
    })
    .await
}

/// Deletes author `id` for good as the system, and returns its files.
async fn purge(db: &DatabaseConnection, id: i64) -> ModelResult<Vec<OwnedPath>> {
    run(db, async |txn| {
        let purged = author(id).purge(txn, Actor::System, FILE_OWNERS, None);
        purged.await.map(|(_, files)| files)
    })
    .await
}

/// Saves a new draft called `title` with the author `author_id` on `txn`.
async fn draft(
    txn: &DatabaseTransaction,
    title: &str,
    author_id: i64,
) -> ModelResult<posts::Model> {
    let day = "2026-10-24".parse().ok();
    let flags = PostFlags::default();
    let input = PostInput::check(title, None, day, [], Some(author_id), "#1E88E5", flags)
        .unwrap_or_else(|error| panic!("{title}: {error}"));
    posts::Model::create(
        txn,
        Actor::System,
        &input,
        "index/0f1e.jpg".to_owned(),
        None,
    )
    .await
}

/// The posts in the way that `outcome` was refused for.
fn refusal<T: std::fmt::Debug>(outcome: ModelResult<T>) -> Dependents {
    let error = outcome.expect_err("posts are in the way");
    posts_in_the_way(&error)
        .unwrap_or_else(|| panic!("another error: {error}"))
        .clone()
}

/// `total` posts, of which a refusal names `names`.
fn dependents(total: i64, names: &[&str]) -> Dependents {
    Dependents {
        total,
        names: names.iter().map(|&name| name.to_owned()).collect(),
    }
}

#[tokio::test]
async fn the_author_trash_meets_every_check_for_a_user_and_for_the_system() {
    with_app(|_router, ctx| async move {
        let editor = account_with(&ctx, "szerzok@example.test", &[Role::Writer], &[], |_| {}).await;
        let editor = Actor::User(editor.id);
        assert_trash(&ctx.db, &AuthorSaves, Actor::System, editor).await;
        assert_trash(&ctx.db, &AuthorSaves, editor, Actor::System).await;
    })
    .await;
}

#[tokio::test]
async fn each_finder_reads_only_its_own_side_of_the_trash_and_a_step_needs_an_id() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = create(db, "Alma kör", None).await.id;
        let trashed = Model::find_trashed_by_id(db, id).await;
        assert!(matches!(trashed, Err(ModelError::EntityNotFound)));
        delete(db, id).await.expect("trashed");
        let trashed = Model::find_trashed_by_id(db, id).await.expect("trashed");
        assert_eq!(trashed.name, "Alma kör");
        let live = Model::find_live_by_id(db, id).await;
        assert!(matches!(live, Err(ModelError::EntityNotFound)));

        let deleted = run(db, async |txn| {
            let nobody = ActiveModel::default();
            nobody.move_to_trash(txn, Actor::System, None).await
        })
        .await;
        let purged = run(db, async |txn| {
            let nobody = ActiveModel::default();
            nobody.purge(txn, Actor::System, FILE_OWNERS, None).await
        })
        .await;
        for error in [deleted.expect_err("no id"), purged.expect_err("no id")] {
            assert_eq!(error.to_string(), EditAuthorError::NoId.to_string());
            assert_eq!(posts_in_the_way(&error), None);
        }
    })
    .await;
}

#[tokio::test]
async fn live_posts_refuse_a_delete_and_any_post_refuses_a_purge_by_title_and_number() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = create(db, "Alma kör", None).await.id;
        let other = create(db, "Körte kör", None).await.id;
        for number in 1..=7 {
            let title = format!("{number}. hír");
            run(db, async |txn| draft(txn, &title, id).await)
                .await
                .expect("a draft");
        }
        run(db, async |txn| draft(txn, "Más híre", other).await)
            .await
            .expect("a draft of another author");
        let sql = async |sql: &str| {
            db.execute_unprepared(sql)
                .await
                .unwrap_or_else(|error| panic!("{sql}: {error}"));
        };

        // Drafts count; the newest five are named.
        let newest = ["7. hír", "6. hír", "5. hír", "4. hír", "3. hír"];
        assert_eq!(refusal(delete(db, id).await), dependents(7, &newest));
        Model::find_live_by_id(db, id).await.expect("still live");

        // A post in the trash does not keep its author from the trash.
        sql("UPDATE posts SET deleted_at = now() WHERE title NOT IN ('2. hír', 'Más híre')").await;
        assert_eq!(refusal(delete(db, id).await), dependents(1, &["2. hír"]));
        sql("UPDATE posts SET deleted_at = now() WHERE title = '2. hír'").await;
        delete(db, id).await.expect("no live post is left");

        // It does keep it from being deleted for good.
        assert_eq!(refusal(purge(db, id).await), dependents(7, &newest));
        sql("DELETE FROM posts WHERE title NOT IN ('1. hír', 'Más híre')").await;
        assert_eq!(refusal(purge(db, id).await), dependents(1, &["1. hír"]));
        Model::find_trashed_by_id(db, id)
            .await
            .expect("still in the trash");
        sql("DELETE FROM posts WHERE title = '1. hír'").await;
        let files = purge(db, id).await.expect("no post is left");
        assert_eq!(files, Vec::<OwnedPath>::new());
        // The state is asked first: a live author is not found by a purge.
        let live = purge(db, other).await;
        assert!(matches!(live, Err(ModelError::EntityNotFound)), "{live:?}");
    })
    .await;
}

#[tokio::test]
async fn a_purge_returns_the_files_of_every_image_the_author_had() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = create(db, "Alma kör", None).await.id;
        let names = ["a", "b"].map(|digit| format!("{}.png", digit.repeat(32)));
        for name in &names {
            set_image(db, id, name).await;
        }
        delete(db, id).await.expect("trashed");
        // The row's own first, then the one that only a revision still names.
        let expected = [&names[1], &names[0]].map(|name| {
            OwnedPath::from_stored_value(IMAGE_OWNER.folder, name).expect("an owned file")
        });
        assert_eq!(purge(db, id).await.expect("purged"), expected);
    })
    .await;
}

#[tokio::test]
async fn a_purge_returns_the_file_of_an_image_that_the_author_got_while_it_waited() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = create(db, "Alma kör", None).await.id;
        delete(db, id).await.expect("trashed");
        let image = format!("{}.png", "a".repeat(32));
        let expected = OwnedPath::from_stored_value(IMAGE_OWNER.folder, &image);
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            // Restored, given an image and deleted again, all before the
            // purge gets the row.
            let first = pool.begin().await.expect("begin the restore");
            author(id)
                .restore(&first, Actor::System, None)
                .await
                .expect("restored");
            author(id)
                .set_image(&first, Actor::System, image, None)
                .await
                .expect("an image");
            author(id)
                .move_to_trash(&first, Actor::System, None)
                .await
                .expect("trashed again");
            let (outcome, ()) = tokio::join!(purge(&pool, id), commit_once_one_waits(db, first));
            assert_eq!(outcome.expect("purged"), [expected.expect("an owned file")]);
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_delete_waits_for_a_post_save_that_names_the_author_and_is_then_refused() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = create(db, "Alma kör", None).await.id;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let save = pool.begin().await.expect("begin the save");
            draft(&save, "Friss hír", id).await.expect("a draft");
            let (outcome, ()) = tokio::join!(delete(&pool, id), commit_once_one_waits(db, save));
            assert_eq!(refusal(outcome), dependents(1, &["Friss hír"]));
        })
        .await;
        Model::find_live_by_id(db, id).await.expect("still live");
    })
    .await;
}

#[tokio::test]
async fn a_post_save_that_waited_for_a_delete_finds_no_author() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = create(db, "Alma kör", None).await.id;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let first = pool.begin().await.expect("begin the delete");
            author(id)
                .move_to_trash(&first, Actor::System, None)
                .await
                .expect("no post has the author yet");
            let save = run(&pool, async |txn| draft(txn, "Késő hír", id).await);
            let (outcome, ()) = tokio::join!(save, commit_once_one_waits(db, first));
            let error = outcome.expect_err("the author is in the trash");
            assert_eq!(
                refused_field(&error),
                Some(FieldError::new(
                    AUTHOR_ID_FIELD,
                    FieldRule::UnavailableRecord
                )),
                "{error}"
            );
        })
        .await;
    })
    .await;
}
