//! `PUT /api/admin/canteen-weeks/{isoYear}/{isoWeek}`, the week save of
//! „Heti étlap” (parity NEW-11, CAN-02, NEW-06; ADR 0007 §4, ADR 0011 §3-§7,
//! ADR 0018 §4.1, §4.4, ADR 0021 §4, ADR 0064 §6).
//!
//! Who may save: `edit canteens` only, which the secretary and admin roles
//! hold; any other account gets `403`, and nobody without a session gets
//! past `401`, before the body is read. What a save answers: the saved week,
//! exactly as `GET` on the same path answers it then, read in the save's
//! transaction. In one transaction it creates a day for a new row, edits a
//! changed one, moves an emptied row's day to the trash through the canteen
//! days' trash step and leaves a row with its stored dishes alone: a
//! revision for each created and changed day, an activity entry for each
//! written day, all sharing the request's id, and nothing for the others.
//! The refusals, each of which writes nothing: `404` for a path that names
//! no week, before the body; `422 invalid_body` for a body that is not the
//! request; a `422` on the first row that breaks a rule, named by its path
//! in the request (a date outside the week's Monday to Friday, a date of an
//! earlier row, a row with one dish or more than three slots, a dish twice
//! in a row, a dish that is missing or in the trash); and `409
//! record_changed` without a field for a week that changed since it was
//! loaded: a loaded day saved, moved to the trash or replaced meanwhile,
//! or a day entered meanwhile on a row that was empty. A row that keeps
//! its loaded day's stored dishes is held to no rule of the dishes, only to
//! its version (research: DECISIONS R73 (D343)): an imported day with one
//! dish, or a day whose dish is in the trash now, does not stop a save of
//! the other weekdays, and the empty row of an imported day without a dish
//! leaves that day alone instead of moving it to the trash (R78 (D359)).
//!
//! Every request carries the admin origin in `Origin`, as the admin UI's
//! does (ADR 0044). Every account, day and dish is invented.

use axum::http::{Method, StatusCode};
use axum_test::{TestResponse, TestServer};
use backend3::{
    controllers::admin::JSON_BODY_LIMIT,
    domain::{
        activity::{Action, Actor},
        authz::{Permission, Role},
        revision::Reason,
    },
    models::{activity_log, canteen_days, revisions, users::Model as User},
};
use chrono::{DateTime, SecondsFormat, TimeDelta};
use loco_rs::app::AppContext;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, QueryOrder, Statement,
};
use serde_json::{Value, json};

use super::admin_authors_write::{assert_envelope, granted, request_id, send_raw, write};
use crate::support::{admin_probe::account_with, with_server};

/// The routes' common path.
const WEEKS: &str = "/api/admin/canteen-weeks";

/// The path of 2026-W53, Monday 2026-12-28 to Friday 2027-01-01, which every
/// test saves.
const W53: &str = "/api/admin/canteen-weeks/2026/53";

/// The single-day form's create route.
const DAYS: &str = "/api/admin/canteen-days";

/// The weekdays of 2026-W53, Monday to Friday.
const DATES: [&str; 5] = [
    "2026-12-28",
    "2026-12-29",
    "2026-12-30",
    "2026-12-31",
    "2027-01-01",
];

