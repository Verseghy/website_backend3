//! `GET /api/admin/diaktoll-issues` and `GET /api/admin/diaktoll-issues/{id}`
//! (parity NEW-04, SHR-02 to SHR-04; ADR 0007 §4, ADR 0010, ADR 0019 §5,
//! ADR 0020).
//!
//! Who may read: `edit diaktoll`, which only the admin role holds besides an
//! extra grant; nobody else (`403`), not even `manage media`, and nobody
//! without a session (`401`). What `/auth/me` offers: the list, the record,
//! the writes, the trash steps and the history to `edit diaktoll`, and the
//! permanent delete only to the admin role. What the list answers: the live
//! issues as `{data, total}`, by date, the latest first; the search box over
//! the title; the trash with `trashed=true`, which says who deleted each; the
//! list contract's refusals. The record route answers a live issue, with the
//! calendar day of its stored Budapest midnight and the `/storage` address of
//! each file, and `404` for anything else. `tests/models/diaktoll_issues.rs`
//! covers every sort, and `admin_diaktoll_issues_write.rs` the writes. Every
//! account, title and path is invented.

use axum::http::{StatusCode, header::COOKIE};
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
    admin_probe::{account_with, session_token},
    with_server,
};

/// The list route.
const LIST: &str = "/api/admin/diaktoll-issues";

/// Writes the issues of the tests, each on its Budapest midnight (23:00 UTC
/// the day before in winter time, 22:00 in summer time), with its own last
/// change: two on one day, a cover on issue 2, a title with an accent, and
/// issue 5 in the trash, deleted by `deleted_by` when it is given.
async fn insert_issues(ctx: &AppContext, deleted_by: Option<i64>) {
    let deleted_by = deleted_by.map_or_else(|| "NULL".to_owned(), |id| id.to_string());
    ctx.db
        .execute_unprepared(&format!(
            "INSERT INTO diaktoll_issues (id, title, date, pdf, cover_image, published, \
             created_at, updated_at, deleted_at, deleted_by) VALUES \
             (1, '2020 tavasz', '2020-04-19 22:00+00', 'uploads/diaktoll/2020tavasz.pdf', \
              NULL, true, '2026-12-01 08:00+00', '2026-12-01 08:00+00', NULL, NULL), \
             (2, '2021 ősz', '2021-11-14 23:00+00', 'uploads/diaktoll/2021 ősz.pdf', \
              'uploads/Képek/borító.jpg', true, '2026-12-02 08:00+00', \
              '2026-12-02 08:00+00', NULL, NULL), \
             (3, 'Különszám', '2021-11-14 23:00+00', 'uploads/diaktoll/kulonszam.pdf', \
              NULL, false, '2026-12-03 08:00+00', '2026-12-03 08:00+00', NULL, NULL), \
             (4, 'Ballagás', '2022-06-17 22:00+00', 'uploads/diaktoll/regi/ballagas.pdf', \
              NULL, false, '2026-12-04 08:00+00', '2026-12-04 08:00+00', NULL, NULL), \
             (5, 'Lomtár', '2019-01-09 23:00+00', 'uploads/diaktoll/lomtar.pdf', \
              NULL, true, '2026-12-05 08:00+00', '2026-12-05 08:00+00', \
              '2026-12-06 08:00+00', {deleted_by})"
        ))
        .await
        .expect("the issues");
}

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

/// Asserts the admin error envelope of `code` on `field`, `no-store`.
fn assert_envelope(response: &TestResponse, status: StatusCode, code: &str, field: &Value) {
    assert_eq!(response.status_code(), status, "{code}");
    assert_eq!(response.header("cache-control"), "no-store", "{code}");
    let body = response.json::<Value>();
    assert_eq!(body["error"], json!(code), "{body}");
    assert_eq!(&body["field"], field, "{body}");
}

/// An account with `edit diaktoll` as its only grant.
async fn editor(ctx: &AppContext) -> User {
    account_with(
        ctx,
        "diaktoll@example.test",
        &[],
        &[Permission::EditDiaktoll],
        |_| {},
    )
    .await
}

