//! The author writes of the `authors` model (parity AUT-02, SHR-09, SHR-10;
//! ADR 0011 §2-§7): `Model::create` and `ActiveModel::edit` pass every check
//! of the safety-net helper (`tests/support/safety_net.rs`) for a user and
//! for the system, with activity entries that have no label, because an
//! author is a person; an empty description is stored as NULL; an edit leaves
//! the image alone and keeps it in the snapshot; a save that changes nothing
//! still writes its revision; two authors may share a name; and an edit of a
//! missing or trashed author is `EntityNotFound`. Every author is invented.

use backend3::{
    domain::{
        activity::{Action, Actor, CHANGED_FIELDS_KEY},
        authors::{AuthorInput, AuthorRevision},
        authz::Role,
    },
    models::{
        activity_log,
        authors::{ActiveModel, EditAuthorError, Entity, Model},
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

/// The checked input of `name` and `description`; panics on a refusal.
fn input(name: &str, description: Option<&str>) -> AuthorInput {
    AuthorInput::check(name, description)
        .unwrap_or_else(|error| panic!("{name} {description:?}: {error}"))
}

/// Creates and commits an author as the system, and returns the stored row.
async fn create(db: &DatabaseConnection, name: &str, description: Option<&str>) -> Model {
    let txn = db.begin().await.expect("begin");
    let author = Model::create(&txn, Actor::System, &input(name, description), None)
        .await
        .unwrap_or_else(|error| panic!("create {name}: {error}"));
    txn.commit().await.expect("commit");
    author
}

/// Saves and commits `next` over the live author `id` as the system.
async fn edit(db: &DatabaseConnection, id: i64, next: &AuthorInput) -> Model {
    let txn = db.begin().await.expect("begin");
    let author = Model::find_live_by_id(&txn, id)
        .await
        .expect("live")
        .into_active_model()
        .edit(&txn, Actor::System, next, None, None)
        .await
        .unwrap_or_else(|error| panic!("edit {id}: {error}"));
    txn.commit().await.expect("commit");
    author
}

/// The latest activity entry about author `id`.
async fn latest_entry(db: &DatabaseConnection, id: i64) -> activity_log::Model {
    activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("authors"))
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

/// The authors under the safety-net helper: each update a longer name, and a
/// description where there was none, or none where there was one.
struct AuthorSaves;

impl SafetyNetEntity for AuthorSaves {
    type Snapshot = AuthorRevision;

    async fn create(&self, txn: &DatabaseTransaction, actor: Actor) -> ModelResult<i64> {
        let request_id = Some("authors-safety-net".to_owned());
        Model::create(txn, actor, &input("Próba szakkör", None), request_id)
            .await
            .map(|author| author.id)
    }

    async fn update(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
        revert_of: Option<i32>,
    ) -> ModelResult<()> {
        let current = Model::find_live_by_id(txn, id).await?;
        let description = current.description.is_none().then_some("Diákok");
        let next = input(&format!("{} +", current.name), description);
        current
            .into_active_model()
            .edit(txn, actor, &next, revert_of, None)
            .await
            .map(|_| ())
    }

    fn changed_fields(&self) -> Vec<String> {
        vec!["description".to_owned(), "name".to_owned()]
    }

    async fn snapshot(&self, db: &DatabaseConnection, id: i64) -> AuthorRevision {
        Entity::find_by_id(id)
            .one(db)
            .await
            .expect("read the author")
            .expect("the author exists")
            .revision_snapshot()
    }

    fn label(&self, _snapshot: &AuthorRevision) -> Option<String> {
        // An author is a person: the log keeps only the id (ADR 0011 §5).
        None
    }
}

#[tokio::test]
async fn the_author_writes_meet_every_safety_net_check_for_a_user_and_for_the_system() {
    with_app(|_router, ctx| async move {
        let editor = account_with(&ctx, "iro@example.test", &[Role::Writer], &[], |_| {}).await;
        for actor in [Actor::User(editor.id), Actor::System] {
            let id = assert_safety_net(&ctx.db, &AuthorSaves, actor).await;
            // Create and two updates: revisions 1 to 3, each of version 1.
            let stored: Vec<_> = revisions::Model::for_record(&ctx.db, "authors", id)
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
async fn an_empty_description_is_stored_as_null() {
    // SHR-09, read in SQL: NULL, never an empty text.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for empty in [None, Some(""), Some(" \t\r\n"), Some("\u{feff}\u{a0}")] {
            let created = create(db, "Alma szakkör", empty).await;
            let cleared = create(db, "Alma szakkör", Some("Diákok")).await;
            let cleared = edit(db, cleared.id, &input("Alma szakkör", empty)).await;
            for author in [created, cleared] {
                assert_eq!(author.description, None, "{empty:?}");
            }
        }
        let count = "SELECT count(*) FROM authors";
        assert_eq!(scalar(db, count).await, 8);
        let nulls = format!("{count} WHERE description IS NULL");
        assert_eq!(scalar(db, &nulls).await, 8);
    })
    .await;
}

#[tokio::test]
async fn an_edit_leaves_the_image_alone_and_keeps_it_in_the_snapshot() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // No save writes an image yet, so the test sets one in SQL, as the
        // legacy import will bring them.
        let author = create(db, "Alma szakkör", None).await;
        db.execute_unprepared(&format!(
            "UPDATE authors SET image = '0f1e.png' WHERE id = {}",
            author.id
        ))
        .await
        .expect("an image");
        // A column set on the active model is never written (SHR-10).
        let txn = db.begin().await.expect("begin");
        let saved = ActiveModel {
            id: ActiveValue::Unchanged(author.id),
            image: ActiveValue::Set(None),
            ..Default::default()
        }
        .edit(
            &txn,
            Actor::System,
            &input("Körte szakkör", None),
            None,
            None,
        )
        .await
        .expect("saved");
        txn.commit().await.expect("commit");
        assert_eq!(saved.image.as_deref(), Some("0f1e.png"));
        let latest = revisions::Model::for_record(db, "authors", author.id)
            .await
            .expect("revisions")
            .pop()
            .expect("revision 2");
        assert_eq!(
            latest.snapshot,
            json!({"name": "Körte szakkör", "description": null, "image": "0f1e.png"})
        );
    })
    .await;
}

