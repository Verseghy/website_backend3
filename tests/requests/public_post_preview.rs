//! `GET /api/v1/posts/{id}?token=`, a draft in preview (public-api.md §3,
//! §7.3, §9; ADR 0018 §1.5; parity PUB-03, POS-H08, POS-H12), one test per
//! rule. `tests/requests/public_posts.rs` has the same route without a token.
//!
//! - **What a token opens**: the draft that it belongs to, with every field of
//!   §6.2, for a legacy token of 80 characters and for one of the server's
//!   form; its labels, and its body through the read path of stored rich text.
//! - **What it does not**: a published post, also with its own token, a post
//!   in the trash, another draft, a missing id and every spelling that is not
//!   the stored token byte for byte are one answer, the `404` of a missing
//!   post. A refused id is its `400` whatever the token (§8).
//! - **What only a draft may lack**: a date, which shows the Budapest day of
//!   the application's clock, an author, an index image and a body, none of
//!   which is logged as a defect.
//! - **No cache** (§9): `no-store`, no `ETag` and no `304`, for `HEAD` too.
//! - **The token is a secret** (ADR 0023 §9): no line of a preview that
//!   warns, fails or gets no turn has it, at any log level, nor does an error
//!   body or the metrics.
//! - **The admin's links** (ADR 0018 §1.5): the link that the admin answers
//!   opens the draft, a new one ends the old one, and publishing ends both.
//!
//! Two backend2 tests are rewritten here
//! (`website_backend2@ced400b:tests/posts.rs`):
//! `unpublished_post_is_only_found_with_its_preview_token` and
//! `preview_token_only_finds_unpublished_posts`. The rules that every public
//! route shares are the global suite's, whose samples send the token of
//! `Draft with new token`. Every value is invented.

use axum::http::{
    Method, StatusCode,
    header::{CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH, ORIGIN, RETRY_AFTER},
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    controllers::{metrics::Metrics, v1::posts::ROUTE},
    domain::{authz::Role, etag::weak_etag},
    models::posts::{PREVIEW_TOKEN_CHARS, new_preview_token},
};
use chrono::{DateTime, Utc};
use loco_rs::{app::AppContext, logger::LogLevel};
use serde_json::{Value, json};
use url::form_urlencoded;

use super::{
    admin_posts_body::{CLEAN, DIRTY, held_run, resanitized},
    admin_posts_write::{LIST, linked, send, stored, write},
    public_posts::{MEDIA_BASE, assert_error, one_permit_read_path, path_of, warnings},
    request_log::Log,
};
use crate::support::{
    SITE_ORIGIN,
    admin_probe::account_with,
    assert_public_cors, assert_public_not_found,
    fixtures::{
        self,
        posts::{
            AUTHORLESS_DRAFT, AUTHORLESS_DRAFT_TOKEN, BUSY_DRAFT, BUSY_LABEL, DATE, GALLERY,
            IMAGELESS_DRAFT, IMAGELESS_DRAFT_TOKEN, INDEX_IMAGE, LEGACY_DRAFT, LEGACY_DRAFT_AUTHOR,
            NEW_DRAFT, NEW_DRAFT_AUTHOR, NEW_DRAFT_TOKEN, POST_COLOR, TRASHED_DRAFT,
            TRASHED_DRAFT_TOKEN, TRASHED_PUBLISHED, UNDATED_DRAFT, UNDATED_DRAFT_TOKEN,
            author_name, label_color, label_name, legacy_token, title, twin_token,
        },
        twin_id, twin_ids_in,
    },
    header_text,
    openapi_schema::{assert_matches_operation, served_document},
    public_get,
    public_rules::Answer,
    trash::call,
    with_server, with_server_at,
};

/// The path of the preview of post `id` with the query `query` as it is.
fn with_query(id: i64, query: &str) -> String {
    format!("{}?{query}", path_of(id))
}

/// The path of the preview of post `id` with `token`, encoded as the public
/// website sends it.
pub(super) fn preview_path(id: i64, token: &str) -> String {
    let query: String = form_urlencoded::Serializer::new(String::new())
        .append_pair("token", token)
        .finish();
    with_query(id, &query)
}

