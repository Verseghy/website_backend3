//! The writes of the `diaktoll_issues` model (parity NEW-04, SHR-10; ADR
//! 0010 point 2, ADR 0011 §2-§7, ADR 0019 §5): `Model::create` and
//! `ActiveModel::edit` pass every check of the safety-net helper
//! (`tests/support/safety_net.rs`) for a user and for the system; a create
//! stores the checked input with its Budapest midnight, its audit columns,
//! its revision of the calendar day and its entry labelled with the title;
//! an edit of a missing or trashed issue is `EntityNotFound`, and one without
//! an id `NoId`; an edit lists exactly the fields it changed. Issues are
//! written through the model, so the identity hands out the ids; every title
//! and path is invented.

use backend3::{
    domain::{
        activity::{Action, Actor, CHANGED_FIELDS_KEY},
        authz::Permission,
        diaktoll::{DiaktollInput, DiaktollRevision},
        revision::Reason,
    },
    models::{
        activity_log,
        diaktoll_issues::{ActiveModel, EditIssueError, Entity, Model},
        revisions,
    },
};
use chrono::NaiveDate;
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

/// The PDF that most saves pick.
pub const PDF: &str = "uploads/diaktoll/2021osz.pdf";

/// The calendar day `text`.
pub fn day(text: &str) -> NaiveDate {
    text.parse().expect("a day")
}

/// The checked input of an issue; panics on a refusal.
///
/// - `title`: the title as a request would send it.
/// - `date`: the issue's day, `YYYY-MM-DD`.
/// - `pdf`: the PDF's path.
/// - `cover_image`: the cover's path, or `None`.
/// - `published`: whether the public site lists it.
pub fn input(
    title: &str,
    date: &str,
    pdf: &str,
    cover_image: Option<&str>,
    published: bool,
) -> DiaktollInput {
    DiaktollInput::check(title, Some(day(date)), pdf, cover_image, published)
        .unwrap_or_else(|error| panic!("{title}: {error}"))
}

/// The number of rows of `table`.
async fn count(db: &DatabaseConnection, table: &str) -> i64 {
    db.query_one_raw(Statement::from_string(
        DbBackend::Postgres,
        format!("SELECT count(*) FROM {table}"),
    ))
    .await
    .expect("count")
    .expect("one row")
    .try_get_by_index(0)
    .expect("a count")
}

/// The number of issues, revisions and activity entries, to show that a
/// refused save wrote none.
pub async fn totals(db: &DatabaseConnection) -> (i64, i64, i64) {
    (
        count(db, "diaktoll_issues").await,
        count(db, "revisions").await,
        count(db, "activity_log").await,
    )
}

/// Creates and commits an issue as `actor` with `title`, and returns the
/// stored row.
///
/// - `db`: the test's database.
/// - `actor`: who creates it.
/// - `title`: its title.
pub async fn create(db: &DatabaseConnection, actor: Actor, title: &str) -> Model {
    let txn = db.begin().await.expect("begin");
    let issue = Model::create(
        &txn,
        actor,
        &input(title, "2021-11-15", PDF, None, false),
        None,
    )
    .await
    .unwrap_or_else(|error| panic!("create {title}: {error}"));
    txn.commit().await.expect("commit");
    issue
}

/// Runs `save` in a transaction of its own, rolls it back, and returns its
/// outcome: for the refusals.
async fn refused_save<F>(db: &DatabaseConnection, save: F) -> ModelResult<Model>
where
    F: AsyncFnOnce(&DatabaseTransaction) -> ModelResult<Model>,
{
    let txn = db.begin().await.expect("begin");
    let outcome = save(&txn).await;
    txn.rollback().await.expect("roll back");
    outcome
}

/// The `changed_fields` of the newest entry of issue `id`.
async fn latest_changed_fields(db: &DatabaseConnection, id: i64) -> Option<serde_json::Value> {
    activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("diaktoll_issues"))
        .filter(activity_log::Column::EntityId.eq(id))
        .order_by_desc(activity_log::Column::Id)
        .one(db)
        .await
        .expect("read")
        .expect("the latest entry")
        .details
        .and_then(|details| details.get(CHANGED_FIELDS_KEY).cloned())
}

/// The issues under the safety-net helper: each update a longer title, the
/// next day, the other published state and a cover that comes and goes.
#[derive(Debug, Default)]
pub struct IssueSaves;

impl SafetyNetEntity for IssueSaves {
    type Snapshot = DiaktollRevision;

