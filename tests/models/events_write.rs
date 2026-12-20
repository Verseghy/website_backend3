//! The event writes of the `events` model (parity EVT-02, EVT-03, SHR-10,
//! SHR-13; ADR 0010, ADR 0011 §2-§7): `Model::create` and
//! `ActiveModel::edit` pass every check of the safety-net helper
//! (`tests/support/safety_net.rs`) for a user and for the system; a save
//! stores the instant of each typed Europe/Budapest wall time, in summer
//! time and in winter time, the first instant of the repeated autumn hour,
//! and whole seconds, a legacy picker second included, and PostgreSQL reads
//! the stored instant back as the same wall time; an event may end when it
//! starts, and a whole-day event is 00:00 to 23:59; an edit of a missing or
//! trashed event is `EntityNotFound`; an edit lists exactly the fields that
//! it changed, a save that changes nothing included; and the history sends a
//! revision's instants as the wall times that the record route sends, and
//! reports a stored instant that has none. Events are written through the
//! model, so the identity hands out the ids; every title is invented.

use backend3::{
    domain::{
        activity::{Action, Actor, CHANGED_FIELDS_KEY},
        authz::Role,
        budapest,
        events::{EventInput, EventRevision},
        revision::Reason,
    },
    dtos::shared::EventWallTime,
    models::{
        activity_log,
        events::{ActiveModel, EditEventError, Entity, Model},
        history::{RevisionField, snapshot_fields},
        revisions,
    },
};
use chrono::{DateTime, Duration, NaiveDateTime, Utc};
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

/// A wall time of the tests, written `YYYY-MM-DD HH:MM:SS`.
fn wall(text: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S").expect(text)
}

/// An instant of the tests, written in RFC 3339.
fn instant(text: &str) -> DateTime<Utc> {
    text.parse().expect(text)
}

/// The checked input of an event; panics on a refusal.
pub fn input(
    title: &str,
    description: Option<&str>,
    color: &str,
    starts_at: &str,
    ends_at: &str,
) -> EventInput {
    EventInput::check(title, description, color, wall(starts_at), wall(ends_at))
        .unwrap_or_else(|error| panic!("{title} {starts_at} {ends_at}: {error}"))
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

/// The number of events, revisions and activity entries, to show that a
/// refused save wrote none.
pub async fn totals(db: &DatabaseConnection) -> (i64, i64, i64) {
    (
        count(db, "events").await,
        count(db, "revisions").await,
        count(db, "activity_log").await,
    )
}

/// Creates and commits an event as `actor`, and returns the stored row.
pub async fn create(db: &DatabaseConnection, actor: Actor, input: &EventInput) -> Model {
    let txn = db.begin().await.expect("begin");
    let event = Model::create(&txn, actor, input, None)
        .await
        .unwrap_or_else(|error| panic!("create {}: {error}", input.title()));
    txn.commit().await.expect("commit");
    event
}

/// Saves `input` over event `id` as `actor` and commits.
async fn edit(db: &DatabaseConnection, actor: Actor, id: i64, input: &EventInput) -> Model {
    let txn = db.begin().await.expect("begin");
    let event = Model::find_live_by_id(&txn, id)
        .await
        .expect("live")
        .into_active_model()
        .edit(&txn, actor, input, None, None)
        .await
        .unwrap_or_else(|error| panic!("edit {id}: {error}"));
    txn.commit().await.expect("commit");
    event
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

/// The Budapest wall time that PostgreSQL reads from event `id`'s stored
/// start and end, in the wire's form: its own conversion, through its own tz
/// data, to compare with backend3's.
async fn walls_in_postgres(db: &DatabaseConnection, id: i64) -> (String, String) {
    let row = db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            format!(
                "SELECT to_char(starts_at AT TIME ZONE 'Europe/Budapest', \
                 'YYYY-MM-DD HH24:MI:SS'), \
                 to_char(ends_at AT TIME ZONE 'Europe/Budapest', 'YYYY-MM-DD HH24:MI:SS') \
                 FROM events WHERE id = {id}"
            ),
        ))
        .await
        .expect("read the walls")
        .expect("the event");
    (
        row.try_get_by_index(0).expect("the start"),
        row.try_get_by_index(1).expect("the end"),
    )
}

/// The events under the safety-net helper: each update moves the title, the
/// start and the end, a day later every time, and keeps the colour and the
/// description.
#[derive(Default)]
pub struct EventSaves;

