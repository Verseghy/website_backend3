//! The dish picker of a canteen day's slots, `GET /api/admin/dishes/picker`
//! and its inline create, `POST /api/admin/dishes/picker` (parity CAN-03,
//! DSH-03; ADR 0007 §4, ADR 0018 §4.3, ADR 0020 §3, ADR 0021 §4).
//!
//! Who may use it: `edit canteens`, which the secretary and admin roles
//! hold; any other account gets `403`, and nobody without a session gets
//! past `401`, before the query or the body is read. What the type-ahead
//! answers: the live dishes whose name contains the term, at most 20,
//! grouped by course with the slot's first, each with its usage count, the
//! live canteen days that use it, and, for a name repeated in its course,
//! the last of those days as a calendar day, and whether its name is the
//! term after case and accent folding, by which the admin offers „Új étel”
//! (research: DECISIONS R66 (D306)); a refused query is a `422` that
//! names its parameter. What the inline create answers: the new dish, `201`,
//! with its revision and entry; the „Ételek” create's `422`s; and `409
//! dish.name_taken` on `name` with the id and the name of the live dish of
//! the course that has the name after case and accent folding, writing
//! nothing, while the „Ételek” create still saves that name (DSH-03).
//! `tests/models/dish_picker.rs` covers the order, the counts and the race
//! of two inline creates. Every request that writes carries the admin
//! origin in `Origin` (ADR 0044). Every account and dish is invented.

use axum::http::{Method, StatusCode};
use axum_test::TestServer;
use backend3::{
    domain::{
        activity::{Action, Actor},
        authz::{Permission, Role},
        revision::Reason,
    },
    models::{activity_log, revisions, users::Model as User},
};
use loco_rs::app::AppContext;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, QueryOrder, Statement,
};
use serde_json::{Value, json};

use super::admin_authors_write::{assert_envelope, granted, request_id, send_raw, write};
use crate::support::{admin_probe::account_with, with_server};

/// The picker's route: its type-ahead and its inline create.
const PICKER: &str = "/api/admin/dishes/picker";

/// An account with `edit canteens` as its only grant.
async fn editor(ctx: &AppContext) -> User {
    granted(ctx, "menza@example.test", &[Permission::EditCanteens]).await
}

/// `GET` of the picker with the query string `query`, as `user` or without
/// a session.
async fn pick(
    server: &TestServer,
    ctx: &AppContext,
    user: Option<&User>,
    query: &str,
) -> axum_test::TestResponse {
    let path = format!("{PICKER}?{query}");
    send_raw(server, ctx, &Method::GET, &path, user, String::new()).await
}

