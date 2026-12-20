//! `DELETE /api/admin/canteen-days/{id}`, `POST
//! /api/admin/canteen-days/{id}/restore` and `POST
//! /api/admin/canteen-days/{id}/purge`: the canteen day trash (parity
//! CAN-01, CAN-04, NEW-05; ADR 0007 §2, §4, ADR 0011 §2 to §6, §8, ADR 0018
//! §4.1, §4.8, ADR 0021 §4, §5).
//!
//! The shared checks of every resource's trash routes are
//! `tests/support/trash.rs`'s: who may call them, the `404`s, a trashed day
//! gone from the list and the record route, the entries, the global trash,
//! and the revisions gone after the purge. The rest is the days' own: what
//! the answers hold; a delete that frees the date for a new day; the `409`s
//! of a restore, each without a field, also in the bulk undo and the global
//! trash: `canteen.restore_date_taken`, which names the date, and
//! `canteen.restore_dish_trashed`, which names the dishes in the trash; a
//! legacy day without 2 or 3 dishes brought back as it was by the restore,
//! the undo of a delete and of a bulk delete and the global trash, whose
//! next save must meet the rule (research: DECISIONS R66 (D305)); the
//! list of the trash, `trashed=true` (ADR 0011 §8), with the live list's
//! order and paging, for `edit canteens` only; the list's bulk delete with
//! its undo, `POST /api/admin/canteen-days/delete` and `.../restore` (ADR
//! 0056); and the `500` of a step whose activity entry the database refuses,
//! which rolls the step back (ADR 0011 §5), and in a bulk delete keeps the
//! days before it in the trash. Every account, dish and day is invented.

use axum::http::{Method, StatusCode};
use axum_test::{TestResponse, TestServer};
use backend3::{
    domain::{
        activity::{Action, Actor},
        authz::{Permission, Role},
        canteen::{CanteenDayInput, CanteenDayRevision},
        dishes::{DishCourse, DishInput},
    },
    models::{
        activity_log, canteen_day_dishes, canteen_days, dishes, revisions, users::Model as User,
    },
};
use chrono::NaiveDate;
use loco_rs::app::AppContext;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, QueryOrder, Statement,
    TransactionTrait,
};
use serde_json::{Value, json};

use super::admin_authors_write::{assert_envelope, send};
use crate::support::{
    admin_probe::account_with,
    stale_save::unversioned,
    trash::{assert_trash_routes, bulk_step, call, post_json},
    with_server,
};

/// The list route.
const LIST: &str = "/api/admin/canteen-days";

/// A secretary, who holds `edit canteens` through the role (ADR 0007 §2).
async fn secretary(ctx: &AppContext) -> User {
    account_with(ctx, "titkar@example.test", &[Role::Secretary], &[], |_| {}).await
}

