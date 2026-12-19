//! `DELETE /api/admin/dishes/{id}`, `POST /api/admin/dishes/{id}/restore` and
//! `POST /api/admin/dishes/{id}/purge`: the dish trash (parity DSH-01,
//! DSH-04, NEW-05; ADR 0007 §2, §4, ADR 0011 §2 to §6, §8, ADR 0018 §4.1,
//! §4.8, ADR 0021 §4).
//!
//! The shared checks of every resource's trash routes are
//! `tests/support/trash.rs`'s: who may call them, the `404`s, a trashed dish
//! gone from the list and the record route, the entries, the global trash,
//! and the revisions gone after the purge. The rest is the dishes' own: what
//! the answers hold; the `409` of a delete while a live canteen day uses the
//! dish and of a purge while any day does, which give the number of the days
//! and name the latest by their dates, also in the bulk steps and the global
//! trash; the list of the trash, `trashed=true` (ADR 0011 §8), with the live
//! list's order, search and paging, for `edit canteens` only; the list's
//! bulk delete with its undo, `POST /api/admin/dishes/delete` and
//! `.../restore` (ADR 0056); and the `500` of a step whose activity entry
//! the database refuses, which rolls the step back (ADR 0011 §5), and in a
//! bulk delete keeps the dishes before it in the trash. Every account, dish
//! and day is invented.

use axum::http::{Method, StatusCode};
use axum_test::{TestResponse, TestServer};
use backend3::{
    domain::{
        activity::{Action, Actor},
        authz::{Permission, Role},
        dishes::{DishCourse, DishInput, DishRevision},
    },
    models::{activity_log, dishes, revisions, users::Model as User},
};
use loco_rs::app::AppContext;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, QueryOrder, Statement,
    TransactionTrait,
};
use serde_json::{Value, json};

use super::admin_authors_write::assert_envelope;
use crate::support::{
    admin_probe::account_with,
    stale_save::unversioned,
    trash::{assert_trash_routes, bulk_step, call, post_json},
    with_server,
};

/// The list route.
const LIST: &str = "/api/admin/dishes";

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
async fn create(ctx: &AppContext, name: &str, course: DishCourse) -> i64 {
    let input = DishInput::check(name, Some(course)).expect("a valid dish");
    let txn = ctx.db.begin().await.expect("begin");
    let dish = dishes::Model::create(&txn, Actor::System, &input, None)
        .await
        .expect("created");
    txn.commit().await.expect("commit");
    dish.id
}

