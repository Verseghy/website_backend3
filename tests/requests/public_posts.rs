//! `GET /api/v1/posts/{id}`, one published post (public-api.md §6.2, §7.3;
//! parity POS-H02, POS-H17, POS-H18, LBL-05, AUT-05, MEDIA-02, PUB-03), one
//! test per rule.
//!
//! §7.3's tests without a token: a published post by id, and an
//! unpublished post without a token gives `404`. Two backend2 tests are
//! rewritten here (`website_backend2@ced400b:tests/posts.rs`):
//! `published_post_is_found_by_id`, whose missing post is a `404` here
//! rather than GraphQL's `null`, and the first half of
//! `unpublished_post_is_only_found_with_its_preview_token`, a draft without
//! a token. The preview with a token, and §7.3's token rows, are in
//! `tests/requests/public_post_preview.rs`.
//!
//! Beyond those, every field of §6.2 against the §17.1 fixtures of
//! `tests/support/fixtures/posts.rs`: a NULL or empty body is `""`
//! (POS-H18, DEC-5a), a body whose tag no longer verifies is the
//! sanitiser's copy, counted (editor.md §8.2 P7 (b), (h)), a body that the
//! sanitiser refuses is `""`, and one that gets no turn at it is
//! `503 server_busy` with `Retry-After`; labels by id, the highest first,
//! without the trash (POS-H17, LBL-05); the gallery in its stored order as
//! absolute URLs with each segment percent-encoded and the extension's case
//! kept (public-api.md §2.3), and a stored gallery that is no array of
//! strings answers `[]` with a warning (DEC-5f), each warning logged once
//! per row, kind and process (`controllers::row_warnings`); an empty
//! description is `null`; the author with its picture's URL, or `null`
//! once in the trash; the date as the Budapest calendar day in summer and
//! in winter time; the id rule of §2.5; posts in the trash and every twin
//! are `404`; and an edit is visible on the next request with a new `ETag`
//! (§9).
//!
//! Every `200` is checked against the schema that the served OpenAPI
//! document declares and for the headers of §16.2. The rules that every
//! public route shares (trailing slash, methods, unknown and repeated
//! parameters, `304`, twins anywhere in the answer) are the global suite's,
//! `tests/requests/public_global.rs`, whose route sample loads `Label
//! counts`. Every value is invented.

use std::{fmt::Display, num::NonZeroUsize, time::Duration};

use axum::http::{
    StatusCode,
    header::{CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH, ORIGIN, RETRY_AFTER},
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    controllers::{
        admin::content_sanitising,
        row_warnings::{RowWarning, RowWarnings, row_warnings},
        v1::{
            media::{PublicMedia, public_media},
            posts::ROUTE,
        },
    },
    domain::{etag::weak_etag, rich_text::Sanitizer},
    models::{
        content::{CanaryMetrics, ContentSanitising},
        content_serve::{ContentServing, ReadMetrics},
    },
};
use loco_rs::app::AppContext;
use serde_json::{Value, json};

use super::{
    admin_posts_body::{CLEAN, DIRTY, failed, held_run, resanitized},
    admin_posts_write::write,
    request_log::Log,
};
use crate::support::{
    SITE_ORIGIN, assert_public_cors, assert_public_not_found,
    fixtures::{
        self,
        posts::{
            DATE, EMPTY_BODY, EMPTY_DESCRIPTION, GALLERY, GALLERY_AUTHOR,
            GALLERY_AUTHOR_DESCRIPTION, GALLERY_BODY, GALLERY_DATE, GALLERY_INDEX_IMAGE,
            GALLERY_PATHS, KEPT_LABEL, LEGACY_DRAFT, NO_DESCRIPTION, NO_DESCRIPTION_AUTHOR,
            NO_LABELS, NULL_BODY, POST_COLOR, SIX_LABEL_IDS, SIX_LABELS, TRASHED_DRAFT,
            TRASHED_LABEL, TRASHED_LABEL_POST, TRASHED_PUBLISHED, author_name, label_color,
            label_name, title,
        },
        twin_id, twin_ids_in,
    },
    header_text,
    openapi_schema::{assert_matches_operation, served_document},
    public_get, with_server,
};

