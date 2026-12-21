//! The body of a post through `PUT /api/admin/posts/{id}` (parity POS-C10,
//! POS-C06, PUB-02; ADR 0013 §5, §6, ADR 0020 §2, ADR 0021 §4 as ADR 0094
//! amends it; editor.md §7.6, §7.7).
//!
//! An edit that carries `content` stores the sanitiser's output, never the
//! HTML that was sent, with its search text, the policy version and its
//! integrity tag for the post, which verifies under the app's key ring, in
//! the same save, its revision and its activity entry, and answers the drift
//! canary `normalized` only when the sanitiser changed the body. An edit
//! without `content` keeps the stored body; `null` or a value that is not
//! text is `422 invalid_body`, and so is a create with a body. Every refusal
//! of the content write service is a `422` on `content` with the first
//! finding's code and params and every finding in `problems`, checked after
//! the fields and before the post is read, and writes nothing.
//!
//! A body that gets no turn at the sanitiser within the wait is
//! `503 server_busy` with `Retry-After` and writes nothing, while an edit
//! without a body needs no turn. A body that the sanitiser changed counts in
//! the app's own canary family, once per rule.
//!
//! `content_not_normalisable` is a sanitiser bug that no body can trigger
//! here; the unit tests of `src/dtos/admin/content.rs` cover its envelope.
//! Every account, post and body is invented.

use std::{
    fmt::Write as _,
    num::NonZeroUsize,
    sync::mpsc::{self, Sender},
    time::Duration,
};

use axum::http::{Method, StatusCode};
use axum_test::TestServer;
use backend3::{
    controllers::{admin::content_sanitising, metrics::Metrics},
    domain::rich_text::{
        POLICY_VERSION, Sanitizer,
        integrity::{Verdict, verify},
    },
    models::content::{CanaryMetrics, ContentSanitising},
};
use loco_rs::app::AppContext;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::{
    admin_media_upload::use_volume,
    admin_posts_write::{
        LIST, assert_envelope, create, history, post, send, stored, totals, writer,
    },
};
use crate::support::{self, trash::call};

/// An uploaded image of the media library, which content-v1 accepts.
const IMAGE: &str = "/storage/uploads/posts/1/kep.jpg";

/// A `YouTube` embed address that content-v1 accepts.
const YOUTUBE: &str = "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ";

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

/// The body of an edit titled `title` with `content`.
fn with_body(title: &str, content: &str) -> Value {
    let mut body = post(title);
    body["content"] = json!(content);
    body
}

