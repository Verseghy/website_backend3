//! The log line of a request that fails in the database
//! (`backend3::controllers::error`; ADR 0023 §9, "Logs"), through the whole
//! middleware stack and Loco's own JSON log format, as production writes it.
//!
//! A statement that PostgreSQL refuses for a constraint carries the refused
//! row in the server's report. The line names the failure by its kind, its
//! SQLSTATE and the constraint, table and column that the server names, and
//! holds nothing of the row: no value that the request sent, and not the
//! report itself. The answer stays Loco's `500`. Each test breaks the schema
//! of its own database on purpose, so that a valid request fails; the two
//! writes send [`MARKER`] in the field that the refused row holds, and the
//! third request fails while the admin route table's guard opens its
//! session, before any handler.

use axum::http::{
    StatusCode,
    header::{COOKIE, ORIGIN},
};
use axum_test::{TestResponse, TestServer};
use backend3::domain::{authz::Role, session::SessionScope, session_cookie::SESSION_COOKIE_NAME};
use loco_rs::app::AppContext;
use sea_orm::ConnectionTrait;
use serde_json::{Value, json};

use super::request_log::Log;
use crate::support::{
    ADMIN_ORIGIN,
    admin_probe::{account_with, session_token},
    with_server,
};

/// The value that the refused row holds, which no line may show.
const MARKER: &str = "titkos-ertek-4521";

/// Loco's body of every `500` (loco-rs 1.4.0 `impl IntoResponse for Error`).
fn internal_server_error() -> Value {
    json!({ "error": "internal_server_error", "description": "Internal Server Error" })
}

/// Runs `sql` on the test's own database.
async fn execute(ctx: &AppContext, sql: &str) {
    ctx.db.execute_unprepared(sql).await.expect(sql);
}

/// Creates the label [`MARKER`] as a writer, who holds `edit labels`.
async fn create_label(server: &TestServer, ctx: &AppContext) -> TestResponse {
    let writer = account_with(ctx, "iro@example.test", &[Role::Writer], &[], |_| {}).await;
    let token = session_token(ctx, &writer, SessionScope::Admin);
    server
        .post("/api/admin/labels")
        .add_header(ORIGIN, ADMIN_ORIGIN)
        .add_header(COOKIE, format!("{SESSION_COOKIE_NAME}={token}"))
        .json(&json!({ "name": MARKER, "color": "#123456" }))
        .await
}

/// The one `controller_error` line among `lines`, and checks that none of
/// them shows the row or the server's report. The tests of other routes
/// whose writes fail use it too.
pub(super) fn failure_line(lines: &[(String, Value)]) -> Value {
    for (text, _) in lines {
        assert!(!text.contains(MARKER), "a line shows the row: {text}");
        // The `Debug` form of the driver's report, and its parts.
        for word in ["PgDatabaseError", "Failing row", "error.details"] {
            assert!(!text.contains(word), "a line shows the report: {text}");
        }
    }
    let failures: Vec<&Value> = lines
        .iter()
        .map(|(_, line)| line)
        .filter(|line| line["fields"]["message"] == "controller_error")
        .collect();
    let [failure] = failures[..] else {
        panic!("one controller_error line expected, got {lines:?}");
    };
    assert_eq!(failure["level"], "ERROR", "{failure}");
    failure["fields"].clone()
}

#[tokio::test]
async fn a_check_violation_is_logged_by_its_constraint_without_the_row() {
    with_server(|server, ctx| async move {
        execute(
            &ctx,
            &format!(
                "ALTER TABLE labels ADD CONSTRAINT labels_probe_check CHECK (name <> '{MARKER}')"
            ),
        )
        .await;
        let (log, _guard) = Log::capture();
        let response = create_label(&server, &ctx).await;
        assert_eq!(response.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(response.json::<Value>(), internal_server_error());
        assert_eq!(
            failure_line(&log.take()),
            json!({
                "message": "controller_error",
                "error.kind": "check_violation",
                "error.sqlstate": "23514",
                "error.constraint": "labels_probe_check",
                "error.table": "labels",
            })
        );
    })
    .await;
}

#[tokio::test]
async fn a_not_null_violation_is_logged_by_its_column_without_the_row() {
    with_server(|server, ctx| async move {
        // No label exists yet, so the column can be added without a value;
        // the model's insert leaves it NULL.
        execute(&ctx, "ALTER TABLE labels ADD COLUMN probe text NOT NULL").await;
        let (log, _guard) = Log::capture();
        let response = create_label(&server, &ctx).await;
        assert_eq!(response.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(response.json::<Value>(), internal_server_error());
        // PostgreSQL 18 names the table and the column of a NOT NULL
        // violation, and no constraint.
        assert_eq!(
            failure_line(&log.take()),
            json!({
                "message": "controller_error",
                "error.kind": "not_null_violation",
                "error.sqlstate": "23502",
                "error.table": "labels",
                "error.column": "probe",
            })
        );
    })
    .await;
}

#[tokio::test]
async fn a_failure_while_the_guard_opens_the_session_is_logged_the_same_way() {
    with_server(|server, ctx| async move {
        let reader = account_with(&ctx, "olvaso@example.test", &[Role::Writer], &[], |_| {}).await;
        let token = session_token(&ctx, &reader, SessionScope::Admin);
        // The guard reads the account's extra grants on every request.
        execute(&ctx, "DROP TABLE user_permissions").await;
        let (log, _guard) = Log::capture();
        let response = server
            .get("/api/admin/labels")
            .add_header(COOKIE, format!("{SESSION_COOKIE_NAME}={token}"))
            .await;
        assert_eq!(response.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(response.json::<Value>(), internal_server_error());
        // An undefined table: the server names no constraint, table or
        // column, and its message, which names the table, is not logged.
        assert_eq!(
            failure_line(&log.take()),
            json!({
                "message": "controller_error",
                "error.kind": "server_error",
                "error.sqlstate": "42P01",
            })
        );
    })
    .await;
}