/// Asserts what every preview carries (public-api.md §9, §16.2): `200` JSON,
/// `no-store`, no `ETag` and the CORS header, and a body that matches the
/// operation's declared schema with no twin in it; and returns the body.
async fn assert_preview(server: &TestServer, response: &TestResponse, context: &str) -> Value {
    assert_eq!(
        response.status_code(),
        StatusCode::OK,
        "{context}: {}",
        response.text()
    );
    assert_eq!(
        header_text(response, &CONTENT_TYPE).as_deref(),
        Some("application/json"),
        "{context}"
    );
    assert_eq!(
        header_text(response, &CACHE_CONTROL).as_deref(),
        Some("no-store"),
        "{context}"
    );
    assert_eq!(header_text(response, &ETAG), None, "{context}");
    assert_public_cors(response, context);
    let body: Value = response.json();
    let document = served_document(server).await;
    assert_matches_operation(&document, ROUTE, StatusCode::OK, &body, context);
    assert_eq!(twin_ids_in(&body), Vec::<String>::new(), "{context}");
    body
}

/// The preview of draft `id` with `token`, checked by [`assert_preview`].
async fn preview_of(server: &TestServer, id: i64, token: &str) -> Value {
    let response = public_get(server, &preview_path(id, token)).await;
    assert_preview(server, &response, &format!("draft {id}")).await
}

/// All of an answer but the two headers that differ between any two answers,
/// the request id and `Date`, which changes with every second: the status,
/// the other headers in order and the body's bytes.
pub(super) fn whole(response: &TestResponse) -> Answer {
    let mut answer = Answer::of("the request".to_owned(), response);
    let before = answer.headers.len();
    answer
        .headers
        .retain(|(name, _)| name != "x-request-id" && name != "date");
    assert_eq!(
        answer.headers.len() + 2,
        before,
        "one request id and one date"
    );
    answer
}