    async fn create(&self, txn: &DatabaseTransaction, actor: Actor) -> ModelResult<i64> {
        Model::create(
            txn,
            actor,
            &input("Próba szám", "2021-11-15", PDF, None, false),
            Some("diaktoll-safety-net".to_owned()),
        )
        .await
        .map(|issue| issue.id)
    }

    async fn update(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
        revert_of: Option<i32>,
    ) -> ModelResult<()> {
        let current = Model::find_live_by_id(txn, id).await?;
        let next_day = current.day()?.succ_opt().expect("a next day").to_string();
        let cover = current
            .cover_image
            .is_none()
            .then_some("uploads/diaktoll/borito.jpg");
        let pdf = if current.pdf == PDF {
            "uploads/diaktoll/masik.pdf"
        } else {
            PDF
        };
        let next = input(
            &format!("{} +", current.title),
            &next_day,
            pdf,
            cover,
            !current.published,
        );
        current
            .into_active_model()
            .edit(txn, actor, &next, revert_of, None)
            .await
            .map(|_| ())
    }

    fn changed_fields(&self) -> Vec<String> {
        // Every update changes all five, in the order the entry lists them.
        vec![
            "cover_image".to_owned(),
            "date".to_owned(),
            "pdf".to_owned(),
            "published".to_owned(),
            "title".to_owned(),
        ]
    }

    async fn snapshot(&self, db: &DatabaseConnection, id: i64) -> DiaktollRevision {
        Entity::find_by_id(id)
            .one(db)
            .await
            .expect("read the issue")
            .expect("the issue exists")
            .revision_snapshot()
            .expect("a Budapest midnight")
    }

    fn label(&self, snapshot: &DiaktollRevision) -> Option<String> {
        // An issue is content, so its entries carry its title (ADR 0011 §5).
        Some(snapshot.title.clone())
    }
}

#[tokio::test]
async fn the_issue_writes_meet_every_safety_net_check_for_a_user_and_for_the_system() {
    with_app(|_router, ctx| async move {
        let editor = account_with(
            &ctx,
            "diaktoll@example.test",
            &[],
            &[Permission::EditDiaktoll],
            |_| {},
        )
        .await;
        for actor in [Actor::User(editor.id), Actor::System] {
            let id = assert_safety_net(&ctx.db, &IssueSaves, actor).await;
            let stored = revisions::Model::for_record(&ctx.db, "diaktoll_issues", id)
                .await
                .expect("revisions");
            assert!(
                stored.iter().all(|revision| revision.schema_version == 1),
                "{actor:?}"
            );
            assert_eq!(stored[0].reason(), Ok(Reason::Create), "revision 1 of {id}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_create_stores_the_checked_input_its_midnight_and_its_snapshot() {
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
        let txn = db.begin().await.expect("begin");
        let issue = Model::create(
            &txn,
            Actor::User(editor.id),
            &input(
                "  2021 ősz ",
                "2021-11-15",
                PDF,
                Some("uploads/Pictures/borító.jpg"),
                true,
            ),
            Some("diaktoll-create".to_owned()),
        )
        .await
        .expect("created");
        txn.commit().await.expect("commit");
        assert_eq!(
            (
                issue.title.as_str(),
                issue.pdf.as_str(),
                issue.cover_image.as_deref(),
                issue.published
            ),
            ("2021 ősz", PDF, Some("uploads/Pictures/borító.jpg"), true)
        );
        // Winter time: the day's Budapest midnight is 23:00 UTC the day
        // before (ADR 0010 point 2).
        assert_eq!(
            issue.date.to_utc(),
            "2021-11-14T23:00:00Z"
                .parse::<chrono::DateTime<chrono::Utc>>()
                .expect("an instant")
        );
        assert_eq!(
            (
                issue.created_by,
                issue.updated_by,
                issue.deleted_at,
                issue.deleted_by
            ),
            (Some(editor.id), Some(editor.id), None, None)
        );
        assert_eq!(issue.created_at, issue.updated_at);
        let revision = revisions::Model::for_record(db, "diaktoll_issues", issue.id)
            .await
            .expect("revisions")
            .pop()
            .expect("revision 1");
        assert_eq!(
            revision.snapshot,
            json!({
                "title": "2021 ősz",
                "date": "2021-11-15",
                "pdf": PDF,
                "cover_image": "uploads/Pictures/borító.jpg",
                "published": true,
            })
        );
        let entry = activity_log::Entity::find()
            .filter(activity_log::Column::EntityType.eq("diaktoll_issues"))
            .filter(activity_log::Column::EntityId.eq(issue.id))
            .one(db)
            .await
            .expect("read the entry")
            .expect("the create entry");
        assert_eq!(entry.action(), Ok(Action::Create));
        assert_eq!(entry.label.as_deref(), Some("2021 ősz"));
        assert_eq!(entry.revision_id, Some(revision.id));
        assert_eq!(entry.request_id.as_deref(), Some("diaktoll-create"));
        // A content entry holds no client address (ADR 0011 §5).
        assert_eq!(entry.client_address(), None);
    })
    .await;
}

#[tokio::test]
async fn an_edit_of_a_missing_or_trashed_issue_is_not_found() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let actor = Actor::System;
        let issue = create(db, actor, "Lomtár").await;
        db.execute_unprepared(&format!(
            "UPDATE diaktoll_issues SET deleted_at = CURRENT_TIMESTAMP WHERE id = {}",
            issue.id
        ))
        .await
        .expect("trash");
        let before = totals(db).await;
        let next = input("Új cím", "2022-04-20", PDF, None, true);
        for id in [issue.id, issue.id + 1000] {
            let outcome = refused_save(db, async |txn| {
                ActiveModel {
                    id: ActiveValue::Unchanged(id),
                    ..Default::default()
                }
                .edit(txn, actor, &next, None, None)
                .await
            })
            .await;
            assert!(
                matches!(outcome, Err(ModelError::EntityNotFound)),
                "{id}: {outcome:?}"
            );
        }
        assert_eq!(totals(db).await, before);
        let stored = Entity::find_by_id(issue.id)
            .one(db)
            .await
            .expect("read")
            .expect("the trashed row");
        assert_eq!((stored.title.as_str(), stored.published), ("Lomtár", false));

        // Without an id there is no row to edit: refused before any query.
        let outcome = refused_save(db, async |txn| {
            ActiveModel::default()
                .edit(txn, actor, &next, None, None)
                .await
        })
        .await;
        let Err(error) = outcome else {
            panic!("an edit without an id was accepted");
        };
        assert_eq!(error.to_string(), EditIssueError::NoId.to_string());
    })
    .await;
}

