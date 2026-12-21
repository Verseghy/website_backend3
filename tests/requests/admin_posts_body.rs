//! A post's body as the editor loads it, `GET /api/admin/posts/{id}/content`,
//! and a body in the post's history, `GET /api/admin/posts/{id}/revisions/{no}`
//! (parity POS-C10, NEW-06; ADR 0011 §4, ADR 0013 §6; editor.md §8.2,
//! §12.3, §12.4).
//!
//! The admin's edit read of P7 (h) of editor.md §13.6: a body that the
//! content write service stored is answered verbatim, with no count; a body
//! that direct SQL changed, whose tag no longer verifies (P7 (b)), is
//! answered as the sanitiser's copy, without `<script>` and without an
//! `img` without a usable source (P7 (g)), counted in the app's
//! `backend3_rich_text_read_resanitized_total{entity="posts"}` and logged
//! once per row, never with the body; a body that the sanitiser refuses is
//! answered empty, with the refusal's reason beside it (research:
//! DECISIONS R69 (D325)), counted in
//! `backend3_rich_text_sanitize_failed_total` and logged once per row as an
//! error, never with the body (D97); a post that never had a body answers
//! `null`; a missing or trashed post `404`;
//! and a body that gets no turn at the sanitiser `503 server_busy` with
//! `Retry-After`. The guard's `401` and `403` are the role matrix's
//! (`tests/requests/authz_matrix.rs`).
//!
//! The history never sends a stored body: a revision with a `<script>` and an
//! iframe of a foreign host shows its display copy without the script and
//! without the foreign address, an `import_original` revision's legacy body
//! goes through the normaliser first, and neither counts as a fallback; a
//! revision's body that the sanitiser refuses shows as `""` with the
//! refusal's reason beside it, which no other field or revision has
//! (research: DECISIONS R70 (D327)), logged once per revision as an error.
//! Every account, post and body is invented.

use std::{
    num::NonZeroUsize,
    sync::mpsc::{self, Sender},
    time::Duration,
};

use axum::http::{Method, StatusCode};
use axum_test::TestServer;
use backend3::{
    controllers::{admin::content_sanitising, metrics::Metrics},
    domain::rich_text::Sanitizer,
    models::{
        content::{CanaryMetrics, ContentSanitising},
        content_serve::{ContentServing, ReadMetrics},
        users::Model as User,
    },
};
use loco_rs::app::AppContext;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::{
    admin_media_upload::use_volume,
    admin_posts_write::{LIST, create, send, write, writer},
    request_log::Log,
};
use crate::support::{self, trash::call};

/// A body with what the fallback removes: a script, an image without a
/// usable source (P7 (g)) and an embed of a host that the policy refuses.
pub(super) const DIRTY: &str = "<p>Hír<script>alert(1)</script></p><p><img src=\"x\"></p>\
     <p><iframe src=\"https://evil.example/embed\"></iframe></p>";

/// What the sanitiser makes of [`DIRTY`]: the script, the image and the embed
/// are gone, the embed whole, because the policy refuses its address
/// (`embed_src_rejected`, editor.md §7.3, §7.5; research: DECISIONS R69
/// (D326)).
pub(super) const CLEAN: &str = "<p>Hír</p><p></p><p></p>";

/// Ends a test that would hang; no passing test waits this long.
const HANG: Duration = Duration::from_secs(120);

/// [`support::with_server`] with a media volume of the test's own, for the
/// index image of the creates.
async fn with_server<F, Fut>(test: F)
where
    F: FnOnce(TestServer, AppContext) -> Fut,
    Fut: Future<Output = ()>,
{
    support::with_server(|server, ctx| async move {
        let _volume = use_volume(&ctx, 0);
        test(server, ctx).await;
    })
    .await;
}

/// The value of `series` (`name_total{label="value"}`) in the app's own
/// registry.
pub(super) fn count(ctx: &AppContext, series: &str) -> u64 {
    let exposition = ctx
        .shared_store
        .get::<Metrics>()
        .expect("App::after_context stores the metrics")
        .render()
        .expect("render the registry");
    let prefix = format!("{series} ");
    exposition
        .lines()
        .find_map(|line| line.strip_prefix(&prefix))
        .unwrap_or_else(|| panic!("no {series} in\n{exposition}"))
        .parse()
        .expect("a count")
}

/// The app's count of reads of unverified post bodies.
pub(super) fn resanitized(ctx: &AppContext) -> u64 {
    count(
        ctx,
        "backend3_rich_text_read_resanitized_total{entity=\"posts\"}",
    )
}

