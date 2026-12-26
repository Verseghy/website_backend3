//! The raw download of a post's and a page's history,
//! `GET /api/admin/<resource>/{id}/revisions/{no}/raw` (parity NEW-06;
//! ADR 0011 §4, ADR 0013 §8; editor.md §12.3, "Raw bytes").
//!
//! An `import_original` revision holds the body as the old site stored it,
//! which no sanitiser has seen. The route sends exactly those bytes, whatever
//! they look like, as a text file to save, and the headers that the whole
//! application answers leave no browser a way to show them as a page. Every
//! other revision, a revision without a body, a trashed record and every
//! name of nothing answer `404 not_found` as the other history routes do, and
//! only an account that is shown the history may download.
//!
//! The history route beside it stays what it was: the same revision's display
//! copy, sanitised. Every account, record and body is invented.

use axum::http::{Method, StatusCode};
use axum_test::{TestResponse, TestServer};
use backend3::{domain::authz::Permission, models::users::Model as User};
use loco_rs::app::AppContext;
use sea_orm::{ConnectionTrait, DbBackend, DbErr, ExecResult, Statement};
use serde_json::{Value, json};

use super::{
    admin_media_upload::use_volume,
    admin_pages_write::{self as pages, editor},
    admin_posts_write::{self as posts, granted, write, writer},
};
use crate::support::{self, trash::call};

/// A legacy body with everything that a careless answer would change or a
/// decoder would take for a mistake: a byte order mark first, all three line
/// ends, a control character, a replacement character, the Unicode line
/// separator, a character outside the first plane, a letter with its accent
/// apart, references that nobody resolved, unclosed elements, trailing
/// spaces, and markup that would act in a page.
const LEGACY: &str = "\u{feff}<center>\u{dc}nneps\u{e9}g</CENTER>\r\n<p>egy\rkett\u{151}\n\
     h\u{e1}rom\u{1}\u{fffd}\u{2028}\u{1f600}o\u{301} &nbsp;&#0;&foo; \"idéz\" 'ő' \\u0000 \\\
     <script>alert(1)</script><img src=x onerror=alert(2)>  \r\n\r\n";

/// A record of one of the two resources, and who may see its history.
struct Probe {
    /// The resource's path.
    list: &'static str,
    /// The resource's table, as the revisions and the file's name have it.
    table: &'static str,
    /// The record.
    id: i64,
    /// An account that is offered the resource's `history`.
    editor: User,
    /// Accounts that are not; for a page, one that may read the page itself
    /// for the menu form's picker.
    others: Vec<User>,
}

impl Probe {
    /// The path of revision `number`'s download.
    fn raw(&self, number: impl std::fmt::Display) -> String {
        format!("{}/{}/revisions/{number}/raw", self.list, self.id)
    }

    /// Writes revision `number` for `reason`: revision 1's fields with `body`
    /// as its body, as the importer or a save would have written it.
    async fn revision(
        &self,
        ctx: &AppContext,
        number: i32,
        reason: &str,
        body: &Value,
    ) -> Result<ExecResult, DbErr> {
        ctx.db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "INSERT INTO revisions (entity_type, entity_id, revision_no, reason, \
                 schema_version, snapshot) SELECT entity_type, entity_id, $1, $2, \
                 schema_version, jsonb_set(snapshot, '{content}', $3::text::jsonb) \
                 FROM revisions WHERE entity_type = $4 AND entity_id = $5 AND revision_no = 1",
                [
                    number.into(),
                    reason.into(),
                    body.to_string().into(),
                    self.table.into(),
                    self.id.into(),
                ],
            ))
            .await
    }
}

