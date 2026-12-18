//! `POST /api/admin/diaktoll-issues` and `PUT /api/admin/diaktoll-issues/{id}`
//! (parity NEW-04, SHR-09, SHR-10, SHR-13; ADR 0007 §4, ADR 0010, ADR 0011
//! §2-§7, ADR 0015 §5, ADR 0019 §5, ADR 0021 §4, ADR 0064).
//!
//! Who may write: `edit diaktoll` only, which the admin role holds besides an
//! extra grant; any other account gets `403`, `manage media` alone included,
//! and nobody without a session gets past `401`, before the body is read.
//! What a write answers: the saved issue, its title trimmed and its paths as
//! sent (`201` for a create, `200` for an edit), with its audit columns, its
//! revision and its one activity entry, labelled with its title, written in
//! one transaction; `422 invalid_body` for a body that is not the request; a
//! `422` on the first field that breaks a rule; a `422` on `pdf` when the
//! picked file is missing from the media library or holds no PDF, which a
//! create always reads and an edit only when it picks another PDF; `404` for
//! an edit of an issue that is missing or in the trash, and `409` for one
//! based on a version that changed meanwhile, before its PDF is read; `500`
//! when the media volume is not mounted. A refused write writes nothing. An
//! issue's history, the routes of the „Előzmények” panel, is read with
//! `edit diaktoll` only (`assert_history_routes`), and its revision holds the
//! five fields that a revert loads into the form (ADR 0011 §4, §8).
//!
//! Every request carries the admin origin in `Origin`, as the admin UI's does
//! (ADR 0044). Every account, title and file is invented.

use std::fs;

use axum::http::{Method, StatusCode};
use axum_test::TestServer;
use backend3::{
    controllers::admin::{JSON_BODY_LIMIT, media_library::MediaLibrary},
    domain::{
        activity::{Action, Actor},
        authz::{Permission, Role},
        revision::Reason,
    },
    models::{activity_log, diaktoll_issues, revisions, users::Model as User},
};
use loco_rs::app::AppContext;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, QueryOrder, Statement,
};
use serde_json::{Value, json};

use super::{
    admin_authors_write::{assert_envelope, granted, request_id, send, send_raw, write},
    admin_media_upload::use_volume,
};
use crate::support::{
    TempMedia, admin_probe::account_with, history::assert_history_routes, stale_save::version_of,
    with_server,
};

/// The list route, where a create posts.
const LIST: &str = "/api/admin/diaktoll-issues";

/// The PDF that most saves pick.
const PDF: &str = "uploads/diaktoll/2021osz.pdf";

/// A second PDF of the folder, in a subfolder.
const OTHER_PDF: &str = "uploads/diaktoll/regi/2020tavasz.pdf";

/// The first bytes of an invented PDF.
const PDF_BYTES: &[u8] = b"%PDF-1.7\nan invented issue";

/// Writes `bytes` at `path` below the media root that the app uses now, with
/// the folders it needs.
///
/// - `ctx`: the test's application, whose media library handle names the
///   root (`use_volume` points it at a volume of the test's own).
/// - `path`: the file's path below the root, such as `uploads/diaktoll/a.pdf`.
/// - `bytes`: its content.
pub(super) fn place_file(ctx: &AppContext, path: &str, bytes: &[u8]) {
    let library = ctx
        .shared_store
        .get::<MediaLibrary>()
        .expect("App::after_context registers the media library");
    let file = library.media.root.join(path);
    fs::create_dir_all(file.parent().expect("a folder")).expect("create the folders");
    fs::write(&file, bytes).expect("write the file");
}

/// A volume of the test's own with the two PDFs of [`PDF`] and
/// [`OTHER_PDF`], which the app's media library reads until it is dropped.
fn volume_with_pdfs(ctx: &AppContext) -> TempMedia {
    let volume = use_volume(ctx, 0);
    place_file(ctx, PDF, PDF_BYTES);
    place_file(ctx, OTHER_PDF, PDF_BYTES);
    volume
}

