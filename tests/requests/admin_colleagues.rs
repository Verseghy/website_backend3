//! `GET /api/admin/colleagues` and `GET /api/admin/colleagues/{id}` (parity
//! COL-01, COL-06, SHR-02 to SHR-04; ADR 0007 §4, ADR 0015 §3, ADR 0020 §3
//! and §4).
//!
//! Who may read: `edit colleagues`, the secretary's permission; nobody else
//! (`403`), and nobody without a session (`401`). What the list answers:
//! live colleagues only, by name in the Hungarian alphabet with a leading
//! `Dr. ` left out, as `{data, total}`, searched by name and jobs, with the
//! image as a root-relative `/storage` address and the category by its name.
//! The record route answers a live colleague, and `404` for anything else.
//! Each answered colleague carries its version (ADR 0064), which
//! `admin_stale_save.rs` compares with the stored one. The create and the
//! edit are `admin_colleagues_write.rs`'s, and the trash is
//! `admin_colleagues_trash.rs`'s; every other method of the two paths is
//! `405`. Every account and colleague is invented.

use axum::http::{Method, StatusCode, header::COOKIE};
use axum_test::{TestResponse, TestServer};
use backend3::{
    domain::{
        authz::{Permission, Role},
        session::SessionScope,
        session_cookie::SESSION_COOKIE_NAME,
    },
    models::users::Model as User,
};
use loco_rs::app::AppContext;
use sea_orm::ConnectionTrait;
use serde_json::{Value, json};

use crate::support::{
    ADMIN_ORIGIN,
    admin_probe::{account_with, session_token},
    stale_save::unversioned,
    with_server,
};

/// The list route.
const LIST: &str = "/api/admin/colleagues";

/// `GET path` with a full session of `user`, or without a session.
async fn get(
    server: &TestServer,
    ctx: &AppContext,
    path: &str,
    user: Option<&User>,
) -> TestResponse {
    let request = server.get(path);
    match user {
        Some(user) => {
            let token = session_token(ctx, user, SessionScope::Admin);
            request
                .add_header(COOKIE, format!("{SESSION_COOKIE_NAME}={token}"))
                .await
        }
        None => request.await,
    }
}

