//! The notice writes of the `notices` model (parity NEW-01, SHR-10, SHR-13;
//! ADR 0010, ADR 0011 §2-§7, ADR 0019 §5): `Model::create` and
//! `ActiveModel::edit` pass every check of the safety-net helper
//! (`tests/support/safety_net.rs`) for a user and for the system; a save
//! stores the checked fields, the priority as its code and the end of the
//! visibility as the instant of the Budapest wall time that the admin sent
//! (ADR 0097 §3, which amends ADR 0010's "Wire formats" for it; research:
//! DECISIONS R62 (D279)); an edit of a missing or trashed notice is
//! `EntityNotFound`; an edit lists exactly the fields that it changed, a save
//! that changes nothing and one that sends the same wall time again included;
//! and the history sends a revision's fields as the record route sends them,
//! the end of the visibility as the same Budapest wall time. Notices are
//! written through the model, so the identity hands out the ids; every
//! message is invented.

use backend3::{
    domain::{
        activity::{Action, Actor, CHANGED_FIELDS_KEY},
        authz::Role,
        budapest,
        notices::{NoticeInput, NoticePriority, NoticeRevision},
        revision::Reason,
    },
    models::{
        activity_log,
        history::{RevisionField, SnapshotField, snapshot_fields},
        notices::{ActiveModel, EditNoticeError, Entity, Model},
        revisions,
    },
};
use chrono::{DateTime, NaiveDateTime, Utc};
use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{
    ActiveValue, ColumnTrait, ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbBackend,
    EntityTrait, IntoActiveModel, QueryFilter, QueryOrder, Statement, TransactionTrait,
};
use serde_json::{Value, json};

use crate::support::{
    admin_probe::account_with,
    safety_net::{SafetyNetEntity, assert_safety_net},
    with_app,
};

/// An instant of the tests, written in RFC 3339.
fn instant(text: &str) -> DateTime<Utc> {
    text.parse().expect(text)
}

/// A Europe/Budapest wall time of the tests, written as the admin API
/// writes it, `YYYY-MM-DD HH:MM:SS`.
fn wall(text: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S").expect(text)
}

/// The checked input of a notice; panics on a refusal.
///
/// - `visible_until`: the Budapest wall time of the end, as the admin sends
///   it, or `None` for never.
pub fn input(
    message: &str,
    link: Option<&str>,
    priority: NoticePriority,
    visible_until: Option<&str>,
) -> NoticeInput {
    NoticeInput::check(message, link, Some(priority), visible_until.map(wall))
        .unwrap_or_else(|error| panic!("{message} {link:?}: {error}"))
}

