//! The colleague writes of the `colleagues` model (parity COL-02, COL-04,
//! SHR-09, SHR-10; ADR 0011 §2-§7): `Model::create` and `ActiveModel::edit`
//! pass every check of the safety-net helper (`tests/support/safety_net.rs`)
//! for a user and for the system, with activity entries that have no label,
//! because a colleague is a person; the category is stored as its code and
//! snapshotted by its name; the free texts keep their line breaks, and an
//! empty one is stored as NULL; an edit leaves the image alone and keeps it
//! in the snapshot; a save that changes nothing still writes its revision;
//! and an edit of a missing or trashed colleague is `EntityNotFound`. Every
//! colleague is invented.

use backend3::{
    domain::{
        activity::{Action, Actor, CHANGED_FIELDS_KEY},
        authz::Role,
        colleagues::{ColleagueCategory, ColleagueInput, ColleagueRevision},
    },
    models::{
        activity_log,
        colleagues::{ActiveModel, EditColleagueError, Entity, Model, UnknownCategory},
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

/// The free texts of a save, in the form's order: jobs, subjects, roles and
/// awards.
type Texts<'a> = [Option<&'a str>; 4];

/// No free text.
const NO_TEXTS: Texts<'static> = [None; 4];

/// The checked input of `name`, the free `texts` and `category`; panics on
/// a refusal.
fn input(name: &str, texts: Texts<'_>, category: ColleagueCategory) -> ColleagueInput {
    let [jobs, subjects, roles, awards] = texts;
    ColleagueInput::check(name, jobs, subjects, roles, Some(category), awards)
        .unwrap_or_else(|error| panic!("{name} {texts:?}: {error}"))
}

/// Creates and commits a colleague as the system, and returns the stored
/// row.
async fn create(db: &DatabaseConnection, next: &ColleagueInput) -> Model {
    let txn = db.begin().await.expect("begin");
    let colleague = Model::create(&txn, Actor::System, next, None)
        .await
        .unwrap_or_else(|error| panic!("create {next:?}: {error}"));
    txn.commit().await.expect("commit");
    colleague
}

/// Saves and commits `next` over the live colleague `id` as the system.
async fn edit(db: &DatabaseConnection, id: i64, next: &ColleagueInput) -> Model {
    let txn = db.begin().await.expect("begin");
    let colleague = Model::find_live_by_id(&txn, id)
        .await
        .expect("live")
        .into_active_model()
        .edit(&txn, Actor::System, next, None, None)
        .await
        .unwrap_or_else(|error| panic!("edit {id}: {error}"));
    txn.commit().await.expect("commit");
    colleague
}

/// The latest activity entry about colleague `id`.
async fn latest_entry(db: &DatabaseConnection, id: i64) -> activity_log::Model {
    activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("colleagues"))
        .filter(activity_log::Column::EntityId.eq(id))
        .order_by_desc(activity_log::Column::Id)
        .one(db)
        .await
        .expect("read the entry")
        .expect("an entry")
}

/// What the scalar query `sql` answers, which must be a `bigint`: sqlx
/// decodes only an `INT8` as an `i64`, so a `smallint` column is cast.
async fn scalar(db: &DatabaseConnection, sql: &str) -> i64 {
    db.query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
        .expect("one row")
        .try_get_by_index(0)
        .expect("a number")
}

/// The colleagues under the safety-net helper: each update a longer name,
/// awards where there were none, or none where there were some, and the next
/// category.
struct ColleagueSaves;

impl SafetyNetEntity for ColleagueSaves {
    type Snapshot = ColleagueRevision;

    async fn create(&self, txn: &DatabaseTransaction, actor: Actor) -> ModelResult<i64> {
        let request_id = Some("colleagues-safety-net".to_owned());
        let first = input("Alma Próba", NO_TEXTS, ColleagueCategory::Management);
        Model::create(txn, actor, &first, request_id)
            .await
            .map(|colleague| colleague.id)
    }

    async fn update(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
        revert_of: Option<i32>,
    ) -> ModelResult<()> {
        let current = Model::find_live_by_id(txn, id).await?;
        let awards = current.awards.is_none().then_some("Első díj\nMásodik díj");
        let category = match current.stored_category()? {
            ColleagueCategory::Management => ColleagueCategory::Teachers,
            _ => ColleagueCategory::Management,
        };
        let next = input(
            &format!("{} +", current.name),
            [None, None, None, awards],
            category,
        );
        current
            .into_active_model()
            .edit(txn, actor, &next, revert_of, None)
            .await
            .map(|_| ())
    }

    fn changed_fields(&self) -> Vec<String> {
        vec![
            "awards".to_owned(),
            "category".to_owned(),
            "name".to_owned(),
        ]
    }