/// An account with `edit diaktoll` as its only grant.
async fn editor(ctx: &AppContext) -> User {
    granted(ctx, "diaktoll@example.test", &[Permission::EditDiaktoll]).await
}

/// A save body of `title` on `date` with `pdf`, no cover and not published.
fn issue(title: &str, date: &str, pdf: &str) -> Value {
    json!({
        "title": title,
        "date": date,
        "pdf": pdf,
        "cover_image": null,
        "published": false,
    })
}

/// Creates an issue through the API as `user` and returns its answer.
async fn create(server: &TestServer, ctx: &AppContext, user: &User, body: &Value) -> Value {
    let response = send(server, ctx, &Method::POST, LIST, user, body).await;
    assert_eq!(response.status_code(), StatusCode::CREATED, "{body}");
    response.json::<Value>()
}

/// The id of an issue answer.
fn id_of(issue: &Value) -> i64 {
    issue["id"].as_i64().expect("an id")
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

/// The number of issues, revisions and activity entries.
async fn totals(ctx: &AppContext) -> [i64; 3] {
    let mut counts = [0; 3];
    for (total, table) in counts
        .iter_mut()
        .zip(["diaktoll_issues", "revisions", "activity_log"])
    {
        *total = count(ctx, &format!("SELECT count(*) FROM {table}")).await;
    }
    counts
}

/// The stored issue `id`.
async fn stored(ctx: &AppContext, id: i64) -> diaktoll_issues::Model {
    diaktoll_issues::Entity::find_by_id(id)
        .one(&ctx.db)
        .await
        .expect("read the issue")
        .expect("the issue exists")
}

/// The revisions of issue `id`, oldest first, and its activity entries,
/// oldest first.
async fn history(ctx: &AppContext, id: i64) -> (Vec<revisions::Model>, Vec<activity_log::Model>) {
    let entries = activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("diaktoll_issues"))
        .filter(activity_log::Column::EntityId.eq(id))
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the entries");
    let revisions = revisions::Model::for_record(&ctx.db, "diaktoll_issues", id)
        .await
        .expect("read the revisions");
    (revisions, entries)
}

/// Asserts the `422` of `code` on `field`, without params.
fn assert_field_refusal(response: &axum_test::TestResponse, code: &str, field: &str, case: &str) {
    assert_envelope(
        response,
        StatusCode::UNPROCESSABLE_ENTITY,
        code,
        &json!(field),
        &json!({}),
        case,
    );
}

#[tokio::test]
async fn every_account_with_edit_diaktoll_may_create_and_edit_issues() {
    // ADR 0007 §2, §4: the admin role holds it, and an extra grant gives it.
    with_server(|server, ctx| async move {
        let _volume = volume_with_pdfs(&ctx);
        let accounts = [
            editor(&ctx).await,
            granted(
                &ctx,
                "mindketto@example.test",
                &[Permission::EditDiaktoll, Permission::ManageMedia],
            )
            .await,
            account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await,
        ];
        for user in &accounts {
            let created = create(&server, &ctx, user, &issue("Ősz", "2021-11-15", PDF)).await;
            let path = format!("{LIST}/{}", id_of(&created));
            let edit = issue("Tavasz", "2022-04-20", OTHER_PDF);
            let edited = send(&server, &ctx, &Method::PUT, &path, user, &edit).await;
            assert_eq!(edited.status_code(), StatusCode::OK, "{:?}", user.email);
        }
    })
    .await;
}