/// The fields of a notice's revision as the history reads them, each a
/// plain field: a notice has no rich text, so a rich-text field fails the
/// test.
///
/// - `db`: the connection to read with.
/// - `id`: the notice's id.
/// - `revision_no`: the revision's number.
async fn plain_fields(db: &DatabaseConnection, id: i64, revision_no: i32) -> Vec<SnapshotField> {
    snapshot_fields::<NoticeRevision>(db, id, revision_no)
        .await
        .unwrap_or_else(|error| panic!("revision {revision_no}: {error}"))
        .fields
        .into_iter()
        .map(|field| match field {
            RevisionField::Plain(field) => field,
            RevisionField::RichText(rich) => panic!("a notice has no rich text: {rich:?}"),
        })
        .collect()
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

/// The number of notices, revisions and activity entries, to show that a
/// refused save wrote none.
pub async fn totals(db: &DatabaseConnection) -> (i64, i64, i64) {
    (
        count(db, "notices").await,
        count(db, "revisions").await,
        count(db, "activity_log").await,
    )
}

/// Creates and commits a notice as `actor`, and returns the stored row.
pub async fn create(db: &DatabaseConnection, actor: Actor, input: &NoticeInput) -> Model {
    let txn = db.begin().await.expect("begin");
    let notice = Model::create(&txn, actor, input, None)
        .await
        .unwrap_or_else(|error| panic!("create {}: {error}", input.message()));
    txn.commit().await.expect("commit");
    notice
}

/// Saves `input` over notice `id` as `actor` and commits.
async fn edit(db: &DatabaseConnection, actor: Actor, id: i64, input: &NoticeInput) -> Model {
    let txn = db.begin().await.expect("begin");
    let notice = Model::find_live_by_id(&txn, id)
        .await
        .expect("live")
        .into_active_model()
        .edit(&txn, actor, input, None, None)
        .await
        .unwrap_or_else(|error| panic!("edit {id}: {error}"));
    txn.commit().await.expect("commit");
    notice
}

/// Runs `save` in a transaction of its own, rolls it back, and returns its
/// outcome.
async fn refused_save<F>(db: &DatabaseConnection, save: F) -> ModelResult<Model>
where
    F: AsyncFnOnce(&DatabaseTransaction) -> ModelResult<Model>,
{
    let txn = db.begin().await.expect("begin");
    let outcome = save(&txn).await;
    txn.rollback().await.expect("roll back");
    outcome
}

/// The notices under the safety-net helper: each update adds to the
/// message and moves the end of the visibility a day later, and keeps the
/// link and the priority.
#[derive(Default)]
pub struct NoticeSaves;

impl SafetyNetEntity for NoticeSaves {
    type Snapshot = NoticeRevision;

    async fn create(&self, txn: &DatabaseTransaction, actor: Actor) -> ModelResult<i64> {
        let notice = input(
            "Próba értesítés",
            Some("/pages/proba"),
            NoticePriority::Medium,
            Some("2026-12-24 12:00:00"),
        );
        Model::create(txn, actor, &notice, Some("notices-safety-net".to_owned()))
            .await
            .map(|notice| notice.id)
    }

    async fn update(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
        revert_of: Option<i32>,
    ) -> ModelResult<()> {
        let current = Model::find_live_by_id(txn, id).await?;
        // The stored end a day later, as the Budapest wall time that the
        // admin would send.
        let later = current.visible_until.map(|stored| {
            budapest::instant_to_wall(stored.to_utc()).expect("a wall time")
                + chrono::Duration::days(1)
        });
        let priority = NoticePriority::from_stored(&current.priority).expect("a stored priority");
        let next = NoticeInput::check(
            &format!("{} +", current.message),
            current.link.as_deref(),
            Some(priority),
            later,
        )
        .expect("a valid update");
        current
            .into_active_model()
            .edit(txn, actor, &next, revert_of, None)
            .await
            .map(|_| ())
    }

    fn changed_fields(&self) -> Vec<String> {
        vec!["message".to_owned(), "visible_until".to_owned()]
    }

    async fn snapshot(&self, db: &DatabaseConnection, id: i64) -> NoticeRevision {
        Entity::find_by_id(id)
            .one(db)
            .await
            .expect("read the notice")
            .expect("the notice exists")
            .revision_snapshot()
    }

    fn label(&self, snapshot: &NoticeRevision) -> Option<String> {
        // A notice is content, so its entries carry its message (ADR 0011
        // §5).
        Some(snapshot.message.clone())
    }
}

#[tokio::test]
async fn the_notice_writes_meet_every_safety_net_check_for_a_user_and_for_the_system() {
    with_app(|_router, ctx| async move {
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        for actor in [Actor::User(admin.id), Actor::System] {
            let id = assert_safety_net(&ctx.db, &NoticeSaves, actor).await;
            // Create and two updates: revisions 1 to 3, each of version 1.
            let stored = revisions::Model::for_record(&ctx.db, "notices", id)
                .await
                .expect("revisions");
            assert_eq!(
                stored
                    .iter()
                    .map(|revision| (revision.revision_no, revision.schema_version))
                    .collect::<Vec<_>>(),
                [(1, 1), (2, 1), (3, 1)],
                "{actor:?}"
            );
            assert_eq!(stored[0].reason(), Ok(Reason::Create), "revision 1 of {id}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_create_stores_the_checked_input_with_the_instant_of_its_end_and_its_snapshot() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let notice = create(
            db,
            Actor::User(admin.id),
            &input(
                "  Holnap tanítás nélküli munkanap.\nA kollégium nyitva. ",
                Some(" https://example.org/naptar?ev=2026 "),
                NoticePriority::High,
                // 12:00 in Budapest in winter time, 11:00 in UTC.
                Some("2026-12-24 12:00:00"),
            ),
        )
        .await;
        assert_eq!(
            (
                notice.message.as_str(),
                notice.link.as_deref(),
                notice.priority.as_str(),
                notice.visible_until.map(|instant| instant.to_utc()),
            ),
            (
                "Holnap tanítás nélküli munkanap.\nA kollégium nyitva.",
                Some("https://example.org/naptar?ev=2026"),
                "high",
                Some(instant("2026-12-24T11:00:00Z")),
            )
        );
        assert_eq!(
            (
                notice.created_by,
                notice.updated_by,
                notice.deleted_at,
                notice.deleted_by
            ),
            (Some(admin.id), Some(admin.id), None, None)
        );
        let revision = revisions::Model::for_record(db, "notices", notice.id)
            .await
            .expect("revisions")
            .pop()
            .expect("revision 1");
        // The revision holds the stored instant, in UTC.
        assert_eq!(
            revision.snapshot,
            json!({
                "message": "Holnap tanítás nélküli munkanap.\nA kollégium nyitva.",
                "link": "https://example.org/naptar?ev=2026",
                "priority": "high",
                "visible_until": "2026-12-24T11:00:00Z",
            })
        );
        let entry = activity_log::Entity::find()
            .filter(activity_log::Column::EntityType.eq("notices"))
            .filter(activity_log::Column::EntityId.eq(notice.id))
            .one(db)
            .await
            .expect("read the entry")
            .expect("the create entry");
        assert_eq!(entry.action(), Ok(Action::Create));
        assert_eq!(
            entry.label.as_deref(),
            Some("Holnap tanítás nélküli munkanap.\nA kollégium nyitva.")
        );
        assert_eq!(entry.revision_id, Some(revision.id));
        // A content entry holds no client address (ADR 0011 §5).
        assert_eq!(entry.client_address(), None);

        // A notice without a link or an end, of each priority.
        for priority in NoticePriority::ALL {
            let plain = create(db, Actor::System, &input("Zárva", None, priority, None)).await;
            assert_eq!(
                (
                    plain.link,
                    plain.priority.as_str(),
                    plain.visible_until,
                    plain.created_by
                ),
                (None, priority.as_str(), None, None)
            );
        }
    })
    .await;
}

#[tokio::test]
async fn an_edit_of_a_missing_or_trashed_notice_is_not_found() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let actor = Actor::System;
        let next = input("Új szöveg", None, NoticePriority::Low, None);
        let notice = create(db, actor, &input("Lomtár", None, NoticePriority::Low, None)).await;
        db.execute_unprepared(&format!(
            "UPDATE notices SET deleted_at = CURRENT_TIMESTAMP WHERE id = {}",
            notice.id
        ))
        .await
        .expect("trash");
        let before = totals(db).await;
        for id in [notice.id, notice.id + 1000] {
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
        let stored = Entity::find_by_id(notice.id)
            .one(db)
            .await
            .expect("read")
            .expect("the trashed row");
        assert_eq!(stored.message, "Lomtár");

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
        assert_eq!(error.to_string(), EditNoticeError::NoId.to_string());
    })
    .await;
}