impl SafetyNetEntity for EventSaves {
    type Snapshot = EventRevision;

    async fn create(&self, txn: &DatabaseTransaction, actor: Actor) -> ModelResult<i64> {
        let event = input(
            "Próba esemény",
            Some("Leírás"),
            "#336699",
            "2026-09-01 08:00:00",
            "2026-09-01 09:30:00",
        );
        Model::create(txn, actor, &event, Some("events-safety-net".to_owned()))
            .await
            .map(|event| event.id)
    }

    async fn update(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
        revert_of: Option<i32>,
    ) -> ModelResult<()> {
        let current = Model::find_live_by_id(txn, id).await?;
        let later = |stored: sea_orm::prelude::DateTimeWithTimeZone| {
            let wall = budapest::instant_to_wall(stored.to_utc()).expect("a wall time");
            (wall + Duration::days(1))
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        };
        let next = input(
            &format!("{} +", current.title),
            current.description.as_deref(),
            &current.color,
            &later(current.starts_at),
            &later(current.ends_at),
        );
        current
            .into_active_model()
            .edit(txn, actor, &next, revert_of, None)
            .await
            .map(|_| ())
    }

    fn changed_fields(&self) -> Vec<String> {
        vec![
            "ends_at".to_owned(),
            "starts_at".to_owned(),
            "title".to_owned(),
        ]
    }

    async fn snapshot(&self, db: &DatabaseConnection, id: i64) -> EventRevision {
        Entity::find_by_id(id)
            .one(db)
            .await
            .expect("read the event")
            .expect("the event exists")
            .revision_snapshot()
    }

    fn label(&self, snapshot: &EventRevision) -> Option<String> {
        // An event is content, so its entries carry its title (ADR 0011 §5).
        Some(snapshot.title.clone())
    }
}

#[tokio::test]
async fn the_event_writes_meet_every_safety_net_check_for_a_user_and_for_the_system() {
    with_app(|_router, ctx| async move {
        let secretary =
            account_with(&ctx, "titkar@example.test", &[Role::Secretary], &[], |_| {}).await;
        for actor in [Actor::User(secretary.id), Actor::System] {
            let id = assert_safety_net(&ctx.db, &EventSaves, actor).await;
            // Create and two updates: revisions 1 to 3, each of version 1.
            let stored = revisions::Model::for_record(&ctx.db, "events", id)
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
async fn a_create_stores_the_checked_input_with_the_instants_and_its_snapshot() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let secretary =
            account_with(&ctx, "titkar@example.test", &[Role::Secretary], &[], |_| {}).await;
        let event = create(
            db,
            Actor::User(secretary.id),
            &input(
                "  Tanévnyitó ",
                Some(" A tornateremben.\nUtána osztályfőnöki óra. "),
                " #a1B2c3",
                "2026-09-01 08:00:00",
                "2026-09-01 09:30:00",
            ),
        )
        .await;
        assert_eq!(
            (
                event.title.as_str(),
                event.description.as_deref(),
                event.color.as_str()
            ),
            (
                "Tanévnyitó",
                Some("A tornateremben.\nUtána osztályfőnöki óra."),
                "#a1B2c3"
            )
        );
        // Summer time: 08:00 in Budapest is 06:00 UTC.
        assert_eq!(event.starts_at.to_utc(), instant("2026-09-01T06:00:00Z"));
        assert_eq!(event.ends_at.to_utc(), instant("2026-09-01T07:30:00Z"));
        assert_eq!(
            (
                event.created_by,
                event.updated_by,
                event.deleted_at,
                event.deleted_by
            ),
            (Some(secretary.id), Some(secretary.id), None, None)
        );
        let revision = revisions::Model::for_record(db, "events", event.id)
            .await
            .expect("revisions")
            .pop()
            .expect("revision 1");
        // The revision holds the stored instants, in UTC.
        assert_eq!(
            revision.snapshot,
            json!({
                "title": "Tanévnyitó",
                "description": "A tornateremben.\nUtána osztályfőnöki óra.",
                "color": "#a1B2c3",
                "starts_at": "2026-09-01T06:00:00Z",
                "ends_at": "2026-09-01T07:30:00Z",
            })
        );
        let entry = activity_log::Entity::find()
            .filter(activity_log::Column::EntityType.eq("events"))
            .filter(activity_log::Column::EntityId.eq(event.id))
            .one(db)
            .await
            .expect("read the entry")
            .expect("the create entry");
        assert_eq!(entry.action(), Ok(Action::Create));
        assert_eq!(entry.label.as_deref(), Some("Tanévnyitó"));
        assert_eq!(entry.revision_id, Some(revision.id));
        // A content entry holds no client address (ADR 0011 §5).
        assert_eq!(entry.client_address(), None);
    })
    .await;
}

#[tokio::test]
async fn each_wall_time_is_stored_as_its_instant_and_reads_back_unchanged() {
    // ADR 0010 points 1 and 6: summer time, winter time, the first instant
    // of the repeated autumn hour, the seconds around the spring change, and
    // a legacy picker second.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for (starts_at, ends_at, start, end) in [
            (
                "2026-07-01 08:00:00",
                "2026-07-01 10:00:00",
                "2026-07-01T06:00:00Z",
                "2026-07-01T08:00:00Z",
            ),
            (
                "2026-12-01 08:00:00",
                "2026-12-01 10:00:00",
                "2026-12-01T07:00:00Z",
                "2026-12-01T09:00:00Z",
            ),
            (
                "2026-10-25 02:30:00",
                "2026-10-25 03:30:00",
                "2026-10-25T00:30:00Z",
                "2026-10-25T02:30:00Z",
            ),
            (
                "2026-03-29 01:59:59",
                "2026-03-29 03:00:00",
                "2026-03-29T00:59:59Z",
                "2026-03-29T01:00:00Z",
            ),
            (
                "2026-09-01 00:00:52",
                "2026-09-01 23:59:52",
                "2026-08-31T22:00:52Z",
                "2026-09-01T21:59:52Z",
            ),
        ] {
            let event = create(
                db,
                Actor::System,
                &input("Időpont", None, "#123456", starts_at, ends_at),
            )
            .await;
            let stored = Entity::find_by_id(event.id)
                .one(db)
                .await
                .expect("read")
                .expect("the event");
            assert_eq!(
                (stored.starts_at.to_utc(), stored.ends_at.to_utc()),
                (instant(start), instant(end)),
                "{starts_at}"
            );
            // backend3 sends the same wall times back, and PostgreSQL's tz
            // data reads them alike.
            let sent = |stored: sea_orm::prelude::DateTimeWithTimeZone| {
                EventWallTime::from_instant(stored.to_utc())
                    .expect("a wall time")
                    .to_string()
            };
            assert_eq!(
                (sent(stored.starts_at), sent(stored.ends_at)),
                (starts_at.to_owned(), ends_at.to_owned())
            );
            assert_eq!(
                walls_in_postgres(db, event.id).await,
                (starts_at.to_owned(), ends_at.to_owned())
            );
        }
    })
    .await;
}