/// An account with `edit canteens` as its only grant.
async fn editor(ctx: &AppContext) -> User {
    granted(ctx, "menza@example.test", &[Permission::EditCanteens]).await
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

/// `method path` with `body` as JSON text, as `user`.
async fn call(
    server: &TestServer,
    ctx: &AppContext,
    method: &Method,
    path: &str,
    user: Option<&User>,
    body: &Value,
) -> TestResponse {
    send_raw(server, ctx, method, path, user, body.to_string()).await
}

/// The week of 2026-W53 as `GET` answers it to `user`.
async fn load(server: &TestServer, ctx: &AppContext, user: &User) -> Value {
    let response = send_raw(server, ctx, &Method::GET, W53, Some(user), String::new()).await;
    assert_eq!(response.status_code(), StatusCode::OK);
    response.json::<Value>()
}

/// Creates the canteen day of `date` with `slots` through the single-day
/// form's route as `user`, and returns its id.
async fn create_day(
    server: &TestServer,
    ctx: &AppContext,
    user: &User,
    date: &str,
    slots: [Option<i64>; 3],
) -> i64 {
    let body = json!({"date": date, "dish_ids": slots});
    let response = call(server, ctx, &Method::POST, DAYS, Some(user), &body).await;
    assert_eq!(response.status_code(), StatusCode::CREATED, "{body}");
    response.json::<Value>()["id"].as_i64().expect("an id")
}

/// The day that the loaded week holds on its weekday `index`, as a row of
/// a save states it: its id and version, or `null`.
fn loaded(week: &Value, index: usize) -> Value {
    let day = &week["weekdays"][index]["day"];
    if day.is_null() {
        Value::Null
    } else {
        json!({"id": day["id"], "version": day["version"]})
    }
}

/// A row of a save of the loaded `week`: its weekday `index`, the day that
/// the week held there, and `slots`.
fn row(week: &Value, index: usize, slots: [Option<i64>; 3]) -> Value {
    json!({"date": DATES[index], "loaded": loaded(week, index), "dish_ids": slots})
}

/// A save of all five rows of the loaded `week`, each with its `slots`.
fn save(week: &Value, slots: [[Option<i64>; 3]; 5]) -> Value {
    let days: Vec<Value> = slots
        .into_iter()
        .enumerate()
        .map(|(index, slots)| row(week, index, slots))
        .collect();
    json!({"days": days})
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

/// The number of days, live days, links, revisions and activity entries.
async fn totals(ctx: &AppContext) -> [i64; 5] {
    let mut counts = [0; 5];
    for (total, sql) in counts.iter_mut().zip([
        "SELECT count(*) FROM canteen_days",
        "SELECT count(*) FROM canteen_days WHERE deleted_at IS NULL",
        "SELECT count(*) FROM canteen_day_dishes",
        "SELECT count(*) FROM revisions",
        "SELECT count(*) FROM activity_log",
    ]) {
        *total = count(ctx, sql).await;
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

/// The id of the day that a week answer holds on its weekday `index`.
fn day_id(week: &Value, index: usize) -> i64 {
    week["weekdays"][index]["day"]["id"]
        .as_i64()
        .expect("a day on the weekday")
}

#[tokio::test]
async fn edit_canteens_may_save_a_week_and_nobody_else() {
    // ADR 0007 §2, §4, ADR 0018 §4.8: the secretary and the admin hold
    // `edit canteens`, which covers the week editor; the content roles do
    // not. The guard answers before the body or the path is read.
    with_server(|server, ctx| async move {
        insert_dishes(&ctx).await;
        let empty = save(&Value::Null, [[None; 3]; 5]);
        for (email, roles, extra, saves) in [
            ("titkar@example.test", &[Role::Secretary][..], &[][..], true),
            ("admin@example.test", &[Role::Admin], &[], true),
            (
                "menzahet@example.test",
                &[],
                &[Permission::EditCanteens],
                true,
            ),
            ("iro@example.test", &[Role::Writer], &[], false),
            ("felugyelo@example.test", &[Role::Supervisor], &[], false),
            (
                "esemenyek@example.test",
                &[],
                &[Permission::EditEvents, Permission::ViewLogs],
                false,
            ),
            ("senki@example.test", &[], &[], false),
        ] {
            let user = account_with(&ctx, email, roles, extra, |_| {}).await;
            let response = call(&server, &ctx, &Method::PUT, W53, Some(&user), &empty).await;
            if saves {
                assert_eq!(response.status_code(), StatusCode::OK, "{email}");
                assert_eq!(response.header("cache-control"), "no-store", "{email}");
            } else {
                assert_envelope(
                    &response,
                    StatusCode::FORBIDDEN,
                    "forbidden",
                    &Value::Null,
                    &json!({}),
                    email,
                );
                // Before the path and the body: neither is told apart.
                for (path, body) in [
                    (format!("{WEEKS}/2027/53"), empty.to_string()),
                    (W53.to_owned(), "not JSON".to_owned()),
                ] {
                    let refused =
                        send_raw(&server, &ctx, &Method::PUT, &path, Some(&user), body).await;
                    assert_eq!(refused.status_code(), StatusCode::FORBIDDEN, "{email}");
                }
            }
            let me = send_raw(
                &server,
                &ctx,
                &Method::GET,
                "/api/admin/auth/me",
                Some(&user),
                String::new(),
            )
            .await;
            let offered = if saves {
                json!(["list", "edit"])
            } else {
                Value::Null
            };
            assert_eq!(
                me.json::<Value>()["access"]["canteen_weeks"],
                offered,
                "{email}"
            );
        }
        assert_envelope(
            &call(&server, &ctx, &Method::PUT, W53, None, &empty).await,
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            &Value::Null,
            &json!({}),
            "no session",
        );
        assert_eq!(totals(&ctx).await[0], 0, "nobody wrote a day");
    })
    .await;
}

/// Checks what the save of `a_save_creates_edits_trashes_and_leaves_days_in_one_request`
/// recorded: Monday's next revision and `update` entry, Tuesday's revision 1
/// and `create` entry, Wednesday's `delete` entry without a revision, nothing
/// for Friday, and every entry and revision of the request with its id.
///
/// - `ctx`: the test app's context, whose database the history is read from.
/// - `user`: the editor who saved the week, the actor of every entry.
/// - `id`: the request id of the save's answer.
/// - `[monday, tuesday, wednesday, friday]`: the ids of the days of those
///   weekdays: edited, created, moved to the trash and left alone.
async fn assert_save_history(
    ctx: &AppContext,
    user: &User,
    id: &str,
    [monday, tuesday, wednesday, friday]: [i64; 4],
) {
    let (revisions, entries) = history(ctx, monday).await;
    assert_eq!(revisions.len(), 2);
    assert_eq!(revisions[1].reason(), Ok(Reason::Update));
    assert_eq!(
        revisions[1].snapshot,
        json!({"date": DATES[0], "dish_ids": [10, 11, 12]})
    );
    assert_eq!(revisions[1].request_id.as_deref(), Some(id));
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[1].action(), Ok(Action::Update));
    assert_eq!(entries[1].revision_id, Some(revisions[1].id));
    assert_eq!(
        entries[1]
            .details
            .as_ref()
            .map(|details| &details["changed_fields"]),
        Some(&json!(["dish_ids"]))
    );

    let (revisions, entries) = history(ctx, tuesday).await;
    assert_eq!(revisions.len(), 1);
    assert_eq!(revisions[0].reason(), Ok(Reason::Create));
    assert_eq!(
        revisions[0].snapshot,
        json!({"date": DATES[1], "dish_ids": [11, 13, 14]})
    );
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].action(), Ok(Action::Create));

    let (revisions, entries) = history(ctx, wednesday).await;
    assert_eq!(revisions.len(), 1, "a trash step writes no revision");
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[1].action(), Ok(Action::Delete));
    assert_eq!(entries[1].label.as_deref(), Some(DATES[2]));

    let (revisions, entries) = history(ctx, friday).await;
    assert_eq!((revisions.len(), entries.len()), (1, 1), "Friday unwritten");

    // One entry per written day, each labelled with its date, by the
    // editor and with the request's id: the activity log shows the save
    // as one request.
    let of_request = activity_log::Entity::find()
        .filter(activity_log::Column::RequestId.eq(id))
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the entries");
    let written: Vec<_> = of_request
        .iter()
        .map(|entry| {
            (
                entry.entity_type.as_deref(),
                entry.entity_id,
                entry.action(),
                entry.actor(),
                entry.label.as_deref(),
            )
        })
        .collect();
    // In date order: the trash of Wednesday comes after Tuesday.
    assert_eq!(
        written,
        [
            (
                Some("canteen_days"),
                Some(monday),
                Ok(Action::Update),
                Ok(Actor::User(user.id)),
                Some(DATES[0])
            ),
            (
                Some("canteen_days"),
                Some(tuesday),
                Ok(Action::Create),
                Ok(Actor::User(user.id)),
                Some(DATES[1])
            ),
            (
                Some("canteen_days"),
                Some(wednesday),
                Ok(Action::Delete),
                Ok(Actor::User(user.id)),
                Some(DATES[2])
            ),
        ]
    );
    assert_eq!(
        count(
            ctx,
            &format!("SELECT count(*) FROM revisions WHERE request_id = '{id}'")
        )
        .await,
        2
    );
}