/// `media.public_base_url` of `config/test.yaml`, which every media URL of
/// an answer starts with.
pub(super) const MEDIA_BASE: &str = "http://localhost/storage";

/// The path of post `id`, or of any other path value.
pub(super) fn path_of(id: impl Display) -> String {
    ROUTE.replace("{id}", &id.to_string())
}

/// Asserts what every `200` of the route carries (public-api.md §9, §16.2):
/// JSON, `no-cache`, the weak `ETag` of exactly its body and the CORS
/// header, and a body that matches the operation's declared schema with no
/// twin in it; and returns the body.
async fn assert_answer(server: &TestServer, response: &TestResponse, context: &str) -> Value {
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
        Some("no-cache"),
        "{context}"
    );
    assert_eq!(
        header_text(response, &ETAG),
        Some(weak_etag(response.as_bytes())),
        "{context}"
    );
    assert_public_cors(response, context);
    let body: Value = response.json();
    let document = served_document(server).await;
    assert_matches_operation(&document, ROUTE, StatusCode::OK, &body, context);
    assert_eq!(twin_ids_in(&body), Vec::<String>::new(), "{context}");
    body
}

/// The answer to post `id`, checked by [`assert_answer`].
async fn post_of(server: &TestServer, id: i64) -> Value {
    let response = public_get(server, &path_of(id)).await;
    assert_answer(server, &response, &format!("post {id}")).await
}

/// Asserts that `response` is the public error `code` with `status`, as §8
/// writes every error: never stored, with the CORS header and a body that
/// the operation declares.
pub(super) async fn assert_error(
    server: &TestServer,
    response: &TestResponse,
    status: StatusCode,
    code: &str,
    context: &str,
) {
    assert_eq!(response.status_code(), status, "{context}");
    let body: Value = response.json();
    assert_eq!(body["error"], code, "{context}: {body}");
    assert_eq!(
        header_text(response, &CACHE_CONTROL).as_deref(),
        Some("no-store"),
        "{context}"
    );
    assert_eq!(header_text(response, &ETAG), None, "{context}");
    assert_public_cors(response, context);
    let document = served_document(server).await;
    assert_matches_operation(&document, ROUTE, status, &body, context);
}

/// The warnings that `log` captured, as their text and JSON line.
pub(super) fn warnings(log: &Log) -> Vec<(String, Value)> {
    log.take()
        .into_iter()
        .filter(|(_, line)| line["level"] == "WARN")
        .collect()
}

/// Gives the app a read path with one sanitiser permit, for which a read
/// waits 20 ms, and returns the sanitising whose permit a test then holds.
pub(super) fn one_permit_read_path(ctx: &AppContext) -> ContentSanitising {
    let app = content_sanitising(ctx).expect("the app's");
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
    sanitising
}

#[tokio::test]
async fn the_media_handle_holds_the_configured_base_and_its_absence_is_a_500() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Gallery"]).await;
        let media = public_media(&ctx).expect("App::after_context stores it");
        assert_eq!(media.base.as_str(), MEDIA_BASE);
        // A context without the handle answers the public 500 before any
        // query, never a URL without its base.
        assert!(ctx.shared_store.remove::<PublicMedia>().is_some());
        let error = public_media(&ctx).expect_err("no handle");
        assert!(error.to_string().contains("App::after_context"), "{error}");
        let response = public_get(&server, &path_of(GALLERY)).await;
        assert_error(
            &server,
            &response,
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_server_error",
            "no media handle",
        )
        .await;
    })
    .await;
}