/// Runs `sql`, panicking on an error.
async fn write(ctx: &AppContext, sql: &str) {
    ctx.db
        .execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// Writes a canteen day on `date`, a `YYYY-MM-DD` day, at its Budapest
/// midnight, with `dish_ids` in its slots in their order, in the trash when
/// `trashed`. SQL writes a day with any dishes, also one in the trash beside a
/// live day of its date; the day save itself is
/// `tests/requests/admin_canteen_days_write.rs`'s, and the day trash
/// `tests/requests/admin_canteen_days_trash.rs`'s.
async fn day(ctx: &AppContext, date: &str, dish_ids: &[i64], trashed: bool) {
    let deleted_at = if trashed {
        "TIMESTAMPTZ '2026-12-11 08:00:00+00'"
    } else {
        "NULL"
    };
    let mut sql = format!(
        "WITH day AS (INSERT INTO canteen_days (date, deleted_at) \
         VALUES (TIMESTAMP '{date} 00:00' AT TIME ZONE 'Europe/Budapest', {deleted_at}) \
         RETURNING id) \
         INSERT INTO canteen_day_dishes (canteen_day_id, dish_id, position) VALUES "
    );
    let slots: Vec<String> = dish_ids
        .iter()
        .enumerate()
        .map(|(position, dish_id)| format!("((SELECT id FROM day), {dish_id}, {position})"))
        .collect();
    sql.push_str(&slots.join(", "));
    write(ctx, &sql).await;
}

/// The number of dishes, revisions and activity entries, to show that a
/// refused step wrote none.
async fn totals(ctx: &AppContext) -> [i64; 3] {
    let mut counts = [0; 3];
    for (count, table) in counts
        .iter_mut()
        .zip(["dishes", "revisions", "activity_log"])
    {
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

/// Takes `step` of dish `id` as `user`: `delete`, `restore` or `purge`.
async fn step(
    (server, ctx): (&TestServer, &AppContext),
    step: &str,
    user: &User,
    id: i64,
) -> TestResponse {
    let record = format!("{LIST}/{id}");
    let (method, path) = match step {
        "delete" => (Method::DELETE, record),
        step => (Method::POST, format!("{record}/{step}")),
    };
    call(server, ctx, method, &path, Some(user)).await
}

/// Takes `name` of dish `id` and asserts that it was done.
async fn done(app: (&TestServer, &AppContext), name: &str, user: &User, id: i64) {
    let expected = match name {
        "purge" => StatusCode::NO_CONTENT,
        _ => StatusCode::OK,
    };
    let response = step(app, name, user, id).await;
    assert_eq!(response.status_code(), expected, "{name} {id}");
}

/// The actions and labels of the entries about dish `id`, oldest first.
async fn history(ctx: &AppContext, id: i64) -> Vec<(Action, Option<String>)> {
    activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("dishes"))
        .filter(activity_log::Column::EntityId.eq(id))
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the entries")
        .into_iter()
        .map(|entry| (entry.action().expect("an action"), entry.label))
        .collect()
}

/// Takes a bulk step of the dish list as `user`: its request id, and each
/// dish's refusal code, `None` for a done one.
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
    assert_eq!(answered, asked, "one result per dish, in order: {answer}");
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

/// `GET` of the dish list with `query`, as `user`: the status and the body,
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

#[tokio::test]
async fn the_dish_trash_routes_meet_every_shared_check() {
    with_server(|server, ctx| async move {
        let editor = secretary(&ctx).await;
        let id = create(&ctx, "Gulyásleves", DishCourse::Soup).await;
        assert_trash_routes::<DishRevision>(&server, &ctx, LIST, &editor, id).await;
    })
    .await;
}

#[tokio::test]
async fn delete_and_restore_answer_the_dish_and_a_purge_keeps_its_name_in_the_log() {
    with_server(|server, ctx| async move {
        let app = (&server, &ctx);
        let (editor, admin) = (secretary(&ctx).await, admin(&ctx).await);
        let id = create(&ctx, "Túrós csusza", DishCourse::MainDish).await;
        // The record route's answer.
        let sent = json!({"id": id, "name": "Túrós csusza", "course": "main_dish"});
        for name in ["delete", "restore", "delete"] {
            let response = step(app, name, &editor, id).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{name}");
            assert_eq!(response.header("cache-control"), "no-store");
            assert_eq!(unversioned(response.json::<Value>()), sent, "{name}");
        }
        let kept = revisions::Model::for_record(&ctx.db, "dishes", id)
            .await
            .expect("revisions");
        assert_eq!(kept.len(), 1, "only the create wrote a revision");
        let purged = step(app, "purge", &admin, id).await;
        assert_eq!(purged.status_code(), StatusCode::NO_CONTENT);

        // The row is gone; the log still tells the dish's whole life.
        let row = dishes::Entity::find_by_id(id).one(&ctx.db).await;
        assert_eq!(row.expect("a query"), None);
        let name = Some("Túrós csusza".to_owned());
        assert_eq!(
            history(&ctx, id).await,
            [
                Action::Create,
                Action::Delete,
                Action::Restore,
                Action::Delete,
                Action::Purge,
            ]
            .map(|action| (action, name.clone()))
        );
    })
    .await;
}

#[tokio::test]
async fn canteen_days_refuse_the_delete_and_the_purge_with_a_409_that_names_them() {
    // ADR 0018 §4.1: "the message gives the number of days"; ADR 0011 §6.
    with_server(|server, ctx| async move {
        let app = (&server, &ctx);
        let (editor, admin) = (secretary(&ctx).await, admin(&ctx).await);
        let id = create(&ctx, "Gulyásleves", DishCourse::Soup).await;
        let other = create(&ctx, "Palacsinta", DishCourse::Dessert).await;
        day(&ctx, "2026-09-01", &[id, other], false).await;
        day(&ctx, "2027-01-04", &[other, id], false).await;
        day(&ctx, "2026-12-14", &[id, other], true).await;
        let before = totals(&ctx).await;
        let live = json!({"count": 2, "days": "2027. 01. 04., 2026. 09. 01."});
        assert_envelope(
            &step(app, "delete", &editor, id).await,
            StatusCode::CONFLICT,
            "dish.has_live_days",
            &Value::Null,
            &live,
            "delete",
        );
        assert_eq!(totals(&ctx).await, before);
        // The bulk delete refuses it for the same reason.
        let (_, refusals) = bulk(&server, &ctx, "delete", &editor, &[id]).await;
        assert_eq!(refusals, [Some("dish.has_live_days".to_owned())]);
        let body = json!({"ids": [id]});
        let response = post_json(&server, &ctx, &format!("{LIST}/delete"), &editor, &body).await;
        let refusal = &response.json::<Value>()["results"][0]["refusal"];
        assert_eq!(refusal["params"], live, "{refusal}");
        assert_eq!(totals(&ctx).await, before);

        // Days in the trash let the dish follow them, and no further.
        write(&ctx, "UPDATE canteen_days SET deleted_at = now()").await;
        done(app, "delete", &editor, id).await;
        let before = totals(&ctx).await;
        let any = json!({
            "count": 3,
            "days": "2027. 01. 04., 2026. 12. 14., 2026. 09. 01.",
        });
        assert_envelope(
            &step(app, "purge", &admin, id).await,
            StatusCode::CONFLICT,
            "dish.has_days",
            &Value::Null,
            &any,
            "purge",
        );
        // The global trash refuses it for the same reason.
        let body = json!({"records": [{"resource": "dishes", "id": id}]});
        let global = bulk_step(&server, &ctx, "purge", &admin, &body).await;
        let refusal = &global.json::<Value>()["results"][0]["refusal"];
        assert_eq!(refusal["error"], json!("dish.has_days"), "{refusal}");
        assert_eq!(refusal["params"], any, "{refusal}");
        assert_eq!(totals(&ctx).await, before);

        // More days than the refusal names: the number of all, and dots.
        for date in ["2025-09-01", "2025-09-02", "2025-09-03"] {
            day(&ctx, date, &[id], true).await;
        }
        let refused = step(app, "purge", &admin, id).await;
        assert_eq!(
            refused.json::<Value>()["params"],
            json!({
                "count": 6,
                "days": "2027. 01. 04., 2026. 12. 14., 2026. 09. 01., \
                         2025. 09. 03., 2025. 09. 02., …",
            })
        );

        // The days' purge removes their links, and the dish can go.
        write(&ctx, "DELETE FROM canteen_days").await;
        done(app, "purge", &admin, id).await;
    })
    .await;
}

#[tokio::test]
async fn a_bulk_delete_leaves_the_dishes_that_live_days_use_and_takes_the_others() {
    // ADR 0056: each record is taken or refused on its own.
    with_server(|server, ctx| async move {
        let editor = secretary(&ctx).await;
        let free = create(&ctx, "Almás pite", DishCourse::Dessert).await;
        let used = create(&ctx, "Bableves", DishCourse::Soup).await;
        let only_trashed = create(&ctx, "Mákos tészta", DishCourse::MainDish).await;
        day(&ctx, "2026-03-30", &[used], false).await;
        // A link to a day in the trash keeps no dish.
        day(&ctx, "2026-03-31", &[only_trashed], true).await;
        let ids = [free, used, only_trashed];
        let (_, refusals) = bulk(&server, &ctx, "delete", &editor, &ids).await;
        assert_eq!(
            refusals,
            [None, Some("dish.has_live_days".to_owned()), None]
        );
        // The undo: the live dish is on the other side of the trash.
        let (_, refusals) = bulk(&server, &ctx, "restore", &editor, &ids).await;
        assert_eq!(refusals, [None, Some("not_found".to_owned()), None]);
    })
    .await;
}

#[tokio::test]
async fn the_trash_filter_lists_the_trashed_dishes_with_when_and_by_whom() {
    with_server(|server, ctx| async move {
        let app = (&server, &ctx);
        let editor = secretary(&ctx).await;
        let by_editor = create(&ctx, "Zöldborsóleves", DishCourse::Soup).await;
        let by_system = create(&ctx, "Almás pite", DishCourse::Dessert).await;
        let live = create(&ctx, "Bableves", DishCourse::Soup).await;
        done(app, "delete", &editor, by_editor).await;
        done(app, "delete", &editor, by_system).await;
        // A trashed row without `deleted_by` is the system's; fixed instants.
        write(
            &ctx,
            &format!(
                "UPDATE dishes SET deleted_at = '2026-11-15 09:30:00+01', \
                 deleted_by = CASE WHEN id = {by_system} THEN NULL ELSE deleted_by END \
                 WHERE id <> {live}"
            ),
        )
        .await;

        // By name in the Hungarian alphabet, as the live list, whose rows
        // have no `deleted`.
        let (status, body) = list(&server, &ctx, &editor, "trashed=true").await;
        assert_eq!(status, StatusCode::OK);
        let at = "2026-11-15T08:30:00Z";
        let user = json!({"kind": "user", "name": editor.name, "active": true});
        assert_eq!(
            body,
            json!({
                "data": [
                    {
                        "id": by_system, "name": "Almás pite", "course": "dessert",
                        "deleted": {"at": at, "by": {"kind": "system"}},
                    },
                    {
                        "id": by_editor, "name": "Zöldborsóleves", "course": "soup",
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
            ("trashed=true&q=ZOLDBORSO", vec![by_editor], 1),
            (
                "trashed=true&sort=course&order=ASC&perPage=10",
                vec![by_editor, by_system],
                2,
            ),
            (
                "trashed=true&sort=name&order=DESC",
                vec![by_editor, by_system],
                2,
            ),
            ("trashed=true&page=2", vec![], 2),
            // A live dish is not in the trash, whatever names it.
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
async fn the_trash_and_the_bulk_steps_ask_for_edit_canteens_and_not_for_view_logs() {
    // ADR 0011 §8: the trash of a resource needs its own permission. The one
    // picker of the dishes, the canteen day form's slots, is behind
    // `edit canteens` too, so the list's route decides.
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

        let id = create(&ctx, "Lencsefőzelék", DishCourse::MainDish).await;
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

#[tokio::test]
async fn the_global_trash_restores_and_purges_a_dish_as_its_own_routes_do() {
    // ADR 0011 §6: the global trash takes each record through its type's
    // own steps (`DishTrash`), with their entries and refusals.
    with_server(|server, ctx| async move {
        let app = (&server, &ctx);
        let (editor, admin) = (secretary(&ctx).await, admin(&ctx).await);
        let restored = create(&ctx, "Visszahozott leves", DishCourse::Soup).await;
        let purged = create(&ctx, "Kidobott leves", DishCourse::Soup).await;
        let live = create(&ctx, "Élő leves", DishCourse::Soup).await;
        for id in [restored, purged] {
            done(app, "delete", &editor, id).await;
        }
        let record = |id: i64| json!({"resource": "dishes", "id": id});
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

        // The global trash lists them under their names.
        let listed = call(
            &server,
            &ctx,
            Method::GET,
            "/api/admin/trash?resource=dishes",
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
        assert_eq!(
            labels,
            [json!("Kidobott leves"), json!("Visszahozott leves")]
        );

        let body = json!({"records": [record(restored), record(live)]});
        let answer = bulk_step(&server, &ctx, "restore", &admin, &body).await;
        assert_eq!(codes(answer), [None, not_found.clone()]);
        dishes::Model::find_live_by_id(&ctx.db, restored)
            .await
            .expect("live again");

        let body = json!({"records": [record(purged), record(live)]});
        let answer = bulk_step(&server, &ctx, "purge", &admin, &body).await;
        assert_eq!(codes(answer), [None, not_found]);
        let row = dishes::Entity::find_by_id(purged).one(&ctx.db).await;
        assert_eq!(row.expect("a query"), None);
        let actions: Vec<_> = history(&ctx, purged)
            .await
            .into_iter()
            .map(|(action, _)| action)
            .collect();
        assert_eq!(actions, [Action::Create, Action::Delete, Action::Purge]);
        dishes::Model::find_live_by_id(&ctx.db, live)
            .await
            .expect("left alone");
    })
    .await;
}

/// Makes the database refuse every activity entry about the dishes `ids`,
/// so that a step on one of them fails after its own change and before its
/// commit, as a database that fails half way would.
async fn refuse_entries_about(ctx: &AppContext, ids: &[i64]) {
    let ids: Vec<String> = ids.iter().map(i64::to_string).collect();
    write(
        ctx,
        &format!(
            "CREATE FUNCTION refuse_entry() RETURNS trigger LANGUAGE plpgsql AS \
             $$ BEGIN RAISE EXCEPTION 'test: this entry is refused'; END $$; \
             CREATE TRIGGER refuse_entry BEFORE INSERT ON activity_log FOR EACH ROW \
             WHEN (NEW.entity_type = 'dishes' AND NEW.entity_id IN ({})) \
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
        let live = create(&ctx, "Zöldborsóleves", DishCourse::Soup).await;
        let trashed = create(&ctx, "Rakott krumpli", DishCourse::MainDish).await;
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
        // The rollback left each dish where it was, the purged one with its
        // revision.
        dishes::Model::find_live_by_id(&ctx.db, live)
            .await
            .expect("still live");
        dishes::Model::find_trashed_by_id(&ctx.db, trashed)
            .await
            .expect("still in the trash");
        let kept = revisions::Model::for_record(&ctx.db, "dishes", trashed)
            .await
            .expect("revisions");
        assert_eq!(kept.len(), 1, "the create's revision is kept");
    })
    .await;
}

#[tokio::test]
async fn a_bulk_delete_that_fails_half_way_keeps_the_dishes_before_it_in_the_trash() {
    // ADR 0056: each record is taken in a transaction of its own, so the
    // ones before a failure stay taken, and the request answers 500.
    with_server(|server, ctx| async move {
        let editor = secretary(&ctx).await;
        let first = create(&ctx, "Paradicsomleves", DishCourse::Soup).await;
        let failing = create(&ctx, "Lecsó", DishCourse::MainDish).await;
        let last = create(&ctx, "Somlói galuska", DishCourse::Dessert).await;
        refuse_entries_about(&ctx, &[failing]).await;
        let body = json!({"ids": [first, failing, last]});
        let failed = post_json(&server, &ctx, &format!("{LIST}/delete"), &editor, &body).await;
        assert_eq!(failed.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
        let request_id = failed.header("x-request-id");
        assert_eq!(
            entries_of(&ctx, request_id.to_str().expect("an id")).await,
            [(Some(first), Action::Delete)]
        );
        dishes::Model::find_trashed_by_id(&ctx.db, first)
            .await
            .expect("in the trash");
        for id in [failing, last] {
            dishes::Model::find_live_by_id(&ctx.db, id)
                .await
                .expect("still live");
        }
    })
    .await;
}