/// The inline create of `name` in `course`, as `user`.
async fn create_inline(
    server: &TestServer,
    ctx: &AppContext,
    user: &User,
    name: &str,
    course: &str,
) -> axum_test::TestResponse {
    let body = json!({"name": name, "course": course}).to_string();
    send_raw(server, ctx, &Method::POST, PICKER, Some(user), body).await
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

/// The number of dishes, revisions and activity entries.
async fn totals(ctx: &AppContext) -> [i64; 3] {
    let mut counts = [0; 3];
    for (total, table) in counts
        .iter_mut()
        .zip(["dishes", "revisions", "activity_log"])
    {
        *total = count(ctx, &format!("SELECT count(*) FROM {table}")).await;
    }
    counts
}

/// Writes the dishes and days of the tests: a name three times among the
/// main dishes, twice used (DSH-03), a dish and a day in the trash, and
/// days in winter and in summer time.
async fn insert_menu(ctx: &AppContext) {
    write(
        ctx,
        "INSERT INTO dishes (id, name, course) VALUES \
         (1, 'Gulyásleves', 0), (2, 'Bableves', 0), \
         (3, 'Rántott sajt', 1), (4, 'RÁNTOTT SAJT', 1), (5, 'rantott sajt', 1), \
         (6, 'Pörkölt', 1), (7, 'Palacsinta', 2), (8, 'Rántott sajt', 2)",
    )
    .await;
    write(
        ctx,
        "INSERT INTO dishes (id, name, course, deleted_at) VALUES \
         (9, 'Rántott Sajt', 1, '2026-12-11 08:00+00'); \
         SELECT setval(pg_get_serial_sequence('dishes', 'id'), 9)",
    )
    .await;
    write(
        ctx,
        "INSERT INTO canteen_days (id, date, deleted_at) VALUES \
         (1, TIMESTAMP '2026-03-02 00:00' AT TIME ZONE 'Europe/Budapest', NULL), \
         (2, TIMESTAMP '2026-06-15 00:00' AT TIME ZONE 'Europe/Budapest', NULL), \
         (3, TIMESTAMP '2026-11-30 00:00' AT TIME ZONE 'Europe/Budapest', NULL), \
         (4, TIMESTAMP '2026-12-07 00:00' AT TIME ZONE 'Europe/Budapest', \
          '2026-12-11 08:00+00')",
    )
    .await;
    write(
        ctx,
        "INSERT INTO canteen_day_dishes (canteen_day_id, dish_id, position) VALUES \
         (1, 1, 0), (1, 3, 1), (1, 7, 2), \
         (2, 1, 0), (2, 3, 1), (2, 8, 2), \
         (3, 1, 0), (3, 4, 1), \
         (4, 2, 0), (4, 4, 1), (4, 9, 2)",
    )
    .await;
}

#[tokio::test]
async fn edit_canteens_may_use_the_picker_and_nobody_else() {
    // ADR 0007 §4: `edit canteens` covers the dishes and the days, and the
    // guard answers before the handler reads the query or the body (§5).
    with_server(|server, ctx| async move {
        let allowed = [
            editor(&ctx).await,
            account_with(&ctx, "titkar@example.test", &[Role::Secretary], &[], |_| {}).await,
            account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await,
        ];
        for (index, user) in allowed.iter().enumerate() {
            let response = pick(&server, &ctx, Some(user), "q=&course=soup").await;
            assert_eq!(response.status_code(), StatusCode::OK, "{:?}", user.email);
            assert_eq!(response.header("cache-control"), "no-store");
            let name = format!("Leves {index}");
            let created = create_inline(&server, &ctx, user, &name, "soup").await;
            assert_eq!(
                created.status_code(),
                StatusCode::CREATED,
                "{:?}",
                user.email
            );
        }
        let before = totals(&ctx).await;
        let refused = [
            granted(&ctx, "esemeny@example.test", &[Permission::EditEvents]).await,
            granted(&ctx, "menu@example.test", &[Permission::EditMenu]).await,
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
            let case = format!("{:?}", user.map(|user| &user.email));
            // A query that the picker would refuse: the guard comes first.
            for query in ["q=&course=soup", "page=1"] {
                assert_envelope(
                    &pick(&server, &ctx, user, query).await,
                    status,
                    code,
                    &Value::Null,
                    &json!({}),
                    &case,
                );
            }
            for body in [
                json!({"name": "Tilos", "course": "dessert"}).to_string(),
                "not JSON".to_owned(),
            ] {
                assert_envelope(
                    &send_raw(&server, &ctx, &Method::POST, PICKER, user, body).await,
                    status,
                    code,
                    &Value::Null,
                    &json!({}),
                    &case,
                );
            }
        }
        assert_eq!(
            totals(&ctx).await,
            before,
            "a refused create writes nothing"
        );
    })
    .await;
}

#[tokio::test]
async fn the_picker_groups_the_live_dishes_with_their_usage_and_a_repeated_names_last_day() {
    with_server(|server, ctx| async move {
        insert_menu(&ctx).await;
        let user = editor(&ctx).await;
        let response = pick(&server, &ctx, Some(&user), "q=&course=main_dish").await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(
            response.json::<Value>(),
            json!({"groups": [
                {"course": "main_dish", "dishes": [
                    {"id": 3, "name": "Rántott sajt", "days": 2, "last_used": "2026-06-15", "exact": false},
                    {"id": 4, "name": "RÁNTOTT SAJT", "days": 1, "last_used": "2026-11-30", "exact": false},
                    {"id": 6, "name": "Pörkölt", "days": 0, "last_used": null, "exact": false},
                    {"id": 5, "name": "rantott sajt", "days": 0, "last_used": null, "exact": false},
                ]},
                {"course": "soup", "dishes": [
                    {"id": 1, "name": "Gulyásleves", "days": 3, "last_used": null, "exact": false},
                    {"id": 2, "name": "Bableves", "days": 0, "last_used": null, "exact": false},
                ]},
                {"course": "dessert", "dishes": [
                    {"id": 7, "name": "Palacsinta", "days": 1, "last_used": null, "exact": false},
                    {"id": 8, "name": "Rántott sajt", "days": 1, "last_used": null, "exact": false},
                ]},
            ]})
        );
        // The term, without regard to case and accents; the slot's course
        // first; no group for a course without a match.
        let response = pick(&server, &ctx, Some(&user), "q=RANTOTT&course=dessert").await;
        let groups = response.json::<Value>()["groups"].clone();
        let courses: Vec<&str> = groups
            .as_array()
            .expect("groups")
            .iter()
            .map(|group| group["course"].as_str().expect("a course"))
            .collect();
        assert_eq!(courses, ["dessert", "main_dish"]);
        assert_eq!(groups[0]["dishes"][0]["id"], json!(8));
        assert_eq!(
            pick(&server, &ctx, Some(&user), "q=bejgli&course=soup")
                .await
                .json::<Value>(),
            json!({"groups": []})
        );
        // An encoded term with a space, as the admin sends it.
        let response = pick(
            &server,
            &ctx,
            Some(&user),
            "q=r%C3%A1ntott%20sajt&course=soup",
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(
            response.json::<Value>()["groups"][0]["course"],
            json!("main_dish")
        );
    })
    .await;
}

/// The `(id, exact)` of every dish of the picker's answer to `query`, by
/// group, as `user`.
async fn exact_marks(
    server: &TestServer,
    ctx: &AppContext,
    user: &User,
    query: &str,
) -> Vec<(String, Vec<(i64, bool)>)> {
    let response = pick(server, ctx, Some(user), query).await;
    assert_eq!(response.status_code(), StatusCode::OK, "{query}");
    let answer = response.json::<Value>();
    answer["groups"]
        .as_array()
        .expect("groups")
        .iter()
        .map(|group| {
            let dishes = group["dishes"]
                .as_array()
                .expect("dishes")
                .iter()
                .map(|dish| {
                    (
                        dish["id"].as_i64().expect("an id"),
                        dish["exact"].as_bool().expect("a mark"),
                    )
                })
                .collect();
            (
                group["course"].as_str().expect("a course").to_owned(),
                dishes,
            )
        })
        .collect()
}

/// One group of [`exact_marks`]: `course` with the `(id, exact)` of its
/// dishes.
fn marked(course: &str, dishes: &[(i64, bool)]) -> (String, Vec<(i64, bool)>) {
    (course.to_owned(), dishes.to_vec())
}

#[tokio::test]
async fn the_picker_marks_each_dish_whose_name_is_the_term_after_folding() {
    // Research: DECISIONS R66 (D306): the admin offers „Új étel” unless a
    // dish of the slot's course is marked, so the mark is the inline
    // create's comparison (ADR 0020 §3's fold), never a contains.
    with_server(|server, ctx| async move {
        insert_menu(&ctx).await;
        let user = editor(&ctx).await;
        let marks = |query: &'static str| exact_marks(&server, &ctx, &user, query);
        // Case and accents aside, the three main dishes of the name and the
        // dessert of the name are marked, and the trashed one is not listed.
        assert_eq!(
            marks("q=r%C3%A1ntott%20SAJT&course=main_dish").await,
            [
                marked("main_dish", &[(3, true), (4, true), (5, true)]),
                marked("dessert", &[(8, true)]),
            ]
        );
        // A term that the names only contain marks nothing, in any course.
        assert_eq!(
            marks("q=sajt&course=dessert").await,
            [
                marked("dessert", &[(8, false)]),
                marked("main_dish", &[(3, false), (4, false), (5, false)]),
            ]
        );
        assert_eq!(
            marks("q=leves&course=soup").await,
            [marked("soup", &[(1, false), (2, false)])]
        );
        // Nor does a term that the names only start with, the register's
        // own case of „Alma” beside „Almás pite” (research: DECISIONS R66
        // (D306)): a mark of a prefix would hide „Új étel” there.
        assert_eq!(
            marks("q=r%C3%A1ntott&course=main_dish").await,
            [
                marked("main_dish", &[(3, false), (4, false), (5, false)]),
                marked("dessert", &[(8, false)]),
            ]
        );
        assert_eq!(
            marks("q=BAB&course=soup").await,
            [marked("soup", &[(2, false)])]
        );
        // The name of a dish of another course is marked in that course
        // only: a soup slot finds no soup of the name.
        assert_eq!(
            marks("q=PALACSINTA&course=soup").await,
            [marked("dessert", &[(7, true)])]
        );
        // No term marks nothing.
        let empty = marks("q=&course=soup").await;
        assert!(
            empty
                .iter()
                .all(|(_, dishes)| dishes.iter().all(|(_, exact)| !exact)),
            "{empty:?}"
        );
        assert_eq!(
            empty.iter().map(|(_, dishes)| dishes.len()).sum::<usize>(),
            8
        );
    })
    .await;
}

#[tokio::test]
async fn the_picker_offers_at_most_20_dishes() {
    // ADR 0020 §3: a type-ahead returns at most 20 rows.
    with_server(|server, ctx| async move {
        write(
            &ctx,
            "INSERT INTO dishes (name, course) \
             SELECT 'Főzelék ' || lpad(n::text, 2, '0'), (n % 3)::smallint \
             FROM generate_series(1, 25) AS n",
        )
        .await;
        let user = editor(&ctx).await;
        for query in [
            "q=&course=soup",
            "q=fozelek&course=dessert",
            "course=main_dish",
        ] {
            let body = pick(&server, &ctx, Some(&user), query)
                .await
                .json::<Value>();
            let offered: usize = body["groups"]
                .as_array()
                .expect("groups")
                .iter()
                .map(|group| group["dishes"].as_array().expect("dishes").len())
                .sum();
            assert_eq!(offered, 20, "{query}: {body}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_refused_query_is_a_422_that_names_its_parameter() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let long = format!("q={}&course=soup", "a".repeat(201));
        for (query, code, field) in [
            ("q=leves", "invalid_filter", "course"),
            ("", "invalid_filter", "course"),
            ("course=leves", "invalid_filter", "course"),
            ("course=0", "invalid_filter", "course"),
            ("course=soup&course=dessert", "invalid_filter", "course"),
            ("q=a&q=b&course=soup", "invalid_filter", "q"),
            ("course=soup&page=1", "unknown_filter", "page"),
            ("course=soup&q=%00", "search.invalid_term", "q"),
            (long.as_str(), "search.term_too_long", "q"),
        ] {
            assert_envelope(
                &pick(&server, &ctx, Some(&user), query).await,
                StatusCode::UNPROCESSABLE_ENTITY,
                code,
                &json!(field),
                &json!({}),
                query,
            );
        }
    })
    .await;
}

/// The revisions of dish `id`, oldest first, and its activity entries,
/// oldest first.
async fn history(ctx: &AppContext, id: i64) -> (Vec<revisions::Model>, Vec<activity_log::Model>) {
    let entries = activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("dishes"))
        .filter(activity_log::Column::EntityId.eq(id))
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the entries");
    let revisions = revisions::Model::for_record(&ctx.db, "dishes", id)
        .await
        .expect("read the revisions");
    (revisions, entries)
}

#[tokio::test]
async fn an_inline_create_answers_201_with_the_trimmed_dish_and_writes_its_safety_net() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let response = create_inline(&server, &ctx, &user, "  Lencsefőzelék\t", "main_dish").await;
        assert_eq!(response.status_code(), StatusCode::CREATED);
        assert_eq!(response.header("cache-control"), "no-store");
        let created = response.json::<Value>();
        let id = created["id"].as_i64().expect("an id");
        assert_eq!(created["name"], json!("Lencsefőzelék"));
        assert_eq!(created["course"], json!("main_dish"));
        assert!(created["version"].is_string(), "{created}");
        let (revisions, entries) = history(&ctx, id).await;
        assert_eq!(revisions.len(), 1);
        assert_eq!(revisions[0].reason(), Ok(Reason::Create));
        assert_eq!(
            revisions[0].snapshot,
            json!({"name": "Lencsefőzelék", "course": "main_dish"})
        );
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].action(), Ok(Action::Create));
        assert_eq!(entries[0].actor(), Ok(Actor::User(user.id)));
        assert_eq!(entries[0].label.as_deref(), Some("Lencsefőzelék"));
        assert_eq!(
            entries[0].request_id.as_deref(),
            Some(request_id(&response).as_str())
        );
        // The picker offers it at once.
        let offered = pick(&server, &ctx, Some(&user), "q=lencse&course=main_dish")
            .await
            .json::<Value>();
        assert_eq!(
            offered,
            json!({"groups": [{"course": "main_dish", "dishes": [
                {"id": id, "name": "Lencsefőzelék", "days": 0, "last_used": null, "exact": false},
            ]}]})
        );
    })
    .await;
}