/// The ids of a list answer's rows, in order.
fn ids(body: &Value) -> Value {
    let rows = body["data"].as_array().expect("data is a list");
    json!(rows.iter().map(|row| &row["id"]).collect::<Vec<_>>())
}

#[tokio::test]
async fn edit_diaktoll_may_read_the_issues_and_nobody_else() {
    // ADR 0007 §4: `edit diaktoll` covers the issues; ADR 0019 §5's
    // `manage media` alone reads none.
    with_server(|server, ctx| async move {
        insert_issues(&ctx, None).await;
        let paths = [LIST.to_owned(), format!("{LIST}/1")];
        for (email, roles, extra, offered) in [
            (
                "admin@example.test",
                &[Role::Admin][..],
                &[][..],
                json!([
                    "list", "show", "create", "edit", "delete", "restore", "purge", "history"
                ]),
            ),
            (
                "diaktoll@example.test",
                &[],
                &[Permission::EditDiaktoll],
                json!([
                    "list", "show", "create", "edit", "delete", "restore", "history"
                ]),
            ),
            (
                "mindketto@example.test",
                &[],
                &[Permission::EditDiaktoll, Permission::ManageMedia],
                json!([
                    "list", "show", "create", "edit", "delete", "restore", "history"
                ]),
            ),
            (
                "mediatar@example.test",
                &[],
                &[Permission::ManageMedia],
                Value::Null,
            ),
            (
                "iro@example.test",
                &[Role::Writer, Role::Supervisor, Role::Secretary],
                &[],
                Value::Null,
            ),
            ("senki@example.test", &[], &[], Value::Null),
        ] {
            let user = account_with(&ctx, email, roles, extra, |_| {}).await;
            for path in &paths {
                let response = get(&server, &ctx, path, Some(&user)).await;
                if offered.is_null() {
                    // Never `[]` and never a 404 (ADR 0007 §5).
                    assert_envelope(&response, StatusCode::FORBIDDEN, "forbidden", &Value::Null);
                } else {
                    assert_eq!(response.status_code(), StatusCode::OK, "{email} {path}");
                }
            }
            let me = get(&server, &ctx, "/api/admin/auth/me", Some(&user)).await;
            assert_eq!(
                me.json::<Value>()["access"]["diaktoll_issues"],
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
async fn the_list_answers_the_live_issues_by_date_the_latest_first() {
    with_server(|server, ctx| async move {
        insert_issues(&ctx, None).await;
        let user = editor(&ctx).await;
        let response = get(&server, &ctx, LIST, Some(&user)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");
        let body = response.json::<Value>();
        assert_eq!(body["total"], json!(4));
        // Two of one day the higher id first; the trashed one left out.
        assert_eq!(ids(&body), json!([4, 3, 2, 1]));
        // Exactly the issue DTO, with the stored day and percent-encoded
        // addresses.
        assert_eq!(
            body["data"][2],
            json!({
                "id": 2,
                "title": "2021 ősz",
                "date": "2021-11-15",
                "pdf": "uploads/diaktoll/2021 ősz.pdf",
                "pdf_src": "/storage/uploads/diaktoll/2021%20%C5%91sz.pdf",
                "cover_image": "uploads/Képek/borító.jpg",
                "cover_image_src": "/storage/uploads/K%C3%A9pek/bor%C3%ADt%C3%B3.jpg",
                "published": true,
                "version": "2026-12-02T08:00:00Z",
            })
        );
        // Summer time: 22:00 UTC is the next day's midnight.
        assert_eq!(body["data"][0]["date"], json!("2022-06-18"));
        assert_eq!(body["data"][3]["date"], json!("2020-04-20"));
        assert_eq!(body["data"][3]["cover_image"], Value::Null);
        assert_eq!(body["data"][3]["cover_image_src"], Value::Null);
    })
    .await;
}

#[tokio::test]
async fn the_list_searches_sorts_and_refuses_as_the_contract_says() {
    with_server(|server, ctx| async move {
        insert_issues(&ctx, None).await;
        let user = editor(&ctx).await;
        for (query, expected) in [
            // The requests the admin's screen writes.
            (
                "page=1&perPage=25&sort=date&order=DESC",
                json!([4, 3, 2, 1]),
            ),
            // Two of one day keep the id tie-break, descending (SHR-03).
            ("page=1&perPage=25&sort=date&order=ASC", json!([1, 3, 2, 4])),
            (
                "page=1&perPage=25&sort=title&order=ASC",
                json!([1, 2, 4, 3]),
            ),
            (
                "page=1&perPage=25&sort=published&order=DESC",
                json!([2, 1, 4, 3]),
            ),
            ("page=1&perPage=25&sort=id&order=ASC", json!([1, 2, 3, 4])),
            ("q=OSZ", json!([2])),
            ("q=k%C3%BCl%C3%B6n", json!([3])),
            ("q=lomtar", json!([])),
            ("perPage=10&page=2", json!([])),
            ("perPage=100&id=5&id=2&id=99", json!([2])),
        ] {
            let response = get(&server, &ctx, &format!("{LIST}?{query}"), Some(&user)).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{query}");
            assert_eq!(ids(&response.json::<Value>()), expected, "{query}");
        }
        for (query, code, field) in [
            ("perPage=20", "invalid_per_page", "perPage"),
            ("sort=updated_at", "invalid_sort", "sort"),
            ("sort=pdf", "invalid_sort", "sort"),
            ("published=true", "unknown_filter", "published"),
            ("trashed=yes", "invalid_filter", "trashed"),
            ("id=abc", "invalid_filter", "id"),
            ("q=a%00b", "search.invalid_term", "q"),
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
async fn the_trash_filter_lists_the_trashed_issues_with_who_deleted_them() {
    // ADR 0011 §8: the list's trash filter, with the deletion of each.
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        insert_issues(&ctx, Some(user.id)).await;
        let response = get(&server, &ctx, &format!("{LIST}?trashed=true"), Some(&user)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let body = response.json::<Value>();
        assert_eq!((body["total"].clone(), ids(&body)), (json!(1), json!([5])));
        assert_eq!(body["data"][0]["date"], json!("2019-01-10"));
        assert_eq!(
            body["data"][0]["deleted"],
            json!({
                "at": "2026-12-06T08:00:00Z",
                "by": {"kind": "user", "name": user.name, "active": true},
            })
        );
        // The live list, without the filter, whose rows carry no deletion.
        let live = get(&server, &ctx, LIST, Some(&user)).await;
        let live = live.json::<Value>();
        assert_eq!(ids(&live), json!([4, 3, 2, 1]));
        // The filter takes no value but `true` (`domain::list_query`).
        let refused = get(&server, &ctx, &format!("{LIST}?trashed=false"), Some(&user)).await;
        assert_eq!(refused.status_code(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(refused.json::<Value>()["field"], json!("trashed"));
        assert!(
            live["data"]
                .as_array()
                .expect("rows")
                .iter()
                .all(|row| row.get("deleted").is_none())
        );
    })
    .await;
}

#[tokio::test]
async fn the_record_route_answers_a_live_issue_and_404_for_anything_else() {
    with_server(|server, ctx| async move {
        insert_issues(&ctx, None).await;
        let user = editor(&ctx).await;
        let response = get(&server, &ctx, &format!("{LIST}/4"), Some(&user)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");
        assert_eq!(
            response.json::<Value>(),
            json!({
                "id": 4,
                "title": "Ballagás",
                "date": "2022-06-18",
                "pdf": "uploads/diaktoll/regi/ballagas.pdf",
                "pdf_src": "/storage/uploads/diaktoll/regi/ballagas.pdf",
                "cover_image": null,
                "cover_image_src": null,
                "published": false,
                "version": "2026-12-04T08:00:00Z",
            })
        );
        for id in ["5", "6", "0", "-1", "szam", "9007199254740992", "%FF"] {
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