/// An account with the `admin` role, which may purge.
async fn admin(ctx: &AppContext) -> User {
    account_with(ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await
}

/// Creates a dish called `name` of `course` as the system, and returns its
/// id.
async fn dish(ctx: &AppContext, name: &str, course: DishCourse) -> i64 {
    let input = DishInput::check(name, Some(course)).expect("a valid dish");
    let txn = ctx.db.begin().await.expect("begin");
    let dish = dishes::Model::create(&txn, Actor::System, &input, None)
        .await
        .expect("created");
    txn.commit().await.expect("commit");
    dish.id
}

/// The dishes of the tests: a soup, a main dish and a dessert.
async fn three_dishes(ctx: &AppContext) -> [i64; 3] {
    [
        dish(ctx, "Gulyásleves", DishCourse::Soup).await,
        dish(ctx, "Rántott sajt", DishCourse::MainDish).await,
        dish(ctx, "Somlói galuska", DishCourse::Dessert).await,
    ]
}

/// Creates a live canteen day on `date`, a `YYYY-MM-DD` day, with `dish_ids`
/// in its first slots, through the model's day save as the system, and
/// returns its id.
async fn day(ctx: &AppContext, date: &str, dish_ids: &[i64]) -> i64 {
    let date: NaiveDate = date.parse().expect("a calendar day");
    let slots: Vec<Option<i64>> = dish_ids.iter().copied().map(Some).collect();
    let input = CanteenDayInput::check(Some(date), &slots).expect("a valid day");
    let txn = ctx.db.begin().await.expect("begin");
    let day = canteen_days::Model::create(&txn, Actor::System, &input, None)
        .await
        .expect("created");
    txn.commit().await.expect("commit");
    day.id
}

/// Runs `sql`, panicking on an error.
async fn write(ctx: &AppContext, sql: &str) {
    ctx.db
        .execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// Writes a canteen day of the legacy import on `date`, a `YYYY-MM-DD` day,
/// with `dish_ids` in its slots, in the trash when `trashed` holds, and
/// returns its id: a day with fewer than 2 dishes, which no save writes and
/// the import keeps (data-migration.md §8, D7).
async fn legacy_day(ctx: &AppContext, date: &str, dish_ids: &[i64], trashed: bool) -> i64 {
    let deleted_at = if trashed {
        "TIMESTAMPTZ '2026-12-11 08:00:00+00'"
    } else {
        "NULL"
    };
    let ids: Vec<String> = dish_ids.iter().map(i64::to_string).collect();
    let ids = ids.join(", ");
    let sql = format!(
        "WITH day AS (INSERT INTO canteen_days (date, deleted_at) \
         VALUES (TIMESTAMP '{date} 00:00' AT TIME ZONE 'Europe/Budapest', \
         {deleted_at}) RETURNING id), \
         link AS (INSERT INTO canteen_day_dishes (canteen_day_id, dish_id, position) \
         SELECT day.id, dish.id, dish.slot - 1 FROM day, \
         unnest(ARRAY[{ids}]::bigint[]) WITH ORDINALITY AS dish (id, slot)) \
         SELECT id FROM day"
    );
    ctx.db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql.clone()))
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
        .expect("one row")
        .try_get_by_index(0)
        .expect("an id")
}

/// The number of days, links, revisions and activity entries, to show that a
/// refused step wrote none.
async fn totals(ctx: &AppContext) -> [i64; 4] {
    let mut counts = [0; 4];
    for (count, table) in counts.iter_mut().zip([
        "canteen_days",
        "canteen_day_dishes",
        "revisions",
        "activity_log",
    ]) {
        *count = ctx
            .db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                format!("SELECT count(*) FROM {table}"),
            ))
            .await
            .expect("count")
            .expect("one row")
            .try_get_by_index(0)
            .expect("a count");
    }
    counts
}

/// Takes `step` of the resource at `list`'s record `id` as `user`:
/// `delete`, `restore` or `purge`.
async fn step_of(
    (server, ctx): (&TestServer, &AppContext),
    list: &str,
    step: &str,
    user: &User,
    id: i64,
) -> TestResponse {
    let record = format!("{list}/{id}");
    let (method, path) = match step {
        "delete" => (Method::DELETE, record),
        step => (Method::POST, format!("{record}/{step}")),
    };
    call(server, ctx, method, &path, Some(user)).await
}

/// Takes `step` of day `id` as `user`: `delete`, `restore` or `purge`.
async fn step(app: (&TestServer, &AppContext), step: &str, user: &User, id: i64) -> TestResponse {
    step_of(app, LIST, step, user, id).await
}

/// Takes `name` of day `id` and asserts that it was done.
async fn done(app: (&TestServer, &AppContext), name: &str, user: &User, id: i64) {
    let expected = match name {
        "purge" => StatusCode::NO_CONTENT,
        _ => StatusCode::OK,
    };
    let response = step(app, name, user, id).await;
    assert_eq!(response.status_code(), expected, "{name} {id}");
}

/// The actions and labels of the entries about day `id`, oldest first.
async fn history(ctx: &AppContext, id: i64) -> Vec<(Action, Option<String>)> {
    activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("canteen_days"))
        .filter(activity_log::Column::EntityId.eq(id))
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the entries")
        .into_iter()
        .map(|entry| (entry.action().expect("an action"), entry.label))
        .collect()
}