#[tokio::test]
async fn an_edit_lists_exactly_the_fields_it_changed() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let actor = Actor::System;
        let notice = create(db, actor, &input("Hírek", None, NoticePriority::Low, None)).await;
        for (message, link, priority, visible_until, changed) in [
            ("Hírek", None, NoticePriority::Low, None, json!([])),
            (
                "Hírek",
                Some("/pages/hirek"),
                NoticePriority::Low,
                None,
                json!(["link"]),
            ),
            (
                "Hírek",
                Some("/pages/hirek"),
                NoticePriority::High,
                None,
                json!(["priority"]),
            ),
            (
                "Hírek",
                Some("/pages/hirek"),
                NoticePriority::High,
                Some("2026-12-24 12:00:00"),
                json!(["visible_until"]),
            ),
            // The same wall time again is the same stored instant: nothing
            // changes.
            (
                "Hírek",
                Some("/pages/hirek"),
                NoticePriority::High,
                Some("2026-12-24 12:00:00"),
                json!([]),
            ),
            (
                "Friss hírek",
                Some(" "),
                NoticePriority::Medium,
                None,
                json!(["link", "message", "priority", "visible_until"]),
            ),
        ] {
            edit(
                db,
                actor,
                notice.id,
                &input(message, link, priority, visible_until),
            )
            .await;
            let entry = activity_log::Entity::find()
                .filter(activity_log::Column::EntityType.eq("notices"))
                .filter(activity_log::Column::EntityId.eq(notice.id))
                .order_by_desc(activity_log::Column::Id)
                .one(db)
                .await
                .expect("read")
                .expect("the latest entry");
            assert_eq!(entry.action(), Ok(Action::Update));
            assert_eq!(
                entry
                    .details
                    .as_ref()
                    .and_then(|details| details.get(CHANGED_FIELDS_KEY)),
                Some(&changed),
                "{message} {link:?} {visible_until:?}"
            );
        }
        // One revision per save, the create's included.
        let stored = revisions::Model::for_record(db, "notices", notice.id)
            .await
            .expect("revisions");
        assert_eq!(stored.len(), 7);
    })
    .await;
}

#[tokio::test]
async fn the_history_sends_a_revision_s_fields_as_the_record_route_sends_them() {
    // Recipe 14: the panel compares the revision with the record, and a
    // revert loads it into the form, so both hold the record route's
    // Budapest wall time, which the snapshot's stored instant converts to
    // (`NoticeRevision::WALL_TIME_FIELDS`).
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let notice = create(
            db,
            Actor::System,
            &input(
                "Téli szünet",
                Some("/pages/szunet"),
                NoticePriority::Medium,
                Some("2027-01-04 07:00:00"),
            ),
        )
        .await;
        let fields = plain_fields(db, notice.id, 1).await;
        assert_eq!(
            fields
                .iter()
                .map(|field| (field.name, field.value.clone()))
                .collect::<Vec<_>>(),
            [
                ("message", json!("Téli szünet")),
                ("link", json!("/pages/szunet")),
                ("priority", json!("medium")),
                ("visible_until", json!("2027-01-04 07:00:00")),
            ]
        );
        assert!(fields.iter().all(|field| field.purged_ids.is_empty()));
        // A notice that never expires has `null` there.
        edit(
            db,
            Actor::System,
            notice.id,
            &input("Téli szünet", None, NoticePriority::Low, None),
        )
        .await;
        let fields = plain_fields(db, notice.id, 2).await;
        assert_eq!(
            fields
                .iter()
                .map(|field| (field.name, field.value.clone()))
                .collect::<Vec<_>>(),
            [
                ("message", json!("Téli szünet")),
                ("link", Value::Null),
                ("priority", json!("low")),
                ("visible_until", Value::Null),
            ]
        );
    })
    .await;
}