#[tokio::test]
async fn every_account_without_edit_diaktoll_is_refused_before_the_body_is_read() {
    // ADR 0007 §5: the guard answers before the handler runs; ADR 0019 §5's
    // `manage media` gives no write of its own.
    with_server(|server, ctx| async move {
        let _volume = volume_with_pdfs(&ctx);
        let created = create(
            &server,
            &ctx,
            &editor(&ctx).await,
            &issue("Ősz", "2021-11-15", PDF),
        )
        .await;
        let id = id_of(&created);
        let before = totals(&ctx).await;
        let refused = [
            granted(&ctx, "mediatar@example.test", &[Permission::ManageMedia]).await,
            granted(&ctx, "esemeny@example.test", &[Permission::EditEvents]).await,
            account_with(
                &ctx,
                "iro@example.test",
                &[Role::Writer, Role::Supervisor, Role::Secretary],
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
            for (method, path) in [
                (Method::POST, LIST.to_owned()),
                (Method::PUT, format!("{LIST}/{id}")),
            ] {
                for body in [
                    issue("Tilos", "2021-11-15", PDF).to_string(),
                    "not JSON".to_owned(),
                ] {
                    assert_envelope(
                        &send_raw(&server, &ctx, &method, &path, user, body).await,
                        status,
                        code,
                        &Value::Null,
                        &json!({}),
                        &format!("{:?} {method}", user.map(|user| &user.email)),
                    );
                }
            }
        }
        assert_eq!(totals(&ctx).await, before, "a refused write writes nothing");
    })
    .await;
}

#[tokio::test]
async fn a_create_answers_201_with_the_trimmed_issue_and_writes_its_safety_net() {
    with_server(|server, ctx| async move {
        let _volume = volume_with_pdfs(&ctx);
        let user = editor(&ctx).await;
        let body = json!({
            "title": "  2021 ősz\t",
            "date": "2021-11-15",
            "pdf": PDF,
            "cover_image": "uploads/Képek/borító.jpg",
            "published": true,
        });
        let response = send(&server, &ctx, &Method::POST, LIST, &user, &body).await;
        assert_eq!(response.status_code(), StatusCode::CREATED);
        assert_eq!(response.header("cache-control"), "no-store");
        let created = response.json::<Value>();
        let id = id_of(&created);
        let row = stored(&ctx, id).await;
        let version = serde_json::to_value(row.updated_at.to_utc()).expect("an instant");
        assert_eq!(
            created,
            json!({
                "id": id,
                "title": "2021 ősz",
                "date": "2021-11-15",
                "pdf": PDF,
                "pdf_src": "/storage/uploads/diaktoll/2021osz.pdf",
                "cover_image": "uploads/Képek/borító.jpg",
                "cover_image_src": "/storage/uploads/K%C3%A9pek/bor%C3%ADt%C3%B3.jpg",
                "published": true,
                "version": version,
            })
        );
        // The day's Budapest midnight, in winter time 23:00 UTC the day
        // before (ADR 0010 point 2).
        assert_eq!(
            serde_json::to_value(row.date.to_utc()).expect("an instant"),
            json!("2021-11-14T23:00:00Z")
        );
        assert_eq!(
            (row.created_by, row.updated_by, row.deleted_at),
            (Some(user.id), Some(user.id), None)
        );
        let (revisions, entries) = history(&ctx, id).await;
        assert_eq!(revisions.len(), 1);
        assert_eq!(revisions[0].reason(), Ok(Reason::Create));
        assert_eq!(
            revisions[0].snapshot,
            json!({
                "title": "2021 ősz",
                "date": "2021-11-15",
                "pdf": PDF,
                "cover_image": "uploads/Képek/borító.jpg",
                "published": true,
            })
        );
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].action(), Ok(Action::Create));
        assert_eq!(entries[0].actor(), Ok(Actor::User(user.id)));
        assert_eq!(entries[0].label.as_deref(), Some("2021 ősz"));
        assert_eq!(entries[0].revision_id, Some(revisions[0].id));
        assert_eq!(
            entries[0].request_id.as_deref(),
            Some(request_id(&response).as_str())
        );

        // An edit writes the next revision and an `update` entry that lists
        // what it changed; an empty cover is none.
        let path = format!("{LIST}/{id}");
        let mut edit = issue("2021 ősz", "2021-11-16", OTHER_PDF);
        edit["cover_image"] = json!(" ");
        let response = send(&server, &ctx, &Method::PUT, &path, &user, &edit).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let edited = response.json::<Value>();
        assert_eq!(
            (
                edited["date"].clone(),
                edited["pdf"].clone(),
                edited["cover_image"].clone()
            ),
            (json!("2021-11-16"), json!(OTHER_PDF), Value::Null)
        );
        let (revisions, entries) = history(&ctx, id).await;
        assert_eq!(revisions.len(), 2);
        assert_eq!(revisions[1].reason(), Ok(Reason::Update));
        assert_eq!(entries[1].action(), Ok(Action::Update));
        assert_eq!(
            entries[1]
                .details
                .as_ref()
                .map(|details| &details["changed_fields"]),
            Some(&json!(["cover_image", "date", "pdf", "published"]))
        );
    })
    .await;
}

