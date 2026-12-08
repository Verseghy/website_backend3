//! The post writes of the `posts` model (parity POS-F01, POS-H09, POS-H14,
//! SHR-10; ADR 0011 §2-§7, ADR 0018 §1): `Model::create` and
//! `ActiveModel::edit` pass every check of the safety-net helper
//! (`tests/support/safety_net.rs`) for a user and for the system, with
//! activity entries labelled with the title; a new post is a draft with a
//! preview token, which an edit keeps; an edit leaves the labels, the author,
//! the content, the images and the two flags alone, and its snapshot holds
//! them; an undated draft gets its date; the row that an edit reads is locked;
//! and an edit of a missing or trashed post is `EntityNotFound`. Every post is
//! invented.

use backend3::{
    domain::{
        activity::{Action, Actor, CHANGED_FIELDS_KEY},
        authz::Role,
        posts::{PostInput, PostRevision},
    },
    models::{
        activity_log,
        posts::{ActiveModel, EditPostError, Entity, Model},
        revisions,
    },
};
use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{
    ActiveValue, ColumnTrait, ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbBackend,
    EntityTrait, IntoActiveModel, QueryFilter, QueryOrder, Statement, TransactionTrait,
};
use serde_json::json;

use crate::support::{
    admin_probe::account_with,
    safety_net::{SafetyNetEntity, assert_safety_net},
    with_app,
};

/// A valid colour.
const COLOR: &str = "#1E88E5";

/// The checked input of the four properties; panics on a refusal.
fn input(title: &str, description: Option<&str>, date: &str, color: &str) -> PostInput {
    let day = date
        .parse()
        .unwrap_or_else(|error| panic!("{date}: {error}"));
    PostInput::check(title, description, Some(day), color)
        .unwrap_or_else(|error| panic!("{title} {date} {color}: {error}"))
}

/// Creates and commits a post as the system, and returns the stored row.
async fn create(db: &DatabaseConnection, input: &PostInput) -> Model {
    let txn = db.begin().await.expect("begin");
    let post = Model::create(&txn, Actor::System, input, None)
        .await
        .unwrap_or_else(|error| panic!("create {input:?}: {error}"));
    txn.commit().await.expect("commit");
    post
}

/// Saves and commits `next` over the live post `id` as the system.
async fn edit(db: &DatabaseConnection, id: i64, next: &PostInput) -> Model {
    let txn = db.begin().await.expect("begin");
    let post = Model::lock_live_by_id(&txn, id)
        .await
        .expect("live")
        .into_active_model()
        .edit(&txn, Actor::System, next, None, None)
        .await
        .unwrap_or_else(|error| panic!("edit {id}: {error}"));
    txn.commit().await.expect("commit");
    post
}

/// The stored post `id`.
async fn stored(db: &DatabaseConnection, id: i64) -> Model {
    Entity::find_by_id(id)
        .one(db)
        .await
        .expect("read the post")
        .expect("the post exists")
}

/// The latest activity entry about post `id`.
async fn latest_entry(db: &DatabaseConnection, id: i64) -> activity_log::Model {
    activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("posts"))
        .filter(activity_log::Column::EntityId.eq(id))
        .order_by_desc(activity_log::Column::Id)
        .one(db)
        .await
        .expect("read the entry")
        .expect("an entry")
}

/// What the scalar query `sql` answers.
async fn scalar(db: &DatabaseConnection, sql: &str) -> i64 {
    db.query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
        .expect("one row")
        .try_get_by_index(0)
        .expect("a number")
}

/// The posts under the safety-net helper: each update changes all four
/// properties.
struct PostSaves;

impl SafetyNetEntity for PostSaves {
    type Snapshot = PostRevision;

    async fn create(&self, txn: &DatabaseTransaction, actor: Actor) -> ModelResult<i64> {
        let request_id = Some("posts-safety-net".to_owned());
        let first = input("Hír", None, "2026-10-24", COLOR);
        Model::create(txn, actor, &first, request_id)
            .await
            .map(|post| post.id)
    }

    async fn update(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
        revert_of: Option<i32>,
    ) -> ModelResult<()> {
        let current = Model::lock_live_by_id(txn, id).await?;
        let title = format!("{} +", current.title);
        let next = if current.description.is_none() {
            input(&title, Some("Rövid leírás"), "2026-12-01", "#FDD835")
        } else {
            input(&title, None, "2026-10-24", COLOR)
        };
        current
            .into_active_model()
            .edit(txn, actor, &next, revert_of, None)
            .await
            .map(|_| ())
    }

