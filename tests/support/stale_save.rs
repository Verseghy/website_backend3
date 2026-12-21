//! The version that an admin update states (ADR 0064), for the request tests.
//!
//! Every update, image upload and single state step of an admin record sends
//! the version of the record that the form read: its `updated_at`, as the
//! record's answer has it (`version`). The tests of what an update does with
//! its fields send the version that is stored when they send the request,
//! through [`versioned_body`] in their `send` helpers, as the admin does with
//! a form that nobody else saved meanwhile. What a stale version does is
//! `tests/requests/admin_stale_save.rs`'s, which sends its versions itself.

use axum::http::Method;
use chrono::{DateTime, FixedOffset, Utc};
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement};
use serde_json::{Value, json};

/// The version that a request states for a record that does not exist: no
/// stored row has it, so the request reaches the `404` of a missing record,
/// which the handlers answer before they compare versions.
pub const NO_RECORD_VERSION: &str = "2000-01-01T00:00:00Z";

/// The tables of the admin records whose updates state a version. The site
/// settings' route has no id, so their request tests state theirs themselves
/// (`tests/requests/admin_site_settings.rs`).
const TABLES: &[&str] = &[
    "labels",
    "authors",
    "posts",
    "pages",
    "menu_items",
    "dishes",
    "colleagues",
    "users",
    "events",
    "diaktoll_issues",
    "banners",
    "canteen_days",
    "notices",
];

/// The table of the records whose routes start with `segment`, of
/// [`TABLES`]: the segment is the table's name, with a hyphen for an
/// underscore (`/menu-items` for `menu_items`).
///
/// - `segment`: the first segment of the path below `/api/admin/`.
fn table_of(segment: &str) -> Option<&'static str> {
    TABLES
        .iter()
        .copied()
        .find(|table| table.replace('_', "-") == segment)
}

/// The version of record `id` in `table` as the admin API sends it, an RFC
/// 3339 instant in UTC with the stored microseconds; `None` when no row, live
/// or trashed, has the id.
///
/// - `db`: the test's database.
/// - `table`: one of the record tables, such as `labels`.
/// - `id`: the record's id.
pub async fn version_of(db: &DatabaseConnection, table: &str, id: i64) -> Option<Value> {
    assert!(TABLES.contains(&table), "no versioned table {table}");
    let sql = format!("SELECT updated_at FROM {table} WHERE id = $1");
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            &sql,
            [id.into()],
        ))
        .await
        .expect(&sql)?;
    let stored: DateTime<FixedOffset> = row.try_get_by_index(0).expect("updated_at");
    Some(wire_version(stored.with_timezone(&Utc)))
}

/// `instant` as the admin API writes a version.
///
/// - `instant`: the stored `updated_at`.
#[must_use]
pub fn wire_version(instant: DateTime<Utc>) -> Value {
    serde_json::to_value(instant).expect("an instant serializes")
}

/// `body` as a request to `path` sends it when the request states a version:
/// with the record's stored version as `version` for a `PUT` of
/// `/api/admin/<table>/<id>` and a `POST` of
/// `/api/admin/users/<id>/activate` or `.../deactivate`, when `body` is a JSON
/// object without one. A record that does not exist gets
/// [`NO_RECORD_VERSION`]. Anything else is sent as it is, so a refused shape
/// stays refused for its own reason.
///
/// - `db`: the test's database.
/// - `method`: the request's method.
/// - `path`: the request's path.
/// - `body`: the body as the test wrote it.
pub async fn versioned_body(
    db: &DatabaseConnection,
    method: &Method,
    path: &str,
    body: &Value,
) -> Value {
    let mut body = body.clone();
    if let (Some((table, id)), Some(members)) =
        (versioned_route(method, path), body.as_object_mut())
        && !members.contains_key("version")
    {
        let version = match id {
            Some(id) => version_of(db, table, id).await,
            None => None,
        };
        members.insert(
            "version".to_owned(),
            version.unwrap_or_else(|| json!(NO_RECORD_VERSION)),
        );
    }
    body
}

