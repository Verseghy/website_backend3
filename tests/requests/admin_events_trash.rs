//! `DELETE /api/admin/events/{id}`, `POST /api/admin/events/{id}/restore`
//! and `POST /api/admin/events/{id}/purge`: the event trash (parity EVT-01,
//! EVT-04, NEW-05, SHR-12; ADR 0007 §2, §4, ADR 0011 §2 to §6, §8).
//!
//! The shared checks of every resource's trash routes are
//! `tests/support/trash.rs`'s: who may call them, the `404`s, a trashed
//! event gone from the list and the record route, the entries, the global
//! trash, and the revisions gone after the purge. The rest is the events'
//! own: what the answers hold, the start and the end as Budapest wall times
//! included; the list of the trash, `trashed=true` (ADR 0011 §8), with the
//! live list's order, search and paging; the global trash's restore and
//! purge of an event; and the list's bulk delete with its undo,
//! `POST /api/admin/events/delete` and `.../restore` (ADR 0056). Nothing
//! refuses an event's step but its state. Every account and event is
//! invented.

use axum::http::{Method, StatusCode};
use axum_test::TestServer;
use backend3::{
    domain::{
        activity::{Action, Actor},
        authz::{Permission, Role},
        events::{EventInput, EventRevision},
    },
    models::{activity_log, events, revisions, users::Model as User},
};
use chrono::NaiveDateTime;
use loco_rs::app::AppContext;
use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, TransactionTrait,
};
use serde_json::{Value, json};

use crate::support::{
    admin_probe::account_with,
    stale_save::unversioned,
    trash::{assert_trash_routes, bulk_step, call, post_json},
    with_server,
};

/// The list route.
const LIST: &str = "/api/admin/events";

/// A secretary, who holds `edit events` through the role (ADR 0007 §2).
async fn secretary(ctx: &AppContext) -> User {
    account_with(ctx, "titkar@example.test", &[Role::Secretary], &[], |_| {}).await
}

/// Creates an event as the system, from 08:00 to 09:30 Budapest time of the
/// day `day` (`YYYY-MM-DD`), and returns its id.
async fn create(ctx: &AppContext, title: &str, day: &str) -> i64 {
    let wall = |time: &str| {
        NaiveDateTime::parse_from_str(&format!("{day} {time}"), "%Y-%m-%d %H:%M:%S")
            .expect("a wall time")
    };
    let input = EventInput::check(
        title,
        Some("Az aulában"),
        "#1E88E5",
        wall("08:00:00"),
        wall("09:30:00"),
    )
    .expect("a valid event");
    let txn = ctx.db.begin().await.expect("begin");
    let event = events::Model::create(&txn, Actor::System, &input, None)
        .await
        .expect("created");
    txn.commit().await.expect("commit");
    event.id
}

/// The actions and labels of the entries about event `id`, oldest first.
async fn history(ctx: &AppContext, id: i64) -> Vec<(Action, Option<String>)> {
    activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("events"))
        .filter(activity_log::Column::EntityId.eq(id))
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the entries")
        .into_iter()
        .map(|entry| (entry.action().expect("an action"), entry.label))
        .collect()
}

#[tokio::test]
async fn the_event_trash_routes_meet_every_shared_check() {
    with_server(|server, ctx| async move {
        let editor = secretary(&ctx).await;
        let id = create(&ctx, "Tanévnyitó", "2026-09-01").await;
        assert_trash_routes::<EventRevision>(&server, &ctx, LIST, &editor, id).await;
    })
    .await;
}

#[tokio::test]
async fn delete_and_restore_answer_the_event_and_a_purge_keeps_its_title_in_the_log() {
    with_server(|server, ctx| async move {
        let editor = secretary(&ctx).await;
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let id = create(&ctx, "Tanévnyitó", "2026-09-01").await;
        let record = format!("{LIST}/{id}");
        // The record route's answer, the wall times of summer time included.
        let sent = json!({
            "id": id,
            "title": "Tanévnyitó",
            "description": "Az aulában",
            "color": "#1E88E5",
            "starts_at": "2026-09-01 08:00:00",
            "ends_at": "2026-09-01 09:30:00",
        });
        for (method, path) in [
            (Method::DELETE, record.clone()),
            (Method::POST, format!("{record}/restore")),
            (Method::DELETE, record.clone()),
        ] {
            let response = call(&server, &ctx, method.clone(), &path, Some(&editor)).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{method} {path}");
            assert_eq!(response.header("cache-control"), "no-store");
            assert_eq!(
                unversioned(response.json::<Value>()),
                sent,
                "{method} {path}"
            );
        }
        let kept = revisions::Model::for_record(&ctx.db, "events", id)
            .await
            .expect("revisions");
        assert_eq!(kept.len(), 1, "only the create wrote a revision");
        let purged = call(
            &server,
            &ctx,
            Method::POST,
            &format!("{record}/purge"),
            Some(&admin),
        )
        .await;
        assert_eq!(purged.status_code(), StatusCode::NO_CONTENT);

        // The row is gone; the log still tells the event's whole life.
        let row = events::Entity::find_by_id(id).one(&ctx.db).await;
        assert_eq!(row.expect("a query"), None);
        let title = Some("Tanévnyitó".to_owned());
        assert_eq!(
            history(&ctx, id).await,
            [
                Action::Create,
                Action::Delete,
                Action::Restore,
                Action::Delete,
                Action::Purge,
            ]
            .map(|action| (action, title.clone()))
        );
    })
    .await;
}