/// The token half of backend2's
/// `unpublished_post_is_only_found_with_its_preview_token`
/// (`website_backend2@ced400b:tests/posts.rs`), for both forms of a token.
#[tokio::test]
async fn a_draft_is_answered_to_the_holder_of_its_token_with_every_field() {
    with_server(|server, ctx| async move {
        fixtures::load(
            &ctx.db,
            &["Draft with legacy token", "Draft with new token"],
        )
        .await;
        for (id, token, author) in [
            (LEGACY_DRAFT, legacy_token(), LEGACY_DRAFT_AUTHOR),
            (NEW_DRAFT, NEW_DRAFT_TOKEN.to_owned(), NEW_DRAFT_AUTHOR),
        ] {
            // Without the token it is not there (§3).
            let hidden = public_get(&server, &path_of(id)).await;
            assert_public_not_found(&hidden, &format!("draft {id} without a token"));
            // ADR 0005: the ten fields of §6.2 and nothing more, so the
            // answer does not say that the post is a draft, and does not
            // repeat its token.
            assert_eq!(
                preview_of(&server, id, &token).await,
                json!({
                    "id": id,
                    "title": title(id),
                    "description": "Rövid leírás.",
                    "color": POST_COLOR,
                    "date": DATE,
                    "indexImage": format!("{MEDIA_BASE}/posts_images/{INDEX_IMAGE}"),
                    "images": [],
                    "content": "<p>Szöveg.</p>",
                    "author": {
                        "id": author,
                        "name": author_name(author),
                        "description": null,
                        "image": null,
                    },
                    "labels": [],
                })
            );
        }
        // The two tokens have the two forms: 80 letters and digits, and the
        // one that the server makes, which needs no encoding in a link.
        assert_eq!(legacy_token().len(), 80);
        for token in [NEW_DRAFT_TOKEN.to_owned(), new_preview_token()] {
            assert_eq!(token.len(), PREVIEW_TOKEN_CHARS);
            assert_eq!(
                preview_path(7, &token),
                format!("{}?token={token}", path_of(7)),
                "sent as it is"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn a_token_that_opens_nothing_is_the_404_of_a_missing_post() {
    with_server(|server, ctx| async move {
        fixtures::load(
            &ctx.db,
            &[
                "Gallery",
                "Trashed posts",
                "Draft with legacy token",
                "Draft with new token",
            ],
        )
        .await;
        let missing = public_get(&server, &path_of(99_999)).await;
        assert_public_not_found(&missing, "a missing post");
        assert_public_cors(&missing, "a missing post");
        let expected = whole(&missing);

        // backend2's `preview_token_only_finds_unpublished_posts`: a
        // published post is not answered, not even with its own token.
        let published = stored(&ctx, GALLERY).await.preview_token;
        let trashed = stored(&ctx, TRASHED_PUBLISHED).await.preview_token;
        let token = NEW_DRAFT_TOKEN;
        let other_case = token.replace('K', "k");
        assert_ne!(other_case, token);
        let cases = [
            ("a published post", preview_path(GALLERY, &published)),
            ("a published post, any token", preview_path(GALLERY, token)),
            (
                "a published post, no token text",
                with_query(GALLERY, "token="),
            ),
            (
                "a draft in the trash",
                preview_path(TRASHED_DRAFT, TRASHED_DRAFT_TOKEN),
            ),
            (
                "a published post in the trash",
                preview_path(TRASHED_PUBLISHED, &trashed),
            ),
            (
                "a draft's twin",
                preview_path(twin_id(NEW_DRAFT), &twin_token(NEW_DRAFT)),
            ),
            (
                "the twin's token on the draft",
                preview_path(NEW_DRAFT, &twin_token(NEW_DRAFT)),
            ),
            (
                "another draft's token",
                preview_path(NEW_DRAFT, &legacy_token()),
            ),
            ("a missing post", preview_path(99_999, token)),
            ("an empty token", with_query(NEW_DRAFT, "token=")),
            ("a token without =", with_query(NEW_DRAFT, "token")),
            ("another case", preview_path(NEW_DRAFT, &other_case)),
            (
                "a space at the end",
                preview_path(NEW_DRAFT, &format!("{token} ")),
            ),
            (
                "a space in front",
                preview_path(NEW_DRAFT, &format!(" {token}")),
            ),
            ("the start of it", preview_path(NEW_DRAFT, &token[..31])),
            (
                "one character more",
                preview_path(NEW_DRAFT, &format!("{token}a")),
            ),
            ("LIKE's wildcard", preview_path(NEW_DRAFT, "%")),
            (
                "U+0000 at the end",
                with_query(NEW_DRAFT, &format!("token={token}%00")),
            ),
            (
                "bytes that are not UTF-8",
                with_query(NEW_DRAFT, &format!("token={token}%FF")),
            ),
            ("255 characters", preview_path(NEW_DRAFT, &"a".repeat(255))),
            ("256 characters", preview_path(NEW_DRAFT, &"a".repeat(256))),
            // The first value counts (§2.1), so the right one after it opens
            // nothing.
            (
                "a wrong token first",
                with_query(NEW_DRAFT, &format!("token=&token={token}")),
            ),
            // Parameter names are case-sensitive: this asks without a token.
            (
                "another parameter",
                with_query(NEW_DRAFT, &format!("Token={token}")),
            ),
        ];
        for (case, path) in &cases {
            let response = public_get(&server, path).await;
            assert_public_not_found(&response, case);
            // Nothing in the answer tells which of the cases it was.
            assert_eq!(whole(&response), expected, "{case}");
        }
        // The draft is there all the while, also with other parameters and a
        // second token.
        preview_of(&server, NEW_DRAFT, token).await;
        let first = with_query(NEW_DRAFT, &format!("x=1&token={token}&token=masik"));
        let response = public_get(&server, &first).await;
        assert_preview(&server, &response, "the right token first").await;
    })
    .await;
}

#[tokio::test]
async fn a_refused_id_is_a_400_whatever_the_token() {
    with_server(|server, _ctx| async move {
        // §8: every 400 comes before the 404 of a token.
        let long = "a".repeat(256);
        for (id, token) in [
            ("0", "Ab1"),
            ("x", ""),
            ("9007199254740992", "%00"),
            ("-1", &long),
        ] {
            let path = format!("{}?token={token}", path_of(id));
            let response = public_get(&server, &path).await;
            assert_error(
                &server,
                &response,
                StatusCode::BAD_REQUEST,
                "invalid_id",
                &format!("id {id:?}"),
            )
            .await;
        }
    })
    .await;
}

#[tokio::test]
async fn a_plus_in_the_query_is_a_space_and_an_encoded_one_a_plus() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Draft with new token", "Undated draft"]).await;
        // Tokens that no server makes, so that the decoding of §2.1 can be
        // seen: every hop on the way of a link may turn `+` into a space.
        write(
            &ctx,
            &format!(
                "UPDATE posts SET preview_token = 'pro ba' WHERE id = {NEW_DRAFT}; \
                 UPDATE posts SET preview_token = 'pro+ba' WHERE id = {UNDATED_DRAFT}"
            ),
        )
        .await;
        for (query, opens) in [
            ("token=pro+ba", NEW_DRAFT),
            ("token=pro%20ba", NEW_DRAFT),
            ("token=pro%2Bba", UNDATED_DRAFT),
        ] {
            for id in [NEW_DRAFT, UNDATED_DRAFT] {
                let response = public_get(&server, &with_query(id, query)).await;
                let case = format!("{query} on draft {id}");
                if id == opens {
                    assert_preview(&server, &response, &case).await;
                } else {
                    assert_public_not_found(&response, &case);
                }
            }
        }
    })
    .await;
}

#[tokio::test]
async fn a_preview_is_never_revalidated_and_head_answers_its_headers() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Draft with new token"]).await;
        let path = preview_path(NEW_DRAFT, NEW_DRAFT_TOKEN);
        let plain = public_get(&server, &path).await;
        assert_preview(&server, &plain, "GET").await;
        // §9: no ETag is sent, and one that a client makes up, or `*`, gets
        // the whole answer again and never a 304.
        for validator in [weak_etag(plain.as_bytes()), "*".to_owned()] {
            let response = server
                .get(&path)
                .add_header(ORIGIN, SITE_ORIGIN)
                .add_header(IF_NONE_MATCH, validator.as_str())
                .await;
            assert_eq!(whole(&response), whole(&plain), "{validator}");
        }
        let head = |path: String| {
            server
                .method(Method::HEAD, &path)
                .add_header(ORIGIN, SITE_ORIGIN)
        };
        let answered = head(path).await;
        assert_eq!(answered.status_code(), StatusCode::OK);
        assert!(answered.as_bytes().is_empty());
        assert_eq!(
            header_text(&answered, &CACHE_CONTROL).as_deref(),
            Some("no-store")
        );
        assert_eq!(header_text(&answered, &ETAG), None);
        assert_public_cors(&answered, "HEAD");
        let refused = head(preview_path(NEW_DRAFT, "masik")).await;
        assert_eq!(refused.status_code(), StatusCode::NOT_FOUND);
        assert!(refused.as_bytes().is_empty());
        assert_eq!(
            header_text(&refused, &CACHE_CONTROL).as_deref(),
            Some("no-store")
        );
    })
    .await;
}

