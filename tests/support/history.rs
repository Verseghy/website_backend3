//! The checks that every resource's history routes share (ADR 0007 §4,
//! ADR 0011 §8; recipe 14 of the project skill): who may read them, what
//! they answer `404 not_found`, and the list contract's refusals. A slice
//! that adds a history calls [`assert_history_routes`] once.
//!
//! It expects `404` for a trashed record. The site settings have no trash and
//! need a rule of their own there (recipe 14 step 1).

use axum::http::{Method, StatusCode};
use axum_test::TestServer;
use backend3::models::users::Model as User;
use loco_rs::app::AppContext;
use serde_json::Value;

use super::trash::call;

/// Checks the three history routes of a resource.
///
/// - `server`, `ctx`: the test server and its context.
/// - `resource`: the resource's path, such as `/api/admin/labels`.
/// - `editor`: an account that the resource's list is offered to.
/// - `others`: accounts that it is not offered to, among them one with a
///   picker's permission where the resource has a picker.
/// - `live`: a live record with a revision 1.
/// - `trashed`: a record in the trash, with revisions.
pub async fn assert_history_routes(
    server: &TestServer,
    ctx: &AppContext,
    resource: &str,
    editor: &User,
    others: &[&User],
    live: i64,
    trashed: i64,
) {
    let expect = async |path: String, user: Option<&User>, status: StatusCode, error: &str| {
        let answer = call(server, ctx, Method::GET, &path, user).await;
        assert_eq!(answer.status_code(), status, "{path}");
        assert_eq!(answer.header("cache-control"), "no-store", "{path}");
        let body = answer.json::<Value>();
        if !error.is_empty() {
            assert_eq!(body["error"], error, "{path}");
        }
        body
    };
    let not_found = StatusCode::NOT_FOUND;
    for route in ["revisions", "revisions/1", "activity"] {
        let path = format!("{resource}/{live}/{route}");
        expect(path.clone(), Some(editor), StatusCode::OK, "").await;
        expect(path.clone(), None, StatusCode::UNAUTHORIZED, "unauthorized").await;
        for other in others {
            let (status, error) = (StatusCode::FORBIDDEN, "forbidden");
            expect(path.clone(), Some(other), status, error).await;
        }
        // The last is no UTF-8 once decoded.
        let trashed = trashed.to_string();
        for id in [
            &trashed,
            "999999",
            "0",
            "-1",
            "x",
            "9007199254740992",
            "%FF",
        ] {
            let path = format!("{resource}/{id}/{route}");
            expect(path, Some(editor), not_found, "not_found").await;
        }
    }
    for number in ["999", "0", "x", "2147483648", "%FF"] {
        let path = format!("{resource}/{live}/revisions/{number}");
        expect(path, Some(editor), not_found, "not_found").await;
    }
    for list in ["revisions", "activity"] {
        for (query, error, field) in [
            ("page=0", "invalid_page", "page"),
            ("perPage=1000", "invalid_per_page", "perPage"),
            ("sort=reason", "invalid_sort", "sort"),
            ("order=up", "invalid_order", "order"),
            ("id=1", "unknown_filter", "id"),
        ] {
            let path = format!("{resource}/{live}/{list}?{query}");
            let status = StatusCode::UNPROCESSABLE_ENTITY;
            let body = expect(path, Some(editor), status, error).await;
            assert_eq!(body["field"], field, "{list}?{query}");
        }
    }
}
