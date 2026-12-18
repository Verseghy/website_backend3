//! The author writes of the `authors` model (parity AUT-02, AUT-03, SHR-09,
//! SHR-10; ADR 0011 §2-§7): `Model::create`, `ActiveModel::edit` and
//! `ActiveModel::set_image` pass every check of the safety-net helper
//! (`tests/support/safety_net.rs`) for a user and for the system, with
//! activity entries that have no label, because an author is a person; an
//! empty description is stored as NULL; an edit keeps the image, clears it or
//! brings an earlier one of the same author back, and no other, also when the
//! image changes while the edit waits; a save that changes nothing still
//! writes its revision; two authors may share a name; and a write to a missing
//! or trashed author is `EntityNotFound`. Every author is invented.

use backend3::{
    domain::{
        activity::{Action, Actor, CHANGED_FIELDS_KEY},
        authors::{AuthorInput, AuthorRevision},
        authz::Role,
        input::{FieldError, FieldRule},
    },
    models::{
        activity_log,
        authors::{ActiveModel, EditAuthorError, Entity, Model},
        revisions::{self, refused_field},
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
    concurrent::{commit_once_one_waits, with_second_pool},
    safety_net::{SafetyNetEntity, assert_safety_net},
    with_app,
};

/// The checked input of `name` and `description`; panics on a refusal.
fn input(name: &str, description: Option<&str>) -> AuthorInput {
    AuthorInput::check(name, description)
        .unwrap_or_else(|error| panic!("{name} {description:?}: {error}"))
}

/// Creates and commits an author as the system, and returns the stored row.
pub(super) async fn create(
    db: &DatabaseConnection,
    name: &str,
    description: Option<&str>,
) -> Model {
    let txn = db.begin().await.expect("begin");
    let author = Model::create(&txn, Actor::System, &input(name, description), None)
        .await
        .unwrap_or_else(|error| panic!("create {name}: {error}"));
    txn.commit().await.expect("commit");
    author
}

/// Saves and commits `next` over the live author `id` as the system, with
/// the image at `image`.
async fn save(
    db: &DatabaseConnection,
    id: i64,
    next: &AuthorInput,
    image: Option<&str>,
) -> ModelResult<Model> {
    let txn = db.begin().await?;
    let author = Model::find_live_by_id(&txn, id)
        .await?
        .into_active_model()
        .edit(&txn, Actor::System, next, image, None, None)
        .await?;
    txn.commit().await?;
    Ok(author)
}

/// Saves and commits `next` over the live author `id`, which has no image.
async fn edit(db: &DatabaseConnection, id: i64, next: &AuthorInput) -> Model {
    save(db, id, next, None)
        .await
        .unwrap_or_else(|error| panic!("edit {id}: {error}"))
}

/// Gives the live author `id` the stored image `value` as the system.
pub(super) async fn set_image(db: &DatabaseConnection, id: i64, value: &str) -> Model {
    let txn = db.begin().await.expect("begin");
    let author = Model::find_live_by_id(&txn, id)
        .await
        .expect("live")
        .into_active_model()
        .set_image(&txn, Actor::System, value.to_owned(), None)
        .await
        .unwrap_or_else(|error| panic!("image {value}: {error}"));
    txn.commit().await.expect("commit");
    author
}

/// The address of the stored image `value`.
fn address(value: &str) -> String {
    format!("/storage/authors_images/{value}")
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
pub(super) struct AuthorSaves;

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
            .edit(txn, actor, &next, None, revert_of, None)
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

/// The new images of an author under the safety-net helper. Its reverts are
/// edits: an upload never is one.
struct ImageSaves;

impl SafetyNetEntity for ImageSaves {
    type Snapshot = AuthorRevision;

    async fn create(&self, txn: &DatabaseTransaction, actor: Actor) -> ModelResult<i64> {
        AuthorSaves.create(txn, actor).await
    }

    async fn update(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
        revert_of: Option<i32>,
    ) -> ModelResult<()> {
        let current = Model::find_live_by_id(txn, id).await?;
        if revert_of.is_some() {
            let same = input(&current.name, current.description.as_deref());
            let author = current.into_active_model();
            author
                .edit(txn, actor, &same, None, revert_of, None)
                .await?;
        } else {
            let image = format!("{}a.png", current.image.as_deref().unwrap_or_default());
            let author = current.into_active_model();
            author.set_image(txn, actor, image, None).await?;
        }
        Ok(())
    }

    fn changed_fields(&self) -> Vec<String> {
        vec!["image".to_owned()]
    }

    async fn snapshot(&self, db: &DatabaseConnection, id: i64) -> AuthorRevision {
        AuthorSaves.snapshot(db, id).await
    }

    fn label(&self, snapshot: &AuthorRevision) -> Option<String> {
        AuthorSaves.label(snapshot)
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
            assert_safety_net(&ctx.db, &ImageSaves, actor).await;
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
async fn an_edit_keeps_an_image_that_no_revision_has_and_writes_no_column_of_the_model() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // Set in SQL, as the seed writes its images: no revision knows it.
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
            Some(&address("0f1e.png")),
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
async fn an_edit_keeps_clears_or_brings_back_an_image_of_the_author_and_no_other() {
    // ADR 0011 §4 (a revert), §6 (a file has one owner).
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let other = create(db, "Körte szakkör", None).await.id;
        set_image(db, other, "masik.png").await;
        let id = create(db, "Alma szakkör", Some("Diákok")).await.id;
        set_image(db, id, "régi.png").await;
        let replaced = set_image(db, id, "uj.png").await;
        assert_eq!(
            (replaced.image.as_deref(), replaced.description.as_deref()),
            (Some("uj.png"), Some("Diákok")),
            "only the image changes"
        );

        let next = input("Alma szakkör", Some("Diákok"));
        // A legacy name is percent-encoded in its address.
        let old = address("r%C3%A9gi.png");
        for (sent, stored, changed) in [
            (Some(address("uj.png")), Some("uj.png"), json!([])),
            (None, None, json!(["image"])),
            (Some(old.clone()), Some("régi.png"), json!(["image"])),
            (Some(old), Some("régi.png"), json!([])),
        ] {
            let saved = save(db, id, &next, sent.as_deref()).await.expect("saved");
            assert_eq!(saved.image.as_deref(), stored, "{sent:?}");
            let entry = latest_entry(db, id).await;
            assert_eq!(
                entry.details,
                Some(json!({ CHANGED_FIELDS_KEY: changed })),
                "{sent:?}"
            );
        }

        let before = scalar(db, "SELECT count(*) FROM revisions").await;
        for refused in [
            address("masik.png"),
            address("soha.png"),
            address("régi.png"),
            "uj.png".to_owned(),
            "/storage/posts_images/uj.png".to_owned(),
            format!("http://localhost{}", address("uj.png")),
            format!("{}?v=1", address("uj.png")),
            address(""),
            address("\0"),
            String::new(),
        ] {
            let error = save(db, id, &next, Some(&refused))
                .await
                .expect_err(&refused);
            assert_eq!(
                refused_field(&error),
                Some(FieldError::new("image", FieldRule::UnknownImage)),
                "{refused:?}: {error}"
            );
        }
        assert_eq!(scalar(db, "SELECT count(*) FROM revisions").await, before);
        let stored = Model::find_live_by_id(db, id).await.expect("live");
        assert_eq!(stored.image.as_deref(), Some("régi.png"));
        assert_eq!(refused_field(&ModelError::EntityNotFound), None);
    })
    .await;
}

#[tokio::test]
async fn an_edit_that_waits_for_a_new_image_compares_its_address_with_that_one() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // An image that no revision has, so only the row can allow it.
        let id = create(db, "Alma szakkör", None).await.id;
        db.execute_unprepared("UPDATE authors SET image = 'regi.png'")
            .await
            .expect("an image");
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let first = pool.begin().await.expect("begin the new image");
            let author = ActiveModel {
                id: ActiveValue::Unchanged(id),
                ..Default::default()
            };
            author
                .set_image(&first, Actor::System, "uj.png".to_owned(), None)
                .await
                .expect("the new image");
            let next = input("Körte szakkör", None);
            let old = address("regi.png");
            let edit = save(&pool, id, &next, Some(&old));
            let (outcome, ()) = tokio::join!(edit, commit_once_one_waits(db, first));
            // An edit that read the row without its lock would put it back.
            assert_eq!(
                refused_field(&outcome.expect_err("the author lost this image")),
                Some(FieldError::new("image", FieldRule::UnknownImage))
            );
        })
        .await;
        let stored = Model::find_live_by_id(db, id).await.expect("live");
        assert_eq!(stored.image.as_deref(), Some("uj.png"));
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
async fn a_write_to_a_missing_or_trashed_author_or_without_an_id_is_refused() {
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
            let edited = author
                .clone()
                .edit(&txn, Actor::System, &next, None, None, None)
                .await;
            let image = "uj.png".to_owned();
            let given = author.set_image(&txn, Actor::System, image, None).await;
            txn.rollback().await.expect("roll back");
            for outcome in [edited, given] {
                let error = outcome.err().unwrap_or_else(|| panic!("{id:?} was saved"));
                assert_eq!(error.to_string(), refusal, "{id:?}");
            }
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