/// The app's count of copies refused for `reason`.
pub(super) fn failed(ctx: &AppContext, reason: &str) -> u64 {
    count(
        ctx,
        &format!("backend3_rich_text_sanitize_failed_total{{reason=\"{reason}\"}}"),
    )
}

/// What `GET {LIST}/{id}/content` answers as `user`'s session, after checking
/// that it is a `200` that may not be cached.
async fn answer_of(server: &TestServer, ctx: &AppContext, user: &User, id: i64) -> Value {
    let path = format!("{LIST}/{id}/content");
    let response = call(server, ctx, Method::GET, &path, Some(user)).await;
    assert_eq!(
        response.status_code(),
        StatusCode::OK,
        "{}",
        response.text()
    );
    assert_eq!(response.header("cache-control"), "no-store");
    response.json::<Value>()
}

/// The body that `GET {LIST}/{id}/content` answers as `user`'s session, after
/// checking that it is a `200` with that one member: no `refusal`.
async fn body_of(server: &TestServer, ctx: &AppContext, user: &User, id: i64) -> Value {
    let answer = answer_of(server, ctx, user, id).await;
    let members = answer.as_object().expect("an object");
    assert_eq!(members.len(), 1, "{answer}");
    answer["content"].clone()
}

/// Sets post `id`'s body to `content` by SQL, as an out-of-band write would,
/// leaving its policy and its tag as they were.
async fn out_of_band(ctx: &AppContext, id: i64, content: &str) {
    write(
        ctx,
        &format!("UPDATE posts SET content = '{content}' WHERE id = {id}"),
    )
    .await;
}

/// Writes revision `number` of post `id` for `reason`: revision 1's fields
/// with `body` as its body, as a revision that another release or the
/// importer wrote would hold it.
async fn revision_with(ctx: &AppContext, id: i64, number: i32, reason: &str, body: &str) {
    write(
        ctx,
        &format!(
            "INSERT INTO revisions (entity_type, entity_id, revision_no, reason, \
             schema_version, snapshot) SELECT entity_type, entity_id, {number}, '{reason}', \
             schema_version, jsonb_set(snapshot, '{{content}}', to_jsonb('{body}'::text)) \
             FROM revisions WHERE entity_type = 'posts' AND entity_id = {id} \
             AND revision_no = 1"
        ),
    )
    .await;
}

/// Work for `ContentSanitising::run` that holds its permit until the test
/// releases it: the work, the signal that it has started, and the sender
/// that ends it.
pub(super) fn held_run() -> (
    impl FnOnce() -> bool + Send + 'static,
    oneshot::Receiver<()>,
    Sender<()>,
) {
    let (started, has_started) = oneshot::channel();
    let (release, released) = mpsc::channel();
    let work = move || {
        // A test that has failed may have dropped the receiver.
        let _ = started.send(());
        released.recv_timeout(HANG).is_ok()
    };
    (work, has_started, release)
}