/// The refused bodies of `every_field_rule_is_a_422_on_its_field_and_writes_nothing`,
/// each with the code, the field and the `params` of its `422`.
fn field_rule_cases() -> Vec<(Value, &'static str, &'static str, Value)> {
    let valid = issue("Ősz", "2021-11-15", PDF);
    let with = |field: &'static str, value: Value, code: &'static str, params: Value| {
        let mut body = valid.clone();
        body[field] = value;
        (body, code, field, params)
    };
    let none = || json!({});
    let pdf = |path: &str| with("pdf", json!(path), "field_invalid_library_pdf", none());
    let outside = |path: &str| {
        let folder = json!({"folder": "uploads/diaktoll"});
        with("pdf", json!(path), "field_outside_library_folder", folder)
    };
    let cover = |path: &str| {
        with(
            "cover_image",
            json!(path),
            "field_invalid_library_image",
            none(),
        )
    };
    let too_long = format!("{}x", "ő".repeat(255));
    vec![
        with("title", json!(""), "field_required", none()),
        with("title", json!(" \t\n"), "field_required", none()),
        with(
            "title",
            json!(too_long),
            "field_too_long",
            json!({"max": 255}),
        ),
        with(
            "title",
            json!("Ő\u{0}sz"),
            "field_invalid_character",
            none(),
        ),
        with("date", Value::Null, "field_required", none()),
        // A day after the years whose midnights backend3 knows.
        with(
            "date",
            json!("2100-01-01"),
            "field_invalid_day",
            json!({"max_year": 2099}),
        ),
        with("pdf", json!(""), "field_required", none()),
        with("pdf", json!("  "), "field_required", none()),
        pdf("uploads/diaktoll/2021osz.docx"),
        pdf("uploads/diaktoll/.pdf"),
        pdf("uploads/diaktoll/../titok.pdf"),
        pdf("https://example.test/2021osz.pdf"),
        pdf("/storage/uploads/diaktoll/2021osz.pdf"),
        with(
            "pdf",
            json!("uploads/diaktoll/a\u{0}.pdf"),
            "field_invalid_character",
            none(),
        ),
        outside("uploads/docs/2021osz.pdf"),
        outside("uploads/diaktoll2/2021osz.pdf"),
        cover("uploads/diaktoll/2021osz.pdf"),
        cover("https://example.test/kep.jpg"),
        cover("uploads"),
        // The fields in the form's order: the title first.
        (
            json!({"title": " ", "date": null, "pdf": "", "cover_image": "x", "published": false}),
            "field_required",
            "title",
            none(),
        ),
    ]
}

