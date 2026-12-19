//! `POST /api/admin/canteen-days` and `PUT /api/admin/canteen-days/{id}`, the
//! single-day form's saves (parity CAN-02, NEW-06, SHR-09, SHR-10; ADR
//! 0007 §4, ADR 0010 point 2, ADR 0011 §2-§7, ADR 0018 §4.1, §4.4, §4.5, ADR
//! 0021 §4, ADR 0064).
//!
//! Who may write: `edit canteens` only, which the secretary and admin roles
//! hold; any other account gets `403`, and nobody without a session gets past
//! `401`, before the body is read. What a write answers: the saved day as its
//! record route answers it (`201` for a create, `200` for an edit), with its
//! dishes in the order of their slots, an empty slot skipped, its audit
//! columns, its revision and its one activity entry, labelled with the day,
//! written in one transaction; `422 invalid_body` for a body that is not the
//! request; a `422` on the first field that breaks a rule: the day, then the
//! number of dishes (`canteen.dish_count`, two or three), then a dish
//! repeated in a later slot (`canteen.dish_repeated`), then a dish that is
//! missing or in the trash, one that the day had already included
//! (`field_unavailable_record`), each on its slot; `409 canteen.date_taken`
//! for a day that another live day has; and `404` for an edit of a day that
//! is missing or in the trash. A refused write writes nothing. A day's
//! history, the routes of the „Előzmények” panel, is read with `edit
//! canteens` only (`assert_history_routes`), and its revision holds the two
//! fields that a revert loads into the form, the dishes in slot order (ADR
//! 0011 §4, §8).
//!
//! Every request carries the admin origin in `Origin`, as the admin UI's
//! does (ADR 0044). Every account, day and dish is invented.

use axum::http::{Method, StatusCode};
use axum_test::TestServer;
use backend3::{
    controllers::admin::JSON_BODY_LIMIT,
    domain::{
        activity::{Action, Actor},
        authz::{Permission, Role},
        revision::Reason,
    },
    models::{activity_log, canteen_days, revisions, users::Model as User},
};
use loco_rs::app::AppContext;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, QueryOrder, Statement,
};
use serde_json::{Value, json};

use super::admin_authors_write::{assert_envelope, granted, request_id, send, send_raw, write};
use crate::support::{admin_probe::account_with, history::assert_history_routes, with_server};

/// The list route, where a create posts.
const LIST: &str = "/api/admin/canteen-days";

/// An account with `edit canteens` as its only grant.
async fn editor(ctx: &AppContext) -> User {
    granted(ctx, "menza@example.test", &[Permission::EditCanteens]).await
}

/// A save body of `date` and the three `slots`, as the form sends it.
fn day(date: &str, slots: [Option<i64>; 3]) -> Value {
    json!({"date": date, "dish_ids": slots})
}

/// Writes the test's dishes: two soups, two main dishes and a dessert, ids
/// 10 to 14, and dish 15, in the trash.
async fn insert_dishes(ctx: &AppContext) {
    write(
        ctx,
        "INSERT INTO dishes (id, name, course, deleted_at) VALUES \
         (10, 'Paradicsomleves', 0, NULL), (11, 'Rakott krumpli', 1, NULL), \
         (12, 'Almás pite', 2, NULL), (13, 'Húsleves', 0, NULL), \
         (14, 'Túrós csusza', 1, NULL), \
         (15, 'Lomtári főzelék', 1, TIMESTAMPTZ '2026-12-11 08:00:00+00')",
    )
    .await;
}

/// Creates a canteen day through the API as `user` and returns its answer.
async fn create(server: &TestServer, ctx: &AppContext, user: &User, body: &Value) -> Value {
    let response = send(server, ctx, &Method::POST, LIST, user, body).await;
    assert_eq!(response.status_code(), StatusCode::CREATED, "{body}");
    response.json::<Value>()
}

/// The id of a canteen day answer.
fn id_of(day: &Value) -> i64 {
    day["id"].as_i64().expect("an id")
}

