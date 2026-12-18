//! `GET /api/admin/roles` and `GET /api/admin/permissions` (parity RBAC-03,
//! RBAC-04; ADR 0007 §2-§5).
//!
//! Who may read: `edit users`, and nobody else (`403`), and nobody without a
//! session (`401`). What they answer: every role and every permission as the
//! code defines them, with the number of live accounts that hold each role,
//! or hold each permission as an extra grant; trashed and anonymised accounts
//! never count. A query parameter is refused. Every account is invented.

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

/// The roles list.
const ROLES: &str = "/api/admin/roles";

/// The permissions list.
const PERMISSIONS: &str = "/api/admin/permissions";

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

/// An account with `edit users` as its only grant, who may read both lists.
async fn user_editor(ctx: &AppContext) -> User {
    account_with(
        ctx,
        "felhasznalok@example.test",
        &[],
        &[Permission::EditUsers],
        |_| {},
    )
    .await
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
async fn edit_users_may_read_both_lists_and_nobody_else() {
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
        for path in [ROLES, PERMISSIONS] {
            for user in &allowed {
                let response = get(&server, &ctx, path, Some(user)).await;
                assert_eq!(response.status_code(), StatusCode::OK, "{path}");
                assert_eq!(response.header("cache-control"), "no-store", "{path}");
            }
            for user in &refused {
                // A list the account may not see is a 403, never `[]`
                // (ADR 0007 §5).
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
async fn the_roles_list_answers_every_role_with_its_permissions_and_live_users() {
    with_server(|server, ctx| async move {
        let editor = user_editor(&ctx).await;
        account_with(&ctx, "iro@example.test", &[Role::Writer], &[], |_| {}).await;
        // Two roles: counted for both.
        account_with(
            &ctx,
            "ketto@example.test",
            &[Role::Writer, Role::Secretary],
            &[],
            |_| {},
        )
        .await;
        let trashed = account_with(
            &ctx,
            "lomtar@example.test",
            &[Role::Writer, Role::Supervisor],
            &[],
            |_| {},
        )
        .await;
        ctx.db
            .execute_unprepared(&format!(
                "UPDATE users SET deleted_at = CURRENT_TIMESTAMP WHERE id = {}",
                trashed.id
            ))
            .await
            .expect("trash the account");

        let body = get(&server, &ctx, ROLES, Some(&editor))
            .await
            .json::<Value>();
        assert_eq!(
            body,
            json!({
                "data": [
                    {
                        "id": 1,
                        "name": "writer",
                        "permissions": ["edit posts", "edit labels", "edit authors", "manage media"],
                        "user_count": 2,
                    },
                    {
                        "id": 2,
                        "name": "secretary",
                        "permissions": ["edit events", "edit canteens", "edit colleagues"],
                        "user_count": 1,
                    },
                    {
                        "id": 3,
                        "name": "supervisor",
                        "permissions": [
                            "edit posts",
                            "publish posts",
                            "edit labels",
                            "edit authors",
                            "manage media",
                        ],
                        "user_count": 0,
                    },
                    {
                        "id": 4,
                        "name": "admin",
                        "permissions": Permission::ALL.map(Permission::name),
                        "user_count": 0,
                    },
                ],
                "total": 4,
            })
        );
    })
    .await;
}

#[tokio::test]
async fn the_permissions_list_answers_every_permission_with_its_roles_and_extra_grants() {
    with_server(|server, ctx| async move {
        let editor = user_editor(&ctx).await;
        account_with(
            &ctx,
            "esemeny@example.test",
            &[Role::Writer],
            &[Permission::EditEvents],
            |_| {},
        )
        .await;
        let trashed = account_with(
            &ctx,
            "lomtar@example.test",
            &[],
            &[Permission::EditEvents, Permission::EditMenu],
            |_| {},
        )
        .await;
        ctx.db
            .execute_unprepared(&format!(
                "UPDATE users SET deleted_at = CURRENT_TIMESTAMP WHERE id = {}",
                trashed.id
            ))
            .await
            .expect("trash the account");

        let body = get(&server, &ctx, PERMISSIONS, Some(&editor))
            .await
            .json::<Value>();
        assert_eq!(body["total"], json!(16));
        let rows = body["data"].as_array().expect("data is a list");
        let ids: Vec<&str> = rows
            .iter()
            .map(|row| row["id"].as_str().expect("an identifier"))
            .collect();
        assert_eq!(ids, Permission::ALL.map(Permission::name));
        for row in rows {
            // Only the extra grants count: the writer's role gives four
            // permissions, and none of them shows a number.
            let expected = match row["id"].as_str() {
                Some("edit users" | "edit events") => 1,
                _ => 0,
            };
            assert_eq!(row["extra_user_count"], json!(expected), "{row}");
        }
        assert_eq!(
            rows[0],
            json!({
                "id": "edit posts",
                "roles": ["writer", "supervisor", "admin"],
                "extra_user_count": 0,
            })
        );
        assert_eq!(rows[15]["roles"], json!(["admin"]));
    })
    .await;
}

#[tokio::test]
async fn a_query_parameter_is_refused_and_named() {
    with_server(|server, ctx| async move {
        let editor = user_editor(&ctx).await;
        for path in [ROLES, PERMISSIONS] {
            for (query, name) in [("page=1&perPage=25", "page"), ("q=admin", "q")] {
                assert_envelope(
                    &get(&server, &ctx, &format!("{path}?{query}"), Some(&editor)).await,
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "unknown_filter",
                    &json!(name),
                );
            }
        }
    })
    .await;
}

#[tokio::test]
async fn the_access_map_offers_the_lists_and_the_users_to_edit_users() {
    with_server(|server, ctx| async move {
        let editor = user_editor(&ctx).await;
        let me = get(&server, &ctx, "/api/admin/auth/me", Some(&editor))
            .await
            .json::<Value>();
        assert_eq!(
            me["access"],
            json!({
                "permissions": ["list"],
                "roles": ["list"],
                "users": ["list", "show", "create", "edit", "delete", "restore", "history"],
            })
        );
    })
    .await;
}