#[tokio::test]
async fn a_draft_without_a_date_shows_today_in_budapest() {
    let instant = |text: &str| text.parse::<DateTime<Utc>>().expect("an instant");
    with_server_at(
        instant("2026-07-14T12:00:00Z"),
        |server, ctx, clock| async move {
            fixtures::load(&ctx.db, &["Undated draft", "Draft with new token"]).await;
            // Both sides of Budapest's midnight, which is 22:00 UTC in summer
            // and 23:00 UTC in winter (ADR 0010).
            for (now, day) in [
                ("2026-07-14T21:59:59Z", "2026-07-14"),
                ("2026-07-14T22:00:00Z", "2026-07-15"),
                ("2026-12-31T22:59:59Z", "2026-12-31"),
                ("2026-12-31T23:00:00Z", "2027-01-01"),
            ] {
                clock.set(instant(now));
                let undated = preview_of(&server, UNDATED_DRAFT, UNDATED_DRAFT_TOKEN).await;
                assert_eq!(undated["date"], json!(day), "{now}");
                // A draft that has a date shows that one.
                let dated = preview_of(&server, NEW_DRAFT, NEW_DRAFT_TOKEN).await;
                assert_eq!(dated["date"], json!(DATE), "{now}");
            }
            // The preview writes nothing: the draft still has no date.
            assert_eq!(stored(&ctx, UNDATED_DRAFT).await.date, None);
        },
    )
    .await;
}

