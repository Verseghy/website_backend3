//! The colleague writes of the `colleagues` model (parity COL-02, COL-03,
//! COL-04, SHR-09, SHR-10, SHR-15; ADR 0011 §2-§7): `Model::create`,
//! `ActiveModel::edit` and `ActiveModel::set_image` pass every check of the
//! safety-net helper (`tests/support/safety_net.rs`) for a user and for the
//! system, with activity entries that have no label, because a colleague is a
//! person; the category is stored as its code and snapshotted by its name;
//! the free texts keep their line breaks, and an empty one is stored as NULL;
//! an edit keeps the image, clears it or brings an earlier one of the same
//! colleague back, and no other, also when the image changes while the edit
//! waits, and keeps it in the snapshot; the file of a replaced or cleared
//! image stays the colleague's while a revision shows it; a save that
//! changes nothing still writes its revision; and a write to a missing or
//! trashed colleague is `EntityNotFound`. Every colleague is invented.

use backend3::{
    domain::{
        activity::{Action, Actor, CHANGED_FIELDS_KEY},
        authz::Role,
        colleagues::{ColleagueCategory, ColleagueInput, ColleagueRevision},
        input::{FieldError, FieldRule},
        owned_files::{FILE_OWNERS, OwnedPath},
    },
    models::{
        activity_log,
        colleagues::{ActiveModel, EditColleagueError, Entity, Model, UnknownCategory},
        owned_files::{delete_unreferenced, files_of_record},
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
    TempMedia,
    admin_probe::account_with,
    concurrent::{commit_once_one_waits, with_second_pool},
    safety_net::{SafetyNetEntity, assert_safety_net},
    with_app,
};

/// The free texts of a save, in the form's order: jobs, subjects, roles and
/// awards.
pub(super) type Texts<'a> = [Option<&'a str>; 4];

/// No free text.
pub(super) const NO_TEXTS: Texts<'static> = [None; 4];

/// The checked input of `name`, the free `texts` and `category`; panics on
/// a refusal.
pub(super) fn input(name: &str, texts: Texts<'_>, category: ColleagueCategory) -> ColleagueInput {
    let [jobs, subjects, roles, awards] = texts;
    ColleagueInput::check(name, jobs, subjects, roles, Some(category), awards)
        .unwrap_or_else(|error| panic!("{name} {texts:?}: {error}"))
}

/// Creates and commits a colleague as the system, and returns the stored
/// row.
pub(super) async fn create(db: &DatabaseConnection, next: &ColleagueInput) -> Model {
    let txn = db.begin().await.expect("begin");
    let colleague = Model::create(&txn, Actor::System, next, None)
        .await
        .unwrap_or_else(|error| panic!("create {next:?}: {error}"));
    txn.commit().await.expect("commit");
    colleague
}

/// Saves and commits `next` over the live colleague `id` as the system, with
/// the image at `image`.
pub(super) async fn save(
    db: &DatabaseConnection,
    id: i64,
    next: &ColleagueInput,
    image: Option<&str>,
) -> ModelResult<Model> {
    let txn = db.begin().await?;
    let colleague = Model::find_live_by_id(&txn, id)
        .await?
        .into_active_model()
        .edit(&txn, Actor::System, next, image, None, None)
        .await?;
    txn.commit().await?;
    Ok(colleague)
}

/// Saves and commits `next` over the live colleague `id`, which has no
/// image.
async fn edit(db: &DatabaseConnection, id: i64, next: &ColleagueInput) -> Model {
    save(db, id, next, None)
        .await
        .unwrap_or_else(|error| panic!("edit {id}: {error}"))
}

/// Gives the live colleague `id` the stored image `value` as the system.
pub(super) async fn set_image(db: &DatabaseConnection, id: i64, value: &str) -> Model {
    let txn = db.begin().await.expect("begin");
    let colleague = Model::find_live_by_id(&txn, id)
        .await
        .expect("live")
        .into_active_model()
        .set_image(&txn, Actor::System, value.to_owned(), None)
        .await
        .unwrap_or_else(|error| panic!("image {value}: {error}"));
    txn.commit().await.expect("commit");
    colleague
}

