//! The trash of the `colleagues` model (parity COL-01, COL-05, NEW-05,
//! SHR-12, SHR-15; ADR 0011 §3, §5, §6, §8): `ActiveModel::move_to_trash`,
//! `restore` and `purge` pass every check of the trash helper
//! (`tests/support/trash.rs`) for a user and for the system, with entries
//! that have no label, because a colleague is a person; each finder reads
//! only its own side of the trash, and a step needs an id; a restore brings
//! the colleague back as it was, its image included; a page of the trash
//! says when and by whom each colleague was deleted, in the live list's name
//! order without „Dr. ” and with its search (§8); a purge returns the files
//! of every image that the row or a revision named, a cleared one and one
//! that the colleague got while the purge waited included, and leaves the
//! other colleagues alone; and of two steps or saves of one colleague at the
//! same time, the second waits for the first and then sees what it left.
//! Every colleague is invented.

use backend3::{
    domain::{
        activity::{Action, Actor},
        authz::Role,
        colleagues::{ColleagueCategory, IMAGE_OWNER, LIST},
        history::ShownActor,
        list_query,
        owned_files::{FILE_OWNERS, OwnedPath},
    },
    models::{
        activity_log,
        colleagues::{ActiveModel, EditColleagueError, Entity, Model},
        revisions,
    },
};
use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{
    ActiveValue, ColumnTrait, DatabaseConnection, DatabaseTransaction, EntityTrait,
    IntoActiveModel, QueryFilter, QueryOrder, TransactionTrait,
};

use super::colleagues_write::{ColleagueSaves, NO_TEXTS, create, input, save, set_image};
use crate::support::{
    admin_probe::account_with,
    concurrent::{commit_once_one_waits, with_second_pool},
    trash::{PurgeEntity, TrashEntity, assert_trash},
    with_app,
};

/// Colleague `id` as an active model that holds nothing but the id, so that
/// the step's own condition decides, not a finder's.
fn colleague(id: i64) -> ActiveModel {
    ActiveModel {
        id: ActiveValue::Unchanged(id),
        ..Default::default()
    }
}

impl TrashEntity for ColleagueSaves {
    async fn move_to_trash(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
    ) -> ModelResult<()> {
        colleague(id)
            .move_to_trash(txn, actor, None)
            .await
            .map(|_| ())
    }

    async fn restore(&self, txn: &DatabaseTransaction, actor: Actor, id: i64) -> ModelResult<()> {
        colleague(id).restore(txn, actor, None).await.map(|_| ())
    }
}

impl PurgeEntity for ColleagueSaves {
    async fn purge(&self, txn: &DatabaseTransaction, actor: Actor, id: i64) -> ModelResult<()> {
        colleague(id)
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

/// Creates and commits a teacher called `name` as the system, and returns
/// its id.
async fn teacher(db: &DatabaseConnection, name: &str) -> i64 {
    create(db, &input(name, NO_TEXTS, ColleagueCategory::Teachers))
        .await
        .id
}

/// Moves colleague `id` to the trash as `actor`.
async fn delete(db: &DatabaseConnection, actor: Actor, id: i64) -> ModelResult<Model> {
    run(db, async |txn| {
        colleague(id).move_to_trash(txn, actor, None).await
    })
    .await
}

/// Deletes colleague `id` for good as the system, and returns its files.
async fn purge(db: &DatabaseConnection, id: i64) -> ModelResult<Vec<OwnedPath>> {
    run(db, async |txn| {
        let purged = colleague(id).purge(txn, Actor::System, FILE_OWNERS, None);
        purged.await.map(|(_, files)| files)
    })
    .await
}

/// The path of the colleague image whose stored value is `name`.
fn owned(name: &str) -> OwnedPath {
    OwnedPath::from_stored_value(IMAGE_OWNER.folder, name).expect("an owned file")
}

/// An invented stored image value: 32 hex digits of `digit` and `.png`, the
/// shape that the upload generates.
fn image_name(digit: char) -> String {
    format!("{}.png", digit.to_string().repeat(32))
}

/// The actions and labels of the entries about colleague `id`, oldest first.
async fn entries(db: &DatabaseConnection, id: i64) -> Vec<(Action, Option<String>)> {
    activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("colleagues"))
        .filter(activity_log::Column::EntityId.eq(id))
        .order_by_asc(activity_log::Column::Id)
        .all(db)
        .await
        .expect("read the entries")
        .into_iter()
        .map(|entry| (entry.action().expect("an action"), entry.label))
        .collect()
}

#[tokio::test]
async fn the_colleague_trash_meets_every_check_for_a_user_and_for_the_system() {
    with_app(|_router, ctx| async move {
        let secretary =
            account_with(&ctx, "titkar@example.test", &[Role::Secretary], &[], |_| {}).await;
        let secretary = Actor::User(secretary.id);
        assert_trash(&ctx.db, &ColleagueSaves, Actor::System, secretary).await;
        assert_trash(&ctx.db, &ColleagueSaves, secretary, Actor::System).await;
    })
    .await;
}

#[tokio::test]
async fn each_finder_reads_only_its_own_side_of_the_trash_and_a_step_needs_an_id() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = teacher(db, "Alma Próba").await;
        let trashed = Model::find_trashed_by_id(db, id).await;
        assert!(matches!(trashed, Err(ModelError::EntityNotFound)));
        delete(db, Actor::System, id).await.expect("trashed");
        let trashed = Model::find_trashed_by_id(db, id).await.expect("trashed");
        assert_eq!(trashed.name, "Alma Próba");
        let live = Model::find_live_by_id(db, id).await;
        assert!(matches!(live, Err(ModelError::EntityNotFound)));
        let query = list_query::parse(&LIST, None).expect("valid");
        let page = Model::list_live_page(db, &query).await.expect("a page");
        assert_eq!(page.total, 0, "the live list never shows the trash");