/// A paragraph with an image of `src` and `alt`.
fn image(src: &str, alt: &str) -> String {
    format!(r#"<p><img src="{src}" alt="{alt}" width="350" height="495"></p>"#)
}

/// A paragraph with a `YouTube` embed of `src`, holding `inner`.
fn embed(src: &str, inner: &str) -> String {
    format!(
        r#"<p data-youtube-video=""><iframe src="{src}" width="640" height="360" title="Videó">{inner}</iframe></p>"#
    )
}

/// A body of `tags` paragraphs, each followed by an `<html>` start tag of
/// `attributes` attributes, every attribute name its own in the whole body,
/// so that the root element that the parser gathers them on would keep them
/// all (ADR 0093 §6).
fn html_tags(tags: usize, attributes: usize) -> String {
    (0..tags).fold(String::new(), |mut body, tag| {
        let _ = write!(body, "<p>Bekezdés {tag}</p><html");
        for i in tag * attributes..(tag + 1) * attributes {
            let _ = write!(body, r#" data-h{i}="x""#);
        }
        body.push('>');
        body
    })
}

/// Ends a test that would hang; no passing test waits this long.
pub(super) const HANG: Duration = Duration::from_secs(120);

/// The value of the drift canary's series for `rule` in the app's own
/// registry (`backend3_rich_text_normalized_total`).
pub(super) fn canary_count(ctx: &AppContext, rule: &str) -> u64 {
    let exposition = ctx
        .shared_store
        .get::<Metrics>()
        .expect("App::after_context stores the metrics")
        .render()
        .expect("render the registry");
    let series = format!("backend3_rich_text_normalized_total{{rule=\"{rule}\"}} ");
    exposition
        .lines()
        .find_map(|line| line.strip_prefix(&series))
        .unwrap_or_else(|| panic!("no {series}in\n{exposition}"))
        .parse()
        .expect("a count")
}

/// Gives the app of `ctx` a content sanitiser with the app's policy, the
/// app's key ring and one permit, for which a write waits `wait`, and
/// returns it.
pub(super) fn one_permit(ctx: &AppContext, wait: Duration) -> ContentSanitising {
    let app = content_sanitising(ctx).expect("the app's");
    let sanitising = ContentSanitising::new(
        Sanitizer::new(app.policy().clone()).expect("the app's policy"),
        NonZeroUsize::MIN,
        wait,
        CanaryMetrics::default(),
        app.integrity().as_ref().clone(),
    );
    ctx.shared_store.insert(sanitising.clone());
    sanitising
}

/// Work for [`ContentSanitising::run`] that holds its permit until the test
/// releases it: the work, the signal that it has started, and the sender
/// that ends it. The work returns whether the test released it.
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

/// The verdict on the stored body of post `id` under the app's key ring
/// (ADR 0013 §6, editor.md §8.2): `Current` for a body that the content
/// write service stored in this very row.
async fn verdict(ctx: &AppContext, id: i64) -> Verdict {
    let sanitising = content_sanitising(ctx).expect("the app's");
    verify(&stored(ctx, id).await.stored_body(), sanitising.integrity())
}

/// The body columns of post `id`: `content`, `content_text`,
/// `content_policy` and `content_mac`.
async fn body_columns(
    ctx: &AppContext,
    id: i64,
) -> (Option<String>, String, Option<String>, Option<String>) {
    let post = stored(ctx, id).await;
    (
        post.content,
        post.content_text,
        post.content_policy,
        post.content_mac,
    )
}

#[tokio::test]
async fn a_body_is_stored_as_the_sanitiser_writes_it_and_the_canary_names_the_removals() {
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Hír").await;
        let path = format!("{LIST}/{id}");
        let sent = r#"<h2 class="cim">Cím</h2><p onclick="x()">Első&nbsp;sor<!-- jegyzet --></p>"#;
        let response = send(
            &server,
            &ctx,
            &Method::PUT,
            &path,
            &user,
            &with_body("Hír", sent),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK);

        let (content, text, policy, mac) = body_columns(&ctx, id).await;
        let content = content.expect("a stored body");
        assert_eq!(content, "<h2>Cím</h2><p>Első&nbsp;sor</p>");
        assert_eq!(text, "Cím Első sor");
        assert_eq!(policy.as_deref(), Some(POLICY_VERSION));
        // The integrity tag of the body in this post, under the app's current
        // key: it verifies, and it is the one that the save wrote.
        assert_eq!(verdict(&ctx, id).await, Verdict::Current);
        let tag = mac.expect("a tag");
        assert!(tag.starts_with('k'), "{tag}");
        // The app's own canary family counted the write once per rule.
        assert_eq!(canary_count(&ctx, "attribute_not_allowed"), 1);
        assert_eq!(canary_count(&ctx, "comment_removed"), 1);
        assert_eq!(canary_count(&ctx, "unrecorded"), 0);

        // The drift canary: the stored body, the counts by rule and what
        // was removed (editor.md §7.7). The answer holds no other body.
        let answer = response.json::<Value>();
        assert_eq!(answer.get("content"), None, "{answer}");
        let normalized = &answer["normalized"];
        assert_eq!(normalized["content"], json!(content));
        let mut rules: Vec<_> = normalized["rules"]
            .as_array()
            .expect("rules")
            .iter()
            .map(|rule| {
                (
                    rule["rule"].as_str().expect("a name"),
                    rule["count"].clone(),
                )
            })
            .collect();
        rules.sort_unstable_by_key(|&(rule, _)| rule);
        assert_eq!(
            rules,
            [
                ("attribute_not_allowed", json!(2)),
                ("comment_removed", json!(1)),
            ]
        );
        let removals = normalized["removals"].as_array().expect("removals");
        let attributes: Vec<_> = removals
            .iter()
            .filter(|removal| removal["rule"] == "attribute_not_allowed")
            .map(|removal| {
                (
                    &removal["element"],
                    &removal["attribute"],
                    &removal["count"],
                )
            })
            .collect();
        assert_eq!(
            attributes,
            [
                (&json!("h2"), &json!("class"), &json!(1)),
                (&json!("p"), &json!("onclick"), &json!(1)),
            ]
        );

        // The revision holds the stored body, the entry names it, and the
        // history shows only the display copy (ADR 0011 §4, editor.md §12.3),
        // which of a stored body, the sanitiser's fixed point, is the body.
        let (revisions, entries) = history(&ctx, id).await;
        let revision = revisions.last().expect("a revision");
        assert_eq!(revision.snapshot["content"], json!(content));
        let entry = entries.last().expect("an entry");
        assert_eq!(entry.revision_id, Some(revision.id));
        assert_eq!(
            entry.details,
            Some(json!({ "changed_fields": ["content"] }))
        );
        let shown = format!("{path}/revisions/{}", revision.revision_no);
        let shown = call(&server, &ctx, Method::GET, &shown, Some(&user)).await;
        assert_eq!(shown.status_code(), StatusCode::OK);
        let fields = shown.json::<Value>()["fields"].clone();
        let shown_body = fields
            .as_array()
            .expect("fields")
            .iter()
            .find(|field| field["name"] == "content")
            .unwrap_or_else(|| panic!("no content in {fields}"));
        assert_eq!(
            shown_body,
            &json!({"name": "content", "value": content, "purged_ids": []})
        );
    })
    .await;
}