#[tokio::test]
async fn a_save_creates_edits_trashes_and_leaves_days_in_one_request() {
    // ADR 0018 §4.4: one transaction; a created or changed day gets a
    // revision, every written day an entry, a trashed one no revision (ADR
    // 0011 §4), and all of them the request's id.
    with_server(|server, ctx| async move {
        insert_dishes(&ctx).await;
        let user = editor(&ctx).await;
        let monday = create_day(&server, &ctx, &user, DATES[0], [Some(10), Some(11), None]).await;
        let wednesday =
            create_day(&server, &ctx, &user, DATES[2], [Some(13), Some(14), None]).await;
        let friday = create_day(&server, &ctx, &user, DATES[4], [Some(10), Some(12), None]).await;
        let week = load(&server, &ctx, &user).await;
        let friday_version = stored(&ctx, friday).await.updated_at;
        let body = save(
            &week,
            [
                // Monday: a dessert more.
                [Some(10), Some(11), Some(12)],
                // Tuesday, new: two main dishes and a soup between them.
                [Some(11), Some(13), Some(14)],
                // Wednesday, emptied: its day goes to the trash.
                [None, None, None],
                // Thursday stays empty.
                [None, None, None],
                // Friday keeps its dishes, its middle slot left empty.
                [Some(10), None, Some(12)],
            ],
        );
        let response = call(&server, &ctx, &Method::PUT, W53, Some(&user), &body).await;
        assert_eq!(response.status_code(), StatusCode::OK, "{body}");
        assert_eq!(response.header("cache-control"), "no-store");
        let saved = response.json::<Value>();
        // The answer is the week as it is read now.
        assert_eq!(saved, load(&server, &ctx, &user).await);
        let tuesday = day_id(&saved, 1);
        assert_eq!(
            [
                saved["weekdays"][0]["day"]["dish_ids"].clone(),
                saved["weekdays"][1]["day"]["dish_ids"].clone(),
                saved["weekdays"][2]["day"].clone(),
                saved["weekdays"][3]["day"].clone(),
                saved["weekdays"][4]["day"]["dish_ids"].clone(),
            ],
            [
                json!([10, 11, 12]),
                json!([11, 13, 14]),
                Value::Null,
                Value::Null,
                json!([10, 12]),
            ]
        );
        assert_eq!(day_id(&saved, 0), monday);
        assert_ne!(
            saved["weekdays"][0]["day"]["version"],
            week["weekdays"][0]["day"]["version"]
        );
        // Friday was not written: its version and audit columns stay.
        assert_eq!(saved["weekdays"][4]["day"], week["weekdays"][4]["day"]);
        assert_eq!(stored(&ctx, friday).await.updated_at, friday_version);
        // Wednesday is in the trash, by the editor, with its dishes kept.
        let trashed = stored(&ctx, wednesday).await;
        assert!(trashed.deleted_at.is_some());
        assert_eq!(trashed.deleted_by, Some(user.id));
        let created = stored(&ctx, tuesday).await;
        assert_eq!(
            (created.created_by, created.updated_by),
            (Some(user.id), Some(user.id))
        );
        assert_eq!(stored(&ctx, monday).await.updated_by, Some(user.id));

        assert_save_history(
            &ctx,
            &user,
            &request_id(&response),
            [monday, tuesday, wednesday, friday],
        )
        .await;

        // The trashed day can be restored as any other once its date is
        // free (ADR 0011 §3): the week's trash step is the days' own.
        let restore = send_raw(
            &server,
            &ctx,
            &Method::POST,
            &format!("{DAYS}/{wednesday}/restore"),
            Some(&user),
            String::new(),
        )
        .await;
        assert_eq!(restore.status_code(), StatusCode::OK);
        assert_eq!(day_id(&load(&server, &ctx, &user).await, 2), wednesday);
    })
    .await;
}

#[tokio::test]
async fn a_save_of_the_week_as_loaded_writes_nothing() {
    with_server(|server, ctx| async move {
        insert_dishes(&ctx).await;
        let user = editor(&ctx).await;
        create_day(&server, &ctx, &user, DATES[1], [Some(13), Some(11), None]).await;
        let week = load(&server, &ctx, &user).await;
        let before = totals(&ctx).await;
        for body in [
            save(
                &week,
                [
                    [None; 3],
                    [Some(13), Some(11), None],
                    [None; 3],
                    [None; 3],
                    [None; 3],
                ],
            ),
            // Rows that the save leaves out are left as they are.
            json!({"days": []}),
            json!({"days": [row(&week, 3, [None; 3])]}),
        ] {
            let response = call(&server, &ctx, &Method::PUT, W53, Some(&user), &body).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{body}");
            assert_eq!(response.json::<Value>(), week, "{body}");
            assert_eq!(totals(&ctx).await, before, "{body}");
        }
    })
    .await;
}