#[tokio::test]
async fn an_event_may_end_when_it_starts_and_a_whole_day_event_is_stored() {
    // The table's CHECK `ends_at >= starts_at` holds both (ADR 0009).
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let instant_event = create(
            db,
            Actor::System,
            &input(
                "Csengő",
                None,
                "#123456",
                "2026-09-01 08:00:00",
                "2026-09-01 08:00:00",
            ),
        )
        .await;
        assert_eq!(instant_event.starts_at, instant_event.ends_at);
        let holiday = create(
            db,
            Actor::System,
            &input(
                "Őszi szünet",
                None,
                "#123456",
                "2026-10-24 00:00:00",
                "2026-11-01 23:59:00",
            ),
        )
        .await;
        // Across the autumn change: the start in summer time, the end in
        // winter time.
        assert_eq!(holiday.starts_at.to_utc(), instant("2026-10-23T22:00:00Z"));
        assert_eq!(holiday.ends_at.to_utc(), instant("2026-11-01T22:59:00Z"));
    })
    .await;
}

#[tokio::test]
async fn an_edit_of_a_missing_or_trashed_event_is_not_found() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let actor = Actor::System;
        let next = input(
            "Új cím",
            None,
            "#654321",
            "2026-09-02 08:00:00",
            "2026-09-02 09:00:00",
        );
        let event = create(
            db,
            actor,
            &input(
                "Lomtár",
                None,
                "#123456",
                "2026-09-01 08:00:00",
                "2026-09-01 09:00:00",
            ),
        )
        .await;
        db.execute_unprepared(&format!(
            "UPDATE events SET deleted_at = CURRENT_TIMESTAMP WHERE id = {}",
            event.id
        ))
        .await
        .expect("trash");
        let before = totals(db).await;
        for id in [event.id, event.id + 1000] {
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
        let stored = Entity::find_by_id(event.id)
            .one(db)
            .await
            .expect("read")
            .expect("the trashed row");
        assert_eq!(stored.title, "Lomtár");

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
        assert_eq!(error.to_string(), EditEventError::NoId.to_string());
    })
    .await;
}