#[tokio::test]
async fn the_editor_reads_a_stored_body_verbatim_and_any_other_as_the_sanitisers_copy() {
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Hír").await;
        // A new post has never had a body.
        assert_eq!(body_of(&server, &ctx, &user, id).await, Value::Null);

        // (a) A body that the write service stored: verbatim, uncounted.
        let path = format!("{LIST}/{id}");
        let mut edit = super::admin_posts_write::post("Hír");
        let stored = "<h2>Cím</h2><p>Szöveg</p>";
        edit["content"] = json!(stored);
        let saved = send(&server, &ctx, &Method::PUT, &path, &user, &edit).await;
        assert_eq!(saved.status_code(), StatusCode::OK);
        assert_eq!(body_of(&server, &ctx, &user, id).await, json!(stored));
        assert_eq!(resanitized(&ctx), 0);

        // (b), (g), (h) Direct SQL leaves a stale tag: the sanitiser's copy,
        // counted on every read and logged once, without the body.
        out_of_band(&ctx, id, DIRTY).await;
        let (log, guard) = Log::capture();
        assert_eq!(body_of(&server, &ctx, &user, id).await, json!(CLEAN));
        assert_eq!(body_of(&server, &ctx, &user, id).await, json!(CLEAN));
        drop(guard);
        assert_eq!(resanitized(&ctx), 2);
        let warnings: Vec<_> = log
            .take()
            .into_iter()
            .filter(|(_, line)| line["level"] == "WARN")
            .collect();
        let [(text, line)] = &warnings[..] else {
            panic!("one warning expected: {warnings:?}");
        };
        assert_eq!(line["fields"]["entity"], "posts", "{text}");
        assert_eq!(line["fields"]["id"], json!(id), "{text}");
        assert_eq!(line["fields"]["reason"], "mismatch", "{text}");
        assert!(!text.contains("script"), "the body is never logged: {text}");

        // A tag that was cleared falls back too.
        write(
            &ctx,
            &format!("UPDATE posts SET content_mac = NULL WHERE id = {id}"),
        )
        .await;
        assert_eq!(body_of(&server, &ctx, &user, id).await, json!(CLEAN));
        assert_eq!(resanitized(&ctx), 3);

        // A body that the sanitiser refuses is served empty (D97), never
        // as stored, with the reason beside it, which the editor warns with
        // before a save would replace the stored body (research: DECISIONS
        // R69 (D325)), counted on every read and logged once as an error,
        // without the body.
        let deep = "<div>".repeat(300);
        out_of_band(&ctx, id, &deep).await;
        assert_eq!(failed(&ctx, "content_too_deep"), 0);
        let (log, guard) = Log::capture();
        let refused = json!({"content": "", "refusal": "content_too_deep"});
        assert_eq!(answer_of(&server, &ctx, &user, id).await, refused);
        assert_eq!(answer_of(&server, &ctx, &user, id).await, refused);
        drop(guard);
        assert_eq!(failed(&ctx, "content_too_deep"), 2);
        assert_eq!(resanitized(&ctx), 5);
        let lines = log.take();
        let errors: Vec<_> = lines
            .iter()
            .filter(|(_, line)| line["level"] == "ERROR")
            .collect();
        let [(text, line)] = &errors[..] else {
            panic!("one error expected: {errors:?}");
        };
        assert_eq!(line["fields"]["entity"], "posts", "{text}");
        assert_eq!(line["fields"]["id"], json!(id), "{text}");
        assert_eq!(line["fields"]["reason"], "content_too_deep", "{text}");
        // The row's fallback was logged above already.
        assert!(
            lines.iter().all(|(_, line)| line["level"] != "WARN"),
            "{lines:?}"
        );
        assert!(
            lines.iter().all(|(text, _)| !text.contains("<div")),
            "the body is never logged: {lines:?}"
        );

        // NULL stays NULL, uncounted: the edit read answers `null`, and the
        // editor opens it empty (the public routes serve `""`, DEC-5a).
        write(
            &ctx,
            &format!("UPDATE posts SET content = NULL WHERE id = {id}"),
        )
        .await;
        assert_eq!(body_of(&server, &ctx, &user, id).await, Value::Null);
        assert_eq!(resanitized(&ctx), 5);
    })
    .await;
}

#[tokio::test]
async fn a_post_that_is_missing_or_in_the_trash_has_no_body_to_read() {
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Hír").await;
        write(
            &ctx,
            &format!("UPDATE posts SET deleted_at = CURRENT_TIMESTAMP WHERE id = {id}"),
        )
        .await;
        for named in [
            id.to_string(),
            "999".to_owned(),
            "0".to_owned(),
            "x".to_owned(),
        ] {
            let path = format!("{LIST}/{named}/content");
            let response = call(&server, &ctx, Method::GET, &path, Some(&user)).await;
            assert_eq!(response.status_code(), StatusCode::NOT_FOUND, "{named}");
            assert_eq!(response.json::<Value>()["error"], "not_found", "{named}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_body_that_gets_no_turn_at_the_sanitiser_is_busy() {
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Hír").await;
        out_of_band(&ctx, id, DIRTY).await;
        revision_with(&ctx, id, 10, "update", DIRTY).await;
        // A read path over one permit, for which a read waits 20 ms.
        let app = content_sanitising(&ctx).expect("the app's");
        let sanitising = ContentSanitising::new(
            Sanitizer::new(app.policy().clone()).expect("the app's policy"),
            NonZeroUsize::MIN,
            Duration::from_millis(20),
            CanaryMetrics::default(),
            app.integrity().as_ref().clone(),
        );
        ctx.shared_store.insert(ContentServing::new(
            sanitising.clone(),
            ReadMetrics::default(),
        ));
        let (work, has_started, release) = held_run();
        let (released, ()) = tokio::join!(sanitising.run(work), async {
            has_started.await.expect("the run started");
            // The body and the history's display copy wait for the same
            // permits as a write; a revision without a body needs none.
            for (path, status) in [
                (
                    format!("{LIST}/{id}/content"),
                    StatusCode::SERVICE_UNAVAILABLE,
                ),
                (
                    format!("{LIST}/{id}/revisions/10"),
                    StatusCode::SERVICE_UNAVAILABLE,
                ),
                (format!("{LIST}/{id}/revisions/1"), StatusCode::OK),
            ] {
                let response = call(&server, &ctx, Method::GET, &path, Some(&user)).await;
                assert_eq!(response.status_code(), status, "{path}");
                if status == StatusCode::SERVICE_UNAVAILABLE {
                    assert_eq!(response.json::<Value>()["error"], "server_busy", "{path}");
                    assert_eq!(response.header("retry-after"), "1", "{path}");
                }
            }
            release.send(()).expect("the run still holds the permit");
        });
        assert_eq!(released.expect("no panic"), Ok(true));
        // With the permit free, the same read is answered.
        assert_eq!(body_of(&server, &ctx, &user, id).await, json!(CLEAN));
    })
    .await;
}