    fn changed_fields(&self) -> Vec<String> {
        ["color", "date", "description", "title"]
            .map(str::to_owned)
            .into()
    }

    async fn snapshot(&self, db: &DatabaseConnection, id: i64) -> PostRevision {
        let post = stored(db, id).await;
        post.revision_snapshot(db).await.expect("the snapshot")
    }

    fn label(&self, snapshot: &PostRevision) -> Option<String> {
        Some(snapshot.title.clone())
    }
}

#[tokio::test]
async fn the_post_writes_meet_every_safety_net_check_for_a_user_and_for_the_system() {
    with_app(|_router, ctx| async move {
        let editor = account_with(&ctx, "iro@example.test", &[Role::Writer], &[], |_| {}).await;
        for actor in [Actor::User(editor.id), Actor::System] {
            let id = assert_safety_net(&ctx.db, &PostSaves, actor).await;
            // Create and two updates: revisions 1 to 3, each of version 1.
            let stored: Vec<_> = revisions::Model::for_record(&ctx.db, "posts", id)
                .await
                .expect("revisions")
                .iter()
                .map(|revision| (revision.revision_no, revision.schema_version))
                .collect();
            assert_eq!(stored, [(1, 1), (2, 1), (3, 1)], "{actor:?}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_new_post_is_a_draft_with_a_token_that_edits_keep_and_the_history_never_holds() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let longest = "Ő".repeat(255);
        let post = create(db, &input(&longest, None, "2026-10-24", COLOR)).await;
        assert!(!post.published && !post.featured);
        assert_eq!((post.author_id, &post.index_image), (None, &None));
        assert_eq!(post.preview_token.len(), 32);
        // The whole title is the entry's label.
        let entry = latest_entry(db, post.id).await;
        assert_eq!(entry.label.as_deref(), Some(longest.as_str()));

        // A token set on the active model is never written (SHR-10).
        let txn = db.begin().await.expect("begin");
        let saved = ActiveModel {
            id: ActiveValue::Unchanged(post.id),
            preview_token: ActiveValue::Set("mas".to_owned()),
            published: ActiveValue::Set(true),
            ..Default::default()
        }
        .edit(
            &txn,
            Actor::System,
            &input("Új cím", None, "2026-10-25", COLOR),
            None,
            None,
        )
        .await
        .expect("saved");
        txn.commit().await.expect("commit");
        assert_eq!(saved.preview_token, post.preview_token);
        assert!(!saved.published);
        for revision in revisions::Model::for_record(db, "posts", post.id)
            .await
            .expect("revisions")
        {
            let text = revision.snapshot.to_string();
            assert!(!text.contains(&post.preview_token), "{text}");
        }
    })
    .await;
}

#[tokio::test]
async fn an_edit_leaves_every_other_column_and_the_labels_alone_and_records_them() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // An undated draft with everything that no save writes yet, as the
        // legacy import brings it (POS-H14); the label 2 is in the trash.
        db.execute_unprepared(
            "INSERT INTO authors (id, name) VALUES (7, 'Próba szakkör'); \
             INSERT INTO labels (id, name, color, deleted_at) VALUES \
             (2, 'Törölt', '#123456', '2026-12-07 08:00+00'), (5, 'Hírek', '#123456', NULL); \
             INSERT INTO posts (id, title, color, content, content_text, preview_token, featured, \
             author_id, index_image, images) VALUES (900, 'Régi terv', '#123456', '<p>Törzs</p>', \
             'Törzs', 'regi', true, 7, 'index/0f1e.jpg', '[\"2a3b.jpg\"]'); \
             INSERT INTO post_labels (post_id, label_id) VALUES (900, 5), (900, 2)",
        )
        .await
        .expect("a draft");
        let before = stored(db, 900).await;
        let next = input("Új terv", Some("Leírás"), "2026-12-08", COLOR);
        let saved = edit(db, 900, &next).await;
        assert_eq!(
            saved,
            Model {
                title: "Új terv".to_owned(),
                description: Some("Leírás".to_owned()),
                date: Some("2026-12-07T23:00:00+00:00".parse().expect("an instant")),
                color: COLOR.to_owned(),
                updated_at: saved.updated_at,
                ..before
            }
        );
        let revision = revisions::Model::for_record(db, "posts", 900)
            .await
            .expect("revisions")
            .pop()
            .expect("a revision");
        assert_eq!(
            revision.snapshot,
            json!({
                "title": "Új terv",
                "description": "Leírás",
                "date": "2026-12-08",
                "label_ids": [2, 5],
                "author_id": 7,
                "color": COLOR,
                "index_image": "index/0f1e.jpg",
                "images": ["2a3b.jpg"],
                "featured": true,
                "published": false,
            })
        );
    })
    .await;
}