        // A step needs the record's id, and writes nothing without it.
        let deleted = run(db, async |txn| {
            let nobody = ActiveModel::default();
            nobody.move_to_trash(txn, Actor::System, None).await
        })
        .await;
        let restored = run(db, async |txn| {
            let nobody = ActiveModel::default();
            nobody.restore(txn, Actor::System, None).await
        })
        .await;
        for refused in [deleted, restored] {
            assert!(matches!(refused, Err(ModelError::Any(_))), "{refused:?}");
        }
        let purged = run(db, async |txn| {
            let nobody = ActiveModel::default();
            nobody.purge(txn, Actor::System, FILE_OWNERS, None).await
        })
        .await;
        let error = purged.expect_err("no id");
        assert_eq!(error.to_string(), EditColleagueError::NoId.to_string());
        assert_eq!(
            entries(db, id).await,
            [(Action::Create, None), (Action::Delete, None)]
        );
    })
    .await;
}

#[tokio::test]
async fn a_restore_brings_back_the_colleague_as_it_was_its_image_included() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let texts = [
            Some("Igazgató"),
            Some("Matematika"),
            None,
            Some("Első díj\nMásodik díj"),
        ];
        let stored = create(
            db,
            &input("Dr. Alma Próba", texts, ColleagueCategory::Management),
        )
        .await;
        let image = image_name('a');
        let stored = set_image(db, stored.id, &image).await;
        let id = stored.id;
        delete(db, Actor::System, id).await.expect("trashed");
        let restored = run(db, async |txn| {
            colleague(id).restore(txn, Actor::System, None).await
        })
        .await
        .expect("restored");
        assert_eq!(
            Model {
                updated_at: stored.updated_at,
                ..restored.clone()
            },
            stored,
            "only the instant of the restore differs"
        );
        assert_eq!(restored.image.as_deref(), Some(image.as_str()));
        assert_eq!((restored.deleted_at, restored.deleted_by), (None, None));
        // Neither step wrote a revision: the create's and the image's.
        let kept = revisions::Model::for_record(db, "colleagues", id).await;
        assert_eq!(kept.expect("revisions").len(), 2);
    })
    .await;
}