/// The refusals of the rows that need no database, each a body, the code
/// and the field of its `422`, in the order of the checks: by row, and in a
/// row the date's rules before the dishes'.
fn row_refusals(week: &Value) -> Vec<(Value, &'static str, &'static str)> {
    let two = [Some(10), Some(11), None];
    let dated = |date: &str, slots: [Option<i64>; 3]| json!({"date": date, "loaded": null, "dish_ids": slots});
    let outside = "canteen.date_outside_week";
    vec![
        // ADR 0018 §4.4: Monday to Friday of the path's week only. The
        // weekend's days are the single-day form's (§4.2).
        (
            json!({"days": [row(week, 0, two), dated("2027-01-02", two)]}),
            outside,
            "days.1.date",
        ),
        (
            json!({"days": [dated("2027-01-03", [None; 3])]}),
            outside,
            "days.0.date",
        ),
        (
            json!({"days": [dated("2026-12-25", two)]}),
            outside,
            "days.0.date",
        ),
        (
            json!({"days": [dated("2027-01-04", two)]}),
            outside,
            "days.0.date",
        ),
        // At most once: the later row is refused.
        (
            json!({"days": [row(week, 1, two), row(week, 3, [None; 3]), dated(DATES[1], two)]}),
            "canteen.date_repeated",
            "days.2.date",
        ),
        // 2 or 3 dishes per non-empty row, in at most three slots.
        (
            save(
                week,
                [two, [None, Some(12), None], [None; 3], [None; 3], [None; 3]],
            ),
            "canteen.dish_count",
            "days.1.dish_ids",
        ),
        (
            json!({"days": [
                {"date": DATES[4], "loaded": null, "dish_ids": [10, 11, 12, 13]},
            ]}),
            "canteen.dish_count",
            "days.0.dish_ids",
        ),
        // A dish twice in one row: at the later slot.
        (
            json!({"days": [row(week, 2, [Some(12), Some(10), Some(12)])]}),
            "canteen.dish_repeated",
            "days.0.dish_ids.2",
        ),
        // The first refused row wins, whatever a later one breaks.
        (
            json!({"days": [
                row(week, 3, [Some(10), None, None]),
                dated("2027-01-02", two),
            ]}),
            "canteen.dish_count",
            "days.0.dish_ids",
        ),
    ]
}

#[tokio::test]
async fn a_row_that_breaks_a_rule_refuses_the_whole_save_at_its_path() {
    with_server(|server, ctx| async move {
        insert_dishes(&ctx).await;
        let user = editor(&ctx).await;
        create_day(&server, &ctx, &user, DATES[0], [Some(10), Some(11), None]).await;
        let week = load(&server, &ctx, &user).await;
        let before = totals(&ctx).await;
        for (body, code, field) in row_refusals(&week) {
            let response = call(&server, &ctx, &Method::PUT, W53, Some(&user), &body).await;
            assert_envelope(
                &response,
                StatusCode::UNPROCESSABLE_ENTITY,
                code,
                &json!(field),
                &json!({}),
                &body.to_string(),
            );
            assert_eq!(totals(&ctx).await, before, "{body}");
        }
        assert_eq!(load(&server, &ctx, &user).await, week);
    })
    .await;
}

#[tokio::test]
async fn a_dish_that_is_not_live_refuses_the_save_at_its_slot() {
    // ADR 0018 §4.4: 2 or 3 live dishes on a row that the save writes; a
    // dish in the trash or missing is refused at its slot, one that the day
    // had already included, after every rule of the rows. A row that keeps
    // its stored dishes is not asked about (research: DECISIONS R73 (D343)),
    // which `rows_that_keep_their_stored_dishes_are_held_to_no_dish_rule`
    // shows.
    with_server(|server, ctx| async move {
        insert_dishes(&ctx).await;
        let user = editor(&ctx).await;
        let monday = create_day(&server, &ctx, &user, DATES[0], [Some(10), Some(14), None]).await;
        let week = load(&server, &ctx, &user).await;
        // The day's dish goes to the trash after the day was saved.
        write(
            &ctx,
            "UPDATE dishes SET deleted_at = CURRENT_TIMESTAMP WHERE id = 14",
        )
        .await;
        let before = totals(&ctx).await;
        for (body, field) in [
            (
                json!({"days": [row(&week, 1, [Some(10), Some(15), None])]}),
                "days.0.dish_ids.1",
            ),
            (
                json!({"days": [row(&week, 3, [None, Some(11), Some(999)])]}),
                "days.0.dish_ids.2",
            ),
            // Monday's dishes in another order: a change, so the dish that
            // is in the trash now stops it at its new slot.
            (
                save(
                    &week,
                    [
                        [Some(14), Some(10), None],
                        [Some(12), Some(13), None],
                        [None; 3],
                        [None; 3],
                        [None; 3],
                    ],
                ),
                "days.0.dish_ids.0",
            ),
            // By the request's order, not by the date.
            (
                json!({"days": [
                    row(&week, 4, [Some(10), Some(999), None]),
                    row(&week, 2, [Some(15), Some(11), None]),
                ]}),
                "days.0.dish_ids.1",
            ),
        ] {
            let response = call(&server, &ctx, &Method::PUT, W53, Some(&user), &body).await;
            assert_envelope(
                &response,
                StatusCode::UNPROCESSABLE_ENTITY,
                "field_unavailable_record",
                &json!(field),
                &json!({}),
                &body.to_string(),
            );
            assert_eq!(totals(&ctx).await, before, "{body}");
        }
        assert_eq!(day_id(&load(&server, &ctx, &user).await, 0), monday);
    })
    .await;
}

/// `version`, an RFC 3339 instant as the week view sends it, one
/// microsecond later: a version that no stored day has, but by the least
/// step that PostgreSQL's `timestamptz` keeps.
fn off_by_a_microsecond(version: &str) -> String {
    let instant = DateTime::parse_from_rfc3339(version).expect("an RFC 3339 version");
    (instant.to_utc() + TimeDelta::microseconds(1)).to_rfc3339_opts(SecondsFormat::Micros, true)
}

/// Checks that `response` is the refusal of a week that changed since it was
/// loaded: `409 record_changed` without a field (ADR 0064 §6).
///
/// - `response`: the answer of the save.
/// - `case`: what the save tried, for the failure message.
fn assert_week_changed(response: &TestResponse, case: &str) {
    assert_envelope(
        response,
        StatusCode::CONFLICT,
        "record_changed",
        &Value::Null,
        &json!({}),
        case,
    );
}

/// Whether the description of the `409` of `response` names `date`, the
/// row that the save found changed.
fn names_date(response: &TestResponse, date: &str) -> bool {
    response.json::<Value>()["description"]
        .as_str()
        .is_some_and(|text| text.contains(date))
}