/// What the scalar query `sql` answers.
async fn count(ctx: &AppContext, sql: &str) -> i64 {
    ctx.db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
        .expect("one row")
        .try_get_by_index(0)
        .expect("a count")
}

/// The number of days, links, revisions and activity entries.
async fn totals(ctx: &AppContext) -> [i64; 4] {
    let mut counts = [0; 4];
    for (total, table) in counts.iter_mut().zip([
        "canteen_days",
        "canteen_day_dishes",
        "revisions",
        "activity_log",
    ]) {
        *total = count(ctx, &format!("SELECT count(*) FROM {table}")).await;
    }
    counts
}

/// The stored day `id`.
async fn stored(ctx: &AppContext, id: i64) -> canteen_days::Model {
    canteen_days::Entity::find_by_id(id)
        .one(&ctx.db)
        .await
        .expect("read the day")
        .expect("the day exists")
}

/// The links of day `id`: each dish with its position, by position.
async fn links(ctx: &AppContext, id: i64) -> Vec<(i64, i16)> {
    let sql = format!(
        "SELECT dish_id, position FROM canteen_day_dishes \
         WHERE canteen_day_id = {id} ORDER BY position"
    );
    ctx.db
        .query_all_raw(Statement::from_string(DbBackend::Postgres, sql.clone()))
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
        .iter()
        .map(|row| {
            (
                row.try_get_by_index(0).expect("a dish id"),
                row.try_get_by_index(1).expect("a position"),
            )
        })
        .collect()
}

/// The revisions of day `id`, oldest first, and its activity entries,
/// oldest first.
async fn history(ctx: &AppContext, id: i64) -> (Vec<revisions::Model>, Vec<activity_log::Model>) {
    let entries = activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("canteen_days"))
        .filter(activity_log::Column::EntityId.eq(id))
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the entries");
    let revisions = revisions::Model::for_record(&ctx.db, "canteen_days", id)
        .await
        .expect("read the revisions");
    (revisions, entries)
}

#[tokio::test]
async fn every_account_with_edit_canteens_may_create_and_edit_canteen_days() {
    // ADR 0007 §2, §4: the secretary and admin roles hold it.
    with_server(|server, ctx| async move {
        insert_dishes(&ctx).await;
        let accounts = [
            editor(&ctx).await,
            account_with(&ctx, "titkar@example.test", &[Role::Secretary], &[], |_| {}).await,
            account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await,
        ];
        for (number, user) in (1..).zip(&accounts) {
            let date = format!("2026-09-0{number}");
            let created =
                create(&server, &ctx, user, &day(&date, [Some(10), Some(11), None])).await;
            let path = format!("{LIST}/{}", id_of(&created));
            let edit = day(&date, [Some(13), Some(14), Some(12)]);
            let edited = send(&server, &ctx, &Method::PUT, &path, user, &edit).await;
            assert_eq!(edited.status_code(), StatusCode::OK, "{:?}", user.email);
        }
    })
    .await;
}

#[tokio::test]
async fn every_account_without_edit_canteens_is_refused_before_the_body_is_read() {
    // ADR 0007 §5: the guard answers before the handler runs.
    with_server(|server, ctx| async move {
        insert_dishes(&ctx).await;
        let created = create(
            &server,
            &ctx,
            &editor(&ctx).await,
            &day("2026-09-01", [Some(10), Some(11), None]),
        )
        .await;
        let id = id_of(&created);
        let before = totals(&ctx).await;
        let refused = [
            granted(&ctx, "esemeny@example.test", &[Permission::EditEvents]).await,
            granted(&ctx, "naplo@example.test", &[Permission::ViewLogs]).await,
            account_with(
                &ctx,
                "iro@example.test",
                &[Role::Writer, Role::Supervisor],
                &[],
                |_| {},
            )
            .await,
            granted(&ctx, "senki@example.test", &[]).await,
        ];
        let sessions = refused
            .iter()
            .map(|user| (Some(user), StatusCode::FORBIDDEN, "forbidden"))
            .chain([(None, StatusCode::UNAUTHORIZED, "unauthorized")]);
        for (user, status, code) in sessions {
            for (method, path) in [
                (Method::POST, LIST.to_owned()),
                (Method::PUT, format!("{LIST}/{id}")),
            ] {
                for body in [
                    day("2026-09-02", [Some(12), Some(13), None]).to_string(),
                    "not JSON".to_owned(),
                ] {
                    assert_envelope(
                        &send_raw(&server, &ctx, &method, &path, user, body).await,
                        status,
                        code,
                        &Value::Null,
                        &json!({}),
                        &format!("{:?} {method}", user.map(|user| &user.email)),
                    );
                }
            }
        }
        assert_eq!(totals(&ctx).await, before, "a refused write writes nothing");
    })
    .await;
}