#[tokio::test]
async fn what_only_a_draft_may_lack_is_null_or_empty_and_no_defect() {
    with_server(|server, ctx| async move {
        fixtures::load(
            &ctx.db,
            &[
                "Draft without author",
                "No index image",
                "Undated draft",
                "Draft with new token",
            ],
        )
        .await;
        write(
            &ctx,
            &format!(
                "UPDATE posts SET content = NULL, content_text = '', content_policy = NULL, \
                 content_mac = NULL WHERE id = {IMAGELESS_DRAFT}"
            ),
        )
        .await;
        let (log, guard) = Log::capture();
        let authorless = preview_of(&server, AUTHORLESS_DRAFT, AUTHORLESS_DRAFT_TOKEN).await;
        assert_eq!(authorless["author"], Value::Null);
        assert_ne!(authorless["indexImage"], Value::Null);
        let imageless = preview_of(&server, IMAGELESS_DRAFT, IMAGELESS_DRAFT_TOKEN).await;
        assert_eq!(imageless["indexImage"], Value::Null);
        assert_eq!(imageless["content"], json!(""));
        assert_ne!(imageless["author"], Value::Null);
        preview_of(&server, UNDATED_DRAFT, UNDATED_DRAFT_TOKEN).await;
        drop(guard);
        let warned = warnings(&log);
        assert!(warned.is_empty(), "{warned:?}");
        assert_eq!(resanitized(&ctx), 0);

        // An author in the trash is never answered (§3). The admin refuses
        // that for the author of any live post (ADR 0011 §3), so a draft's is
        // logged as a published post's is.
        write(
            &ctx,
            &format!(
                "UPDATE authors SET deleted_at = CURRENT_TIMESTAMP WHERE id = {NEW_DRAFT_AUTHOR}"
            ),
        )
        .await;
        let (log, guard) = Log::capture();
        let body = preview_of(&server, NEW_DRAFT, NEW_DRAFT_TOKEN).await;
        drop(guard);
        assert_eq!(body["author"], Value::Null);
        let warned = warnings(&log);
        let [(text, line)] = &warned[..] else {
            panic!("one warning expected: {warned:?}");
        };
        assert_eq!(line["fields"]["post_id"], json!(NEW_DRAFT), "{text}");
        assert_eq!(
            line["fields"]["author_id"],
            json!(NEW_DRAFT_AUTHOR),
            "{text}"
        );
        assert!(!text.contains(NEW_DRAFT_TOKEN), "{text}");
    })
    .await;
}

#[tokio::test]
async fn a_preview_has_the_draft_s_live_labels() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Busy author and label"]).await;
        // The token that the insert made (ADR 0018 §1.5).
        let token = stored(&ctx, BUSY_DRAFT).await.preview_token;
        let labels = preview_of(&server, BUSY_DRAFT, &token).await["labels"].clone();
        assert_eq!(
            labels,
            json!([{
                "id": BUSY_LABEL,
                "name": label_name(BUSY_LABEL),
                "color": label_color(BUSY_LABEL),
            }])
        );
        write(
            &ctx,
            &format!("UPDATE labels SET deleted_at = CURRENT_TIMESTAMP WHERE id = {BUSY_LABEL}"),
        )
        .await;
        let body = preview_of(&server, BUSY_DRAFT, &token).await;
        assert_eq!(body["labels"], json!([]));
    })
    .await;
}

/// The lines that `log` captured, each checked to hold nothing of
/// [`NEW_DRAFT_TOKEN`], and that the span of Loco's logger names the preview
/// without it on every line that has the span.
///
/// - `context`: the request, for the failure message.
fn lines_without_the_token(log: &Log, context: &str) -> Vec<Value> {
    let lines = log.take();
    let mut in_the_span = 0;
    for (text, line) in &lines {
        assert!(!text.contains(NEW_DRAFT_TOKEN), "{context}: {text}");
        let spans = line["spans"].as_array().cloned().unwrap_or_default();
        for span in spans.iter().filter(|span| span["name"] == "http-request") {
            in_the_span += 1;
            assert_eq!(
                span["http.uri"],
                json!(format!("{}?token=redacted", path_of(NEW_DRAFT))),
                "{context}: {text}"
            );
        }
    }
    assert!(in_the_span > 0, "{context}: no line in the span: {lines:?}");
    lines.into_iter().map(|(_, line)| line).collect()
}