#[tokio::test]
async fn the_row_warnings_once_log_is_stored_and_its_absence_is_a_500() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Gallery"]).await;
        // App::after_context stores one once-log, which every request of
        // the process shares: what one request noted, the next one sees.
        let warnings = row_warnings(&ctx).expect("App::after_context stores it");
        let warning = RowWarning {
            table: "posts",
            id: GALLERY,
            kind: "probe",
        };
        assert!(warnings.first(warning));
        assert!(!row_warnings(&ctx).expect("still there").first(warning));
        // A context without it answers the public 500 before any query.
        assert!(ctx.shared_store.remove::<RowWarnings>().is_some());
        let error = row_warnings(&ctx).expect_err("no once-log");
        assert!(error.to_string().contains("App::after_context"), "{error}");
        let response = public_get(&server, &path_of(GALLERY)).await;
        assert_error(
            &server,
            &response,
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_server_error",
            "no once-log",
        )
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_published_post_answers_every_field_of_post_detail() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Gallery"]).await;
        let body = post_of(&server, GALLERY).await;
        let images: Vec<String> = GALLERY_PATHS
            .iter()
            .map(|path| format!("{MEDIA_BASE}/{path}"))
            .collect();
        assert_eq!(
            body,
            json!({
                "id": GALLERY,
                "title": title(GALLERY),
                "description": "Rövid leírás.",
                "color": POST_COLOR,
                "date": GALLERY_DATE,
                "indexImage": format!("{MEDIA_BASE}/posts_images/{GALLERY_INDEX_IMAGE}"),
                "images": images,
                "content": GALLERY_BODY,
                "author": {
                    "id": GALLERY_AUTHOR,
                    "name": author_name(GALLERY_AUTHOR),
                    "description": GALLERY_AUTHOR_DESCRIPTION,
                    "image": format!(
                        "{MEDIA_BASE}/authors_images/di%C3%A1k%20szerkeszt%C5%91s%C3%A9g.png"
                    ),
                },
                "labels": [],
            })
        );
        // ADR 0005: the ten fields of §6.2 and nothing more, so neither the
        // token, the flags nor the audit columns reach the public site.
        let mut members: Vec<&String> = body.as_object().expect("an object").keys().collect();
        members.sort();
        assert_eq!(
            members,
            [
                "author",
                "color",
                "content",
                "date",
                "description",
                "id",
                "images",
                "indexImage",
                "labels",
                "title",
            ]
        );
        let mut author: Vec<&String> = body["author"]
            .as_object()
            .expect("an object")
            .keys()
            .collect();
        author.sort();
        assert_eq!(author, ["description", "id", "image", "name"]);
    })
    .await;
}

/// backend2's `published_post_is_found_by_id`
/// (`website_backend2@ced400b:tests/posts.rs`), whose missing post answered
/// GraphQL's `null`: here a `404`.
#[tokio::test]
async fn a_published_post_is_found_by_id_and_a_missing_one_is_not() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["No description"]).await;
        let body = post_of(&server, NO_DESCRIPTION).await;
        assert_eq!(body["id"], json!(NO_DESCRIPTION));
        assert_eq!(body["title"], json!(title(NO_DESCRIPTION)));
        let missing = public_get(&server, &path_of(99_999)).await;
        assert_public_not_found(&missing, "a missing post");
        assert_public_cors(&missing, "a missing post");
    })
    .await;
}

/// The first half of backend2's
/// `unpublished_post_is_only_found_with_its_preview_token`
/// (`website_backend2@ced400b:tests/posts.rs`): without a token a draft is
/// not found. The token half is in `public_post_preview.rs`.
#[tokio::test]
async fn an_unpublished_post_is_not_found_without_a_token() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Draft with legacy token"]).await;
        let response = public_get(&server, &path_of(LEGACY_DRAFT)).await;
        assert_public_not_found(&response, "a draft");
        // A published post that goes back to a draft is gone on the next
        // request (§3, no server-side cache).
        fixtures::load(&ctx.db, &["Gallery"]).await;
        post_of(&server, GALLERY).await;
        write(
            &ctx,
            &format!("UPDATE posts SET published = false WHERE id = {GALLERY}"),
        )
        .await;
        let response = public_get(&server, &path_of(GALLERY)).await;
        assert_public_not_found(&response, "an unpublished post");
    })
    .await;
}

#[tokio::test]
async fn posts_in_the_trash_and_every_twin_are_not_found() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Trashed posts", "Gallery"]).await;
        for id in [TRASHED_PUBLISHED, TRASHED_DRAFT, twin_id(GALLERY)] {
            let response = public_get(&server, &path_of(id)).await;
            assert_public_not_found(&response, &format!("post {id}"));
        }
        // A post moved to the trash is gone on the next request.
        post_of(&server, GALLERY).await;
        write(
            &ctx,
            &format!("UPDATE posts SET deleted_at = CURRENT_TIMESTAMP WHERE id = {GALLERY}"),
        )
        .await;
        let response = public_get(&server, &path_of(GALLERY)).await;
        assert_public_not_found(&response, "a post in the trash");
    })
    .await;
}