/// The table and, when the path names it as a number, the id of the record
/// whose version a request of `method` to `path` states; `None` for a request
/// that states none.
///
/// - `method`: the request's method.
/// - `path`: the request's path, without a query.
fn versioned_route(method: &Method, path: &str) -> Option<(&'static str, Option<i64>)> {
    let rest = path.strip_prefix("/api/admin/")?;
    let (segment, rest) = rest.split_once('/')?;
    let table = table_of(segment)?;
    let id = match (method, rest.split_once('/')) {
        (&Method::PUT, None) => rest,
        (&Method::POST, Some((id, "activate" | "deactivate"))) if table == "users" => id,
        _ => return None,
    };
    Some((table, id.parse().ok()))
}

/// The `VersionRequest` of record `id` in `table`, as the first part of an
/// image upload or the body of a state step sends it: the stored version, or
/// [`NO_RECORD_VERSION`] for a record that does not exist.
///
/// - `db`: the test's database.
/// - `table`: one of the record tables.
/// - `id`: the record's id.
pub async fn version_request(db: &DatabaseConnection, table: &str, id: i64) -> Value {
    let version = version_of(db, table, id).await;
    json!({"version": version.unwrap_or_else(|| json!(NO_RECORD_VERSION))})
}

#[test]
fn a_versioned_route_names_its_table_and_perhaps_its_id() {
    for (method, path, expected) in [
        (
            Method::PUT,
            "/api/admin/labels/7",
            Some(("labels", Some(7))),
        ),
        (Method::PUT, "/api/admin/users/abc", Some(("users", None))),
        (
            Method::POST,
            "/api/admin/users/7/deactivate",
            Some(("users", Some(7))),
        ),
        (
            Method::POST,
            "/api/admin/users/7/activate",
            Some(("users", Some(7))),
        ),
        (Method::POST, "/api/admin/labels", None),
        (Method::PUT, "/api/admin/labels", None),
        (Method::POST, "/api/admin/labels/7/restore", None),
        (Method::POST, "/api/admin/users/bulk-deactivate", None),
        (Method::POST, "/api/admin/posts/7/images", None),
        (Method::PUT, "/api/admin/pages/7", Some(("pages", Some(7)))),
        (
            Method::PUT,
            "/api/admin/menu-items/7",
            Some(("menu_items", Some(7))),
        ),
        (
            Method::PUT,
            "/api/admin/colleagues/7",
            Some(("colleagues", Some(7))),
        ),
        (Method::POST, "/api/admin/colleagues", None),
        (Method::PUT, "/api/admin/menu_items/7", None),
        (
            Method::PUT,
            "/api/admin/dishes/7",
            Some(("dishes", Some(7))),
        ),
        (Method::POST, "/api/admin/dishes", None),
        (
            Method::PUT,
            "/api/admin/diaktoll-issues/7",
            Some(("diaktoll_issues", Some(7))),
        ),
        (Method::PUT, "/api/admin/diaktoll_issues/7", None),
        (Method::POST, "/api/admin/diaktoll-issues/7/restore", None),
        (
            Method::PUT,
            "/api/admin/banners/7",
            Some(("banners", Some(7))),
        ),
        // A move states no version (ADR 0082, as ADR 0080 §2 for the menu).
        (Method::POST, "/api/admin/banners/7/move", None),
        (
            Method::PUT,
            "/api/admin/canteen-days/7",
            Some(("canteen_days", Some(7))),
        ),
        (Method::POST, "/api/admin/canteen-days", None),
        (Method::PUT, "/api/admin/canteen_days/7", None),
        (Method::PUT, "/api/v1/labels/7", None),
    ] {
        assert_eq!(versioned_route(&method, path), expected, "{method} {path}");
    }
}

/// The `VersionRequest` that an image upload to `path` sends as its first
/// part, `fields`: the stored version of the record that the path names, or
/// [`NO_RECORD_VERSION`] for one that does not exist; `None` for a path that
/// is no image upload of an existing record (`/api/admin/authors/<id>/image`,
/// `/api/admin/colleagues/<id>/image`, `/api/admin/posts/<id>/index_image`,
/// `/api/admin/posts/<id>/images`).
///
/// - `db`: the test's database.
/// - `path`: the request's path.
pub async fn image_upload_version(db: &DatabaseConnection, path: &str) -> Option<Value> {
    let (table, id) = image_route(path)?;
    Some(match id {
        Some(id) => version_request(db, table, id).await,
        None => json!({"version": NO_RECORD_VERSION}),
    })
}