/// Asserts that the answer and the metrics hold nothing of
/// [`NEW_DRAFT_TOKEN`].
fn assert_token_kept(ctx: &AppContext, response: &TestResponse, context: &str) {
    assert!(!response.text().contains(NEW_DRAFT_TOKEN), "{context}");
    for (name, value) in response.iter_headers() {
        let value = String::from_utf8_lossy(value.as_bytes());
        assert!(!value.contains(NEW_DRAFT_TOKEN), "{context}: {name}");
    }
    let metrics = ctx.shared_store.get::<Metrics>().expect("the metrics");
    let exposition = metrics.render().expect("render the registry");
    assert!(!exposition.contains(NEW_DRAFT_TOKEN), "{context}");
    assert!(
        exposition.contains(ROUTE),
        "{context}: the route's template"
    );
}

#[tokio::test]
async fn no_log_line_metric_or_error_of_a_preview_holds_its_token() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Draft with new token"]).await;
        let path = preview_path(NEW_DRAFT, NEW_DRAFT_TOKEN);

        // At the level of production a preview that goes well logs its one
        // line, which has no span; at `trace`, everything there is to log,
        // the queries included.
        let (log, guard) = Log::capture();
        let answered = public_get(&server, &path).await;
        assert_preview(&server, &answered, "a preview").await;
        drop(guard);
        for (text, line) in log.take() {
            assert!(!text.contains(NEW_DRAFT_TOKEN), "{text}");
            assert_eq!(line["fields"]["message"], "request answered", "{text}");
        }
        let (log, guard) = Log::capture_at(&LogLevel::Trace);
        let answered = public_get(&server, &path).await;
        drop(guard);
        assert_eq!(answered.status_code(), StatusCode::OK);
        lines_without_the_token(&log, "a preview at trace");
        assert_token_kept(&ctx, &answered, "a preview at trace");

        // A warning inside the request: the body's tag does not verify, so
        // the sanitiser's copy is answered, counted (editor.md §8.2, and
        // §13.6 P7 (b), (h)).
        write(
            &ctx,
            &format!("UPDATE posts SET content = '{DIRTY}' WHERE id = {NEW_DRAFT}"),
        )
        .await;
        let (log, guard) = Log::capture();
        let copied = public_get(&server, &path).await;
        drop(guard);
        let lines = lines_without_the_token(&log, "a preview that warns");
        assert_eq!(copied.json::<Value>()["content"], json!(CLEAN));
        assert_eq!(resanitized(&ctx), 1);
        assert!(
            lines.iter().any(|line| line["level"] == "WARN"),
            "{lines:?}"
        );

        // No turn at the sanitiser: `503` with `Retry-After`.
        let sanitising = one_permit_read_path(&ctx);
        // The copy of the read before is cached by the stored body, so this
        // is another one.
        write(
            &ctx,
            &format!("UPDATE posts SET content = '{DIRTY}<p>2</p>' WHERE id = {NEW_DRAFT}"),
        )
        .await;
        let (work, has_started, release) = held_run();
        let (released, ()) = tokio::join!(sanitising.run(work), async {
            has_started.await.expect("the run started");
            let (log, guard) = Log::capture();
            let busy = public_get(&server, &path).await;
            drop(guard);
            assert_error(
                &server,
                &busy,
                StatusCode::SERVICE_UNAVAILABLE,
                "server_busy",
                "a busy preview",
            )
            .await;
            assert_eq!(header_text(&busy, &RETRY_AFTER).as_deref(), Some("1"));
            lines_without_the_token(&log, "a busy preview");
            assert_token_kept(&ctx, &busy, "a busy preview");
            release.send(()).expect("the run still holds the permit");
        });
        assert_eq!(released.expect("no panic"), Ok(true));

        // A query that fails after the draft was found: the public `500`.
        write(&ctx, "DROP TABLE post_labels").await;
        for level in [LogLevel::Info, LogLevel::Trace] {
            let (log, guard) = Log::capture_at(&level);
            let failed = public_get(&server, &path).await;
            drop(guard);
            assert_error(
                &server,
                &failed,
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_server_error",
                "a failed preview",
            )
            .await;
            let lines = lines_without_the_token(&log, "a failed preview");
            assert!(
                lines.iter().any(|line| line["level"] == "ERROR"),
                "{lines:?}"
            );
            assert_token_kept(&ctx, &failed, "a failed preview");
        }
        // The same failure without a token keeps its address in the span.
        write(
            &ctx,
            &format!(
                "UPDATE posts SET published = true, content = NULL, content_text = '', \
                 content_policy = NULL, content_mac = NULL WHERE id = {NEW_DRAFT}"
            ),
        )
        .await;
        let path = with_query(NEW_DRAFT, "x=1");
        let (log, guard) = Log::capture();
        let failed = public_get(&server, &path).await;
        drop(guard);
        assert_eq!(failed.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
        let lines = log.take();
        assert!(
            lines
                .iter()
                .any(|(_, line)| line["spans"][1]["http.uri"] == json!(path)),
            "{lines:?}"
        );
    })
    .await;
}

