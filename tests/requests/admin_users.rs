//! `GET /api/admin/users` and `GET /api/admin/users/{id}` (parity RBAC-02,
//! NEW-10; ADR 0006 §7, ADR 0007 §4, ADR 0021 §4).
//!
//! Who may read: `edit users`, and nobody else (`403`), and nobody without a
//! session (`401`). What they answer: exactly the members of `UserResponse`,
//! so no hash, TOTP value, session key or version, with the account's roles
//! and extra grants. The list holds live accounts and takes the filters of
//! `domain::users::LIST`, each refusal a `422` naming its parameter
//! (`tests/models/users_list.rs` covers what each filter matches). The record
//! route also answers an account in the trash, and `404` for an anonymised
//! one. Every account is invented.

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
use sea_orm::{ActiveValue, ConnectionTrait};
use serde_json::{Value, json};

use crate::support::{
    admin_probe::{account_with, session_token},
    stale_save::unversioned,
    with_server,
};

/// The list route.
const LIST: &str = "/api/admin/users";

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

/// An account named „Olvasó Próba” with `edit users` as its only grant, who
/// may read both routes.
async fn user_editor(ctx: &AppContext) -> User {
    account_with(
        ctx,
        "felhasznalok@example.test",
        &[],
        &[Permission::EditUsers],
        |row| row.name = ActiveValue::Set("Olvasó Próba".to_owned()),
    )
    .await
}

/// Runs one SQL statement.
async fn sql(ctx: &AppContext, statement: &str) {
    ctx.db
        .execute_unprepared(statement)
        .await
        .unwrap_or_else(|error| panic!("{statement}: {error}"));
}

/// The e-mail addresses of a `200` list answer, in order, after checking the
/// total.
fn emails(response: &TestResponse, case: &str) -> Vec<String> {
    assert_eq!(response.status_code(), StatusCode::OK, "{case}");
    assert_eq!(response.header("cache-control"), "no-store", "{case}");
    let body = response.json::<Value>();
    let rows = body["data"].as_array().expect("data is a list");
    assert_eq!(body["total"], json!(rows.len()), "{case}");
    rows.iter()
        .map(|row| row["email"].as_str().expect("an address").to_owned())
        .collect()
}

/// Asserts the refusal `code` with `status` and `field`, `no-store`.
fn assert_envelope(response: &TestResponse, status: StatusCode, code: &str, field: &Value) {
    assert_eq!(response.status_code(), status, "{code}");
    assert_eq!(response.header("cache-control"), "no-store", "{code}");
    let body = response.json::<Value>();
    assert_eq!(body["error"], json!(code), "{body}");
    assert_eq!(&body["field"], field, "{body}");
}