#[tokio::test]
async fn a_page_of_the_trash_says_when_and_by_whom_each_colleague_was_deleted() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let secretary =
            account_with(&ctx, "titkar@example.test", &[Role::Secretary], &[], |_| {}).await;
        let live = teacher(db, "Élő Próba").await;
        // „Dr. ” is left out of the name order: Csiga before Dávid.
        let doctor = teacher(db, "Dr. Csiga Próba").await;
        let plain = teacher(db, "Dávid Próba").await;
        delete(db, Actor::User(secretary.id), doctor)
            .await
            .expect("trashed");
        delete(db, Actor::System, plain).await.expect("trashed");
        let page = async |params: &str| {
            let query = list_query::parse(&LIST, Some(params)).expect("valid");
            let live = Model::list_live_page(db, &query).await.expect("a page");
            assert!(live.rows.iter().all(|row| row.deleted_at.is_none()));
            Model::list_trashed_page(db, &query).await.expect("a page")
        };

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
        assert_eq!(rows, [(doctor, by_secretary), (plain, ShownActor::System)]);
        for (row, deletion) in &trashed.rows {
            assert_eq!(row.deleted_at, Some(deletion.at), "{}", row.name);
        }
        assert!(trashed.rows.iter().all(|(row, _)| row.id != live));

        // The search and the sorts of the live list.
        let searched = page("trashed=true&q=csiga").await;
        let ids: Vec<_> = searched.rows.iter().map(|(row, _)| row.id).collect();
        assert_eq!((ids, searched.total), (vec![doctor], 1));
        let descending = page("trashed=true&sort=name&order=DESC").await;
        let ids: Vec<_> = descending.rows.iter().map(|(row, _)| row.id).collect();
        assert_eq!(ids, [plain, doctor]);
    })
    .await;
}

#[tokio::test]
async fn a_purge_returns_the_files_of_every_image_the_colleague_had() {
    // COL-05, SHR-15: the row's image first, then those that only a revision
    // still names, each once.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = teacher(db, "Alma Próba").await;
        let names = ['a', 'b'].map(image_name);
        for name in &names {
            set_image(db, id, name).await;
        }
        delete(db, Actor::System, id).await.expect("trashed");
        let expected = [owned(&names[1]), owned(&names[0])];
        assert_eq!(purge(db, id).await.expect("purged"), expected);

        // A cleared image is named by the revisions alone.
        let cleared = teacher(db, "Körte Próba").await;
        let names = ['c', 'd'].map(image_name);
        for name in &names {
            set_image(db, cleared, name).await;
        }
        let same = input("Körte Próba", NO_TEXTS, ColleagueCategory::Teachers);
        save(db, cleared, &same, None).await.expect("cleared");
        delete(db, Actor::System, cleared).await.expect("trashed");
        let expected = [owned(&names[0]), owned(&names[1])];
        assert_eq!(purge(db, cleared).await.expect("purged"), expected);

        // A colleague without an image has no file.
        let without = teacher(db, "Szilva Próba").await;
        delete(db, Actor::System, without).await.expect("trashed");
        assert_eq!(purge(db, without).await.expect("purged"), []);
    })
    .await;
}