#[tokio::test]
async fn an_edit_lists_exactly_the_fields_it_changed_and_no_label() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = create(db, "Alma szakkör", None).await.id;
        for (name, description, changed) in [
            ("Alma szakkör", Some("Diákok"), json!(["description"])),
            ("Körte szakkör", Some("Diákok"), json!(["name"])),
            ("Alma szakkör", None, json!(["description", "name"])),
            // ADR 0011 §4: every update writes a revision, also one that
            // changes nothing; an empty description is the stored NULL.
            (" Alma szakkör ", Some(" "), json!([])),
        ] {
            edit(db, id, &input(name, description)).await;
            let entry = latest_entry(db, id).await;
            assert_eq!(entry.action(), Ok(Action::Update), "{name}");
            assert_eq!(
                entry.details,
                Some(json!({ CHANGED_FIELDS_KEY: changed })),
                "{name} {description:?}"
            );
            assert_eq!(entry.label, None, "{name}");
        }
        let stored = revisions::Model::for_record(db, "authors", id).await;
        assert_eq!(stored.expect("revisions").len(), 5);
    })
    .await;
}

#[tokio::test]
async fn an_edit_of_a_missing_or_trashed_author_or_without_an_id_is_refused() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let trashed = create(db, "Lomtár", None).await.id;
        db.execute_unprepared("UPDATE authors SET deleted_at = CURRENT_TIMESTAMP")
            .await
            .expect("trash");
        for (id, refusal) in [
            (
                ActiveValue::Unchanged(trashed),
                ModelError::EntityNotFound.to_string(),
            ),
            (
                ActiveValue::Unchanged(trashed + 1000),
                ModelError::EntityNotFound.to_string(),
            ),
            (ActiveValue::NotSet, EditAuthorError::NoId.to_string()),
        ] {
            let txn = db.begin().await.expect("begin");
            let author = ActiveModel {
                id: id.clone(),
                ..Default::default()
            };
            let next = input("Új név", None);
            let outcome = author.edit(&txn, Actor::System, &next, None, None).await;
            txn.rollback().await.expect("roll back");
            let error = outcome.err().unwrap_or_else(|| panic!("{id:?} was saved"));
            assert_eq!(error.to_string(), refusal, "{id:?}");
        }
        // Only the create's revision and entry, and the trashed row's name.
        for table in ["revisions", "activity_log"] {
            let count = format!("SELECT count(*) FROM {table}");
            assert_eq!(scalar(db, &count).await, 1, "{table}");
        }
        let stored = Entity::find_by_id(trashed).one(db).await.expect("read");
        assert_eq!(stored.expect("the trashed row").name, "Lomtár");
    })
    .await;
}