/// Runs `test` once for a post and once for a page, both live and with one
/// revision of their create.
async fn with_each<F, Fut>(test: F)
where
    F: Fn(TestServer, AppContext, Probe) -> Fut + Copy,
    Fut: Future<Output = ()>,
{
    support::with_server(|server, ctx| async move {
        let _volume = use_volume(&ctx, 0);
        let writer = writer(&ctx).await;
        let menu = granted(&ctx, "menu@example.test", &[Permission::EditMenu]).await;
        let post = Probe {
            list: posts::LIST,
            table: "posts",
            id: posts::create(&server, &ctx, &writer, "Hír").await,
            editor: writer,
            others: vec![menu.clone()],
        };
        test(server, ctx, post).await;
    })
    .await;
    support::with_server(|server, ctx| async move {
        let editor = editor(&ctx).await;
        let menu = granted(&ctx, "menu@example.test", &[Permission::EditMenu]).await;
        let logs = granted(&ctx, "naplo@example.test", &[Permission::ViewLogs]).await;
        let body = pages::body("Tájékoztató", None);
        let page = pages::create(&server, &ctx, &editor, &body).await;
        let page = Probe {
            list: pages::LIST,
            table: "pages",
            id: pages::id_of(&page),
            editor,
            others: vec![menu, logs],
        };
        test(server, ctx, page).await;
    })
    .await;
}

/// The values of `response`'s header `name`: none, one, or a mistake.
fn values(response: &TestResponse, name: &str) -> Vec<String> {
    response
        .headers()
        .get_all(name)
        .iter()
        .map(|value| value.to_str().expect("ASCII").to_owned())
        .collect()
}

#[tokio::test]
async fn the_download_is_the_stored_bytes_in_a_text_file_that_no_browser_shows() {
    with_each(|server, ctx, probe| async move {
        // A body over the sanitiser's input limit downloads whole: nothing
        // reads it but the database.
        let long = LEGACY.repeat(10_000);
        for (number, stored) in [(10, LEGACY), (11, ""), (12, long.as_str())] {
            probe
                .revision(&ctx, number, "import_original", &json!(stored))
                .await
                .expect("the revision");
            let path = probe.raw(number);
            let response = call(&server, &ctx, Method::GET, &path, Some(&probe.editor)).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{path}");
            let sent = response.as_bytes();
            assert!(sent == stored.as_bytes(), "{path}: other bytes");
            assert!(!sent.contains(&0), "{path}: a NUL");
            let name = format!("{}-{}-revision-{number}.txt", probe.table, probe.id);
            // As the whole application answers: what the route sets, what the
            // table's layer sets, and the policy of every API answer, each
            // once and none changed by a middleware.
            for (header, value) in [
                ("content-type", "text/plain; charset=utf-8".to_owned()),
                (
                    "content-disposition",
                    format!("attachment; filename=\"{name}\""),
                ),
                ("x-content-type-options", "nosniff".to_owned()),
                ("cache-control", "no-store".to_owned()),
                (
                    "content-security-policy",
                    "default-src 'none'; frame-ancestors 'none'; base-uri 'none'; \
                     form-action 'none'"
                        .to_owned(),
                ),
            ] {
                assert_eq!(values(&response, header), [value], "{path}: {header}");
            }
            for header in ["access-control-allow-origin", "etag", "last-modified"] {
                assert_eq!(values(&response, header), [""; 0], "{path}: {header}");
            }
        }

        // The history itself still sends the display copy alone.
        let path = format!("{}/{}/revisions/10", probe.list, probe.id);
        let shown = call(&server, &ctx, Method::GET, &path, Some(&probe.editor)).await;
        assert_eq!(shown.status_code(), StatusCode::OK, "{path}");
        let shown = shown.text();
        assert!(shown.contains("\u{dc}nneps\u{e9}g"), "{shown}");
        for markup in ["<script", "onerror", "center>"] {
            assert!(!shown.contains(markup), "{markup}: {shown}");
        }
    })
    .await;
}