#[tokio::test]
async fn edit_users_may_read_accounts_and_nobody_else() {
    with_server(|server, ctx| async move {
        let everything_else: Vec<Permission> = Permission::ALL
            .into_iter()
            .filter(|permission| *permission != Permission::EditUsers)
            .collect();
        let allowed = [
            user_editor(&ctx).await,
            account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await,
        ];
        let refused = [
            account_with(
                &ctx,
                "fo@example.test",
                &[Role::Supervisor, Role::Secretary],
                &everything_else,
                |_| {},
            )
            .await,
            account_with(&ctx, "senki@example.test", &[], &[], |_| {}).await,
        ];
        // One's own record too: the route is the user editor's, not a
        // profile page.
        let record = format!("{LIST}/{}", refused[1].id);
        for path in [LIST, record.as_str()] {
            for user in &allowed {
                let response = get(&server, &ctx, path, Some(user)).await;
                assert_eq!(response.status_code(), StatusCode::OK, "{path}");
            }
            for user in &refused {
                assert_envelope(
                    &get(&server, &ctx, path, Some(user)).await,
                    StatusCode::FORBIDDEN,
                    "forbidden",
                    &Value::Null,
                );
            }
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
async fn an_account_is_answered_with_its_allow_listed_members_and_no_secret() {
    with_server(|server, ctx| async move {
        let editor = user_editor(&ctx).await;
        let full = account_with(
            &ctx,
            "minden@example.test",
            &[Role::Supervisor, Role::Writer],
            &[Permission::ViewLogs, Permission::EditEvents],
            |row| row.name = ActiveValue::Set("Aranka Próba".to_owned()),
        )
        .await;
        // Every secret column filled with a value that can be looked for.
        sql(
            &ctx,
            &format!(
                "UPDATE users SET password_hash = 'invented-hash', \
                 totp_secret_encrypted = 'invented-secret'::bytea, \
                 totp_enabled_at = '2026-01-02T03:04:05Z', totp_last_step = 987654321, \
                 token_version = 123454321, last_login_at = '2026-10-24T12:05:00Z', \
                 active = false WHERE id = {}",
                full.id
            ),
        )
        .await;
        let expected = json!({
            "id": full.id,
            "name": "Aranka Próba",
            "email": "minden@example.test",
            // In the order of ADR 0007's tables, not of the inserts.
            "roles": ["writer", "supervisor"],
            "extra_permissions": ["edit events", "view logs"],
            "active": false,
            // Whether two-factor is on, and nothing else of it.
            "totp_enabled": true,
            "last_login_at": "2026-10-24T12:05:00Z",
            "deleted_at": null,
        });

        let list = get(&server, &ctx, LIST, Some(&editor)).await;
        assert_eq!(
            unversioned(list.json::<Value>()),
            json!({
                "data": [
                    expected,
                    {
                        "id": editor.id,
                        "name": "Olvasó Próba",
                        "email": "felhasznalok@example.test",
                        "roles": [],
                        "extra_permissions": ["edit users"],
                        "active": true,
                        "totp_enabled": false,
                        "last_login_at": null,
                        "deleted_at": null,
                    },
                ],
                "total": 2,
            })
        );
        let record = get(&server, &ctx, &format!("{LIST}/{}", full.id), Some(&editor)).await;
        assert_eq!(record.status_code(), StatusCode::OK);
        assert_eq!(record.header("cache-control"), "no-store");
        assert_eq!(unversioned(record.json::<Value>()), expected);

        let pid = full.pid.to_string();
        for text in [list.text(), record.text()] {
            for secret in ["invented", "987654321", "123454321", "2026-01-02", &pid] {
                assert!(!text.contains(secret), "{secret} in {text}");
            }
        }
    })
    .await;
}

#[tokio::test]
async fn the_list_takes_each_filter_and_the_sign_in_sort() {
    with_server(|server, ctx| async move {
        let editor = user_editor(&ctx).await;
        let me = "felhasznalok@example.test";
        account_with(&ctx, "iro@example.test", &[Role::Writer], &[], |row| {
            row.name = ActiveValue::Set("Író Próba".to_owned());
            row.last_login_at =
                ActiveValue::Set(Some("2026-09-10T08:00:00Z".parse().expect("RFC 3339")));
        })
        .await;
        let writer = "iro@example.test";
        for (query, expected) in [
            ("", &[writer, me][..]),
            ("?sort=name&order=DESC", &[me, writer]),
            ("?sort=last_login_at&order=ASC", &[me, writer]),
            ("?sort=last_login_at&order=DESC", &[writer, me]),
            ("?q=iro", &[writer]),
            ("?q=FELHASZNALOK%40", &[me]),
            ("?role=writer", &[writer]),
            ("?role=admin", &[]),
            ("?extra_permission=edit+users", &[me]),
            ("?never_signed_in=true", &[me]),
            ("?last_login_before=2026-09-10", &[]),
            ("?last_login_before=2026-09-11", &[writer]),
        ] {
            let response = get(&server, &ctx, &format!("{LIST}{query}"), Some(&editor)).await;
            assert_eq!(emails(&response, query), expected, "{query}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_page_and_the_id_filter_answer_their_accounts_with_their_own_grants() {
    with_server(|server, ctx| async move {
        // First by name, so the 31 accounts are the editor and then 1001 to
        // 1030.
        let editor = user_editor(&ctx).await;
        for statement in [
            "INSERT INTO users (id, pid, name, email) SELECT 1000 + n, gen_random_uuid(), \
             'Próba ' || lpad(n::text, 2, '0'), n || '@example.test' FROM generate_series(1, 30) n",
            // 1002 and 1027 stand in the same place of their pages.
            "INSERT INTO user_roles (user_id, role_id) VALUES (1002, 3), (1027, 1)",
            "INSERT INTO user_permissions (user_id, permission) VALUES (1027, 'view logs')",
        ] {
            sql(&ctx, statement).await;
        }
        let first: Vec<i64> = std::iter::once(editor.id).chain(1001..=1024).collect();
        let second: Vec<i64> = (1025..=1030).collect();
        for (query, ids, total) in [
            ("page=1&perPage=25&sort=name&order=ASC", &first[..], 31),
            ("page=2&perPage=25&sort=name&order=ASC", &second, 31),
            ("page=3&perPage=25&sort=name&order=ASC", &[], 31),
            // ra-core's getMany; no account has the id 999999.
            ("perPage=100&id=1027&id=1002&id=999999", &[1002, 1027], 2),
        ] {
            let response = get(&server, &ctx, &format!("{LIST}?{query}"), Some(&editor)).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{query}");
            let body = response.json::<Value>();
            assert_eq!(body["total"], json!(total), "{query}");
            let rows = body["data"].as_array().expect("data is a list");
            let answered: Vec<_> = rows.iter().map(|row| row["id"].as_i64()).collect();
            let expected: Vec<_> = ids.iter().copied().map(Some).collect();
            assert_eq!(answered, expected, "{query}");
            for row in rows {
                let (roles, extra) = match row["id"].as_i64() {
                    Some(1002) => (json!(["supervisor"]), json!([])),
                    Some(1027) => (json!(["writer"]), json!(["view logs"])),
                    id if id == Some(editor.id) => (json!([]), json!(["edit users"])),
                    _ => (json!([]), json!([])),
                };
                assert_eq!(row["roles"], roles, "{query}: {row}");
                assert_eq!(row["extra_permissions"], extra, "{query}: {row}");
            }
        }
    })
    .await;
}

#[tokio::test]
async fn a_refused_parameter_is_a_422_that_names_it() {
    with_server(|server, ctx| async move {
        let editor = user_editor(&ctx).await;
        for (query, code, field) in [
            ("sort=password_hash", "invalid_sort", "sort"),
            ("perPage=1000", "invalid_per_page", "perPage"),
            ("deleted=true", "unknown_filter", "deleted"),
            ("role=4", "invalid_filter", "role"),
            ("role=admin&role=writer", "invalid_filter", "role"),
            (
                "extra_permission=edit",
                "invalid_filter",
                "extra_permission",
            ),
            ("never_signed_in=false", "invalid_filter", "never_signed_in"),
            (
                "last_login_before=2026.+09.+10.",
                "invalid_filter",
                "last_login_before",
            ),
            ("q=a%00", "search.invalid_term", "q"),
        ] {
            assert_envelope(
                &get(&server, &ctx, &format!("{LIST}?{query}"), Some(&editor)).await,
                StatusCode::UNPROCESSABLE_ENTITY,
                code,
                &json!(field),
            );
        }
    })
    .await;
}

#[tokio::test]
async fn a_trashed_account_has_a_record_but_no_list_row_and_an_anonymised_one_neither() {
    with_server(|server, ctx| async move {
        let editor = user_editor(&ctx).await;
        let trashed = account_with(&ctx, "lomtar@example.test", &[], &[], |_| {}).await;
        let anonymised = account_with(&ctx, "torolt@example.test", &[], &[], |_| {}).await;
        sql(
            &ctx,
            &format!(
                "UPDATE users SET deleted_at = '2026-11-15T08:00:00Z' WHERE id IN ({}, {})",
                trashed.id, anonymised.id
            ),
        )
        .await;
        sql(
            &ctx,
            &format!(
                "UPDATE users SET anonymised_at = '2026-11-16T08:00:00Z', email = NULL, \
                 active = false WHERE id = {}",
                anonymised.id
            ),
        )
        .await;

        let list = get(&server, &ctx, LIST, Some(&editor)).await;
        assert_eq!(emails(&list, "live only"), ["felhasznalok@example.test"]);

        let record = get(
            &server,
            &ctx,
            &format!("{LIST}/{}", trashed.id),
            Some(&editor),
        )
        .await;
        assert_eq!(record.status_code(), StatusCode::OK);
        let record = record.json::<Value>();
        assert_eq!(record["email"], json!("lomtar@example.test"));
        assert_eq!(record["deleted_at"], json!("2026-11-15T08:00:00Z"));

        for id in [
            anonymised.id.to_string(),
            "999999".to_owned(),
            "0".to_owned(),
            "-1".to_owned(),
            "abc".to_owned(),
            "9007199254740992".to_owned(),
            "%FF".to_owned(),
        ] {
            assert_envelope(
                &get(&server, &ctx, &format!("{LIST}/{id}"), Some(&editor)).await,
                StatusCode::NOT_FOUND,
                "not_found",
                &Value::Null,
            );
        }
    })
    .await;
}