#[tokio::test]
async fn every_field_rule_is_a_422_on_its_field_and_writes_nothing() {
    with_server(|server, ctx| async move {
        let _volume = volume_with_pdfs(&ctx);
        let user = editor(&ctx).await;
        let created = create(&server, &ctx, &user, &issue("Ősz", "2021-11-15", PDF)).await;
        let before = totals(&ctx).await;
        let longest = "ő".repeat(255);
        for (body, code, field, params) in field_rule_cases() {
            for (method, path) in [
                (Method::POST, LIST.to_owned()),
                (Method::PUT, format!("{LIST}/{}", id_of(&created))),
            ] {
                assert_envelope(
                    &send(&server, &ctx, &method, &path, &user, &body).await,
                    StatusCode::UNPROCESSABLE_ENTITY,
                    code,
                    &json!(field),
                    &params,
                    &format!("{method} {code} {body}"),
                );
            }
        }
        assert_eq!(totals(&ctx).await, before, "a refused write writes nothing");
        assert_eq!(stored(&ctx, id_of(&created)).await.title, "Ősz");
        // 255 characters, trimmed, are within the limit; the year 2099 too.
        let response = send(
            &server,
            &ctx,
            &Method::POST,
            LIST,
            &user,
            &issue(&format!(" {longest} "), "2099-12-31", PDF),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::CREATED);
        assert_eq!(response.json::<Value>()["title"], json!(longest));
    })
    .await;
}

#[tokio::test]
async fn the_picked_pdf_is_read_and_a_missing_file_or_one_that_holds_no_pdf_is_refused() {
    // ADR 0019 §5, ADR 0015 §5: the PDF comes from the media library.
    with_server(|server, ctx| async move {
        let _volume = volume_with_pdfs(&ctx);
        place_file(&ctx, "uploads/diaktoll/kep.pdf", b"\xFF\xD8\xFF\xE0 a JPEG");
        place_file(&ctx, "uploads/diaktoll/ures.pdf", b"");
        place_file(&ctx, "uploads/diaktoll/mappa.pdf/a.pdf", PDF_BYTES);
        // In upper case: the extension is compared without case, the content
        // decides.
        place_file(&ctx, "uploads/diaktoll/NAGY.PDF", PDF_BYTES);
        let user = editor(&ctx).await;
        let created = create(&server, &ctx, &user, &issue("Ősz", "2021-11-15", PDF)).await;
        let path = format!("{LIST}/{}", id_of(&created));
        let before = totals(&ctx).await;
        for (pdf, code) in [
            ("uploads/diaktoll/nincs.pdf", "field_missing_library_file"),
            (
                "uploads/diaktoll/nincs/sehol.pdf",
                "field_missing_library_file",
            ),
            // A folder whose name ends in `.pdf` is no file.
            ("uploads/diaktoll/mappa.pdf", "field_missing_library_file"),
            ("uploads/diaktoll/kep.pdf", "field_not_pdf"),
            ("uploads/diaktoll/ures.pdf", "field_not_pdf"),
        ] {
            for (method, path) in [(Method::POST, LIST), (Method::PUT, path.as_str())] {
                assert_field_refusal(
                    &send(
                        &server,
                        &ctx,
                        &method,
                        path,
                        &user,
                        &issue("Új", "2022-04-20", pdf),
                    )
                    .await,
                    code,
                    "pdf",
                    &format!("{method} {pdf}"),
                );
            }
        }
        assert_eq!(totals(&ctx).await, before, "a refused file writes nothing");
        let upper = issue("Nagy", "2022-04-20", "uploads/diaktoll/NAGY.PDF");
        assert_eq!(
            send(&server, &ctx, &Method::PUT, &path, &user, &upper)
                .await
                .status_code(),
            StatusCode::OK
        );

        // An edit that keeps the stored PDF does not read it again: an issue
        // whose file went away meanwhile still takes a new title.
        let kept = issue("Nagy", "2022-04-20", "uploads/diaktoll/NAGY.PDF");
        fs::remove_file(
            ctx.shared_store
                .get::<MediaLibrary>()
                .expect("the handle")
                .media
                .root
                .join("uploads/diaktoll/NAGY.PDF"),
        )
        .expect("remove the file");
        let mut renamed = kept.clone();
        renamed["title"] = json!("Nagybetűs");
        let response = send(&server, &ctx, &Method::PUT, &path, &user, &renamed).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.json::<Value>()["title"], json!("Nagybetűs"));
        // A create with the same path reads it, and refuses it.
        assert_field_refusal(
            &send(&server, &ctx, &Method::POST, LIST, &user, &kept).await,
            "field_missing_library_file",
            "pdf",
            "a create of the removed file",
        );
    })
    .await;
}