#[tokio::test]
async fn an_edit_lists_exactly_the_fields_it_changed() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let actor = Actor::System;
        let event = create(
            db,
            actor,
            &input(
                "Hírek",
                None,
                "#123456",
                "2026-09-01 08:00:00",
                "2026-09-01 09:00:00",
            ),
        )
        .await;
        for (title, description, color, starts_at, ends_at, changed) in [
            (
                "Hírek",
                None,
                "#123456",
                "2026-09-01 08:00:00",
                "2026-09-01 09:00:00",
                json!([]),
            ),
            (
                "Hírek",
                Some("Szöveg"),
                "#123456",
                "2026-09-01 08:00:00",
                "2026-09-01 09:00:00",
                json!(["description"]),
            ),
            (
                "Hírek",
                Some("Szöveg"),
                "#123456",
                "2026-09-01 07:45:00",
                "2026-09-01 09:00:00",
                json!(["starts_at"]),
            ),
            (
                "Hírek",
                Some("Szöveg"),
                "#123456",
                "2026-09-01 07:45:00",
                "2026-09-01 09:00:01",
                json!(["ends_at"]),
            ),
            (
                "Friss hírek",
                Some(" "),
                "#ABCDEF",
                "2026-09-01 07:45:00",
                "2026-09-01 09:00:01",
                json!(["color", "description", "title"]),
            ),
        ] {
            edit(
                db,
                actor,
                event.id,
                &input(title, description, color, starts_at, ends_at),
            )
            .await;
            let entry = activity_log::Entity::find()
                .filter(activity_log::Column::EntityType.eq("events"))
                .filter(activity_log::Column::EntityId.eq(event.id))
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
                "{title} {starts_at} {ends_at}"
            );
        }
        // One revision per save, the create's included.
        let stored = revisions::Model::for_record(db, "events", event.id)
            .await
            .expect("revisions");
        assert_eq!(stored.len(), 6);
    })
    .await;
}

#[tokio::test]
async fn the_history_sends_a_revision_s_instants_as_wall_times() {
    // Recipe 14: the panel compares the revision with the record, and a
    // revert loads it into the form, so both hold the record route's wall
    // times.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let event = create(
            db,
            Actor::System,
            &input(
                "Őszi szünet",
                None,
                "#123456",
                "2026-10-24 00:00:00",
                "2026-11-01 23:59:00",
            ),
        )
        .await;
        let read = snapshot_fields::<EventRevision>(db, event.id, 1)
            .await
            .expect("revision 1");
        // An event has no rich text.
        let fields: Vec<_> = read
            .fields
            .into_iter()
            .map(|field| match field {
                RevisionField::Plain(field) => field,
                RevisionField::RichText(rich) => panic!("{rich:?}"),
            })
            .collect();
        assert_eq!(
            fields
                .iter()
                .map(|field| (field.name, field.value.clone()))
                .collect::<Vec<_>>(),
            [
                ("title", json!("Őszi szünet")),
                ("description", Value::Null),
                ("color", json!("#123456")),
                ("starts_at", json!("2026-10-24 00:00:00")),
                ("ends_at", json!("2026-11-01 23:59:00")),
            ]
        );
        assert!(fields.iter().all(|field| field.purged_ids.is_empty()));

        // A stored instant with a fraction of a second, which no write path
        // stores, has no wall time of the wire's form: reported, not
        // rounded.
        db.execute_unprepared(&format!(
            "INSERT INTO revisions (entity_type, entity_id, revision_no, reason, \
             schema_version, snapshot) VALUES ('events', {}, 2, 'update', 1, \
             '{{\"title\": \"Őszi szünet\", \"description\": null, \"color\": \"#123456\", \
             \"starts_at\": \"2026-10-23T22:00:00.5Z\", \"ends_at\": \"2026-11-01T22:59:00Z\"}}')",
            event.id
        ))
        .await
        .expect("a revision with a fraction");
        let error = snapshot_fields::<EventRevision>(db, event.id, 2)
            .await
            .expect_err("a fraction has no wall time");
        assert!(
            error.to_string().contains("starts_at"),
            "the error names the field: {error}"
        );
    })
    .await;
}