#[tokio::test]
async fn an_id_that_breaks_the_id_rule_is_a_400_and_leading_zeros_are_allowed() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Gallery"]).await;
        // §2.5: ASCII digits with a value from 1 to 2^53 - 1, else
        // `400 invalid_id`, before the database is asked.
        for raw in [
            "0",
            "00",
            "-1",
            "+121",
            "121.0",
            "1e3",
            "x",
            "%20121",
            "121%20",
            "%EF%BC%91",
            "9007199254740992",
            "99999999999999999999999",
        ] {
            let response = public_get(&server, &path_of(raw)).await;
            assert_error(
                &server,
                &response,
                StatusCode::BAD_REQUEST,
                "invalid_id",
                &format!("id {raw:?}"),
            )
            .await;
        }
        // The largest id passes the rule and finds nothing.
        let response = public_get(&server, &path_of("9007199254740991")).await;
        assert_public_not_found(&response, "the largest id");
        // Leading zeros name the same post, with the same bytes.
        let plain = public_get(&server, &path_of(GALLERY)).await;
        let padded = public_get(&server, &path_of(format!("000{GALLERY}"))).await;
        assert_answer(&server, &padded, "leading zeros").await;
        assert_eq!(padded.as_bytes(), plain.as_bytes());
    })
    .await;
}

#[tokio::test]
async fn a_post_without_a_body_answers_an_empty_content() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Empty body"]).await;
        // POS-H18: a NULL body, as 28 published legacy posts have, is "",
        // as a stored empty one is, and neither is a fallback.
        for id in [NULL_BODY, EMPTY_BODY] {
            let body = post_of(&server, id).await;
            assert_eq!(body["content"], json!(""), "post {id}");
        }
        assert_eq!(resanitized(&ctx), 0);
    })
    .await;
}

#[tokio::test]
async fn a_body_whose_tag_does_not_verify_is_answered_as_the_sanitisers_copy() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Gallery"]).await;
        // A body that the write service stored is served as it is.
        assert_eq!(
            post_of(&server, GALLERY).await["content"],
            json!(GALLERY_BODY)
        );
        assert_eq!(resanitized(&ctx), 0);

        // P7 (b), (h): direct SQL leaves a stale tag, and the answer is the
        // sanitiser's copy, counted on every read, logged once and never
        // with the body.
        write(
            &ctx,
            &format!("UPDATE posts SET content = '{DIRTY}' WHERE id = {GALLERY}"),
        )
        .await;
        let (log, guard) = Log::capture();
        assert_eq!(post_of(&server, GALLERY).await["content"], json!(CLEAN));
        assert_eq!(post_of(&server, GALLERY).await["content"], json!(CLEAN));
        drop(guard);
        assert_eq!(resanitized(&ctx), 2);
        let warned = warnings(&log);
        let [(text, line)] = &warned[..] else {
            panic!("one warning expected: {warned:?}");
        };
        assert_eq!(line["fields"]["entity"], "posts", "{text}");
        assert_eq!(line["fields"]["id"], json!(GALLERY), "{text}");
        assert!(!text.contains("script"), "the body is never logged: {text}");

        // A body that the sanitiser refuses is served empty (D97), never as
        // stored.
        let deep = "<div>".repeat(300);
        write(
            &ctx,
            &format!("UPDATE posts SET content = '{deep}' WHERE id = {GALLERY}"),
        )
        .await;
        assert_eq!(post_of(&server, GALLERY).await["content"], json!(""));
        assert_eq!(failed(&ctx, "content_too_deep"), 1);
    })
    .await;
}

#[tokio::test]
async fn a_body_that_gets_no_turn_at_the_sanitiser_is_a_503_with_retry_after() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Gallery", "Empty body"]).await;
        write(
            &ctx,
            &format!("UPDATE posts SET content = '{DIRTY}' WHERE id = {GALLERY}"),
        )
        .await;
        let sanitising = one_permit_read_path(&ctx);
        let (work, has_started, release) = held_run();
        let (released, ()) = tokio::join!(sanitising.run(work), async {
            has_started.await.expect("the run started");
            let response = public_get(&server, &path_of(GALLERY)).await;
            assert_error(
                &server,
                &response,
                StatusCode::SERVICE_UNAVAILABLE,
                "server_busy",
                "a busy read",
            )
            .await;
            assert_eq!(
                header_text(&response, &RETRY_AFTER).as_deref(),
                Some("1"),
                "the read's wait, rounded up to a second"
            );
            // A body that verifies, or none, needs no permit.
            post_of(&server, EMPTY_BODY).await;
            post_of(&server, NULL_BODY).await;
            release.send(()).expect("the run still holds the permit");
        });
        assert_eq!(released.expect("no panic"), Ok(true));
        // With the permit free, the same read is answered.
        assert_eq!(post_of(&server, GALLERY).await["content"], json!(CLEAN));
    })
    .await;
}