#[tokio::test]
async fn an_edit_lists_exactly_the_fields_it_changed() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = create(db, &input("Hír", None, "2026-10-24", COLOR))
            .await
            .id;
        for (next, changed) in [
            (input("Hír", None, "2026-10-25", COLOR), json!(["date"])),
            (
                input("Hír", Some("Leírás"), "2026-10-25", "#FDD835"),
                json!(["color", "description"]),
            ),
            (
                input("Más", Some("Leírás"), "2026-10-25", "#FDD835"),
                json!(["title"]),
            ),
            // ADR 0011 §4: a save that changes nothing is recorded too.
            (
                input(" Más ", Some("Leírás "), "2026-10-25", "#FDD835"),
                json!([]),
            ),
        ] {
            edit(db, id, &next).await;
            let entry = latest_entry(db, id).await;
            assert_eq!(entry.action(), Ok(Action::Update), "{next:?}");
            assert_eq!(
                entry.details,
                Some(json!({ CHANGED_FIELDS_KEY: changed })),
                "{next:?}"
            );
            assert_eq!(entry.label.as_deref(), Some(next.title()));
        }
    })
    .await;
}

#[tokio::test]
async fn the_post_that_an_edit_reads_is_locked_until_the_edit_ends() {
    // ADR 0018 §1.2: nobody publishes a draft between the check that it is
    // one and the save.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = create(db, &input("Hír", None, "2026-10-24", COLOR))
            .await
            .id;
        let unlocked = format!(
            "SELECT count(*) FROM (SELECT id FROM posts WHERE id = {id} FOR UPDATE SKIP LOCKED) row"
        );
        let txn = db.begin().await.expect("begin");
        Model::lock_live_by_id(&txn, id).await.expect("live");
        assert_eq!(scalar(db, &unlocked).await, 0);
        txn.rollback().await.expect("roll back");
        assert_eq!(scalar(db, &unlocked).await, 1);
    })
    .await;
}

#[tokio::test]
async fn an_edit_of_a_missing_or_trashed_post_or_without_an_id_is_refused() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let trashed = create(db, &input("Lomtár", None, "2026-10-24", COLOR))
            .await
            .id;
        db.execute_unprepared("UPDATE posts SET deleted_at = CURRENT_TIMESTAMP")
            .await
            .expect("trash");
        let not_found = ModelError::EntityNotFound.to_string();
        for (id, refusal) in [
            (ActiveValue::Unchanged(trashed), not_found.clone()),
            (ActiveValue::Unchanged(trashed + 1000), not_found.clone()),
            (ActiveValue::NotSet, EditPostError::NoId.to_string()),
        ] {
            let txn = db.begin().await.expect("begin");
            if let ActiveValue::Unchanged(id) = id {
                let read = Model::lock_live_by_id(&txn, id).await;
                assert!(matches!(read, Err(ModelError::EntityNotFound)), "{read:?}");
            }
            let post = ActiveModel {
                id: id.clone(),
                ..Default::default()
            };
            let next = input("Új cím", None, "2026-10-25", COLOR);
            let outcome = post.edit(&txn, Actor::System, &next, None, None).await;
            txn.rollback().await.expect("roll back");
            let error = outcome.err().unwrap_or_else(|| panic!("{id:?} was saved"));
            assert_eq!(error.to_string(), refusal, "{id:?}");
        }
        // Only the create's revision and entry, and the trashed row's title.
        for table in ["revisions", "activity_log"] {
            let count = format!("SELECT count(*) FROM {table}");
            assert_eq!(scalar(db, &count).await, 1, "{table}");
        }
        assert_eq!(stored(db, trashed).await.title, "Lomtár");
    })
    .await;
}