/// Takes a bulk step of the day list as `user`: its request id, and each
/// day's refusal, `None` for a done one.
async fn bulk(
    server: &TestServer,
    ctx: &AppContext,
    step: &str,
    user: &User,
    ids: &[i64],
) -> (String, Vec<Option<Value>>) {
    let path = format!("{LIST}/{step}");
    let response = post_json(server, ctx, &path, user, &json!({ "ids": ids })).await;
    assert_eq!(response.status_code(), StatusCode::OK, "{path}");
    assert_eq!(response.header("cache-control"), "no-store");
    let request_id = response.header("x-request-id");
    let answer = response.json::<Value>();
    let results = answer["results"].as_array().expect("results");
    let answered: Vec<_> = results.iter().map(|result| result["id"].as_i64()).collect();
    let asked: Vec<_> = ids.iter().copied().map(Some).collect();
    assert_eq!(answered, asked, "one result per day, in order: {answer}");
    let refusals = results
        .iter()
        .map(|result| {
            let refusal = &result["refusal"];
            (!refusal.is_null()).then(|| refusal.clone())
        })
        .collect();
    (request_id.to_str().expect("an id").to_owned(), refusals)
}

/// The code of each of `refusals`, `None` for a done step.
fn codes(refusals: &[Option<Value>]) -> Vec<Option<&str>> {
    refusals
        .iter()
        .map(|refusal| {
            refusal
                .as_ref()
                .and_then(|refusal| refusal["error"].as_str())
        })
        .collect()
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

/// `GET` of the day list with `query`, as `user`: the status and the body,
/// without the versions of a `200`.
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

/// The ids of a list answer's rows, in order.
fn ids_of(body: &Value) -> Vec<Option<i64>> {
    body["data"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|row| row["id"].as_i64())
        .collect()
}

#[tokio::test]
async fn the_canteen_day_trash_routes_meet_every_shared_check() {
    with_server(|server, ctx| async move {
        let editor = secretary(&ctx).await;
        let [soup, main, dessert] = three_dishes(&ctx).await;
        let id = day(&ctx, "2026-09-01", &[soup, main, dessert]).await;
        assert_trash_routes::<CanteenDayRevision>(&server, &ctx, LIST, &editor, id).await;
    })
    .await;
}

#[tokio::test]
async fn delete_and_restore_answer_the_day_and_a_purge_keeps_its_date_in_the_log() {
    with_server(|server, ctx| async move {
        let app = (&server, &ctx);
        let (editor, admin) = (secretary(&ctx).await, admin(&ctx).await);
        let [soup, main, dessert] = three_dishes(&ctx).await;
        let id = day(&ctx, "2026-10-24", &[main, soup, dessert]).await;
        // The record route's answer, with the dishes by course and their
        // slots.
        let sent = json!({
            "id": id,
            "date": "2026-10-24",
            "weekday": "saturday",
            "dishes": [
                {"id": soup, "name": "Gulyásleves", "course": "soup"},
                {"id": main, "name": "Rántott sajt", "course": "main_dish"},
                {"id": dessert, "name": "Somlói galuska", "course": "dessert"},
            ],
            "dish_ids": [main, soup, dessert],
        });
        for name in ["delete", "restore", "delete"] {
            let response = step(app, name, &editor, id).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{name}");
            assert_eq!(response.header("cache-control"), "no-store");
            assert_eq!(unversioned(response.json::<Value>()), sent, "{name}");
        }
        let kept = revisions::Model::for_record(&ctx.db, "canteen_days", id)
            .await
            .expect("revisions");
        assert_eq!(kept.len(), 1, "only the create wrote a revision");
        let purged = step(app, "purge", &admin, id).await;
        assert_eq!(purged.status_code(), StatusCode::NO_CONTENT);
        // The row and its links are gone, the dishes stay; the log still
        // tells the day's whole life under its date.
        let row = canteen_days::Entity::find_by_id(id).one(&ctx.db).await;
        assert_eq!(row.expect("a query"), None);
        let links = canteen_day_dishes::Model::dish_ids(&ctx.db, id)
            .await
            .expect("links");
        assert!(links.is_empty(), "{links:?}");
        for dish in [soup, main, dessert] {
            dishes::Model::find_live_by_id(&ctx.db, dish)
                .await
                .expect("live");
        }
        let label = Some("2026-10-24".to_owned());
        assert_eq!(
            history(&ctx, id).await,
            [
                Action::Create,
                Action::Delete,
                Action::Restore,
                Action::Delete,
                Action::Purge,
            ]
            .map(|action| (action, label.clone()))
        );
    })
    .await;
}

#[tokio::test]
async fn a_deleted_date_takes_a_new_day_and_the_restore_is_refused_with_the_date() {
    // ADR 0018 §4.1: "re-entering a deleted day is normal", and "restoring a
    // day whose date is taken is refused with a 409".
    with_server(|server, ctx| async move {
        let app = (&server, &ctx);
        let editor = secretary(&ctx).await;
        let [soup, main, dessert] = three_dishes(&ctx).await;
        let first = day(&ctx, "2027-01-04", &[soup, main, dessert]).await;
        done(app, "delete", &editor, first).await;
        // The single-day form takes the date again.
        let body = json!({"date": "2027-01-04", "dish_ids": [main, dessert, null]});
        let created = post_json(&server, &ctx, LIST, &editor, &body).await;
        assert_eq!(created.status_code(), StatusCode::CREATED);
        let again = created.json::<Value>()["id"].as_i64().expect("an id");
        let before = totals(&ctx).await;
        let taken = json!({"date": "2027. 01. 04."});
        assert_envelope(
            &step(app, "restore", &editor, first).await,
            StatusCode::CONFLICT,
            "canteen.restore_date_taken",
            &Value::Null,
            &taken,
            "restore",
        );
        assert_eq!(
            totals(&ctx).await,
            before,
            "a refused restore writes nothing"
        );
        // The bulk undo refuses it for the same reason, with the same words.
        let (_, refusals) = bulk(&server, &ctx, "restore", &editor, &[first]).await;
        assert_eq!(codes(&refusals), [Some("canteen.restore_date_taken")]);
        let refusal = refusals[0].as_ref().expect("refused");
        assert_eq!(refusal["params"], taken, "{refusal}");
        assert_eq!(refusal["field"], Value::Null, "{refusal}");
        assert_eq!(totals(&ctx).await, before);

        // Once the new day is in the trash, the first comes back.
        done(app, "delete", &editor, again).await;
        done(app, "restore", &editor, first).await;
        let (_, body) = list(&server, &ctx, &editor, "").await;
        assert_eq!(ids_of(&body), [Some(first)]);
    })
    .await;
}

#[tokio::test]
async fn a_restore_is_refused_while_a_dish_is_in_the_trash_also_for_a_legacy_day() {
    // ADR 0011 §3: the message names the blocking rows, whatever the number
    // of the day's dishes (research: DECISIONS R66 (D305)).
    with_server(|server, ctx| async move {
        let app = (&server, &ctx);
        let (editor, admin) = (secretary(&ctx).await, admin(&ctx).await);
        let [soup, main, dessert] = three_dishes(&ctx).await;
        let id = day(&ctx, "2026-09-01", &[dessert, main, soup]).await;
        done(app, "delete", &editor, id).await;
        for dish in [soup, dessert] {
            let response = step_of(app, "/api/admin/dishes", "delete", &editor, dish).await;
            assert_eq!(response.status_code(), StatusCode::OK, "dish {dish}");
        }
        let before = totals(&ctx).await;
        let named = json!({"dishes": "„Somlói galuska”, „Gulyásleves”"});
        assert_envelope(
            &step(app, "restore", &editor, id).await,
            StatusCode::CONFLICT,
            "canteen.restore_dish_trashed",
            &Value::Null,
            &named,
            "restore",
        );
        // The global trash refuses it for the same reason.
        let body = json!({"records": [{"resource": "canteen_days", "id": id}]});
        let global = bulk_step(&server, &ctx, "restore", &admin, &body).await;
        let refusal = &global.json::<Value>()["results"][0]["refusal"];
        assert_eq!(refusal["error"], json!("canteen.restore_dish_trashed"));
        assert_eq!(refusal["params"], named, "{refusal}");
        assert_eq!(
            totals(&ctx).await,
            before,
            "a refused restore writes nothing"
        );

        // A legacy day with one dish is refused while that dish is in the
        // trash, as any other day is.
        let legacy = legacy_day(&ctx, "2018-03-05", &[soup], true).await;
        assert_envelope(
            &step(app, "restore", &editor, legacy).await,
            StatusCode::CONFLICT,
            "canteen.restore_dish_trashed",
            &Value::Null,
            &json!({"dishes": "„Gulyásleves”"}),
            "restore",
        );
        // It may still be deleted for good.
        done(app, "purge", &admin, legacy).await;

        // The dishes come back first, and then the day.
        for dish in [soup, dessert] {
            let response = step_of(app, "/api/admin/dishes", "restore", &editor, dish).await;
            assert_eq!(response.status_code(), StatusCode::OK, "dish {dish}");
        }
        done(app, "restore", &editor, id).await;
        // A live day keeps its dish from the trash (dish.has_live_days).
        let refused = step_of(app, "/api/admin/dishes", "delete", &editor, soup).await;
        assert_eq!(refused.status_code(), StatusCode::CONFLICT);
        assert_eq!(
            refused.json::<Value>()["error"],
            json!("dish.has_live_days")
        );
    })
    .await;
}

#[tokio::test]
async fn a_legacy_day_without_two_or_three_dishes_comes_back_and_its_next_save_meets_the_rule() {
    // Research: DECISIONS R66 (D305), "Restore it as it was": the restore,
    // the global trash and the undo of a delete and of a bulk delete (ADR
    // 0056) bring back the days that the import keeps with one dish or none
    // (data-migration.md §8, D7), as they were; the next save of such a day
    // must hold 2 or 3 dishes (ADR 0018 §4.1). The schema stores at most
    // three dishes a day, so no stored day has four.
    with_server(|server, ctx| async move {
        let app = (&server, &ctx);
        let (editor, admin) = (secretary(&ctx).await, admin(&ctx).await);
        let [soup, main, _] = three_dishes(&ctx).await;
        let one = legacy_day(&ctx, "2018-03-05", &[soup], true).await;
        let none = legacy_day(&ctx, "2018-03-06", &[], true).await;

        // From the trash, by its own route and by the global trash.
        let response = step(app, "restore", &editor, one).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let restored = unversioned(response.json::<Value>());
        assert_eq!(
            (&restored["date"], &restored["dish_ids"]),
            (&json!("2018-03-05"), &json!([soup]))
        );
        let body = json!({"records": [{"resource": "canteen_days", "id": none}]});
        let global = bulk_step(&server, &ctx, "restore", &admin, &body).await;
        assert_eq!(global.status_code(), StatusCode::OK);
        let answer = global.json::<Value>();
        assert_eq!(answer["results"][0]["refusal"], Value::Null, "{answer}");

        // The undo of a delete, and of a bulk delete.
        done(app, "delete", &editor, one).await;
        done(app, "restore", &editor, one).await;
        let ids = [one, none];
        let (_, refusals) = bulk(&server, &ctx, "delete", &editor, &ids).await;
        assert_eq!(codes(&refusals), [None, None]);
        let (request_id, refusals) = bulk(&server, &ctx, "restore", &editor, &ids).await;
        assert_eq!(codes(&refusals), [None, None]);
        assert_eq!(
            entries_of(&ctx, &request_id).await,
            [(Some(one), Action::Restore), (Some(none), Action::Restore)]
        );
        // A legacy day that the import wrote live comes back from its undo
        // too.
        let live = legacy_day(&ctx, "2018-03-07", &[main], false).await;
        done(app, "delete", &editor, live).await;
        done(app, "restore", &editor, live).await;
        for (id, dishes) in [
            (one, json!([soup])),
            (none, json!([])),
            (live, json!([main])),
        ] {
            let record = call(
                &server,
                &ctx,
                Method::GET,
                &format!("{LIST}/{id}"),
                Some(&editor),
            )
            .await;
            assert_eq!(record.status_code(), StatusCode::OK, "day {id}");
            assert_eq!(record.json::<Value>()["dish_ids"], dishes, "day {id}");
        }

        // The next save meets the rule of 2 or 3, at the dishes, as the
        // form shows it.
        let path = format!("{LIST}/{one}");
        let keep = json!({"date": "2018-03-05", "dish_ids": [soup, null, null]});
        assert_envelope(
            &send(&server, &ctx, &Method::PUT, &path, &editor, &keep).await,
            StatusCode::UNPROCESSABLE_ENTITY,
            "canteen.dish_count",
            &json!("dish_ids"),
            &json!({}),
            "a save of the one dish",
        );
        let two = json!({"date": "2018-03-05", "dish_ids": [soup, main, null]});
        let saved = send(&server, &ctx, &Method::PUT, &path, &editor, &two).await;
        assert_eq!(saved.status_code(), StatusCode::OK);
        assert_eq!(saved.json::<Value>()["dish_ids"], json!([soup, main]));
    })
    .await;
}

#[tokio::test]
async fn a_bulk_delete_takes_the_live_days_and_its_undo_refuses_a_taken_date() {
    // ADR 0056: each record is taken or refused on its own.
    with_server(|server, ctx| async move {
        let app = (&server, &ctx);
        let editor = secretary(&ctx).await;
        let [soup, main, dessert] = three_dishes(&ctx).await;
        let first = day(&ctx, "2026-03-30", &[soup, main]).await;
        let second = day(&ctx, "2026-03-31", &[main, dessert]).await;
        let trashed = day(&ctx, "2026-04-01", &[soup, dessert]).await;
        done(app, "delete", &editor, trashed).await;
        let ids = [first, second, trashed];
        let (request_id, refusals) = bulk(&server, &ctx, "delete", &editor, &ids).await;
        assert_eq!(codes(&refusals), [None, None, Some("not_found")]);
        assert_eq!(
            entries_of(&ctx, &request_id).await,
            [
                (Some(first), Action::Delete),
                (Some(second), Action::Delete)
            ]
        );
        // A new day takes the second's date before the undo.
        day(&ctx, "2026-03-31", &[soup, main]).await;
        let (request_id, refusals) = bulk(&server, &ctx, "restore", &editor, &ids).await;
        assert_eq!(
            codes(&refusals),
            [None, Some("canteen.restore_date_taken"), None]
        );
        assert_eq!(
            entries_of(&ctx, &request_id).await,
            [
                (Some(first), Action::Restore),
                (Some(trashed), Action::Restore),
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn the_trash_filter_lists_the_trashed_days_with_when_and_by_whom() {
    with_server(|server, ctx| async move {
        let app = (&server, &ctx);
        let editor = secretary(&ctx).await;
        let [soup, main, dessert] = three_dishes(&ctx).await;
        let by_editor = day(&ctx, "2026-12-14", &[soup, main]).await;
        let by_system = day(&ctx, "2027-01-04", &[dessert, main, soup]).await;
        let live = day(&ctx, "2026-11-02", &[main, dessert]).await;
        done(app, "delete", &editor, by_editor).await;
        done(app, "delete", &editor, by_system).await;
        // A trashed row without `deleted_by` is the system's; fixed instants.
        write(
            &ctx,
            &format!(
                "UPDATE canteen_days SET deleted_at = '2026-11-15 09:30:00+01', \
                 deleted_by = CASE WHEN id = {by_system} THEN NULL ELSE deleted_by END \
                 WHERE id <> {live}"
            ),
        )
        .await;

        // By date, the latest first, as the live list, whose rows have no
        // `deleted`.
        let (status, body) = list(&server, &ctx, &editor, "trashed=true").await;
        assert_eq!(status, StatusCode::OK);
        let at = "2026-11-15T08:30:00Z";
        let user = json!({"kind": "user", "name": editor.name, "active": true});
        assert_eq!(
            body,
            json!({
                "data": [
                    {
                        "id": by_system, "date": "2027-01-04", "weekday": "monday",
                        "dishes": [
                            {"id": soup, "name": "Gulyásleves", "course": "soup"},
                            {"id": main, "name": "Rántott sajt", "course": "main_dish"},
                            {"id": dessert, "name": "Somlói galuska", "course": "dessert"},
                        ],
                        "dish_ids": [dessert, main, soup],
                        "deleted": {"at": at, "by": {"kind": "system"}},
                    },
                    {
                        "id": by_editor, "date": "2026-12-14", "weekday": "monday",
                        "dishes": [
                            {"id": soup, "name": "Gulyásleves", "course": "soup"},
                            {"id": main, "name": "Rántott sajt", "course": "main_dish"},
                        ],
                        "dish_ids": [soup, main],
                        "deleted": {"at": at, "by": user},
                    },
                ],
                "total": 2,
            })
        );
        let (_, body) = list(&server, &ctx, &editor, "").await;
        assert_eq!(ids_of(&body), [Some(live)]);
        assert_eq!(body["data"][0].get("deleted"), None, "{body}");

        // The rest of the list contract holds in the trash too.
        for (query, expected, total) in [
            (
                "trashed=true&sort=date&order=ASC&perPage=10",
                vec![by_editor, by_system],
                2,
            ),
            ("trashed=true&page=2", vec![], 2),
            // A live day is not in the trash, whatever names it.
            (
                &format!("trashed=true&id={live}&id={by_editor}"),
                vec![by_editor],
                1,
            ),
        ] {
            let (status, body) = list(&server, &ctx, &editor, query).await;
            assert_eq!(status, StatusCode::OK, "{query}");
            let expected: Vec<Option<i64>> = expected.into_iter().map(Some).collect();
            assert_eq!(ids_of(&body), expected, "{query}");
            assert_eq!(body["total"], json!(total), "{query}");
        }
    })
    .await;
}

#[tokio::test]
async fn the_trash_and_the_bulk_steps_ask_for_edit_canteens_and_not_for_view_logs() {
    // ADR 0011 §8: the trash of a resource needs its own permission. No
    // picker reads the days, so the list's route decides.
    with_server(|server, ctx| async move {
        let editor = account_with(
            &ctx,
            "menza@example.test",
            &[],
            &[Permission::EditCanteens],
            |_| {},
        )
        .await;
        let others: Vec<_> = Permission::ALL
            .into_iter()
            .filter(|permission| *permission != Permission::EditCanteens)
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

        let [soup, main, _] = three_dishes(&ctx).await;
        let id = day(&ctx, "2026-09-01", &[soup, main]).await;
        for (step, action) in [("delete", Action::Delete), ("restore", Action::Restore)] {
            let path = format!("{LIST}/{step}");
            let refused = post_json(&server, &ctx, &path, &other, &json!({"ids": [id]})).await;
            assert_eq!(refused.status_code(), StatusCode::FORBIDDEN, "{path}");
            assert_eq!(refused.json::<Value>()["error"], json!("forbidden"));
            let (request_id, refusals) = bulk(&server, &ctx, step, &editor, &[id]).await;
            assert_eq!(codes(&refusals), [None], "{path}");
            assert_eq!(entries_of(&ctx, &request_id).await, [(Some(id), action)]);
        }
    })
    .await;
}

#[tokio::test]
async fn the_global_trash_restores_and_purges_a_day_as_its_own_routes_do() {
    // ADR 0011 §6: the global trash takes each record through its type's
    // own steps (`CanteenDayTrash`), with their entries and refusals, and
    // lists a day under its calendar day.
    with_server(|server, ctx| async move {
        let app = (&server, &ctx);
        let (editor, admin) = (secretary(&ctx).await, admin(&ctx).await);
        let [soup, main, dessert] = three_dishes(&ctx).await;
        let restored = day(&ctx, "2026-09-01", &[soup, main]).await;
        let purged = day(&ctx, "2026-09-02", &[main, dessert]).await;
        let live = day(&ctx, "2026-09-03", &[soup, dessert]).await;
        for id in [restored, purged] {
            done(app, "delete", &editor, id).await;
        }
        let record = |id: i64| json!({"resource": "canteen_days", "id": id});
        let codes = |response: TestResponse| {
            assert_eq!(response.status_code(), StatusCode::OK);
            let answer = response.json::<Value>();
            let results = answer["results"].as_array().expect("results").clone();
            results
                .iter()
                .map(|result| result["refusal"]["error"].as_str().map(str::to_owned))
                .collect::<Vec<_>>()
        };
        let not_found = Some("not_found".to_owned());

        let listed = call(
            &server,
            &ctx,
            Method::GET,
            "/api/admin/trash?resource=canteen_days",
            Some(&admin),
        )
        .await;
        assert_eq!(listed.status_code(), StatusCode::OK);
        let listed = listed.json::<Value>();
        assert_eq!(listed["total"], json!(2), "{listed}");
        let mut labels: Vec<_> = listed["data"]
            .as_array()
            .expect("rows")
            .iter()
            .map(|row| row["label"].clone())
            .collect();
        labels.sort_by_key(ToString::to_string);
        assert_eq!(labels, [json!("2026-09-01"), json!("2026-09-02")]);

        let body = json!({"records": [record(restored), record(live)]});
        let answer = bulk_step(&server, &ctx, "restore", &admin, &body).await;
        assert_eq!(codes(answer), [None, not_found.clone()]);
        canteen_days::Model::find_live_by_id(&ctx.db, restored)
            .await
            .expect("live again");

        let body = json!({"records": [record(purged), record(live)]});
        let answer = bulk_step(&server, &ctx, "purge", &admin, &body).await;
        assert_eq!(codes(answer), [None, not_found]);
        let row = canteen_days::Entity::find_by_id(purged).one(&ctx.db).await;
        assert_eq!(row.expect("a query"), None);
        let actions: Vec<_> = history(&ctx, purged)
            .await
            .into_iter()
            .map(|(action, _)| action)
            .collect();
        assert_eq!(actions, [Action::Create, Action::Delete, Action::Purge]);
        canteen_days::Model::find_live_by_id(&ctx.db, live)
            .await
            .expect("left alone");
    })
    .await;
}

/// Makes the database refuse every activity entry about the days `ids`, so
/// that a step on one of them fails after its own change and before its
/// commit, as a database that fails half way would.
async fn refuse_entries_about(ctx: &AppContext, ids: &[i64]) {
    let ids: Vec<String> = ids.iter().map(i64::to_string).collect();
    write(
        ctx,
        &format!(
            "CREATE FUNCTION refuse_entry() RETURNS trigger LANGUAGE plpgsql AS \
             $$ BEGIN RAISE EXCEPTION 'test: this entry is refused'; END $$; \
             CREATE TRIGGER refuse_entry BEFORE INSERT ON activity_log FOR EACH ROW \
             WHEN (NEW.entity_type = 'canteen_days' AND NEW.entity_id IN ({})) \
             EXECUTE FUNCTION refuse_entry();",
            ids.join(", ")
        ),
    )
    .await;
}

#[tokio::test]
async fn a_step_whose_entry_the_database_refuses_answers_500_and_changes_nothing() {
    // ADR 0011 §5: a step and its entry commit together or not at all.
    with_server(|server, ctx| async move {
        let app = (&server, &ctx);
        let (editor, admin) = (secretary(&ctx).await, admin(&ctx).await);
        let [soup, main, dessert] = three_dishes(&ctx).await;
        let live = day(&ctx, "2026-09-01", &[soup, main]).await;
        let trashed = day(&ctx, "2026-09-02", &[main, dessert]).await;
        done(app, "delete", &editor, trashed).await;
        refuse_entries_about(&ctx, &[live, trashed]).await;
        let before = totals(&ctx).await;

        for (name, user, id) in [
            ("delete", &editor, live),
            ("restore", &editor, trashed),
            ("purge", &admin, trashed),
        ] {
            let failed = step(app, name, user, id).await;
            assert_eq!(
                failed.status_code(),
                StatusCode::INTERNAL_SERVER_ERROR,
                "{name}"
            );
            assert_eq!(totals(&ctx).await, before, "{name} wrote nothing");
        }
        // The rollback left each day where it was, the purged one with its
        // links and its revision.
        canteen_days::Model::find_live_by_id(&ctx.db, live)
            .await
            .expect("still live");
        canteen_days::Model::find_trashed_by_id(&ctx.db, trashed)
            .await
            .expect("still in the trash");
        let kept = revisions::Model::for_record(&ctx.db, "canteen_days", trashed)
            .await
            .expect("revisions");
        assert_eq!(kept.len(), 1, "the create's revision is kept");
    })
    .await;
}

#[tokio::test]
async fn a_bulk_delete_that_fails_half_way_keeps_the_days_before_it_in_the_trash() {
    // ADR 0056: each record is taken in a transaction of its own, so the
    // ones before a failure stay taken, and the request answers 500.
    with_server(|server, ctx| async move {
        let editor = secretary(&ctx).await;
        let [soup, main, dessert] = three_dishes(&ctx).await;
        let first = day(&ctx, "2026-09-01", &[soup, main]).await;
        let failing = day(&ctx, "2026-09-02", &[main, dessert]).await;
        let last = day(&ctx, "2026-09-03", &[soup, dessert]).await;
        refuse_entries_about(&ctx, &[failing]).await;
        let body = json!({"ids": [first, failing, last]});
        let failed = post_json(&server, &ctx, &format!("{LIST}/delete"), &editor, &body).await;
        assert_eq!(failed.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
        let request_id = failed.header("x-request-id");
        assert_eq!(
            entries_of(&ctx, request_id.to_str().expect("an id")).await,
            [(Some(first), Action::Delete)]
        );
        canteen_days::Model::find_trashed_by_id(&ctx.db, first)
            .await
            .expect("in the trash");
        for id in [failing, last] {
            canteen_days::Model::find_live_by_id(&ctx.db, id)
                .await
                .expect("still live");
        }
    })
    .await;
}