#[tokio::test]
async fn a_create_answers_201_with_the_day_in_slot_order_and_writes_its_safety_net() {
    with_server(|server, ctx| async move {
        insert_dishes(&ctx).await;
        let user = editor(&ctx).await;
        // The middle slot is empty; the dessert stands before the soup.
        let response = send(
            &server,
            &ctx,
            &Method::POST,
            LIST,
            &user,
            &day("2026-12-07", [Some(12), None, Some(10)]),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::CREATED);
        assert_eq!(response.header("cache-control"), "no-store");
        let created = response.json::<Value>();
        let id = id_of(&created);
        let row = stored(&ctx, id).await;
        let version = serde_json::to_value(row.updated_at.to_utc()).expect("an instant");
        // The record route's answer: the dishes by course for the list, the
        // slots in their order for the form.
        assert_eq!(
            created,
            json!({
                "id": id,
                "date": "2026-12-07",
                "weekday": "monday",
                "dishes": [
                    {"id": 10, "name": "Paradicsomleves", "course": "soup"},
                    {"id": 12, "name": "Almás pite", "course": "dessert"},
                ],
                "dish_ids": [12, 10],
                "version": version,
            })
        );
        let record = send_raw(
            &server,
            &ctx,
            &Method::GET,
            &format!("{LIST}/{id}"),
            Some(&user),
            String::new(),
        )
        .await;
        assert_eq!(record.json::<Value>(), created);
        // ADR 0010 point 2: the Budapest midnight, 23:00 UTC in winter.
        let midnight: chrono::DateTime<chrono::Utc> =
            "2026-12-06T23:00:00Z".parse().expect("an instant");
        assert_eq!(row.date.to_utc(), midnight);
        assert_eq!(
            (row.created_by, row.updated_by, row.deleted_at),
            (Some(user.id), Some(user.id), None)
        );
        assert_eq!(links(&ctx, id).await, [(12, 0), (10, 1)]);
        let (revisions, entries) = history(&ctx, id).await;
        assert_eq!(revisions.len(), 1);
        assert_eq!(revisions[0].reason(), Ok(Reason::Create));
        assert_eq!(
            revisions[0].snapshot,
            json!({"date": "2026-12-07", "dish_ids": [12, 10]})
        );
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].action(), Ok(Action::Create));
        assert_eq!(entries[0].actor(), Ok(Actor::User(user.id)));
        assert_eq!(entries[0].label.as_deref(), Some("2026-12-07"));
        assert_eq!(entries[0].revision_id, Some(revisions[0].id));
        assert_eq!(
            entries[0].request_id.as_deref(),
            Some(request_id(&response).as_str())
        );
    })
    .await;
}