#[tokio::test]
async fn a_loaded_day_saved_or_trashed_meanwhile_refuses_the_whole_save() {
    // ADR 0018 §4.4, ADR 0064 §6: every row that had a day at load must
    // still carry its version, the rows that the save leaves included, or
    // the whole save is `409 record_changed`, without a field, and nothing
    // of it is written.
    with_server(|server, ctx| async move {
        insert_dishes(&ctx).await;
        let user = editor(&ctx).await;
        let monday = create_day(&server, &ctx, &user, DATES[0], [Some(10), Some(11), None]).await;
        let thursday = create_day(&server, &ctx, &user, DATES[3], [Some(13), Some(14), None]).await;
        let week = load(&server, &ctx, &user).await;
        // The editor's save: a new Tuesday, the rest as loaded.
        let slots = [
            [Some(10), Some(11), None],
            [Some(12), Some(13), None],
            [None; 3],
            [Some(13), Some(14), None],
            [None; 3],
        ];

        // Monday saved again by another editor, on its own form.
        let other = call(
            &server,
            &ctx,
            &Method::PUT,
            &format!("{DAYS}/{monday}"),
            Some(&user),
            &json!({
                "date": DATES[0],
                "dish_ids": [11, 10, null],
                "version": week["weekdays"][0]["day"]["version"],
            }),
        )
        .await;
        assert_eq!(other.status_code(), StatusCode::OK);
        let before = totals(&ctx).await;
        let response = call(
            &server,
            &ctx,
            &Method::PUT,
            W53,
            Some(&user),
            &save(&week, slots),
        )
        .await;
        assert_week_changed(&response, "a loaded day saved again");
        assert!(
            names_date(&response, DATES[0]),
            "the description names the date"
        );
        assert_eq!(totals(&ctx).await, before);

        // Reloaded, the same save goes through.
        let week = load(&server, &ctx, &user).await;
        let response = call(
            &server,
            &ctx,
            &Method::PUT,
            W53,
            Some(&user),
            &save(&week, slots),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let week = response.json::<Value>();

        // Thursday moved to the trash meanwhile: it is no longer live.
        let delete = send_raw(
            &server,
            &ctx,
            &Method::DELETE,
            &format!("{DAYS}/{thursday}"),
            Some(&user),
            String::new(),
        )
        .await;
        assert_eq!(delete.status_code(), StatusCode::OK);
        let before = totals(&ctx).await;
        let stale = save(
            &week,
            [
                [Some(10), Some(11), None],
                [Some(12), Some(13), None],
                [None; 3],
                [Some(13), Some(10), None],
                [None; 3],
            ],
        );
        let response = call(&server, &ctx, &Method::PUT, W53, Some(&user), &stale).await;
        assert_week_changed(&response, "a loaded day in the trash");
        assert_eq!(totals(&ctx).await, before);
        // Even an emptied row: the day it would trash is not the one loaded.
        let emptied = json!({"days": [row(&week, 3, [None; 3])]});
        let response = call(&server, &ctx, &Method::PUT, W53, Some(&user), &emptied).await;
        assert_week_changed(&response, "an emptied row whose day is in the trash");
        assert_eq!(totals(&ctx).await, before);
    })
    .await;
}

#[tokio::test]
async fn a_day_entered_meanwhile_or_another_loaded_day_refuses_the_whole_save() {
    // ADR 0018 §4.4: a row that was empty at load and a row whose loaded
    // day is not the stored one are refused like a changed day.
    with_server(|server, ctx| async move {
        insert_dishes(&ctx).await;
        let user = editor(&ctx).await;
        let monday = create_day(&server, &ctx, &user, DATES[0], [Some(10), Some(11), None]).await;
        let tuesday = create_day(&server, &ctx, &user, DATES[1], [Some(12), Some(13), None]).await;

        // A day entered meanwhile on a row that was empty at load: the
        // one-live-day index refuses the create in the save.
        let week = load(&server, &ctx, &user).await;
        create_day(&server, &ctx, &user, DATES[4], [Some(13), Some(11), None]).await;
        let before = totals(&ctx).await;
        let late = json!({"days": [
            row(&week, 2, [Some(10), Some(12), None]),
            row(&week, 4, [Some(10), Some(11), None]),
        ]});
        let response = call(&server, &ctx, &Method::PUT, W53, Some(&user), &late).await;
        assert_week_changed(&response, "a day entered on an empty row");
        assert!(
            names_date(&response, DATES[4]),
            "the description names the date"
        );
        // Wednesday's create, before Friday's in date order, rolled back.
        assert_eq!(totals(&ctx).await, before);

        // A version that is not the stored one, by a microsecond, and an id
        // that is another day's or none's.
        let week = load(&server, &ctx, &user).await;
        let monday_version = week["weekdays"][0]["day"]["version"]
            .as_str()
            .expect("a version")
            .to_owned();
        let off_by_a_microsecond = off_by_a_microsecond(&monday_version);
        for loaded in [
            json!({"id": monday, "version": "2026-12-11T08:00:00Z"}),
            json!({"id": monday, "version": off_by_a_microsecond}),
            json!({"id": tuesday, "version": monday_version}),
            json!({"id": 2_147_483_647, "version": monday_version}),
        ] {
            let body = json!({"days": [
                {"date": DATES[0], "loaded": loaded, "dish_ids": [10, 11, null]},
            ]});
            let response = call(&server, &ctx, &Method::PUT, W53, Some(&user), &body).await;
            assert_week_changed(&response, &body.to_string());
        }
        // A row that leaves out its loaded day is taken for an empty row:
        // its create meets the stored day.
        let body = json!({"days": [
            {"date": DATES[0], "loaded": null, "dish_ids": [12, 13, null]},
        ]});
        let response = call(&server, &ctx, &Method::PUT, W53, Some(&user), &body).await;
        assert_week_changed(&response, "a row without its loaded day");
        assert_eq!(load(&server, &ctx, &user).await, week);
    })
    .await;
}

/// Writes the imported day 40 of Wednesday 2026-12-30 without a dish, as the
/// legacy import keeps the one such D7 day (data-migration.md §8): straight
/// into the table, with no revision and no activity entry of its own.
async fn insert_legacy_day_without_a_dish(ctx: &AppContext) {
    write(
        ctx,
        "INSERT INTO canteen_days (id, date) VALUES (40, '2026-12-29 23:00:00+00')",
    )
    .await;
}

/// Writes the imported day 40 of [`insert_legacy_day_without_a_dish`] with
/// one dish, 11, as the import keeps the other D7 days.
async fn insert_legacy_day(ctx: &AppContext) {
    insert_legacy_day_without_a_dish(ctx).await;
    write(
        ctx,
        "INSERT INTO canteen_day_dishes (canteen_day_id, dish_id, position) VALUES (40, 11, 0)",
    )
    .await;
}

#[tokio::test]
async fn a_week_with_an_untouched_legacy_day_of_one_dish_saves_another_weekday() {
    // research: DECISIONS R73 (D343), R66 (D305), data-migration.md §8
    // (D7): the imported day keeps its one dish while the save writes
    // another weekday; it is not written, so it gets no revision, no entry
    // and no new version.
    with_server(|server, ctx| async move {
        insert_dishes(&ctx).await;
        insert_legacy_day(&ctx).await;
        let user = editor(&ctx).await;
        let week = load(&server, &ctx, &user).await;
        assert_eq!(day_id(&week, 2), 40);
        assert_eq!(week["weekdays"][2]["day"]["dish_ids"], json!([11]));
        let legacy_version = stored(&ctx, 40).await.updated_at;
        // The admin sends every row: the legacy Wednesday as loaded, and a
        // new Monday.
        let body = save(
            &week,
            [
                [Some(10), Some(14), None],
                [None; 3],
                [Some(11), None, None],
                [None; 3],
                [None; 3],
            ],
        );
        let response = call(&server, &ctx, &Method::PUT, W53, Some(&user), &body).await;
        assert_eq!(response.status_code(), StatusCode::OK, "{body}");
        let saved = response.json::<Value>();
        assert_eq!(saved, load(&server, &ctx, &user).await);
        assert_eq!(saved["weekdays"][0]["day"]["dish_ids"], json!([10, 14]));
        assert_eq!(saved["weekdays"][2]["day"], week["weekdays"][2]["day"]);
        assert_eq!(stored(&ctx, 40).await.updated_at, legacy_version);
        let (revisions, entries) = history(&ctx, 40).await;
        assert!(
            revisions.is_empty() && entries.is_empty(),
            "the legacy day was not written: {revisions:?} {entries:?}"
        );
        // Monday's create is the save's one write.
        let (revisions, entries) = history(&ctx, day_id(&saved, 0)).await;
        assert_eq!((revisions.len(), entries.len()), (1, 1));
        assert_eq!(entries[0].action(), Ok(Action::Create));

        // Its one dish in another slot is still that dish: the day stores no
        // empty slot. A save of it alone writes nothing.
        let before = totals(&ctx).await;
        let body = json!({"days": [row(&saved, 2, [None, None, Some(11)])]});
        let response = call(&server, &ctx, &Method::PUT, W53, Some(&user), &body).await;
        assert_eq!(response.status_code(), StatusCode::OK, "{body}");
        assert_eq!(response.json::<Value>(), saved);
        assert_eq!(totals(&ctx).await, before);
    })
    .await;
}

#[tokio::test]
async fn a_legacy_day_with_one_dish_meets_the_rule_when_its_row_changes() {
    // research: DECISIONS R73 (D343), R66 (D305): a row that changes the
    // imported day must meet the rule, as the day's next save at its
    // single-day form would; the refusal names the row, after the version
    // check; an emptied row may still take the day to the trash.
    with_server(|server, ctx| async move {
        insert_dishes(&ctx).await;
        insert_legacy_day(&ctx).await;
        let user = editor(&ctx).await;
        let week = load(&server, &ctx, &user).await;
        let before = totals(&ctx).await;
        for (body, field) in [
            // Another single dish.
            (
                json!({"days": [row(&week, 2, [Some(13), None, None])]}),
                "days.0.dish_ids",
            ),
            // Named by its row in the request, after a valid new Monday.
            (
                json!({"days": [
                    row(&week, 0, [Some(10), Some(11), None]),
                    row(&week, 2, [None, Some(12), None]),
                ]}),
                "days.1.dish_ids",
            ),
        ] {
            let response = call(&server, &ctx, &Method::PUT, W53, Some(&user), &body).await;
            assert_envelope(
                &response,
                StatusCode::UNPROCESSABLE_ENTITY,
                "canteen.dish_count",
                &json!(field),
                &json!({}),
                &body.to_string(),
            );
            assert_eq!(totals(&ctx).await, before, "{body}");
        }
        // Its single dish is judged only once the stored day is read, so a
        // later row that breaks a rule of the check is named first.
        let changed = row(&week, 2, [Some(13), None, None]);
        for (body, code, field) in [
            (
                json!({"days": [
                    changed,
                    {"date": "2027-01-02", "loaded": null, "dish_ids": [10, 11, null]},
                ]}),
                "canteen.date_outside_week",
                "days.1.date",
            ),
            (
                json!({"days": [changed, row(&week, 0, [Some(10), None, None])]}),
                "canteen.dish_count",
                "days.1.dish_ids",
            ),
        ] {
            let response = call(&server, &ctx, &Method::PUT, W53, Some(&user), &body).await;
            assert_envelope(
                &response,
                StatusCode::UNPROCESSABLE_ENTITY,
                code,
                &json!(field),
                &json!({}),
                &body.to_string(),
            );
            assert_eq!(totals(&ctx).await, before, "{body}");
        }
        // A version that is not the stored one refuses the whole save first,
        // also for the row that keeps its one dish and for one that changes
        // it to another single dish.
        for (slots, case) in [
            (
                [Some(11), None, None],
                "the legacy day kept at another version",
            ),
            (
                [Some(13), None, None],
                "the legacy day changed at another version",
            ),
        ] {
            let mut stale = row(&week, 2, slots);
            stale["loaded"]["version"] = json!("2026-12-11T08:00:00Z");
            let response = call(
                &server,
                &ctx,
                &Method::PUT,
                W53,
                Some(&user),
                &json!({"days": [stale]}),
            )
            .await;
            assert_week_changed(&response, case);
            assert_eq!(totals(&ctx).await, before, "{case}");
        }
        // With a second dish it is an edit, with the day's first revision
        // from the admin.
        let body = json!({"days": [row(&week, 2, [Some(11), Some(13), None])]});
        let response = call(&server, &ctx, &Method::PUT, W53, Some(&user), &body).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let saved = response.json::<Value>();
        assert_eq!(saved["weekdays"][2]["day"]["dish_ids"], json!([11, 13]));
        let (revisions, entries) = history(&ctx, 40).await;
        assert_eq!((revisions.len(), entries.len()), (1, 1));
        assert_eq!(entries[0].action(), Ok(Action::Update));
        // Emptied, the day goes to the trash as any other.
        let body = json!({"days": [row(&saved, 2, [None; 3])]});
        let response = call(&server, &ctx, &Method::PUT, W53, Some(&user), &body).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert!(stored(&ctx, 40).await.deleted_at.is_some());
    })
    .await;
}

#[tokio::test]
async fn a_week_with_an_untouched_legacy_day_without_a_dish_leaves_that_day_alone() {
    // research: DECISIONS R78 (D359), data-migration.md §8 (D7): the row of
    // the imported day without a dish was loaded with every slot empty, so
    // the save of another weekday does not take it for an emptied row: the
    // day is not written and does not go to the trash.
    with_server(|server, ctx| async move {
        insert_dishes(&ctx).await;
        insert_legacy_day_without_a_dish(&ctx).await;
        let user = editor(&ctx).await;
        let week = load(&server, &ctx, &user).await;
        assert_eq!(day_id(&week, 2), 40);
        assert_eq!(week["weekdays"][2]["day"]["dish_ids"], json!([]));
        let legacy_version = stored(&ctx, 40).await.updated_at;
        let body = save(
            &week,
            [
                [Some(10), Some(14), None],
                [None; 3],
                [None; 3],
                [None; 3],
                [None; 3],
            ],
        );
        let response = call(&server, &ctx, &Method::PUT, W53, Some(&user), &body).await;
        assert_eq!(response.status_code(), StatusCode::OK, "{body}");
        let saved = response.json::<Value>();
        assert_eq!(saved, load(&server, &ctx, &user).await);
        assert_eq!(saved["weekdays"][0]["day"]["dish_ids"], json!([10, 14]));
        assert_eq!(saved["weekdays"][2]["day"], week["weekdays"][2]["day"]);
        let day = stored(&ctx, 40).await;
        assert_eq!((day.deleted_at, day.updated_at), (None, legacy_version));
        let (revisions, entries) = history(&ctx, 40).await;
        assert!(
            revisions.is_empty() && entries.is_empty(),
            "the legacy day was not written: {revisions:?} {entries:?}"
        );
        // Monday's create is the save's one write.
        let (revisions, entries) = history(&ctx, day_id(&saved, 0)).await;
        assert_eq!((revisions.len(), entries.len()), (1, 1));
        assert_eq!(entries[0].action(), Ok(Action::Create));

        // A save of its row alone writes nothing, also as an empty list.
        let before = totals(&ctx).await;
        let mut listed = row(&saved, 2, [None; 3]);
        listed["dish_ids"] = json!([]);
        for body in [
            json!({"days": [row(&saved, 2, [None; 3])]}),
            json!({"days": [listed]}),
        ] {
            let response = call(&server, &ctx, &Method::PUT, W53, Some(&user), &body).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{body}");
            assert_eq!(response.json::<Value>(), saved);
            assert_eq!(totals(&ctx).await, before);
        }

        // It is still held to its version, which refuses the whole save.
        let mut stale = row(&saved, 2, [None; 3]);
        stale["loaded"]["version"] = json!("2026-12-11T08:00:00Z");
        let body = json!({"days": [row(&saved, 1, [Some(12), Some(13), None]), stale]});
        let response = call(&server, &ctx, &Method::PUT, W53, Some(&user), &body).await;
        assert_week_changed(&response, "the untouched day at another version");
        assert!(
            names_date(&response, DATES[2]),
            "the description names Wednesday"
        );
        assert_eq!(totals(&ctx).await, before);
    })
    .await;
}

#[tokio::test]
async fn a_legacy_day_without_a_dish_is_a_changed_row_once_dishes_are_entered() {
    // research: DECISIONS R78 (D359), R73 (D343): a filled row meets the
    // single-day form's rule and edits the imported day, which a later save
    // that empties the row moves to the trash like any other.
    with_server(|server, ctx| async move {
        insert_dishes(&ctx).await;
        insert_legacy_day_without_a_dish(&ctx).await;
        let user = editor(&ctx).await;
        let week = load(&server, &ctx, &user).await;
        let before = totals(&ctx).await;
        for (slots, code, field) in [
            (
                [Some(11), None, None],
                "canteen.dish_count",
                "days.0.dish_ids",
            ),
            // Dish 15 is in the trash.
            (
                [Some(10), Some(15), None],
                "field_unavailable_record",
                "days.0.dish_ids.1",
            ),
        ] {
            let body = json!({"days": [row(&week, 2, slots)]});
            let response = call(&server, &ctx, &Method::PUT, W53, Some(&user), &body).await;
            assert_envelope(
                &response,
                StatusCode::UNPROCESSABLE_ENTITY,
                code,
                &json!(field),
                &json!({}),
                &body.to_string(),
            );
            assert_eq!(totals(&ctx).await, before, "{body}");
        }
        let body = json!({"days": [row(&week, 2, [Some(10), Some(11), None])]});
        let response = call(&server, &ctx, &Method::PUT, W53, Some(&user), &body).await;
        assert_eq!(response.status_code(), StatusCode::OK, "{body}");
        let saved = response.json::<Value>();
        assert_eq!(day_id(&saved, 2), 40);
        assert_eq!(saved["weekdays"][2]["day"]["dish_ids"], json!([10, 11]));
        let (revisions, entries) = history(&ctx, 40).await;
        assert_eq!((revisions.len(), entries.len()), (1, 1));
        assert_eq!(entries[0].action(), Ok(Action::Update));
        // Emptied now, the row had dishes at load, so the day goes to the
        // trash.
        let body = json!({"days": [row(&saved, 2, [None; 3])]});
        let response = call(&server, &ctx, &Method::PUT, W53, Some(&user), &body).await;
        assert_eq!(response.status_code(), StatusCode::OK, "{body}");
        assert_eq!(response.json::<Value>()["weekdays"][2]["day"], Value::Null);
        assert!(stored(&ctx, 40).await.deleted_at.is_some());
    })
    .await;
}

#[tokio::test]
async fn rows_that_keep_their_stored_dishes_are_held_to_no_dish_rule() {
    // research: DECISIONS R73 (D343): a dish that went to the trash after
    // its day was saved stops only a save that writes the day; the day is
    // still held to its version. That such a row still asks for the days'
    // `edit` is `CheckedRow::day_action`'s, which `domain::canteen::week_save`
    // tests: the route's permission and the days' are the same one today.
    with_server(|server, ctx| async move {
        insert_dishes(&ctx).await;
        let user = editor(&ctx).await;
        let monday = create_day(&server, &ctx, &user, DATES[0], [Some(10), Some(14), None]).await;
        let week = load(&server, &ctx, &user).await;
        write(
            &ctx,
            "UPDATE dishes SET deleted_at = CURRENT_TIMESTAMP WHERE id = 14",
        )
        .await;
        let monday_version = stored(&ctx, monday).await.updated_at;
        let body = save(
            &week,
            [
                [Some(10), Some(14), None],
                [Some(12), Some(13), None],
                [None; 3],
                [None; 3],
                [None; 3],
            ],
        );
        let response = call(&server, &ctx, &Method::PUT, W53, Some(&user), &body).await;
        assert_eq!(response.status_code(), StatusCode::OK, "{body}");
        let saved = response.json::<Value>();
        assert_eq!(saved["weekdays"][0]["day"], week["weekdays"][0]["day"]);
        assert_eq!(saved["weekdays"][1]["day"]["dish_ids"], json!([12, 13]));
        assert_eq!(stored(&ctx, monday).await.updated_at, monday_version);
        let (revisions, entries) = history(&ctx, monday).await;
        assert_eq!((revisions.len(), entries.len()), (1, 1), "the create only");

        // Still held to its version: the row as kept, but stating a version
        // that is not the stored one, refuses the whole save.
        let before = totals(&ctx).await;
        let mut stale = row(&saved, 0, [Some(10), Some(14), None]);
        let version = saved["weekdays"][0]["day"]["version"]
            .as_str()
            .expect("a version");
        stale["loaded"]["version"] = json!(off_by_a_microsecond(version));
        let body = json!({"days": [stale, row(&saved, 2, [Some(12), Some(13), None])]});
        let response = call(&server, &ctx, &Method::PUT, W53, Some(&user), &body).await;
        assert_week_changed(&response, "a kept row at another version");
        assert!(
            names_date(&response, DATES[0]),
            "the description names Monday"
        );
        assert_eq!(totals(&ctx).await, before);
        // At its version, a save of that row alone writes nothing.
        let body = json!({"days": [row(&saved, 0, [Some(10), Some(14), None])]});
        let response = call(&server, &ctx, &Method::PUT, W53, Some(&user), &body).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.json::<Value>(), saved);
        assert_eq!(totals(&ctx).await, before);
    })
    .await;
}