/// `GET` of the event list with `query`, as `user`: the status and the
/// body, without the versions of a `200`.
async fn list(
    server: &TestServer,
    ctx: &AppContext,
    user: &User,
    query: &str,
) -> (StatusCode, Value) {
    let path = format!("{LIST}?{query}");
    let response = call(server, ctx, Method::GET, &path, Some(user)).await;
    assert_eq!(response.header("cache-control"), "no-store", "{path}");
    let body = response.json::<Value>();
    let status = response.status_code();
    (
        status,
        if status == StatusCode::OK {
            unversioned(body)
        } else {
            body
        },
    )
}

#[tokio::test]
async fn the_trash_filter_lists_the_trashed_events_with_when_and_by_whom() {
    with_server(|server, ctx| async move {
        let editor = secretary(&ctx).await;
        let by_editor = create(&ctx, "Őszi kirándulás", "2026-10-10").await;
        let by_system = create(&ctx, "Téli koncert", "2026-12-18").await;
        let live = create(&ctx, "Tavaszi bál", "2027-03-05").await;
        let deleted = call(
            &server,
            &ctx,
            Method::DELETE,
            &format!("{LIST}/{by_editor}"),
            Some(&editor),
        )
        .await;
        assert_eq!(deleted.status_code(), StatusCode::OK);
        // A trashed row without `deleted_by` is the system's; fixed instants.
        ctx.db
            .execute_unprepared(&format!(
                "UPDATE events SET deleted_at = '2026-11-15 09:30:00+01' WHERE id <> {live}"
            ))
            .await
            .expect("set the instants");

        // By start, the latest first, as the live list, whose rows have no
        // `deleted`; the times are the Budapest wall times, in winter time
        // and in summer time.
        let (status, body) = list(&server, &ctx, &editor, "trashed=true").await;
        assert_eq!(status, StatusCode::OK);
        let at = "2026-11-15T08:30:00Z";
        let user = json!({"kind": "user", "name": editor.name, "active": true});
        assert_eq!(
            body,
            json!({
                "data": [
                    {
                        "id": by_system, "title": "Téli koncert",
                        "description": "Az aulában", "color": "#1E88E5",
                        "starts_at": "2026-12-18 08:00:00",
                        "ends_at": "2026-12-18 09:30:00",
                        "deleted": {"at": at, "by": {"kind": "system"}},
                    },
                    {
                        "id": by_editor, "title": "Őszi kirándulás",
                        "description": "Az aulában", "color": "#1E88E5",
                        "starts_at": "2026-10-10 08:00:00",
                        "ends_at": "2026-10-10 09:30:00",
                        "deleted": {"at": at, "by": user},
                    },
                ],
                "total": 2,
            })
        );
        let (_, body) = list(&server, &ctx, &editor, "").await;
        assert_eq!(body["total"], json!(1));
        assert_eq!(body["data"][0]["id"], json!(live));
        assert_eq!(body["data"][0].get("deleted"), None, "{body}");

        // The rest of the list contract holds in the trash too.
        for (query, expected, total) in [
            ("trashed=true&q=KIRANDULAS", vec![by_editor], 1),
            ("trashed=true&q=aula", vec![by_system, by_editor], 2),
            (
                "trashed=true&sort=starts_at&order=ASC&perPage=10",
                vec![by_editor, by_system],
                2,
            ),
            (
                "trashed=true&sort=title&order=DESC",
                vec![by_system, by_editor],
                2,
            ),
            ("trashed=true&page=2", vec![], 2),
            // A live event is not in the trash, whatever names it.
            (
                &format!("trashed=true&id={live}&id={by_editor}"),
                vec![by_editor],
                1,
            ),
        ] {
            let (status, body) = list(&server, &ctx, &editor, query).await;
            assert_eq!(status, StatusCode::OK, "{query}");
            let rows = body["data"].as_array().expect("rows");
            let listed: Vec<Option<i64>> = rows.iter().map(|row| row["id"].as_i64()).collect();
            let expected: Vec<Option<i64>> = expected.into_iter().map(Some).collect();
            assert_eq!(listed, expected, "{query}");
            assert_eq!(body["total"], json!(total), "{query}");
        }
    })
    .await;
}