#[tokio::test]
async fn an_edit_lists_exactly_the_fields_it_changed_and_keeps_its_creator() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let creator = account_with(
            &ctx,
            "diaktoll@example.test",
            &[],
            &[Permission::EditDiaktoll],
            |_| {},
        )
        .await;
        let editor = account_with(
            &ctx,
            "masik@example.test",
            &[],
            &[Permission::EditDiaktoll],
            |_| {},
        )
        .await;
        let issue = create(db, Actor::User(creator.id), "Ősz").await;
        let cover = Some("uploads/kep.png");
        for (title, date, pdf, cover_image, published, changed) in [
            ("Ősz", "2021-11-15", PDF, None, true, json!(["published"])),
            ("Ősz", "2021-11-16", PDF, None, true, json!(["date"])),
            (
                "Ősz",
                "2021-11-16",
                "uploads/diaktoll/b.pdf",
                cover,
                true,
                json!(["cover_image", "pdf"]),
            ),
            (
                "2021 ősz",
                "2021-11-16",
                "uploads/diaktoll/b.pdf",
                None,
                false,
                json!(["cover_image", "published", "title"]),
            ),
            // Trimmed, the same values: an entry that lists no field (ADR
            // 0011 §4: every update writes one revision).
            (
                " 2021 ősz ",
                "2021-11-16",
                "uploads/diaktoll/b.pdf",
                None,
                false,
                json!([]),
            ),
        ] {
            let txn = db.begin().await.expect("begin");
            let saved = Model::find_live_by_id(&txn, issue.id)
                .await
                .expect("live")
                .into_active_model()
                .edit(
                    &txn,
                    Actor::User(editor.id),
                    &input(title, date, pdf, cover_image, published),
                    None,
                    None,
                )
                .await
                .expect("saved");
            txn.commit().await.expect("commit");
            assert_eq!(
                (saved.created_by, saved.updated_by),
                (Some(creator.id), Some(editor.id)),
                "{title}"
            );
            assert_eq!(
                latest_changed_fields(db, issue.id).await,
                Some(changed),
                "{title} {date} {pdf} {cover_image:?} {published}"
            );
        }
        let stored = revisions::Model::for_record(db, "diaktoll_issues", issue.id)
            .await
            .expect("revisions");
        assert_eq!(stored.len(), 6);
        assert!(
            stored[1..]
                .iter()
                .all(|revision| revision.reason() == Ok(Reason::Update))
        );
    })
    .await;
}