#[tokio::test]
async fn labels_are_ordered_by_id_descending_without_the_trash() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Label counts", "Trashed label"]).await;
        // POS-H17: by id, the highest first, whatever the order of the
        // links; each label's twin is linked too and never answered.
        let mut ids = SIX_LABEL_IDS.to_vec();
        ids.sort_unstable_by(|a, b| b.cmp(a));
        let expected: Vec<Value> = ids
            .iter()
            .map(|&id| json!({ "id": id, "name": label_name(id), "color": label_color(id) }))
            .collect();
        assert_eq!(
            post_of(&server, SIX_LABELS).await["labels"],
            json!(expected)
        );
        assert_eq!(post_of(&server, NO_LABELS).await["labels"], json!([]));
        // LBL-05: a label in the trash is dropped from the post.
        assert_eq!(
            post_of(&server, TRASHED_LABEL_POST).await["labels"],
            json!([{
                "id": KEPT_LABEL,
                "name": label_name(KEPT_LABEL),
                "color": label_color(KEPT_LABEL),
            }])
        );
        // Restored, it is back on the next request, in its place.
        write(
            &ctx,
            &format!("UPDATE labels SET deleted_at = NULL WHERE id = {TRASHED_LABEL}"),
        )
        .await;
        let labels = post_of(&server, TRASHED_LABEL_POST).await["labels"].clone();
        let order: Vec<&Value> = labels
            .as_array()
            .expect("a list")
            .iter()
            .map(|label| &label["id"])
            .collect();
        assert_eq!(order, [&json!(TRASHED_LABEL), &json!(KEPT_LABEL)]);
    })
    .await;
}

#[tokio::test]
async fn a_stored_gallery_that_is_no_list_of_files_answers_what_it_can_with_a_warning() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Gallery"]).await;
        // DEC-5f: a value that the table's CHECK takes (an array) but whose
        // entries are not all text answers no gallery at all.
        write(
            &ctx,
            &format!(r#"UPDATE posts SET images = '["a.jpg", 5]' WHERE id = {GALLERY}"#),
        )
        .await;
        let (log, guard) = Log::capture();
        let body = post_of(&server, GALLERY).await;
        drop(guard);
        assert_eq!(body["images"], json!([]));
        let warned = warnings(&log);
        let [(text, line)] = &warned[..] else {
            panic!("one warning expected: {warned:?}");
        };
        assert_eq!(line["fields"]["post_id"], json!(GALLERY), "{text}");
        assert!(text.contains("not an array of strings"), "{text}");

        // An entry that names no file is left out, each with a warning, and
        // the others keep their order.
        write(
            &ctx,
            &format!(
                r#"UPDATE posts SET images = '["b.jpg", "", "../c.jpg", "a.jpg"]' WHERE id = {GALLERY}"#
            ),
        )
        .await;
        let (log, guard) = Log::capture();
        let body = post_of(&server, GALLERY).await;
        drop(guard);
        assert_eq!(
            body["images"],
            json!([
                format!("{MEDIA_BASE}/posts_images/b.jpg"),
                format!("{MEDIA_BASE}/posts_images/a.jpg"),
            ])
        );
        let warned = warnings(&log);
        assert_eq!(warned.len(), 2, "{warned:?}");
        for (text, line) in &warned {
            assert_eq!(line["fields"]["post_id"], json!(GALLERY), "{text}");
            assert!(text.contains("names no file"), "{text}");
        }

        // The row stays as it is, and the next answer is the same without a
        // second warning: each is logged once per row, kind and process, so
        // a client that repeats the request cannot fill the log with it.
        let (log, guard) = Log::capture();
        let again = post_of(&server, GALLERY).await;
        drop(guard);
        assert_eq!(again["images"], body["images"]);
        let warned = warnings(&log);
        assert!(warned.is_empty(), "{warned:?}");
    })
    .await;
}