#[tokio::test]
async fn a_body_the_sanitiser_keeps_has_no_canary_and_an_edit_without_one_keeps_it() {
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Hír").await;
        let path = format!("{LIST}/{id}");
        // The editor's stored form: the image's canonical style and the
        // embed's fixed attributes (editor.md §3.6), which the sanitiser
        // keeps byte for byte.
        let kept = format!(
            "<h2>Cím</h2><p>Szöveg</p><p><img src=\"{IMAGE}\" alt=\"A díjazottak\" width=\"350\" \
             height=\"495\" style=\"display: block; height: auto; margin: 0 auto; max-width: \
             100%\"></p><p data-youtube-video=\"\"><iframe src=\"{YOUTUBE}\" width=\"640\" \
             height=\"360\" title=\"Videó\" allow=\"accelerometer; autoplay; clipboard-write; \
             encrypted-media; gyroscope; picture-in-picture; web-share\" allowfullscreen=\"\" \
             referrerpolicy=\"strict-origin-when-cross-origin\"></iframe></p>"
        );
        let body = with_body("Hír", &kept);
        let response = send(&server, &ctx, &Method::PUT, &path, &user, &body).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.json::<Value>().get("normalized"), None);
        assert_eq!(canary_count(&ctx, "attribute_not_allowed"), 0);
        let saved = body_columns(&ctx, id).await;
        assert_eq!(saved.0.as_deref(), Some(kept.as_str()));
        assert_eq!(saved.1, "Cím Szöveg");

        // Without `content`, an edit keeps the body and its columns, and
        // its entry does not name it.
        let response = send(&server, &ctx, &Method::PUT, &path, &user, &post("Más")).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.json::<Value>().get("normalized"), None);
        assert_eq!(body_columns(&ctx, id).await, saved);
        let (revisions, entries) = history(&ctx, id).await;
        assert_eq!(
            revisions
                .last()
                .map(|revision| &revision.snapshot["content"]),
            Some(&json!(kept))
        );
        assert_eq!(
            entries.last().and_then(|entry| entry.details.clone()),
            Some(json!({ "changed_fields": ["title"] }))
        );

        // An empty body is a body: stored empty, with an empty search text.
        let response = send(
            &server,
            &ctx,
            &Method::PUT,
            &path,
            &user,
            &with_body("Más", ""),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let (content, text, policy, mac) = body_columns(&ctx, id).await;
        assert_eq!(
            (content, text, policy),
            (
                Some(String::new()),
                String::new(),
                Some(POLICY_VERSION.to_owned())
            )
        );
        // Tagged like any other body, with a tag of its own.
        assert_ne!(mac, saved.3);
        assert_eq!(verdict(&ctx, id).await, Verdict::Current);
    })
    .await;
}