#[tokio::test]
async fn a_purge_returns_the_file_of_an_image_that_the_colleague_got_while_it_waited() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = teacher(db, "Alma Próba").await;
        delete(db, Actor::System, id).await.expect("trashed");
        let image = image_name('a');
        let expected = owned(&image);
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            // Restored, given an image and deleted again, all before the
            // purge gets the row.
            let first = pool.begin().await.expect("begin the restore");
            colleague(id)
                .restore(&first, Actor::System, None)
                .await
                .expect("restored");
            colleague(id)
                .set_image(&first, Actor::System, image, None)
                .await
                .expect("an image");
            colleague(id)
                .move_to_trash(&first, Actor::System, None)
                .await
                .expect("trashed again");
            let (outcome, ()) = tokio::join!(purge(&pool, id), commit_once_one_waits(db, first));
            assert_eq!(outcome.expect("purged"), [expected]);
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn of_a_restore_and_a_purge_at_the_same_time_only_the_first_happens() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let restored = teacher(db, "Visszahozott Próba").await;
        let purged = teacher(db, "Kidobott Próba").await;
        delete(db, Actor::System, restored).await.expect("trashed");
        delete(db, Actor::System, purged).await.expect("trashed");
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let first = pool.begin().await.expect("begin the restore");
            colleague(restored)
                .restore(&first, Actor::System, None)
                .await
                .expect("restored");
            let (outcome, ()) =
                tokio::join!(purge(&pool, restored), commit_once_one_waits(db, first));
            assert!(
                matches!(outcome, Err(ModelError::EntityNotFound)),
                "a purge after the restore: {outcome:?}"
            );

            let first = pool.begin().await.expect("begin the purge");
            colleague(purged)
                .purge(&first, Actor::System, FILE_OWNERS, None)
                .await
                .expect("purged");
            let restore = run(&pool, async |txn| {
                colleague(purged).restore(txn, Actor::System, None).await
            });
            let (outcome, ()) = tokio::join!(restore, commit_once_one_waits(db, first));
            assert!(
                matches!(outcome, Err(ModelError::EntityNotFound)),
                "a restore after the purge: {outcome:?}"
            );
        })
        .await;
        // The restored colleague kept its history, the purged one has none,
        // and its row is gone.
        Model::find_live_by_id(db, restored).await.expect("live");
        for (id, expected) in [(restored, 1), (purged, 0)] {
            let left = revisions::Model::for_record(db, "colleagues", id)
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
async fn a_delete_waits_for_a_running_edit_and_trashes_what_it_saved() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let old = create(
            db,
            &input("Régi Név", NO_TEXTS, ColleagueCategory::Teachers),
        )
        .await;
        let id = old.id;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let edit = pool.begin().await.expect("begin the edit");
            let renamed = input("Új Név", NO_TEXTS, ColleagueCategory::Teachers);
            old.into_active_model()
                .edit(&edit, Actor::System, &renamed, None, None, None)
                .await
                .expect("edited");
            let delete = delete(&pool, Actor::System, id);
            let (outcome, ()) = tokio::join!(delete, commit_once_one_waits(db, edit));
            assert_eq!(outcome.expect("trashed").name, "Új Név");
        })
        .await;
        // A person's entries keep no name (ADR 0011 §5).
        assert_eq!(
            entries(db, id).await,
            [
                (Action::Create, None),
                (Action::Update, None),
                (Action::Delete, None)
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn an_edit_that_waited_for_a_delete_finds_no_colleague_and_writes_nothing() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = teacher(db, "Törlendő Próba").await;
        let live = Model::find_live_by_id(db, id).await.expect("live");
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let delete = pool.begin().await.expect("begin the delete");
            colleague(id)
                .move_to_trash(&delete, Actor::System, None)
                .await
                .expect("trashed");
            let changed = input("Módosított Próba", NO_TEXTS, ColleagueCategory::Teachers);
            let edit = run(&pool, async |txn| {
                live.into_active_model()
                    .edit(txn, Actor::System, &changed, None, None, None)
                    .await
            });
            let (outcome, ()) = tokio::join!(edit, commit_once_one_waits(db, delete));
            assert!(
                matches!(outcome, Err(ModelError::EntityNotFound)),
                "an edit after the delete: {outcome:?}"
            );
        })
        .await;
        let trashed = Model::find_trashed_by_id(db, id).await.expect("trashed");
        assert_eq!(trashed.name, "Törlendő Próba");
        assert_eq!(
            entries(db, id).await,
            [(Action::Create, None), (Action::Delete, None)]
        );
    })
    .await;
}

#[tokio::test]
async fn the_purge_leaves_the_other_colleagues_and_their_revisions_alone() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let kept = teacher(db, "Marad Próba").await;
        let purged = teacher(db, "Megy Próba").await;
        delete(db, Actor::System, kept).await.expect("trashed");
        delete(db, Actor::System, purged).await.expect("trashed");
        let left = run(db, async |txn| {
            colleague(purged)
                .purge(txn, Actor::System, FILE_OWNERS, None)
                .await
        })
        .await
        .expect("purged");
        assert_eq!(left.0.id, purged, "the row as it was");
        assert_eq!(left.0.name, "Megy Próba");
        Model::find_trashed_by_id(db, kept)
            .await
            .expect("still in the trash");
        let revisions = revisions::Model::for_record(db, "colleagues", kept)
            .await
            .expect("revisions");
        assert_eq!(revisions.len(), 1, "the create's");
        // The purge's entry keeps only the id: a colleague is a person.
        assert_eq!(
            entries(db, purged).await,
            [
                (Action::Create, None),
                (Action::Delete, None),
                (Action::Purge, None)
            ]
        );
        let row = Entity::find_by_id(purged).one(db).await.expect("a query");
        assert_eq!(row, None);
    })
    .await;
}