#[tokio::test]
async fn the_trash_is_shown_to_edit_events_only() {
    // ADR 0011 §8: the trash of a resource needs its own permission. No
    // picker reads the events, so the list's route decides.
    with_server(|server, ctx| async move {
        let editor = account_with(
            &ctx,
            "esemenyek@example.test",
            &[],
            &[Permission::EditEvents],
            |_| {},
        )
        .await;
        let others: Vec<_> = Permission::ALL
            .into_iter()
            .filter(|permission| *permission != Permission::EditEvents)
            .collect();
        let other = account_with(&ctx, "minden-mas@example.test", &[], &others, |_| {}).await;
        let (status, _) = list(&server, &ctx, &editor, "trashed=true").await;
        assert_eq!(status, StatusCode::OK);
        let (status, refused) = list(&server, &ctx, &other, "trashed=true").await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(refused["error"], json!("forbidden"));
        // No value but `true`.
        for query in ["trashed=false", "trashed=", "trashed=true&trashed=true"] {
            let (status, body) = list(&server, &ctx, &editor, query).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{query}");
            assert_eq!(body["field"], json!("trashed"), "{query}: {body}");
        }
    })
    .await;
}

#[tokio::test]
async fn the_global_trash_restores_and_purges_an_event_as_its_own_routes_do() {
    // ADR 0011 §6: the global trash takes each record through its type's
    // own steps (`EventTrash`), with their entries and refusals.
    with_server(|server, ctx| async move {
        let editor = secretary(&ctx).await;
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let restored = create(&ctx, "Visszahozott", "2026-09-01").await;
        let purged = create(&ctx, "Kidobott", "2026-09-02").await;
        let live = create(&ctx, "Élő", "2026-09-03").await;
        for id in [restored, purged] {
            let path = format!("{LIST}/{id}");
            let deleted = call(&server, &ctx, Method::DELETE, &path, Some(&editor)).await;
            assert_eq!(deleted.status_code(), StatusCode::OK);
        }
        let record = |id: i64| json!({"resource": "events", "id": id});
        let refusal = |answer: &Value, index: usize| {
            answer["results"][index]["refusal"]["error"]
                .as_str()
                .map(str::to_owned)
        };

        let body = json!({"records": [record(restored), record(live)]});
        let answer = bulk_step(&server, &ctx, "restore", &admin, &body).await;
        assert_eq!(answer.status_code(), StatusCode::OK);
        let answer = answer.json::<Value>();
        assert_eq!(refusal(&answer, 0), None, "{answer}");
        assert_eq!(
            refusal(&answer, 1).as_deref(),
            Some("not_found"),
            "{answer}"
        );
        events::Model::find_live_by_id(&ctx.db, restored)
            .await
            .expect("live again");

        let body = json!({"records": [record(purged), record(live)]});
        let answer = bulk_step(&server, &ctx, "purge", &admin, &body).await;
        assert_eq!(answer.status_code(), StatusCode::OK);
        let answer = answer.json::<Value>();
        assert_eq!(refusal(&answer, 0), None, "{answer}");
        assert_eq!(
            refusal(&answer, 1).as_deref(),
            Some("not_found"),
            "{answer}"
        );
        let row = events::Entity::find_by_id(purged).one(&ctx.db).await;
        assert_eq!(row.expect("a query"), None);
        let actions: Vec<_> = history(&ctx, purged)
            .await
            .into_iter()
            .map(|(action, _)| action)
            .collect();
        assert_eq!(actions, [Action::Create, Action::Delete, Action::Purge]);
        events::Model::find_live_by_id(&ctx.db, live)
            .await
            .expect("left alone");
    })
    .await;
}

/// Takes a bulk step of the event list as `user`: its request id, and each
/// event's refusal code, `None` for a done one.
async fn bulk(
    server: &TestServer,
    ctx: &AppContext,
    step: &str,
    user: &User,
    ids: &[i64],
) -> (String, Vec<Option<String>>) {
    let path = format!("{LIST}/{step}");
    let response = post_json(server, ctx, &path, user, &json!({ "ids": ids })).await;
    assert_eq!(response.status_code(), StatusCode::OK, "{path}");
    assert_eq!(response.header("cache-control"), "no-store");
    let request_id = response.header("x-request-id");
    let answer = response.json::<Value>();
    let results = answer["results"].as_array().expect("results");
    let answered: Vec<_> = results.iter().map(|result| result["id"].as_i64()).collect();
    let asked: Vec<_> = ids.iter().copied().map(Some).collect();
    assert_eq!(answered, asked, "one result per event, in order: {answer}");
    let refusals = results
        .iter()
        .map(|result| result["refusal"]["error"].as_str().map(str::to_owned))
        .collect();
    (request_id.to_str().expect("an id").to_owned(), refusals)
}