#[tokio::test]
async fn an_inline_create_of_a_name_that_the_course_has_is_a_409_with_that_dish() {
    // ADR 0018 §4.3: compared after case and accent folding, within the
    // course, among the live dishes; the one that the picker lists first.
    with_server(|server, ctx| async move {
        insert_menu(&ctx).await;
        let user = editor(&ctx).await;
        let before = totals(&ctx).await;
        for typed in ["Rántott sajt", "RANTOTT SAJT", " rántott Sajt "] {
            assert_envelope(
                &create_inline(&server, &ctx, &user, typed, "main_dish").await,
                StatusCode::CONFLICT,
                "dish.name_taken",
                &json!("name"),
                &json!({"id": 3, "name": "Rántott sajt"}),
                typed,
            );
        }
        assert_envelope(
            &create_inline(&server, &ctx, &user, "palacsinta", "dessert").await,
            StatusCode::CONFLICT,
            "dish.name_taken",
            &json!("name"),
            &json!({"id": 7, "name": "Palacsinta"}),
            "palacsinta",
        );
        assert_eq!(
            totals(&ctx).await,
            before,
            "a refused create writes nothing"
        );

        // The „Ételek” create keeps the duplicate (DSH-03).
        let body = json!({"name": "Rántott sajt", "course": "main_dish"}).to_string();
        let own = send_raw(
            &server,
            &ctx,
            &Method::POST,
            "/api/admin/dishes",
            Some(&user),
            body,
        )
        .await;
        assert_eq!(own.status_code(), StatusCode::CREATED);
        // Another course, and a name that only a dish in the trash has.
        for (name, course) in [("Pörkölt", "soup"), ("Csirkepaprikás", "main_dish")] {
            let created = create_inline(&server, &ctx, &user, name, course).await;
            assert_eq!(created.status_code(), StatusCode::CREATED, "{name}");
        }
        write(
            &ctx,
            "UPDATE dishes SET deleted_at = '2026-12-12 08:00+00' WHERE id = 2",
        )
        .await;
        let created = create_inline(&server, &ctx, &user, "BABLEVES", "soup").await;
        assert_eq!(created.status_code(), StatusCode::CREATED);
    })
    .await;
}