#[tokio::test]
async fn a_media_volume_that_is_not_mounted_is_an_internal_error_that_writes_nothing() {
    // ADR 0015 §3: without the root no file of the library can be told.
    with_server(|server, ctx| async move {
        let volume = volume_with_pdfs(&ctx);
        let user = editor(&ctx).await;
        let created = create(&server, &ctx, &user, &issue("Ősz", "2021-11-15", PDF)).await;
        let path = format!("{LIST}/{}", id_of(&created));
        fs::remove_dir_all(&volume.settings().root).expect("unmount the volume");
        let before = totals(&ctx).await;
        for (method, path) in [(Method::POST, LIST), (Method::PUT, path.as_str())] {
            let response = send(
                &server,
                &ctx,
                &method,
                path,
                &user,
                &issue("Új", "2022-04-20", OTHER_PDF),
            )
            .await;
            assert_eq!(
                response.status_code(),
                StatusCode::INTERNAL_SERVER_ERROR,
                "{method}"
            );
        }
        assert_eq!(totals(&ctx).await, before);
    })
    .await;
}

#[tokio::test]
async fn a_body_that_is_not_the_issue_request_is_refused_whole() {
    // SHR-10: the id, the addresses and the audit and trash columns are not
    // writable; every member is required, the date and the cover may be
    // `null`, and a date is `YYYY-MM-DD`.
    with_server(|server, ctx| async move {
        let _volume = volume_with_pdfs(&ctx);
        let user = editor(&ctx).await;
        let created = create(&server, &ctx, &user, &issue("Ősz", "2021-11-15", PDF)).await;
        let id = id_of(&created);
        let before = totals(&ctx).await;
        let invalid = (StatusCode::UNPROCESSABLE_ENTITY, "invalid_body");
        let head = r#"{"title":"Ősz""#;
        let oversized = format!("{head}{}}}", " ".repeat(JSON_BODY_LIMIT - head.len()));
        let too_large = (StatusCode::PAYLOAD_TOO_LARGE, "body_too_large");
        let valid = issue("Ősz", "2021-11-15", PDF);
        let with = |member: &str, value: Value| {
            let mut body = valid.clone();
            body[member] = value;
            body.to_string()
        };
        let without = |member: &str| {
            let mut body = valid.clone();
            body.as_object_mut().expect("an object").remove(member);
            body.to_string()
        };
        for (body, (status, code)) in [
            (with("id", json!(id)), invalid),
            (with("deleted_at", Value::Null), invalid),
            (with("pdf_src", json!("/storage/x.pdf")), invalid),
            (with("file", json!("x.pdf")), invalid),
            (with("date", json!("2021.11.15")), invalid),
            (with("date", json!("2021-11-15 00:00:00")), invalid),
            (with("date", json!("2021-02-30")), invalid),
            (with("date", json!(20_211_115)), invalid),
            (with("title", Value::Null), invalid),
            (with("title", json!(5)), invalid),
            (with("pdf", Value::Null), invalid),
            (with("cover_image", json!(false)), invalid),
            (with("published", Value::Null), invalid),
            (with("published", json!("true")), invalid),
            (without("date"), invalid),
            (without("cover_image"), invalid),
            (without("published"), invalid),
            (without("pdf"), invalid),
            (json!(["Ősz", "2021-11-15", PDF]).to_string(), invalid),
            (r#"{"title":"#.to_owned(), invalid),
            (String::new(), invalid),
            (oversized, too_large),
        ] {
            for (method, path) in [
                (Method::POST, LIST.to_owned()),
                (Method::PUT, format!("{LIST}/{id}")),
            ] {
                let start: String = body.chars().take(60).collect();
                // An edit that is a JSON object below the limit states the
                // stored version, so the case is its only fault.
                let response = match serde_json::from_str::<Value>(&body) {
                    Ok(object @ Value::Object(_))
                        if method == Method::PUT && body.len() < JSON_BODY_LIMIT =>
                    {
                        send(&server, &ctx, &method, &path, &user, &object).await
                    }
                    _ => send_raw(&server, &ctx, &method, &path, Some(&user), body.clone()).await,
                };
                assert_envelope(
                    &response,
                    status,
                    code,
                    &Value::Null,
                    &json!({}),
                    &format!("{method} {start}"),
                );
            }
        }
        assert_eq!(totals(&ctx).await, before, "a refused body writes nothing");
    })
    .await;
}

#[tokio::test]
async fn an_edit_of_an_issue_that_is_missing_trashed_or_unnamable_is_404() {
    with_server(|server, ctx| async move {
        let _volume = volume_with_pdfs(&ctx);
        let user = editor(&ctx).await;
        let created = create(&server, &ctx, &user, &issue("Lomtár", "2021-11-15", PDF)).await;
        write(
            &ctx,
            &format!(
                "UPDATE diaktoll_issues SET deleted_at = CURRENT_TIMESTAMP WHERE id = {}",
                id_of(&created)
            ),
        )
        .await;
        let before = totals(&ctx).await;
        // A PDF that does not exist: the 404 comes before the file is read.
        let body = issue("Új", "2022-04-20", "uploads/diaktoll/nincs.pdf");
        for id in [
            id_of(&created).to_string(),
            "999".to_owned(),
            "0".to_owned(),
            "szam".to_owned(),
            "9007199254740992".to_owned(),
        ] {
            assert_envelope(
                &send(
                    &server,
                    &ctx,
                    &Method::PUT,
                    &format!("{LIST}/{id}"),
                    &user,
                    &body,
                )
                .await,
                StatusCode::NOT_FOUND,
                "not_found",
                &Value::Null,
                &json!({}),
                &id,
            );
        }
        assert_eq!(totals(&ctx).await, before);
    })
    .await;
}

#[tokio::test]
async fn an_edit_over_a_newer_version_is_refused_as_such_before_its_pdf_is_read() {
    // ADR 0064 §3: the version first, then every refusal that reads the
    // stored issue or its files.
    with_server(|server, ctx| async move {
        let _volume = volume_with_pdfs(&ctx);
        let user = editor(&ctx).await;
        let created = create(&server, &ctx, &user, &issue("Ősz", "2021-11-15", PDF)).await;
        let id = id_of(&created);
        let path = format!("{LIST}/{id}");
        let stale = version_of(&ctx.db, "diaktoll_issues", id)
            .await
            .expect("a version");
        write(
            &ctx,
            &format!(
                "UPDATE diaktoll_issues SET updated_at = updated_at + interval '1 second' \
                 WHERE id = {id}"
            ),
        )
        .await;
        let current = version_of(&ctx.db, "diaktoll_issues", id)
            .await
            .expect("a version");
        let before = totals(&ctx).await;
        let mut missing = issue("Új", "2022-04-20", "uploads/diaktoll/nincs.pdf");
        let mut revert = issue("Új", "2022-04-20", PDF);
        revert["revert_of"] = json!(99);
        for (body, later) in [
            (&mut missing, "field_missing_library_file"),
            (&mut revert, "invalid_revert_of"),
        ] {
            body["version"] = stale.clone();
            let refused = send(&server, &ctx, &Method::PUT, &path, &user, body).await;
            assert_envelope(
                &refused,
                StatusCode::CONFLICT,
                "record_changed",
                &Value::Null,
                &json!({}),
                later,
            );
            body["version"] = current.clone();
            let response = send(&server, &ctx, &Method::PUT, &path, &user, body).await;
            assert_eq!(
                (
                    response.status_code(),
                    response.json::<Value>()["error"].clone()
                ),
                (StatusCode::UNPROCESSABLE_ENTITY, json!(later))
            );
        }
        assert_eq!(totals(&ctx).await, before, "a refused save writes nothing");
    })
    .await;
}

#[tokio::test]
async fn an_edit_with_revert_of_is_a_revert_to_a_revision_the_issue_has() {
    // ADR 0011 §4: a revert writes a revision and a `revert` entry.
    with_server(|server, ctx| async move {
        let _volume = volume_with_pdfs(&ctx);
        let user = editor(&ctx).await;
        let created = create(&server, &ctx, &user, &issue("Ősz", "2021-11-15", PDF)).await;
        let path = format!("{LIST}/{}", id_of(&created));
        let mut body = issue("Ősz", "2021-11-15", PDF);
        body["revert_of"] = json!(2);
        assert_envelope(
            &send(&server, &ctx, &Method::PUT, &path, &user, &body).await,
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_revert_of",
            &json!("revert_of"),
            &json!({}),
            "no revision 2",
        );
        body["revert_of"] = json!(1);
        let response = send(&server, &ctx, &Method::PUT, &path, &user, &body).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let (revisions, entries) = history(&ctx, id_of(&created)).await;
        assert_eq!(revisions.len(), 2);
        assert_eq!(revisions[1].reason(), Ok(Reason::Revert));
        assert_eq!(entries[1].action(), Ok(Action::Revert));
    })
    .await;
}

#[tokio::test]
async fn an_issues_history_is_read_with_edit_diaktoll_only() {
    // ADR 0007 §4, ADR 0011 §8: `edit diaktoll`, which the list asks for;
    // neither `manage media` nor the global log's `view logs`.
    with_server(|server, ctx| async move {
        let _volume = volume_with_pdfs(&ctx);
        let user = editor(&ctx).await;
        let mut first = issue("2021 ősz", "2021-11-15", PDF);
        first["cover_image"] = json!("uploads/Képek/borító.jpg");
        let live = id_of(&create(&server, &ctx, &user, &first).await);
        let trashed = id_of(&create(&server, &ctx, &user, &issue("Régi", "2020-04-20", PDF)).await);
        write(
            &ctx,
            &format!(
                "UPDATE diaktoll_issues SET deleted_at = CURRENT_TIMESTAMP WHERE id = {trashed}"
            ),
        )
        .await;
        let media = granted(&ctx, "mediatar@example.test", &[Permission::ManageMedia]).await;
        let logs = granted(&ctx, "naplo@example.test", &[Permission::ViewLogs]).await;
        assert_history_routes(&server, &ctx, LIST, &user, &[&media, &logs], live, trashed).await;

        // What a revert loads into the form (recipe 14 step 4): the five
        // fields, the date as the form's input takes it.
        let path = format!("{LIST}/{live}/revisions/1");
        let revision = send_raw(
            &server,
            &ctx,
            &Method::GET,
            &path,
            Some(&user),
            String::new(),
        )
        .await;
        assert_eq!(revision.status_code(), StatusCode::OK, "{path}");
        assert_eq!(
            revision.json::<Value>()["fields"],
            json!([
                {"name": "title", "value": "2021 ősz", "purged_ids": []},
                {"name": "date", "value": "2021-11-15", "purged_ids": []},
                {"name": "pdf", "value": PDF, "purged_ids": []},
                {"name": "cover_image", "value": "uploads/Képek/borító.jpg", "purged_ids": []},
                {"name": "published", "value": false, "purged_ids": []},
            ])
        );
    })
    .await;
}