/// The table and, when the path names it as a number, the id of the record
/// whose image an upload to `path` changes; `None` for any other path.
///
/// - `path`: the request's path, without a query.
fn image_route(path: &str) -> Option<(&'static str, Option<i64>)> {
    let rest = path.strip_prefix("/api/admin/")?;
    let (table, rest) = rest.split_once('/')?;
    let (id, target) = rest.split_once('/')?;
    let table = match (table, target) {
        ("authors", "image") => "authors",
        ("colleagues", "image") => "colleagues",
        ("posts", "index_image" | "images") => "posts",
        _ => return None,
    };
    Some((table, id.parse().ok()))
}

#[test]
fn an_image_route_names_its_table_and_perhaps_its_id() {
    for (path, expected) in [
        ("/api/admin/authors/7/image", Some(("authors", Some(7)))),
        (
            "/api/admin/colleagues/7/image",
            Some(("colleagues", Some(7))),
        ),
        ("/api/admin/posts/7/index_image", Some(("posts", Some(7)))),
        ("/api/admin/posts/abc/images", Some(("posts", None))),
        ("/api/admin/posts/7/image", None),
        ("/api/admin/posts", None),
        ("/api/admin/media/files", None),
    ] {
        assert_eq!(image_route(path), expected, "{path}");
    }
}

/// `answer` without the `version` of its record or records, for the tests
/// that compare an answer with the exact DTO beside its version: a record, an
/// array of records, or a list page (`data` and `total`). Each version taken
/// out must be an RFC 3339 instant in UTC; that it is the stored one is
/// `tests/requests/admin_stale_save.rs`'s to check.
///
/// - `answer`: the answer's JSON body.
///
/// # Panics
///
/// When a record has no `version`, or one that is not such an instant.
#[must_use]
pub fn unversioned(mut answer: Value) -> Value {
    if let Some(rows) = answer.get_mut("data").and_then(Value::as_array_mut) {
        rows.iter_mut().for_each(take_version);
    } else if let Some(rows) = answer.as_array_mut() {
        rows.iter_mut().for_each(take_version);
    } else {
        take_version(&mut answer);
    }
    answer
}

/// Takes the `version` out of one record and checks its form.
///
/// - `record`: a record's JSON object.
fn take_version(record: &mut Value) {
    let shown = record.to_string();
    let version = record
        .as_object_mut()
        .and_then(|members| members.remove("version"))
        .unwrap_or_else(|| panic!("a record with its version: {shown}"));
    let text = version
        .as_str()
        .unwrap_or_else(|| panic!("a text version: {shown}"));
    let instant = DateTime::parse_from_rfc3339(text).unwrap_or_else(|_| panic!("{text}"));
    assert_eq!(
        wire_version(instant.with_timezone(&Utc)),
        version,
        "{shown}"
    );
}

#[test]
fn a_version_is_taken_out_of_a_record_a_list_and_a_page() {
    let version = "2026-12-09T08:00:00.000001Z";
    let record = json!({"id": 1, "version": version});
    assert_eq!(unversioned(record.clone()), json!({"id": 1}));
    assert_eq!(
        unversioned(json!([record.clone(), record.clone()])),
        json!([{"id": 1}, {"id": 1}])
    );
    assert_eq!(
        unversioned(json!({"data": [record], "total": 1})),
        json!({"data": [{"id": 1}], "total": 1})
    );
    assert_eq!(
        unversioned(json!({"data": [], "total": 0})),
        json!({"data": [], "total": 0})
    );
}

#[test]
#[should_panic(expected = "a record with its version")]
fn a_record_without_its_version_is_refused() {
    let _ = unversioned(json!({"id": 1}));
}

#[test]
#[should_panic(expected = "2026-12-09T08:00:00+01:00")]
fn a_version_in_another_form_is_refused() {
    let _ = unversioned(json!({"id": 1, "version": "2026-12-09T08:00:00+01:00"}));
}