/// Runs `sql`, which writes the test's colleagues.
async fn write(ctx: &AppContext, sql: &str) {
    ctx.db
        .execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// An account with `edit colleagues` as its only grant.
async fn secretary(ctx: &AppContext) -> User {
    account_with(
        ctx,
        "munkatarsak@example.test",
        &[],
        &[Permission::EditColleagues],
        |_| {},
    )
    .await
}

/// Asserts a `200` list answer with `ids` in order and `total`, `no-store`.
fn assert_page(response: &TestResponse, ids: &[i64], total: u64, case: &str) {
    assert_eq!(response.status_code(), StatusCode::OK, "{case}");
    assert_eq!(response.header("cache-control"), "no-store", "{case}");
    let body = response.json::<Value>();
    let answered: Vec<i64> = body["data"]
        .as_array()
        .expect("data is a list")
        .iter()
        .map(|row| row["id"].as_i64().expect("an id"))
        .collect();
    assert_eq!(answered, ids, "{case}");
    assert_eq!(body["total"], json!(total), "{case}");
}

/// Asserts the admin error envelope of `code` on `field`, `no-store`.
fn assert_envelope(response: &TestResponse, status: StatusCode, code: &str, field: &Value) {
    assert_eq!(response.status_code(), status, "{code}");
    assert_eq!(response.header("cache-control"), "no-store", "{code}");
    let body = response.json::<Value>();
    assert_eq!(body["error"], json!(code), "{body}");
    assert_eq!(&body["field"], field, "{body}");
}

#[tokio::test]
async fn edit_colleagues_may_read_colleagues_and_nobody_else() {
    // ADR 0007 §2, §4: the secretary and the admin hold `edit colleagues`;
    // the content roles do not. The permanent delete is the `admin` role's
    // alone (ADR 0011 §6).
    with_server(|server, ctx| async move {
        write(
            &ctx,
            "INSERT INTO colleagues (id, name, category) VALUES (1, 'Alma Próba', 1)",
        )
        .await;
        let paths = [LIST.to_owned(), format!("{LIST}/1")];
        for (email, roles, extra, reads) in [
            ("titkar@example.test", &[Role::Secretary][..], &[][..], true),
            ("admin@example.test", &[Role::Admin], &[], true),
            (
                "munkatars@example.test",
                &[],
                &[Permission::EditColleagues],
                true,
            ),
            ("iro@example.test", &[Role::Writer], &[], false),
            ("felugyelo@example.test", &[Role::Supervisor], &[], false),
            (
                "felhasznalok@example.test",
                &[],
                &[Permission::EditUsers, Permission::EditEvents],
                false,
            ),
            ("senki@example.test", &[], &[], false),
        ] {
            let user = account_with(&ctx, email, roles, extra, |_| {}).await;
            for path in &paths {
                let response = get(&server, &ctx, path, Some(&user)).await;
                if reads {
                    assert_eq!(response.status_code(), StatusCode::OK, "{email} {path}");
                } else {
                    // Never `[]` and never a 404 (ADR 0007 §5).
                    assert_envelope(&response, StatusCode::FORBIDDEN, "forbidden", &Value::Null);
                }
            }
            let me = get(&server, &ctx, "/api/admin/auth/me", Some(&user)).await;
            let offered = if !reads {
                Value::Null
            } else if roles.contains(&Role::Admin) {
                json!([
                    "list", "show", "create", "edit", "delete", "restore", "purge", "history"
                ])
            } else {
                json!([
                    "list", "show", "create", "edit", "delete", "restore", "history"
                ])
            };
            assert_eq!(
                me.json::<Value>()["access"]["colleagues"],
                offered,
                "{email}"
            );
        }
        for path in &paths {
            assert_envelope(
                &get(&server, &ctx, path, None).await,
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                &Value::Null,
            );
        }
    })
    .await;
}

#[tokio::test]
async fn the_list_answers_live_colleagues_without_dr_in_hungarian_order_with_their_fields() {
    with_server(|server, ctx| async move {
        write(
            &ctx,
            "INSERT INTO colleagues \
             (id, name, jobs, subjects, roles, awards, image, category, deleted_at) VALUES \
             (1, 'Dr. Zsák Próba', 'Igazgató', 'Matematika', 'Osztályfőnök', \
              E'Első díj\\nMásodik díj', '0123456789abcdef0123456789abcdef.JPG', 0, NULL), \
             (2, 'Zúgó Próba', NULL, NULL, NULL, NULL, NULL, 4, NULL), \
             (3, 'dr. Ábra Próba', 'Tanár', NULL, NULL, NULL, '../uploads/kép.png', 1, NULL), \
             (4, 'Csiga Próba', NULL, NULL, NULL, NULL, NULL, 2, NULL), \
             (5, 'Lomtár Próba', NULL, NULL, NULL, NULL, NULL, 3, \
              TIMESTAMPTZ '2026-12-11 08:00:00+00')",
        )
        .await;
        let user = secretary(&ctx).await;
        let response = get(&server, &ctx, LIST, Some(&user)).await;
        // `Csiga`, then `dr. Ábra` under D, `Zúgó`, and `Dr. Zsák` under Zs:
        // only the exact `Dr. ` is left out (ADR 0020 §4).
        assert_page(&response, &[4, 3, 2, 1], 4, "the default order");
        // Exactly the colleague DTO. A stored image that names no file below
        // the media root is no image.
        assert_eq!(
            unversioned(response.json::<Value>())["data"],
            json!([
                {
                    "id": 4,
                    "name": "Csiga Próba",
                    "jobs": null,
                    "subjects": null,
                    "roles": null,
                    "awards": null,
                    "image": null,
                    "category": "lecturers",
                },
                {
                    "id": 3,
                    "name": "dr. Ábra Próba",
                    "jobs": "Tanár",
                    "subjects": null,
                    "roles": null,
                    "awards": null,
                    "image": null,
                    "category": "teachers",
                },
                {
                    "id": 2,
                    "name": "Zúgó Próba",
                    "jobs": null,
                    "subjects": null,
                    "roles": null,
                    "awards": null,
                    "image": null,
                    "category": "maintenance",
                },
                {
                    "id": 1,
                    "name": "Dr. Zsák Próba",
                    "jobs": "Igazgató",
                    "subjects": "Matematika",
                    "roles": "Osztályfőnök",
                    "awards": "Első díj\nMásodik díj",
                    "image": "/storage/colleagues_images/0123456789abcdef0123456789abcdef.JPG",
                    "category": "management",
                },
            ])
        );
    })
    .await;
}

#[tokio::test]
async fn every_category_goes_out_under_its_name() {
    with_server(|server, ctx| async move {
        write(
            &ctx,
            "INSERT INTO colleagues (id, name, category) \
             SELECT code + 1, 'Próba ' || code, code FROM generate_series(0, 4) AS code",
        )
        .await;
        let user = secretary(&ctx).await;
        let response = get(&server, &ctx, &format!("{LIST}?sort=category"), Some(&user)).await;
        assert_page(&response, &[1, 2, 3, 4, 5], 5, "by category");
        let categories: Vec<Value> = response.json::<Value>()["data"]
            .as_array()
            .expect("data")
            .iter()
            .map(|row| row["category"].clone())
            .collect();
        assert_eq!(
            categories,
            [
                "management",
                "teachers",
                "lecturers",
                "administration",
                "maintenance"
            ]
            .map(|name| json!(name))
        );
    })
    .await;
}

#[tokio::test]
async fn the_list_pages_sorts_filters_and_searches_as_the_contract_says() {
    with_server(|server, ctx| async move {
        // 30 colleagues whose name order is their id order, every other one
        // with the prefix that the order leaves out; every third has jobs,
        // 10, 20 and 30 an image, and the category is the id modulo 5.
        write(
            &ctx,
            "INSERT INTO colleagues (id, name, jobs, image, category) \
             SELECT id, \
                    CASE WHEN id % 2 = 0 THEN 'Dr. ' ELSE '' END \
                        || 'Próba ' || lpad(id::text, 2, '0'), \
                    CASE WHEN id % 3 = 0 THEN 'Igazgatóhelyettes' END, \
                    CASE WHEN id % 10 = 0 THEN id || '.png' END, \
                    id % 5 \
             FROM generate_series(1, 30) AS id",
        )
        .await;
        let user = secretary(&ctx).await;
        let all: Vec<i64> = (1..=30).collect();
        let reversed: Vec<i64> = (1..=30).rev().collect();
        let threes: Vec<i64> = (1..=30).filter(|id| id % 3 == 0).collect();
        let doctors: Vec<i64> = (1..=30).filter(|id| id % 2 == 0).collect();
        // Ties go to the higher id, and NULL comes last.
        let by_jobs: Vec<i64> = reversed
            .iter()
            .filter(|&id| id % 3 == 0)
            .chain(reversed.iter().filter(|&id| id % 3 != 0))
            .copied()
            .collect();
        // By the stored file name, then the colleagues without an image.
        let by_image: Vec<i64> = [10, 20, 30]
            .into_iter()
            .chain(reversed.iter().filter(|&id| id % 10 != 0).copied())
            .collect();
        // By the code, the higher id first within each.
        let by_category: Vec<i64> = (0..5)
            .flat_map(|code| reversed.iter().filter(move |&id| id % 5 == code))
            .copied()
            .collect();
        // ADR 0020 §3: a term of 200 characters is searched, one of 201 is
        // refused.
        let at_limit = format!("q={}", "x".repeat(200));
        let too_long = format!("q={}", "x".repeat(201));
        for (query, ids, total) in [
            // The requests the admin's screen writes.
            ("page=1&perPage=25&sort=name&order=ASC", &all[..25], 30),
            ("page=2&perPage=25&sort=name&order=ASC", &all[25..], 30),
            ("page=1&perPage=100&sort=jobs&order=ASC", &by_jobs, 30),
            ("page=1&perPage=100&sort=image&order=ASC", &by_image, 30),
            (
                "page=1&perPage=100&sort=category&order=ASC",
                &by_category,
                30,
            ),
            ("perPage=50&sort=name&order=DESC", &reversed, 30),
            // getMany, and the search box over the name and the jobs.
            ("perPage=100&id=12&id=3&id=999", &[3, 12], 2),
            ("q=proba+07", &[7], 1),
            ("q=IGAZGATOHELYETTES", &threes, 10),
            ("perPage=50&q=dr.+pr", &doctors, 15),
            ("q=%25", &[], 0),
            (at_limit.as_str(), &[], 0),
            // An empty term, or one of white space only, filters nothing.
            ("perPage=50&q=", &all, 30),
            ("perPage=50&q=+%C2%A0", &all, 30),
        ] {
            let response = get(&server, &ctx, &format!("{LIST}?{query}"), Some(&user)).await;
            assert_page(&response, ids, total, query);
        }
        for (query, code, field) in [
            ("page=0", "invalid_page", "page"),
            ("perPage=20", "invalid_per_page", "perPage"),
            ("sort=subjects", "invalid_sort", "sort"),
            ("sort=created_at", "invalid_sort", "sort"),
            ("order=asc", "invalid_order", "order"),
            ("category=1", "unknown_filter", "category"),
            // The trash filter takes `true` only (its own tests:
            // `admin_colleagues_trash.rs`).
            ("trashed=false", "invalid_filter", "trashed"),
            ("id=abc", "invalid_filter", "id"),
            ("q=a%00b", "search.invalid_term", "q"),
            (too_long.as_str(), "search.term_too_long", "q"),
        ] {
            assert_envelope(
                &get(&server, &ctx, &format!("{LIST}?{query}"), Some(&user)).await,
                StatusCode::UNPROCESSABLE_ENTITY,
                code,
                &json!(field),
            );
        }
    })
    .await;
}

#[tokio::test]
async fn the_record_route_answers_a_live_colleague_and_404_for_anything_else() {
    with_server(|server, ctx| async move {
        write(
            &ctx,
            "INSERT INTO colleagues (id, name, jobs, category, deleted_at) VALUES \
             (5, 'Dr. Alma Próba', 'Portás', 4, NULL), \
             (6, 'Lomtár Próba', NULL, 1, TIMESTAMPTZ '2026-12-11 08:00:00+00')",
        )
        .await;
        let user = secretary(&ctx).await;
        let response = get(&server, &ctx, &format!("{LIST}/5"), Some(&user)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");
        assert_eq!(
            unversioned(response.json::<Value>()),
            json!({
                "id": 5,
                "name": "Dr. Alma Próba",
                "jobs": "Portás",
                "subjects": null,
                "roles": null,
                "awards": null,
                "image": null,
                "category": "maintenance",
            })
        );
        for id in ["6", "7", "0", "-5", "abc", "9007199254740992", "%FF"] {
            assert_envelope(
                &get(&server, &ctx, &format!("{LIST}/{id}"), Some(&user)).await,
                StatusCode::NOT_FOUND,
                "not_found",
                &Value::Null,
            );
        }
    })
    .await;
}

#[tokio::test]
async fn every_other_method_of_the_two_paths_is_405() {
    // The list and the record take only the methods of their reads, writes
    // and trash; axum answers 405 to every other. The create and the edit are
    // `admin_colleagues_write.rs`'s, the delete `admin_colleagues_trash.rs`'s.
    with_server(|server, ctx| async move {
        write(
            &ctx,
            "INSERT INTO colleagues (id, name, category) VALUES (1, 'Alma Próba', 1)",
        )
        .await;
        let token = session_token(&ctx, &secretary(&ctx).await, SessionScope::Admin);
        for (method, path) in [
            (Method::DELETE, LIST.to_owned()),
            (Method::PUT, LIST.to_owned()),
            (Method::POST, format!("{LIST}/1")),
            (Method::PATCH, format!("{LIST}/1")),
            (Method::PATCH, LIST.to_owned()),
        ] {
            let response = server
                .method(method.clone(), &path)
                .add_header(COOKIE, format!("{SESSION_COOKIE_NAME}={token}"))
                .add_header("origin", ADMIN_ORIGIN)
                .await;
            assert_eq!(
                response.status_code(),
                StatusCode::METHOD_NOT_ALLOWED,
                "{method} {path}"
            );
        }
    })
    .await;
}