/// The address of the preview that the admin's link `answer` names, on the
/// public API: the website's `/posts/preview/{id}?token=…` reads the id and
/// the token and sends both.
fn api_path_of_link(answer: &TestResponse) -> String {
    assert_eq!(answer.status_code(), StatusCode::OK, "{}", answer.text());
    let link: Value = answer.json();
    assert_eq!(link["kind"], "preview", "{link}");
    let url = link["url"].as_str().expect("a link");
    let (_, id_and_query) = url.split_once("/posts/preview/").expect("a preview link");
    path_of(id_and_query)
}

#[tokio::test]
async fn the_admins_link_opens_the_draft_until_it_is_replaced_or_the_post_published() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Draft with new token"]).await;
        let publisher =
            account_with(&ctx, "fo@example.test", &[Role::Supervisor], &[], |_| {}).await;
        let record = format!("{LIST}/{NEW_DRAFT}");
        let link = call(
            &server,
            &ctx,
            Method::GET,
            &format!("{record}/link"),
            Some(&publisher),
        )
        .await;
        let first = api_path_of_link(&link);
        let opened = public_get(&server, &first).await;
        assert_preview(&server, &opened, "the admin's link").await;

        // A new token ends the old link and opens the same draft.
        let replaced = call(
            &server,
            &ctx,
            Method::POST,
            &format!("{record}/preview-token"),
            Some(&publisher),
        )
        .await;
        let second = api_path_of_link(&replaced);
        assert_ne!(first, second);
        let dead = public_get(&server, &first).await;
        assert_public_not_found(&dead, "the replaced link");
        let reopened = public_get(&server, &second).await;
        assert_eq!(whole(&reopened), whole(&opened), "the new link");

        // Published, the post is public and no link opens it as a preview.
        let mut body = linked(&title(NEW_DRAFT), &json!([]), &json!(NEW_DRAFT_AUTHOR));
        body["published"] = json!(true);
        let saved = send(&server, &ctx, &Method::PUT, &record, &publisher, &body).await;
        assert_eq!(saved.status_code(), StatusCode::OK, "{}", saved.text());
        for path in [&first, &second] {
            let gone = public_get(&server, path).await;
            assert_public_not_found(&gone, "a published post's link");
        }
        let public = public_get(&server, &path_of(NEW_DRAFT)).await;
        assert_eq!(public.status_code(), StatusCode::OK);
        assert_eq!(public.json::<Value>()["title"], json!(title(NEW_DRAFT)));

        // A draft again, its last link works again (ADR 0018 §1.5).
        body["published"] = json!(false);
        let saved = send(&server, &ctx, &Method::PUT, &record, &publisher, &body).await;
        assert_eq!(saved.status_code(), StatusCode::OK, "{}", saved.text());
        let again = public_get(&server, &second).await;
        assert_preview(&server, &again, "a draft again").await;
        assert_public_not_found(&public_get(&server, &first).await, "the replaced link");
    })
    .await;
}