/// The address of the stored image `value`.
fn address(value: &str) -> String {
    format!("/storage/colleagues_images/{value}")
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
pub(super) struct ColleagueSaves;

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
        // These saves never give the colleague an image, so none keeps it.
        current
            .into_active_model()
            .edit(txn, actor, &next, None, revert_of, None)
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

/// The new images of a colleague under the safety-net helper. Its reverts
/// are edits: an upload never is one.
struct ImageSaves;

impl SafetyNetEntity for ImageSaves {
    type Snapshot = ColleagueRevision;

    async fn create(&self, txn: &DatabaseTransaction, actor: Actor) -> ModelResult<i64> {
        ColleagueSaves.create(txn, actor).await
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
            // The colleague was created without free texts, and only its
            // image changes here.
            let same = input(&current.name, NO_TEXTS, current.stored_category()?);
            current
                .into_active_model()
                .edit(txn, actor, &same, None, revert_of, None)
                .await?;
        } else {
            let image = format!("{}a.png", current.image.as_deref().unwrap_or_default());
            current
                .into_active_model()
                .set_image(txn, actor, image, None)
                .await?;
        }
        Ok(())
    }

    fn changed_fields(&self) -> Vec<String> {
        vec!["image".to_owned()]
    }

    async fn snapshot(&self, db: &DatabaseConnection, id: i64) -> ColleagueRevision {
        ColleagueSaves.snapshot(db, id).await
    }

    fn label(&self, snapshot: &ColleagueRevision) -> Option<String> {
        ColleagueSaves.label(snapshot)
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
            assert_safety_net(&ctx.db, &ImageSaves, actor).await;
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
async fn an_edit_keeps_an_image_that_no_revision_has_and_writes_no_column_of_the_model() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // Set in SQL, as the seed writes its image: no revision knows it.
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
            Some(&address("0f1e.png")),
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
async fn an_edit_keeps_clears_or_brings_back_an_image_of_the_colleague_and_no_other() {
    // COL-03, SHR-15; ADR 0011 §4 (a revert), §6 (a file has one owner).
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let teachers = ColleagueCategory::Teachers;
        let other = create(db, &input("Körte Próba", NO_TEXTS, teachers))
            .await
            .id;
        set_image(db, other, "masik.png").await;
        let awards = [None, None, None, Some("Díj")];
        let id = create(db, &input("Alma Próba", awards, teachers)).await.id;
        set_image(db, id, "régi.png").await;
        let replaced = set_image(db, id, "uj.png").await;
        assert_eq!(
            (replaced.image.as_deref(), replaced.awards.as_deref()),
            (Some("uj.png"), Some("Díj")),
            "only the image changes"
        );
        let entry = latest_entry(db, id).await;
        assert_eq!(
            (entry.action(), entry.details),
            (
                Ok(Action::Update),
                Some(json!({ CHANGED_FIELDS_KEY: ["image"] }))
            )
        );

        let next = input("Alma Próba", awards, teachers);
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
            "/storage/authors_images/uj.png".to_owned(),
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
    })
    .await;
}

#[tokio::test]
async fn an_edit_that_waits_for_a_new_image_compares_its_address_with_that_one() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // An image that no revision has, so only the row can allow it.
        let teachers = ColleagueCategory::Teachers;
        let id = create(db, &input("Alma Próba", NO_TEXTS, teachers))
            .await
            .id;
        db.execute_unprepared("UPDATE colleagues SET image = 'regi.png'")
            .await
            .expect("an image");
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let first = pool.begin().await.expect("begin the new image");
            let colleague = ActiveModel {
                id: ActiveValue::Unchanged(id),
                ..Default::default()
            };
            colleague
                .set_image(&first, Actor::System, "uj.png".to_owned(), None)
                .await
                .expect("the new image");
            let next = input("Körte Próba", NO_TEXTS, teachers);
            let old = address("regi.png");
            let edit = save(&pool, id, &next, Some(&old));
            let (outcome, ()) = tokio::join!(edit, commit_once_one_waits(db, first));
            // An edit that read the row without its lock would put it back.
            assert_eq!(
                refused_field(&outcome.expect_err("the colleague lost this image")),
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
async fn a_write_to_a_missing_or_trashed_colleague_or_without_an_id_is_refused() {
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
            let edited = colleague
                .clone()
                .edit(&txn, Actor::System, &next, None, None, None)
                .await;
            let image = "uj.png".to_owned();
            let given = colleague.set_image(&txn, Actor::System, image, None).await;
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

#[tokio::test]
async fn a_replaced_or_cleared_image_stays_owned_by_the_colleague_until_its_purge() {
    // SHR-15, MEDIA-01, ADR 0011 §6: the colleagues join the file-owner
    // registry, so the files of every image that the row or a revision shows
    // are the colleague's, and the removal of unreferenced files keeps them.
    // Only the colleague's purge lets them go (`colleagues_trash.rs`).
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let volume = TempMedia::new();
        let teachers = ColleagueCategory::Teachers;
        let id = create(db, &input("Alma Próba", NO_TEXTS, teachers))
            .await
            .id;
        let [first, second] = [
            "0123456789abcdef0123456789abcdef.png",
            "fedcba9876543210fedcba9876543210.jpg",
        ];
        set_image(db, id, first).await;
        set_image(db, id, second).await;
        save(db, id, &input("Alma Próba", NO_TEXTS, teachers), None)
            .await
            .expect("cleared");
        let owned = |name: &str| {
            OwnedPath::parse(&format!("colleagues_images/{name}")).expect("an owned path")
        };
        let mut files: Vec<String> = files_of_record::<ColleagueRevision>(db, FILE_OWNERS, id)
            .await
            .expect("the colleague's files")
            .iter()
            .map(|path| path.path().to_owned())
            .collect();
        files.sort();
        files.dedup();
        assert_eq!(files, [owned(first).path(), owned(second).path()]);

        let root = &volume.settings().root;
        for name in [first, second] {
            let file = root.join(owned(name).path());
            std::fs::create_dir_all(file.parent().expect("a folder")).expect("the folder");
            std::fs::write(&file, b"invented image bytes").expect("the file");
        }
        let report = delete_unreferenced(
            db,
            volume.settings(),
            FILE_OWNERS,
            &[owned(first), owned(second)],
        )
        .await
        .expect("the removal");
        assert_eq!(
            (report.kept.len(), report.deleted.len()),
            (2, 0),
            "{report:?}"
        );
        assert_eq!(TempMedia::files(root).len(), 2);
    })
    .await;
}