#[tokio::test]
async fn a_post_without_a_description_answers_null() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["No description"]).await;
        // 139 published legacy posts have none; an empty one, which only a
        // write outside the admin stores, reads the same.
        for id in [NO_DESCRIPTION, EMPTY_DESCRIPTION] {
            assert_eq!(
                post_of(&server, id).await["description"],
                Value::Null,
                "post {id}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn the_author_is_answered_with_null_fields_and_as_null_once_in_the_trash() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["No description", "Gallery"]).await;
        // An author without an introduction or a picture.
        assert_eq!(
            post_of(&server, NO_DESCRIPTION).await["author"],
            json!({
                "id": NO_DESCRIPTION_AUTHOR,
                "name": author_name(NO_DESCRIPTION_AUTHOR),
                "description": null,
                "image": null,
            })
        );
        // An author that direct SQL moved to the trash under a published
        // post, which the admin refuses (ADR 0011 §3): `null`, with a
        // warning, and the post is still answered.
        write(
            &ctx,
            &format!(
                "UPDATE authors SET deleted_at = CURRENT_TIMESTAMP WHERE id = {GALLERY_AUTHOR}"
            ),
        )
        .await;
        let (log, guard) = Log::capture();
        let body = post_of(&server, GALLERY).await;
        drop(guard);
        assert_eq!(body["author"], Value::Null);
        let warned = warnings(&log);
        let [(text, line)] = &warned[..] else {
            panic!("one warning expected: {warned:?}");
        };
        assert_eq!(line["fields"]["author_id"], json!(GALLERY_AUTHOR), "{text}");
        // Once per process: the next answer is the same, without a warning.
        let (log, guard) = Log::capture();
        assert_eq!(post_of(&server, GALLERY).await["author"], Value::Null);
        drop(guard);
        let warned = warnings(&log);
        assert!(warned.is_empty(), "{warned:?}");
    })
    .await;
}

#[tokio::test]
async fn the_date_is_the_budapest_calendar_day_in_summer_and_in_winter_time() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["No description", "Gallery"]).await;
        // A midnight at +02:00 and one at +01:00, which UTC puts on the day
        // before (ADR 0010).
        assert_eq!(post_of(&server, NO_DESCRIPTION).await["date"], json!(DATE));
        assert_eq!(post_of(&server, GALLERY).await["date"], json!(GALLERY_DATE));
    })
    .await;
}

#[tokio::test]
async fn an_edit_is_visible_on_the_next_request_with_a_new_etag() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Gallery"]).await;
        let path = path_of(GALLERY);
        let before = public_get(&server, &path).await;
        assert_answer(&server, &before, "before the edit").await;
        let old_tag = header_text(&before, &ETAG).expect("a tag");
        write(
            &ctx,
            &format!("UPDATE posts SET title = 'Új cím' WHERE id = {GALLERY}"),
        )
        .await;
        // No server-side cache (ADR 0016): the next request reads the edit.
        let after = public_get(&server, &path).await;
        let body = assert_answer(&server, &after, "after the edit").await;
        assert_eq!(body["title"], "Új cím");
        let new_tag = header_text(&after, &ETAG).expect("a tag");
        assert_ne!(new_tag, old_tag);
        // A client that revalidates the old answer gets the new one, and the
        // new tag gets a 304 (§9).
        let stale = server
            .get(&path)
            .add_header(ORIGIN, SITE_ORIGIN)
            .add_header(IF_NONE_MATCH, old_tag.as_str())
            .await;
        assert_eq!(stale.status_code(), StatusCode::OK);
        assert_eq!(stale.json::<Value>(), body);
        let fresh = server
            .get(&path)
            .add_header(ORIGIN, SITE_ORIGIN)
            .add_header(IF_NONE_MATCH, new_tag.as_str())
            .await;
        assert_eq!(fresh.status_code(), StatusCode::NOT_MODIFIED);
        assert!(fresh.as_bytes().is_empty());
        assert_public_cors(&fresh, "the 304");
    })
    .await;
}