#[tokio::test]
async fn an_edit_answers_200_with_the_new_slot_order_and_a_new_version() {
    with_server(|server, ctx| async move {
        insert_dishes(&ctx).await;
        let user = editor(&ctx).await;
        let created = create(
            &server,
            &ctx,
            &user,
            &day("2026-09-01", [Some(10), Some(11), Some(12)]),
        )
        .await;
        let id = id_of(&created);
        let path = format!("{LIST}/{id}");
        // The same dishes in another order: only the slots change.
        let response = send(
            &server,
            &ctx,
            &Method::PUT,
            &path,
            &user,
            &day("2026-09-01", [Some(12), Some(10), Some(11)]),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let edited = response.json::<Value>();
        assert_eq!(edited["dish_ids"], json!([12, 10, 11]));
        assert_ne!(edited["version"], created["version"]);
        assert_eq!(links(&ctx, id).await, [(12, 0), (10, 1), (11, 2)]);
        let (revisions, entries) = history(&ctx, id).await;
        assert_eq!(revisions.len(), 2);
        assert_eq!(revisions[1].reason(), Ok(Reason::Update));
        assert_eq!(entries[1].action(), Ok(Action::Update));
        assert_eq!(entries[1].label.as_deref(), Some("2026-09-01"));
        assert_eq!(
            entries[1]
                .details
                .as_ref()
                .map(|details| &details["changed_fields"]),
            Some(&json!(["dish_ids"]))
        );

        // Another day and two dishes: the entry names both fields and the
        // new day.
        let response = send(
            &server,
            &ctx,
            &Method::PUT,
            &path,
            &user,
            &day("2026-09-08", [None, Some(14), Some(13)]),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let edited = response.json::<Value>();
        assert_eq!(
            (&edited["date"], &edited["weekday"], &edited["dish_ids"]),
            (&json!("2026-09-08"), &json!("tuesday"), &json!([14, 13]))
        );
        assert_eq!(links(&ctx, id).await, [(14, 0), (13, 1)]);
        let (_, entries) = history(&ctx, id).await;
        assert_eq!(entries[2].label.as_deref(), Some("2026-09-08"));
        assert_eq!(
            entries[2]
                .details
                .as_ref()
                .map(|details| &details["changed_fields"]),
            Some(&json!(["date", "dish_ids"]))
        );
    })
    .await;
}

/// The refusals of the fields, each a body with the code, the field and the
/// params of its `422`, in the order that the server checks them: the day,
/// then the number of dishes, then a dish repeated in a later slot, then a
/// dish that is missing or in the trash, which only the model can tell.
/// Dishes 10 to 14 are live, 15 is in the trash and 999 is missing
/// ([`insert_dishes`]).
fn field_refusals() -> Vec<(Value, &'static str, &'static str, Value)> {
    let no_date = |slots: [Option<i64>; 3]| json!({"date": null, "dish_ids": slots});
    let count = "canteen.dish_count";
    let repeated = "canteen.dish_repeated";
    let unavailable = "field_unavailable_record";
    vec![
        // The day first, as the form shows it.
        (
            no_date([Some(10), Some(11), None]),
            "field_required",
            "date",
            json!({}),
        ),
        (
            no_date([None, None, None]),
            "field_required",
            "date",
            json!({}),
        ),
        // A day after the tz table's last change has no stored midnight.
        (
            day("2100-01-04", [Some(10), Some(11), None]),
            "field_invalid_day",
            "date",
            json!({"max_year": 2099}),
        ),
        // CAN-02: two or three dishes, in at most three slots.
        (
            day("2026-09-02", [None, None, None]),
            count,
            "dish_ids",
            json!({}),
        ),
        (
            day("2026-09-02", [Some(10), None, None]),
            count,
            "dish_ids",
            json!({}),
        ),
        (
            day("2026-09-02", [None, None, Some(15)]),
            count,
            "dish_ids",
            json!({}),
        ),
        (
            json!({"date": "2026-09-02", "dish_ids": []}),
            count,
            "dish_ids",
            json!({}),
        ),
        (
            json!({"date": "2026-09-02", "dish_ids": [10, 11, 12, 13]}),
            count,
            "dish_ids",
            json!({}),
        ),
        (
            json!({"date": "2026-09-02", "dish_ids": [10, 11, 12, null]}),
            count,
            "dish_ids",
            json!({}),
        ),
        // A dish is on a day once: the later slot is the refused one.
        (
            day("2026-09-02", [Some(10), Some(10), Some(11)]),
            repeated,
            "dish_ids.1",
            json!({}),
        ),
        (
            day("2026-09-02", [Some(11), None, Some(11)]),
            repeated,
            "dish_ids.2",
            json!({}),
        ),
        // Before the dishes are read.
        (
            day("2026-09-02", [Some(15), Some(15), None]),
            repeated,
            "dish_ids.1",
            json!({}),
        ),
        // A dish that is missing or in the trash, at its own slot.
        (
            day("2026-09-02", [Some(10), None, Some(15)]),
            unavailable,
            "dish_ids.2",
            json!({}),
        ),
        (
            day("2026-09-02", [Some(999), Some(10), Some(15)]),
            unavailable,
            "dish_ids.0",
            json!({}),
        ),
        (
            day("2026-09-02", [Some(0), Some(10), None]),
            unavailable,
            "dish_ids.0",
            json!({}),
        ),
    ]
}

#[tokio::test]
async fn every_rule_is_a_422_on_its_field_in_order_and_writes_nothing() {
    with_server(|server, ctx| async move {
        insert_dishes(&ctx).await;
        let user = editor(&ctx).await;
        let created = create(
            &server,
            &ctx,
            &user,
            &day("2026-09-01", [Some(10), Some(11), None]),
        )
        .await;
        let id = id_of(&created);
        let before = totals(&ctx).await;
        for (body, code, field, params) in field_refusals() {
            for (method, path) in [
                (Method::POST, LIST.to_owned()),
                (Method::PUT, format!("{LIST}/{id}")),
            ] {
                assert_envelope(
                    &send(&server, &ctx, &method, &path, &user, &body).await,
                    StatusCode::UNPROCESSABLE_ENTITY,
                    code,
                    &json!(field),
                    &params,
                    &format!("{method} {code} {body}"),
                );
            }
        }
        assert_eq!(totals(&ctx).await, before, "a refused write writes nothing");
        assert_eq!(links(&ctx, id).await, [(10, 0), (11, 1)]);
        // The last day of the tz table is stored.
        let response = send(
            &server,
            &ctx,
            &Method::POST,
            LIST,
            &user,
            &day("2099-12-31", [Some(10), Some(11), None]),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::CREATED);
    })
    .await;
}

#[tokio::test]
async fn a_dish_that_the_day_already_had_is_refused_at_its_slot_once_it_is_in_the_trash() {
    // A live day holds 2 or 3 live dishes (ADR 0018 §4.4, §4.5): an edit
    // asks about every dish, also one that the day had before, unlike a
    // post's labels (D208), which are tags.
    with_server(|server, ctx| async move {
        insert_dishes(&ctx).await;
        let user = editor(&ctx).await;
        let created = create(
            &server,
            &ctx,
            &user,
            &day("2026-09-01", [Some(10), Some(11), None]),
        )
        .await;
        let id = id_of(&created);
        write(
            &ctx,
            "UPDATE dishes SET deleted_at = TIMESTAMPTZ '2026-12-11 08:00:00+00' WHERE id = 11",
        )
        .await;
        let before = totals(&ctx).await;
        let path = format!("{LIST}/{id}");
        for (slots, field) in [
            // The same dishes, as the form sends them back unchanged.
            ([Some(10), Some(11), None], "dish_ids.1"),
            // Moved to the first slot, beside dishes that the save adds.
            ([Some(11), Some(13), Some(12)], "dish_ids.0"),
        ] {
            assert_envelope(
                &send(
                    &server,
                    &ctx,
                    &Method::PUT,
                    &path,
                    &user,
                    &day("2026-09-01", slots),
                )
                .await,
                StatusCode::UNPROCESSABLE_ENTITY,
                "field_unavailable_record",
                &json!(field),
                &json!({}),
                &format!("{slots:?}"),
            );
        }
        assert_eq!(totals(&ctx).await, before, "a refused write writes nothing");
        assert_eq!(links(&ctx, id).await, [(10, 0), (11, 1)]);

        // Once the editor puts another dish in its slot, the day is saved.
        let response = send(
            &server,
            &ctx,
            &Method::PUT,
            &path,
            &user,
            &day("2026-09-01", [Some(10), Some(14), Some(12)]),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(links(&ctx, id).await, [(10, 0), (14, 1), (12, 2)]);
    })
    .await;
}

#[tokio::test]
async fn a_body_that_is_not_the_canteen_day_request_is_refused_whole() {
    // SHR-10: the id and the audit and trash columns are not writable; the
    // date is a calendar day `YYYY-MM-DD` or `null`, and the slots a list of
    // ids or `null`s; both members are required.
    with_server(|server, ctx| async move {
        insert_dishes(&ctx).await;
        let user = editor(&ctx).await;
        let created = create(
            &server,
            &ctx,
            &user,
            &day("2026-09-01", [Some(10), Some(11), None]),
        )
        .await;
        let id = id_of(&created);
        let before = totals(&ctx).await;
        let invalid = (StatusCode::UNPROCESSABLE_ENTITY, "invalid_body");
        let head = r#"{"date":"2026-09-02""#;
        let oversized = format!("{head}{}}}", " ".repeat(JSON_BODY_LIMIT - head.len()));
        let too_large = (StatusCode::PAYLOAD_TOO_LARGE, "body_too_large");
        let valid = day("2026-09-02", [Some(10), Some(11), None]);
        let with = |member: &str, value: Value| {
            let mut body = valid.clone();
            body[member] = value;
            body.to_string()
        };
        let without = |member: &str| {
            let mut body = valid.clone();
            body.as_object_mut().expect("an object").remove(member);
            body.to_string()
        };
        for (body, (status, code)) in [
            (with("id", json!(id)), invalid),
            (with("deleted_at", Value::Null), invalid),
            (with("dishes", json!([10, 11])), invalid),
            (with("weekday", json!("wednesday")), invalid),
            (with("date", json!("2026-02-30")), invalid),
            (with("date", json!("2026. 09. 02.")), invalid),
            (with("date", json!("2026-09-02 00:00:00")), invalid),
            (with("date", json!(20_260_902)), invalid),
            (with("dish_ids", Value::Null), invalid),
            (with("dish_ids", json!("10,11")), invalid),
            (with("dish_ids", json!([10, "11"])), invalid),
            (with("dish_ids", json!([10, 11.5])), invalid),
            (with("dish_ids", json!({"0": 10, "1": 11})), invalid),
            (without("date"), invalid),
            (without("dish_ids"), invalid),
            (json!(["2026-09-02", [10, 11]]).to_string(), invalid),
            (r#"{"date":"#.to_owned(), invalid),
            (String::new(), invalid),
            (oversized, too_large),
        ] {
            for (method, path) in [
                (Method::POST, LIST.to_owned()),
                (Method::PUT, format!("{LIST}/{id}")),
            ] {
                let start: String = body.chars().take(60).collect();
                // An edit that is a JSON object below the limit states the
                // stored version, so the case is its only fault.
                let response = match serde_json::from_str::<Value>(&body) {
                    Ok(object @ Value::Object(_))
                        if method == Method::PUT && body.len() < JSON_BODY_LIMIT =>
                    {
                        send(&server, &ctx, &method, &path, &user, &object).await
                    }
                    _ => send_raw(&server, &ctx, &method, &path, Some(&user), body.clone()).await,
                };
                assert_envelope(
                    &response,
                    status,
                    code,
                    &Value::Null,
                    &json!({}),
                    &format!("{method} {start}"),
                );
            }
        }
        assert_eq!(totals(&ctx).await, before, "a refused body writes nothing");
    })
    .await;
}

#[tokio::test]
async fn a_date_that_another_live_day_has_is_a_409_and_a_trashed_days_is_free() {
    // ADR 0018 §4.1: one live day per date; the trash frees it.
    with_server(|server, ctx| async move {
        insert_dishes(&ctx).await;
        let user = editor(&ctx).await;
        let taken = id_of(
            &create(
                &server,
                &ctx,
                &user,
                &day("2026-09-01", [Some(10), Some(11), None]),
            )
            .await,
        );
        let other = id_of(
            &create(
                &server,
                &ctx,
                &user,
                &day("2026-09-02", [Some(13), Some(14), None]),
            )
            .await,
        );
        let before = totals(&ctx).await;
        let body = day("2026-09-01", [Some(12), Some(13), None]);
        for (method, path) in [
            (Method::POST, LIST.to_owned()),
            (Method::PUT, format!("{LIST}/{other}")),
        ] {
            assert_envelope(
                &send(&server, &ctx, &method, &path, &user, &body).await,
                StatusCode::CONFLICT,
                "canteen.date_taken",
                &json!("date"),
                &json!({}),
                &format!("{method} {path}"),
            );
        }
        // A rule of the fields comes first.
        assert_envelope(
            &send(
                &server,
                &ctx,
                &Method::POST,
                LIST,
                &user,
                &day("2026-09-01", [Some(12), Some(15), None]),
            )
            .await,
            StatusCode::UNPROCESSABLE_ENTITY,
            "field_unavailable_record",
            &json!("dish_ids.1"),
            &json!({}),
            "an unavailable dish on a taken day",
        );
        assert_eq!(totals(&ctx).await, before, "a refused write writes nothing");
        assert_eq!(links(&ctx, other).await, [(13, 0), (14, 1)]);

        // A day keeps its own date.
        let response = send(
            &server,
            &ctx,
            &Method::PUT,
            &format!("{LIST}/{taken}"),
            &user,
            &day("2026-09-01", [Some(12), Some(13), None]),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK);

        write(
            &ctx,
            &format!(
                "UPDATE canteen_days SET deleted_at = TIMESTAMPTZ '2026-12-11 08:00:00+00' \
                 WHERE id = {taken}"
            ),
        )
        .await;
        let response = send(
            &server,
            &ctx,
            &Method::PUT,
            &format!("{LIST}/{other}"),
            &user,
            &body,
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.json::<Value>()["date"], json!("2026-09-01"));
    })
    .await;
}

#[tokio::test]
async fn an_edit_of_a_day_that_is_missing_trashed_or_unnamable_is_404() {
    with_server(|server, ctx| async move {
        insert_dishes(&ctx).await;
        let user = editor(&ctx).await;
        let created = create(
            &server,
            &ctx,
            &user,
            &day("2026-09-01", [Some(10), Some(11), None]),
        )
        .await;
        write(
            &ctx,
            &format!(
                "UPDATE canteen_days SET deleted_at = CURRENT_TIMESTAMP WHERE id = {}",
                id_of(&created)
            ),
        )
        .await;
        let before = totals(&ctx).await;
        let body = day("2026-09-03", [Some(12), Some(13), None]);
        for id in [
            id_of(&created).to_string(),
            "999".to_owned(),
            "0".to_owned(),
            "hetfo".to_owned(),
            "9007199254740992".to_owned(),
        ] {
            assert_envelope(
                &send(
                    &server,
                    &ctx,
                    &Method::PUT,
                    &format!("{LIST}/{id}"),
                    &user,
                    &body,
                )
                .await,
                StatusCode::NOT_FOUND,
                "not_found",
                &Value::Null,
                &json!({}),
                &id,
            );
        }
        assert_eq!(totals(&ctx).await, before);
    })
    .await;
}

#[tokio::test]
async fn an_edit_with_revert_of_is_a_revert_to_a_revision_the_day_has() {
    // ADR 0011 §4: a revert writes a revision and a `revert` entry; the
    // slots come back in their order.
    with_server(|server, ctx| async move {
        insert_dishes(&ctx).await;
        let user = editor(&ctx).await;
        let created = create(
            &server,
            &ctx,
            &user,
            &day("2026-09-01", [Some(10), Some(11), Some(12)]),
        )
        .await;
        let path = format!("{LIST}/{}", id_of(&created));
        let response = send(
            &server,
            &ctx,
            &Method::PUT,
            &path,
            &user,
            &day("2026-09-01", [Some(12), Some(11), None]),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK);
        // What the form sends after loading revision 1: its date and its
        // slots, padded to three.
        let mut body = day("2026-09-01", [Some(10), Some(11), Some(12)]);
        body["revert_of"] = json!(3);
        assert_envelope(
            &send(&server, &ctx, &Method::PUT, &path, &user, &body).await,
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_revert_of",
            &json!("revert_of"),
            &json!({}),
            "no revision 3",
        );
        body["revert_of"] = json!(1);
        let response = send(&server, &ctx, &Method::PUT, &path, &user, &body).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.json::<Value>()["dish_ids"], json!([10, 11, 12]));
        let (revisions, entries) = history(&ctx, id_of(&created)).await;
        assert_eq!(revisions.len(), 3);
        assert_eq!(revisions[2].reason(), Ok(Reason::Revert));
        assert_eq!(revisions[2].snapshot, revisions[0].snapshot);
        assert_eq!(entries[2].action(), Ok(Action::Revert));
    })
    .await;
}

#[tokio::test]
async fn a_canteen_days_history_is_read_with_edit_canteens_only() {
    // ADR 0007 §4, ADR 0011 §8: `edit canteens`, which the list asks for;
    // neither `edit events` nor the global log's `view logs`.
    with_server(|server, ctx| async move {
        insert_dishes(&ctx).await;
        let user = editor(&ctx).await;
        let live = id_of(
            &create(
                &server,
                &ctx,
                &user,
                &day("2026-09-01", [Some(10), Some(11), None]),
            )
            .await,
        );
        let trashed = id_of(
            &create(
                &server,
                &ctx,
                &user,
                &day("2026-09-02", [Some(13), Some(14), None]),
            )
            .await,
        );
        write(
            &ctx,
            &format!("UPDATE canteen_days SET deleted_at = CURRENT_TIMESTAMP WHERE id = {trashed}"),
        )
        .await;
        let events = granted(&ctx, "esemeny@example.test", &[Permission::EditEvents]).await;
        let logs = granted(&ctx, "naplo@example.test", &[Permission::ViewLogs]).await;
        assert_history_routes(&server, &ctx, LIST, &user, &[&events, &logs], live, trashed).await;

        // What a revert loads into the form (recipe 14 step 4): the day and
        // the dishes in slot order, with the ids of the dishes that were
        // purged since. Dish 11 leaves the day, then its row goes.
        let response = send(
            &server,
            &ctx,
            &Method::PUT,
            &format!("{LIST}/{live}"),
            &user,
            &day("2026-09-01", [Some(12), Some(10), None]),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK);
        write(&ctx, "DELETE FROM dishes WHERE id = 11").await;
        for (number, fields) in [
            (
                1,
                json!([
                    {"name": "date", "value": "2026-09-01", "purged_ids": []},
                    {"name": "dish_ids", "value": [10, 11], "purged_ids": [11]},
                ]),
            ),
            (
                2,
                json!([
                    {"name": "date", "value": "2026-09-01", "purged_ids": []},
                    {"name": "dish_ids", "value": [12, 10], "purged_ids": []},
                ]),
            ),
        ] {
            let path = format!("{LIST}/{live}/revisions/{number}");
            let revision = send_raw(
                &server,
                &ctx,
                &Method::GET,
                &path,
                Some(&user),
                String::new(),
            )
            .await;
            assert_eq!(revision.status_code(), StatusCode::OK, "{path}");
            assert_eq!(revision.json::<Value>()["fields"], fields, "{path}");
        }
    })
    .await;
}