#[tokio::test]
async fn no_stored_body_holds_a_nul() {
    with_each(|server, ctx, probe| async move {
        // `jsonb` refuses U+0000 (and half of a surrogate pair), so a file
        // that a program could cut at a NUL cannot be stored.
        for (number, body) in [(10, r#""egy\u0000kettő""#), (11, r#""egy\ud83dkettő""#)] {
            let refused = ctx
                .db
                .execute_raw(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    "INSERT INTO revisions (entity_type, entity_id, revision_no, reason, \
                     schema_version, snapshot) VALUES ($1, $2, $3, 'import_original', 1, \
                     jsonb_build_object('content', $4::text::jsonb))",
                    [
                        probe.table.into(),
                        probe.id.into(),
                        number.into(),
                        body.into(),
                    ],
                ))
                .await;
            assert!(refused.is_err(), "{body} was stored");
            let path = probe.raw(number);
            let response = call(&server, &ctx, Method::GET, &path, Some(&probe.editor)).await;
            assert_eq!(response.status_code(), StatusCode::NOT_FOUND, "{path}");
        }
    })
    .await;
}

#[tokio::test]
async fn every_other_revision_and_every_name_of_nothing_is_not_found() {
    with_each(|server, ctx, probe| async move {
        let not_found = async |path: String| {
            let response = call(&server, &ctx, Method::GET, &path, Some(&probe.editor)).await;
            assert_eq!(response.status_code(), StatusCode::NOT_FOUND, "{path}");
            assert_eq!(response.json::<Value>()["error"], "not_found", "{path}");
            assert_eq!(values(&response, "cache-control"), ["no-store"], "{path}");
            assert_eq!(values(&response, "content-disposition"), [""; 0], "{path}");
            assert!(!response.text().contains("ellenőrzött"), "{path}");
        };
        // Bodies that went through the sanitiser, or say that they did: only
        // the reason decides. The last has no body.
        for (number, reason, body) in [
            (10, "update", json!("<p>ellenőrzött</p>")),
            (11, "revert", json!("<p>ellenőrzött</p>")),
            (12, "import", json!("<p>ellenőrzött</p>")),
            (13, "import_original", Value::Null),
        ] {
            probe
                .revision(&ctx, number, reason, &body)
                .await
                .expect("the revision");
            not_found(probe.raw(number)).await;
        }
        // The create's own revision, and numbers that name none; the last is
        // no UTF-8 once decoded.
        for number in ["1", "999", "0", "-1", "x", "1.0", "2147483648", "%FF"] {
            not_found(probe.raw(number)).await;
        }

        probe
            .revision(&ctx, 14, "import_original", &json!(LEGACY))
            .await
            .expect("the revision");
        for id in ["999999", "0", "-1", "x", "9007199254740992", "%FF"] {
            not_found(format!("{}/{id}/revisions/14/raw", probe.list)).await;
        }
        let path = probe.raw(14);
        let live = call(&server, &ctx, Method::GET, &path, Some(&probe.editor)).await;
        assert_eq!(live.status_code(), StatusCode::OK, "{path}");
        // A record in the trash shows no history, its original included.
        write(
            &ctx,
            &format!(
                "UPDATE {} SET deleted_at = CURRENT_TIMESTAMP WHERE id = {}",
                probe.table, probe.id
            ),
        )
        .await;
        not_found(path).await;
    })
    .await;
}

#[tokio::test]
async fn only_an_account_that_is_shown_the_history_may_download() {
    with_each(|server, ctx, probe| async move {
        probe
            .revision(&ctx, 10, "import_original", &json!(LEGACY))
            .await
            .expect("the revision");
        let path = probe.raw(10);
        let refused = async |user: Option<&User>, status: StatusCode, error: &str| {
            let response = call(&server, &ctx, Method::GET, &path, user).await;
            assert_eq!(response.status_code(), status, "{path}");
            assert_eq!(response.json::<Value>()["error"], error, "{path}");
            assert_eq!(values(&response, "content-disposition"), [""; 0], "{path}");
            assert!(!response.text().contains("center"), "{path}");
        };
        refused(None, StatusCode::UNAUTHORIZED, "unauthorized").await;
        for other in &probe.others {
            refused(Some(other), StatusCode::FORBIDDEN, "forbidden").await;
        }
    })
    .await;
}