    async fn snapshot(&self, db: &DatabaseConnection, id: i64) -> ColleagueRevision {
        Entity::find_by_id(id)
            .one(db)
            .await
            .expect("read the colleague")
            .expect("the colleague exists")
            .revision_snapshot()
            .expect("a known category")
    }

    fn label(&self, _snapshot: &ColleagueRevision) -> Option<String> {
        // A colleague is a person: the log keeps only the id (ADR 0011 §5).
        None
    }
}

#[tokio::test]
async fn the_colleague_writes_meet_every_safety_net_check_for_a_user_and_for_the_system() {
    with_app(|_router, ctx| async move {
        let editor =
            account_with(&ctx, "titkar@example.test", &[Role::Secretary], &[], |_| {}).await;
        for actor in [Actor::User(editor.id), Actor::System] {
            let id = assert_safety_net(&ctx.db, &ColleagueSaves, actor).await;
            // Create and two updates: revisions 1 to 3, each of version 1.
            let stored: Vec<_> = revisions::Model::for_record(&ctx.db, "colleagues", id)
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
async fn a_colleague_is_stored_with_its_line_breaks_and_its_category_code() {
    // COL-04: the public page splits the awards on their line breaks.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let texts = [
            Some(" Igazgató\nOsztályfőnök "),
            Some("Matematika"),
            Some("Diákönkormányzat\r\nMunkaközösség-vezető"),
            Some("\nElső díj\nMásodik díj\n\n"),
        ];
        let colleague = create(
            db,
            &input("Dr. Alma Próba", texts, ColleagueCategory::Lecturers),
        )
        .await;
        assert_eq!(colleague.jobs.as_deref(), Some("Igazgató\nOsztályfőnök"));
        assert_eq!(
            colleague.roles.as_deref(),
            Some("Diákönkormányzat\r\nMunkaközösség-vezető")
        );
        assert_eq!(colleague.awards.as_deref(), Some("Első díj\nMásodik díj"));
        // Read back in SQL: the code of „Óraadók”, and the line break kept.
        let id = colleague.id;
        assert_eq!(
            scalar(
                db,
                &format!("SELECT category::bigint FROM colleagues WHERE id = {id}")
            )
            .await,
            2
        );
        let lines = format!(
            "SELECT cardinality(string_to_array(awards, E'\\n'))::bigint FROM colleagues WHERE id = {id}"
        );
        assert_eq!(scalar(db, &lines).await, 2);
        let first = revisions::Model::for_record(db, "colleagues", id)
            .await
            .expect("revisions")
            .pop()
            .expect("revision 1");
        assert_eq!(
            first.snapshot,
            json!({
                "name": "Dr. Alma Próba",
                "jobs": "Igazgató\nOsztályfőnök",
                "subjects": "Matematika",
                "roles": "Diákönkormányzat\r\nMunkaközösség-vezető",
                "category": "lecturers",
                "awards": "Első díj\nMásodik díj",
                "image": null,
            })
        );
    })
    .await;
}

#[tokio::test]
async fn an_empty_free_text_is_stored_as_null() {
    // SHR-09, read in SQL: NULL, never an empty text.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let full = [Some("Tanár"), Some("Fizika"), Some("Ügyelet"), Some("Díj")];
        for empty in [None, Some(""), Some(" \t\r\n"), Some("\u{feff}\u{a0}")] {
            let created = create(
                db,
                &input("Alma Próba", [empty; 4], ColleagueCategory::Teachers),
            )
            .await;
            let cleared = create(db, &input("Alma Próba", full, ColleagueCategory::Teachers)).await;
            let cleared = edit(
                db,
                cleared.id,
                &input("Alma Próba", [empty; 4], ColleagueCategory::Teachers),
            )
            .await;
            for colleague in [created, cleared] {
                assert_eq!(
                    [
                        colleague.jobs,
                        colleague.subjects,
                        colleague.roles,
                        colleague.awards
                    ],
                    [None, None, None, None],
                    "{empty:?}"
                );
            }
        }
        let count = "SELECT count(*) FROM colleagues";
        assert_eq!(scalar(db, count).await, 8);
        let nulls = format!(
            "{count} WHERE jobs IS NULL AND subjects IS NULL AND roles IS NULL AND awards IS NULL"
        );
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
        let colleague = create(
            db,
            &input("Alma Próba", NO_TEXTS, ColleagueCategory::Teachers),
        )
        .await;
        db.execute_unprepared(&format!(
            "UPDATE colleagues SET image = '0f1e.png' WHERE id = {}",
            colleague.id
        ))
        .await
        .expect("an image");
        // A column set on the active model is never written (SHR-10).
        let txn = db.begin().await.expect("begin");
        let saved = ActiveModel {
            id: ActiveValue::Unchanged(colleague.id),
            image: ActiveValue::Set(None),
            created_by: ActiveValue::Set(Some(1)),
            ..Default::default()
        }
        .edit(
            &txn,
            Actor::System,
            &input("Körte Próba", NO_TEXTS, ColleagueCategory::Maintenance),
            None,
            None,
        )
        .await
        .expect("saved");
        txn.commit().await.expect("commit");
        assert_eq!(saved.image.as_deref(), Some("0f1e.png"));
        assert_eq!(saved.created_by, None);
        let latest = revisions::Model::for_record(db, "colleagues", colleague.id)
            .await
            .expect("revisions")
            .pop()
            .expect("revision 2");
        assert_eq!(
            latest.snapshot,
            json!({
                "name": "Körte Próba",
                "jobs": null,
                "subjects": null,
                "roles": null,
                "category": "maintenance",
                "awards": null,
                "image": "0f1e.png",
            })
        );
    })
    .await;
}