#[tokio::test]
async fn a_revisions_body_is_shown_only_as_its_display_copy() {
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Hír").await;
        // Two more revisions with revision 1's fields and another body: an
        // ordinary one with what the sanitiser removes, and the legacy
        // bytes of an import, which no sanitiser has seen.
        let legacy = "<center><p>Ünnepség</p></center><script>alert(1)</script>";
        revision_with(&ctx, id, 10, "update", DIRTY).await;
        revision_with(&ctx, id, 11, "import_original", legacy).await;
        // The `content` field of revision `number`, after checking that no
        // other field has a `refusal`.
        let body_field = async |number: i32| {
            let path = format!("{LIST}/{id}/revisions/{number}");
            let response = call(&server, &ctx, Method::GET, &path, Some(&user)).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{number}");
            let fields = response.json::<Value>()["fields"].clone();
            let fields = fields.as_array().expect("fields");
            for field in fields.iter().filter(|field| field["name"] != "content") {
                assert_eq!(field.as_object().expect("a field").len(), 3, "{field}");
            }
            let body = fields
                .iter()
                .find(|field| field["name"] == "content")
                .unwrap_or_else(|| panic!("no content in {fields:?}"))
                .clone();
            assert_eq!(body["purged_ids"], json!([]), "{number}");
            body
        };
        // The display copy of a body that the sanitiser did not refuse,
        // which has no `refusal` beside it.
        let shown = async |number: i32| {
            let body = body_field(number).await;
            assert_eq!(body.get("refusal"), None, "{number}: {body}");
            body["value"].clone()
        };
        assert_eq!(shown(1).await, Value::Null);
        let copy = shown(10).await;
        assert_eq!(copy, json!(CLEAN));
        let copy = copy.as_str().expect("a copy");
        // Without the script and the foreign iframe, which goes whole
        // (research: DECISIONS R69 (D326)).
        assert!(
            !copy.contains("script") && !copy.contains("evil.example") && !copy.contains("<iframe"),
            "{copy}"
        );
        let normalised = shown(11).await;
        let normalised = normalised.as_str().expect("a copy");
        assert!(normalised.contains("text-align: center"), "{normalised}");
        assert!(!normalised.contains("script"), "{normalised}");
        // Neither is a fallback of a stored row.
        assert_eq!(resanitized(&ctx), 0);

        // A body that the sanitiser refuses shows as `""` with the refusal's
        // reason beside it, which the history panel marks and warns with
        // before a revert loads it (research: DECISIONS R70 (D327)),
        // counted on every read and logged once per revision as an error,
        // without the body.
        revision_with(&ctx, id, 12, "update", &"<div>".repeat(300)).await;
        let (log, guard) = Log::capture();
        let refused = json!({
            "name": "content",
            "value": "",
            "purged_ids": [],
            "refusal": "content_too_deep",
        });
        assert_eq!(body_field(12).await, refused);
        assert_eq!(body_field(12).await, refused);
        drop(guard);
        assert_eq!(failed(&ctx, "content_too_deep"), 2);
        assert_eq!(resanitized(&ctx), 0);
        let lines = log.take();
        let errors: Vec<_> = lines
            .iter()
            .filter(|(_, line)| line["level"] == "ERROR")
            .collect();
        let [(text, line)] = &errors[..] else {
            panic!("one error expected: {errors:?}");
        };
        let fields = &line["fields"];
        assert_eq!(fields["entity"], "posts", "{text}");
        assert_eq!(fields["id"], json!(id), "{text}");
        assert_eq!(fields["revision_no"], 12, "{text}");
        assert_eq!(fields["field"], "content", "{text}");
        assert_eq!(fields["reason"], "content_too_deep", "{text}");
        assert!(
            lines.iter().all(|(text, _)| !text.contains("<div")),
            "the body is never logged: {lines:?}"
        );
        // The marker belongs to the revision whose body was refused: the
        // others still have none.
        assert_eq!(shown(10).await, json!(CLEAN));
    })
    .await;
}