/// The record ids and actions of the entries that request `request_id`
/// wrote, in order.
async fn entries_of(ctx: &AppContext, request_id: &str) -> Vec<(Option<i64>, Action)> {
    activity_log::Entity::find()
        .filter(activity_log::Column::RequestId.eq(request_id))
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the entries")
        .into_iter()
        .map(|entry| (entry.entity_id, entry.action().expect("an action")))
        .collect()
}

#[tokio::test]
async fn a_bulk_delete_moves_each_live_event_and_its_undo_brings_exactly_those_back() {
    // ADR 0056: each event on its own, an entry for each, no revision.
    with_server(|server, ctx| async move {
        let editor = secretary(&ctx).await;
        let first = create(&ctx, "Első", "2026-09-01").await;
        let trashed = create(&ctx, "Régi", "2026-09-02").await;
        let last = create(&ctx, "Utolsó", "2026-09-03").await;
        let untouched = create(&ctx, "Érintetlen", "2026-09-04").await;
        let path = format!("{LIST}/{trashed}");
        let deleted = call(&server, &ctx, Method::DELETE, &path, Some(&editor)).await;
        assert_eq!(deleted.status_code(), StatusCode::OK);

        let not_found = || Some("not_found".to_owned());
        let asked = [first, trashed, 999_999, -1, last];
        let (request_id, refusals) = bulk(&server, &ctx, "delete", &editor, &asked).await;
        assert_eq!(
            refusals,
            [None, not_found(), not_found(), not_found(), None]
        );
        assert_eq!(
            entries_of(&ctx, &request_id).await,
            [(Some(first), Action::Delete), (Some(last), Action::Delete)]
        );
        for id in [first, last] {
            let event = events::Model::find_trashed_by_id(&ctx.db, id).await;
            assert_eq!(event.expect("in the trash").deleted_by, Some(editor.id));
            let revisions = revisions::Model::for_record(&ctx.db, "events", id).await;
            assert_eq!(revisions.expect("revisions").len(), 1, "the create's only");
        }
        events::Model::find_live_by_id(&ctx.db, untouched)
            .await
            .expect("still live");

        // The undo names exactly the two that the delete moved.
        let (request_id, refusals) = bulk(&server, &ctx, "restore", &editor, &[last, first]).await;
        assert_eq!(refusals, [None, None]);
        assert_eq!(
            entries_of(&ctx, &request_id).await,
            [
                (Some(last), Action::Restore),
                (Some(first), Action::Restore)
            ]
        );
        for id in [first, last] {
            events::Model::find_live_by_id(&ctx.db, id)
                .await
                .expect("live again");
        }
        // Trashed before the bulk delete, so its undo left it there.
        events::Model::find_trashed_by_id(&ctx.db, trashed)
            .await
            .expect("still in the trash");
    })
    .await;
}

#[tokio::test]
async fn the_bulk_steps_ask_for_edit_events_and_not_for_view_logs() {
    with_server(|server, ctx| async move {
        let editor = account_with(
            &ctx,
            "esemenyek@example.test",
            &[],
            &[Permission::EditEvents],
            |_| {},
        )
        .await;
        let others: Vec<_> = Permission::ALL
            .into_iter()
            .filter(|permission| *permission != Permission::EditEvents)
            .collect();
        let other = account_with(&ctx, "minden-mas@example.test", &[], &others, |_| {}).await;
        let id = create(&ctx, "Hangverseny", "2026-09-01").await;
        for (step, action) in [("delete", Action::Delete), ("restore", Action::Restore)] {
            let path = format!("{LIST}/{step}");
            let refused = post_json(&server, &ctx, &path, &other, &json!({"ids": [id]})).await;
            assert_eq!(refused.status_code(), StatusCode::FORBIDDEN, "{path}");
            assert_eq!(refused.json::<Value>()["error"], json!("forbidden"));
            let (request_id, refusals) = bulk(&server, &ctx, step, &editor, &[id]).await;
            assert_eq!(refusals, [None], "{path}");
            assert_eq!(entries_of(&ctx, &request_id).await, [(Some(id), action)]);
        }
    })
    .await;
}