#[tokio::test]
async fn an_inline_create_refuses_a_body_and_a_field_as_the_dishes_create_does() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let before = totals(&ctx).await;
        for (body, code, field) in [
            ("not JSON".to_owned(), "invalid_body", Value::Null),
            (
                json!({"name": "Leves"}).to_string(),
                "invalid_body",
                Value::Null,
            ),
            (
                json!({"name": "Leves", "course": "soup", "id": 1}).to_string(),
                "invalid_body",
                Value::Null,
            ),
            (
                json!({"name": "   ", "course": "soup"}).to_string(),
                "field_required",
                json!("name"),
            ),
            (
                json!({"name": "Leves", "course": null}).to_string(),
                "field_required",
                json!("course"),
            ),
        ] {
            let response = send_raw(
                &server,
                &ctx,
                &Method::POST,
                PICKER,
                Some(&user),
                body.clone(),
            )
            .await;
            assert_eq!(
                response.status_code(),
                StatusCode::UNPROCESSABLE_ENTITY,
                "{body}"
            );
            let answer = response.json::<Value>();
            assert_eq!(answer["error"], json!(code), "{body}: {answer}");
            assert_eq!(answer["field"], field, "{body}: {answer}");
        }
        let long = json!({"name": "é".repeat(65), "course": "soup"}).to_string();
        let response = send_raw(&server, &ctx, &Method::POST, PICKER, Some(&user), long).await;
        assert_eq!(response.json::<Value>()["error"], json!("field_too_long"));
        assert_eq!(
            totals(&ctx).await,
            before,
            "a refused create writes nothing"
        );
    })
    .await;
}

#[tokio::test]
async fn the_picker_leaves_the_dishes_record_routes_alone() {
    // axum matches the fixed `picker` before the record's `{id}`, and the
    // record routes still answer for an id.
    with_server(|server, ctx| async move {
        insert_menu(&ctx).await;
        let user = editor(&ctx).await;
        let record = send_raw(
            &server,
            &ctx,
            &Method::GET,
            "/api/admin/dishes/3",
            Some(&user),
            String::new(),
        )
        .await;
        assert_eq!(record.status_code(), StatusCode::OK);
        assert_eq!(record.json::<Value>()["name"], json!("Rántott sajt"));
        for method in [Method::PUT, Method::DELETE, Method::PATCH] {
            let response =
                send_raw(&server, &ctx, &method, PICKER, Some(&user), String::new()).await;
            assert_eq!(
                response.status_code(),
                StatusCode::METHOD_NOT_ALLOWED,
                "{method}"
            );
        }
        assert_eq!(count(&ctx, "SELECT count(*) FROM dishes").await, 9);
    })
    .await;
}