#[tokio::test]
async fn an_edit_lists_exactly_the_fields_it_changed_and_no_label() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let teachers = ColleagueCategory::Teachers;
        let id = create(db, &input("Alma Próba", NO_TEXTS, teachers))
            .await
            .id;
        for (name, texts, category, changed) in [
            (
                "Alma Próba",
                [Some("Tanár"), None, None, None],
                teachers,
                json!(["jobs"]),
            ),
            (
                "Alma Próba",
                [Some("Tanár"), Some("Kémia"), Some("Ügyelet"), None],
                teachers,
                json!(["roles", "subjects"]),
            ),
            (
                "Körte Próba",
                [Some("Tanár"), Some("Kémia"), Some("Ügyelet"), Some("Díj")],
                ColleagueCategory::Administration,
                json!(["awards", "category", "name"]),
            ),
            // ADR 0011 §4: every update writes a revision, also one that
            // changes nothing; an empty text is the stored NULL, and the
            // inner line breaks are compared as they are.
            (
                " Körte Próba ",
                [
                    Some(" Tanár"),
                    Some("Kémia "),
                    Some("Ügyelet"),
                    Some("Díj\n"),
                ],
                ColleagueCategory::Administration,
                json!([]),
            ),
            (
                "Körte Próba",
                [
                    Some("Tanár"),
                    Some("Kémia"),
                    Some("Ügyelet"),
                    Some("Díj\nDíj"),
                ],
                ColleagueCategory::Administration,
                json!(["awards"]),
            ),
        ] {
            edit(db, id, &input(name, texts, category)).await;
            let entry = latest_entry(db, id).await;
            assert_eq!(entry.action(), Ok(Action::Update), "{name}");
            assert_eq!(
                entry.details,
                Some(json!({ CHANGED_FIELDS_KEY: changed })),
                "{name} {texts:?}"
            );
            assert_eq!(entry.label, None, "{name}");
        }
        let stored = revisions::Model::for_record(db, "colleagues", id).await;
        assert_eq!(stored.expect("revisions").len(), 6);
    })
    .await;
}

#[tokio::test]
async fn an_edit_of_a_missing_or_trashed_colleague_or_without_an_id_is_refused() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let trashed = create(
            db,
            &input("Lomtár Próba", NO_TEXTS, ColleagueCategory::Teachers),
        )
        .await
        .id;
        db.execute_unprepared("UPDATE colleagues SET deleted_at = CURRENT_TIMESTAMP")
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
            (ActiveValue::NotSet, EditColleagueError::NoId.to_string()),
        ] {
            let txn = db.begin().await.expect("begin");
            let colleague = ActiveModel {
                id: id.clone(),
                ..Default::default()
            };
            let next = input("Új Próba", NO_TEXTS, ColleagueCategory::Teachers);
            let outcome = colleague.edit(&txn, Actor::System, &next, None, None).await;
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
        assert_eq!(stored.expect("the trashed row").name, "Lomtár Próba");
    })
    .await;
}

#[tokio::test]
async fn a_stored_category_outside_the_five_codes_is_an_error_not_a_category() {
    // The CHECK keeps such a code out of the table; a row read past it would
    // be a broken invariant, which the snapshot and the answer refuse.
    with_app(|_router, ctx| async move {
        let colleague = create(
            &ctx.db,
            &input("Alma Próba", NO_TEXTS, ColleagueCategory::Teachers),
        )
        .await;
        for code in [-1, 5, i16::MAX] {
            let broken = Model {
                category: code,
                ..colleague.clone()
            };
            let expected = UnknownCategory {
                id: colleague.id,
                code,
            };
            for error in [
                broken.stored_category().expect_err("no category"),
                broken.revision_snapshot().expect_err("no snapshot"),
            ] {
                assert!(error.to_string().contains(&expected.to_string()), "{error}");
            }
        }
        let refused = ctx
            .db
            .execute_unprepared("UPDATE colleagues SET category = 5")
            .await
            .expect_err("the CHECK");
        assert!(
            refused.to_string().contains("colleagues_category_known"),
            "{refused}"
        );
    })
    .await;
}