#[tokio::test]
async fn a_body_that_is_not_text_and_a_body_on_a_create_are_invalid_bodies() {
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Hír").await;
        let path = format!("{LIST}/{id}");
        let before = totals(&ctx).await;
        for value in [
            Value::Null,
            json!(5),
            json!(["<p>x</p>"]),
            json!({"html": "x"}),
        ] {
            let mut body = post("Hír");
            body["content"] = value.clone();
            assert_envelope(
                &send(&server, &ctx, &Method::PUT, &path, &user, &body).await,
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_body",
                &Value::Null,
                &json!({}),
                &value.to_string(),
            );
        }
        // The create takes no body yet: a new post has none.
        assert_envelope(
            &send(
                &server,
                &ctx,
                &Method::POST,
                LIST,
                &user,
                &with_body("Hír", "<p>x</p>"),
            )
            .await,
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_body",
            &Value::Null,
            &json!({}),
            "create",
        );
        assert_eq!(totals(&ctx).await, before);
        assert_eq!(stored(&ctx, id).await.content, None);
    })
    .await;
}

#[tokio::test]
async fn every_refusal_of_the_write_service_is_a_422_on_content_and_writes_nothing() {
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Hír").await;
        let path = format!("{LIST}/{id}");
        let kept = "<p>Megmarad</p>";
        let response = send(
            &server,
            &ctx,
            &Method::PUT,
            &path,
            &user,
            &with_body("Hír", kept),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let before = (totals(&ctx).await, stored(&ctx, id).await);

        // The limits are config/test.yaml's: 2 MiB of input, 256 levels.
        let too_long = "a".repeat(2_097_153);
        let many_attributes = format!("<p{}>x</p>", r#" title="x""#.repeat(300));
        // Two `<html>` start tags of 150 attributes each: no tag is over the
        // limit of 256, but their 300 count together (ADR 0093 §6).
        let html_attributes = html_tags(2, 150);
        let deep = "<blockquote>".repeat(300);
        let cases = [
            (
                image(IMAGE, " "),
                "image_alt_missing",
                json!({"index": 1, "src": IMAGE}),
            ),
            (
                image("https://kulso.example/kep.jpg", "Kép"),
                "image_src_rejected",
                json!({"index": 1, "src": "https://kulso.example/kep.jpg"}),
            ),
            (
                embed("https://kulso.example/embed/x", ""),
                "embed_rejected",
                json!({"index": 1, "src": "https://kulso.example/embed/x"}),
            ),
            (
                embed(YOUTUBE, "szöveg"),
                "iframe_content",
                json!({"index": 1}),
            ),
            (
                too_long,
                "content_too_large",
                json!({"limit": 2_097_152, "actual": 2_097_153, "measured": "input"}),
            ),
            (
                many_attributes,
                "content_too_large",
                json!({"limit": 256, "actual": 300, "measured": "attributes"}),
            ),
            (
                html_attributes,
                "content_too_large",
                json!({"limit": 256, "actual": 300, "measured": "attributes"}),
            ),
            (deep, "content_too_deep", json!({"limit": 256, "line": 1})),
        ];
        for (content, code, params) in cases {
            let response = send(
                &server,
                &ctx,
                &Method::PUT,
                &path,
                &user,
                &with_body("Más", &content),
            )
            .await;
            assert_envelope(
                &response,
                StatusCode::UNPROCESSABLE_ENTITY,
                code,
                &json!("content"),
                &params,
                code,
            );
            let answer = response.json::<Value>();
            let mut detail = params.clone();
            let index = detail.as_object_mut().expect("an object").remove("index");
            assert_eq!(
                answer["problems"],
                json!([{"code": code, "index": index, "detail": detail}]),
                "{code}"
            );
            assert_eq!(
                (totals(&ctx).await, stored(&ctx, id).await),
                before,
                "{code}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn every_finding_is_in_problems_after_the_fields_and_before_the_post_is_read() {
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Hír").await;
        let path = format!("{LIST}/{id}");
        let before = totals(&ctx).await;
        // Images first, then embeds; one embed with both faults gives its
        // content first (editor.md §7.6).
        let content = format!(
            "{}{}{}{}",
            embed("javascript:alert(1)", "x"),
            image(IMAGE, "Első"),
            image(IMAGE, ""),
            image("/mashol/kep.jpg", "Harmadik"),
        );
        let response = send(
            &server,
            &ctx,
            &Method::PUT,
            &path,
            &user,
            &with_body("Hír", &content),
        )
        .await;
        assert_envelope(
            &response,
            StatusCode::UNPROCESSABLE_ENTITY,
            "image_alt_missing",
            &json!("content"),
            &json!({"index": 2, "src": IMAGE}),
            "findings",
        );
        let answer = response.json::<Value>();
        assert_eq!(answer["description"], json!("image 2 has no alt text"));
        assert_eq!(
            answer["problems"],
            json!([
                {"code": "image_alt_missing", "index": 2, "detail": {"src": IMAGE}},
                {"code": "image_src_rejected", "index": 3, "detail": {"src": "/mashol/kep.jpg"}},
                {"code": "iframe_content", "index": 1, "detail": {}},
                {"code": "embed_rejected", "index": 1, "detail": {"src": "javascript:alert(1)"}},
            ])
        );

        // A refused field answers first, and a refused body before the
        // post is looked up.
        let untitled = with_body(" ", &content);
        let response = send(&server, &ctx, &Method::PUT, &path, &user, &untitled).await;
        assert_eq!(response.status_code(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(response.json::<Value>()["field"], json!("title"));
        let missing = format!("{LIST}/{}", id + 1000);
        let response = send(
            &server,
            &ctx,
            &Method::PUT,
            &missing,
            &user,
            &with_body("Hír", &content),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(response.json::<Value>()["field"], json!("content"));
        assert_eq!(totals(&ctx).await, before);
    })
    .await;
}

#[tokio::test]
async fn a_body_that_gets_no_turn_at_the_sanitiser_is_busy_and_writes_nothing() {
    with_server(|server, ctx| async move {
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Hír").await;
        let path = format!("{LIST}/{id}");
        let sanitising = one_permit(&ctx, Duration::from_millis(20));
        let before = (totals(&ctx).await, stored(&ctx, id).await);
        // A run of the sanitiser holds the one permit meanwhile.
        let (work, has_started, release) = held_run();
        let (released, ()) = tokio::join!(sanitising.run(work), async {
            has_started.await.expect("the run started");
            let busy = send(
                &server,
                &ctx,
                &Method::PUT,
                &path,
                &user,
                &with_body("Más", "<p>Új szöveg</p>"),
            )
            .await;
            assert_envelope(
                &busy,
                StatusCode::SERVICE_UNAVAILABLE,
                "server_busy",
                &json!(null),
                &json!({}),
                "busy",
            );
            assert_eq!(busy.header("retry-after"), "1");
            assert_eq!(
                (totals(&ctx).await, stored(&ctx, id).await),
                before,
                "a busy save writes nothing"
            );
            // An edit without a body needs no turn.
            let saved = send(&server, &ctx, &Method::PUT, &path, &user, &post("Más")).await;
            assert_eq!(saved.status_code(), StatusCode::OK);
            release.send(()).expect("the run still holds the permit");
        });
        assert_eq!(released.expect("no panic"), Ok(true));

        // Once the permit is free, the body is stored.
        let response = send(
            &server,
            &ctx,
            &Method::PUT,
            &path,
            &user,
            &with_body("Más", "<p>Új szöveg</p>"),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let (content, text, ..) = body_columns(&ctx, id).await;
        assert_eq!(
            (content.as_deref(), text.as_str()),
            (Some("<p>Új szöveg</p>"), "Új szöveg")
        );
    })
    .await;
}