#[tokio::test]
async fn a_path_or_body_that_is_not_a_week_save_is_refused_before_anything_is_read() {
    // Recipe 11 step 4: a path that names no week is `404 not_found`,
    // before the body; recipe 12: a body that is not the request is `422
    // invalid_body`, and one over the admin API's 4 MiB JSON limit `413
    // body_too_large`.
    with_server(|server, ctx| async move {
        insert_dishes(&ctx).await;
        let user = editor(&ctx).await;
        let week = load(&server, &ctx, &user).await;
        let valid = save(&week, [[None; 3]; 5]).to_string();
        let before = totals(&ctx).await;
        for path in ["2027/53", "2099/53", "2026/0", "abc/1"] {
            for body in [valid.clone(), "not JSON".to_owned()] {
                let response = send_raw(
                    &server,
                    &ctx,
                    &Method::PUT,
                    &format!("{WEEKS}/{path}"),
                    Some(&user),
                    body,
                )
                .await;
                assert_envelope(
                    &response,
                    StatusCode::NOT_FOUND,
                    "not_found",
                    &Value::Null,
                    &json!({}),
                    path,
                );
            }
        }
        for body in [
            "not JSON",
            "[]",
            "{}",
            r#"{"days": null}"#,
            r#"{"days": [], "version": "2026-12-11T08:00:00Z"}"#,
            r#"{"days": [{"date": "2026-12-28", "dish_ids": [10, 11]}]}"#,
            r#"{"days": [{"date": "2026-12-28", "loaded": null}]}"#,
            r#"{"days": [{"date": "2026. 12. 28.", "loaded": null, "dish_ids": []}]}"#,
            r#"{"days": [{"date": "2026-12-28", "loaded": {"id": 1}, "dish_ids": []}]}"#,
            r#"{"days": [{"date": "2026-12-28", "loaded": null, "dish_ids": ["10"]}]}"#,
        ] {
            let response = send_raw(
                &server,
                &ctx,
                &Method::PUT,
                W53,
                Some(&user),
                body.to_owned(),
            )
            .await;
            assert_eq!(
                response.status_code(),
                StatusCode::UNPROCESSABLE_ENTITY,
                "{body}"
            );
            assert_eq!(
                response.json::<Value>()["error"],
                json!("invalid_body"),
                "{body}"
            );
        }
        // A valid start padded with white space to one byte over the limit:
        // the limit refuses it before serde reads it.
        let head = r#"{"days":[]"#;
        let oversized = format!("{head}{}}}", " ".repeat(JSON_BODY_LIMIT - head.len()));
        assert_eq!(oversized.len(), JSON_BODY_LIMIT + 1);
        let response = send_raw(&server, &ctx, &Method::PUT, W53, Some(&user), oversized).await;
        assert_envelope(
            &response,
            StatusCode::PAYLOAD_TOO_LARGE,
            "body_too_large",
            &Value::Null,
            &json!({}),
            "oversized",
        );
        assert_eq!(totals(&ctx).await, before, "a refused save writes nothing");
    })
    .await;
}
