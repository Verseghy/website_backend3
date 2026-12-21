//! The body of a page: its write through `PUT /api/admin/pages/{id}`, its
//! read for the page form's editor, `GET /api/admin/pages/{id}/content`, a
//! body in the page's history, `GET /api/admin/pages/{id}/revisions/{no}`,
//! and a copy's body, `POST /api/admin/pages/{id}/clone` (parity PAGE-02,
//! EDIT-01; ADR 0011 §4, ADR 0013 §5, §6, ADR 0018 §2.1, §2.4, ADR 0021 §4
//! as ADR 0094 amends it, ADR 0108; editor.md §7.7, §8.2, §12.4).
//!
//! The write, as a post's (`tests/requests/admin_posts_content.rs`): an
//! edit that carries `content` stores the sanitiser's output, never the
//! HTML that was sent, with the policy version and its integrity tag for
//! the page, in the same save, its revision and its activity entry, and
//! answers the drift canary `normalized` only when the sanitiser changed
//! the body. An edit without `content` keeps the stored body. The empty
//! body is a body, and a body over 64 KiB, the legacy column's limit, is
//! stored whole: the sanitiser's input limit is the only one. Every refusal
//! of the content write service is a `422` on `content` with every finding
//! in `problems`, after the fields and before the page is read, and writes
//! nothing; a body that gets no turn at the sanitiser is `503 server_busy`.
//! The invalid bodies (`null`, a value that is not text, a body on a
//! create) are `tests/requests/admin_pages_write.rs`'s.
//!
//! The read, as a post's (`tests/requests/admin_posts_body.rs`): a body
//! that the write service stored is answered verbatim, one that direct SQL
//! changed as the sanitiser's copy, counted in
//! `backend3_rich_text_read_resanitized_total{entity="pages"}`, and one that
//! the sanitiser refuses as the empty body with the refusal's reason beside
//! it; a new page answers its empty body verbatim, because the create
//! stored it tagged; a body that gets no turn at the sanitiser is
//! `503 server_busy`; a missing or trashed page `404`; and the read needs
//! `edit pages`, which the menu form's `edit menu` lacks. The history shows
//! a body only as its display copy, a refused one as `""` with the
//! refusal's reason beside it, which neither another revision nor the empty
//! body of a version-1 revision has (research: DECISIONS R70 (D327)).
//!
//! The copy's body is the source's as every read serves it, tagged for the
//! copy: the stored bytes of a source whose tag verifies, without the
//! sanitiser and so without a permit, whole also when they are larger than
//! the sanitiser's input limit, and the sanitiser's copy of any other body.
//! A source whose unverified body the sanitiser refuses gives no copy, a
//! `422` on `content`, and one whose unverified body gets no turn at the
//! sanitiser `503 server_busy`, both writing nothing. Every request carries
//! the admin origin in `Origin` (ADR 0044). Every account, page and body is
//! invented.

use std::{fmt::Write as _, time::Duration};

use axum::http::{Method, StatusCode};
use axum_test::TestServer;
use backend3::{
    controllers::admin::content_sanitising,
    domain::{
        authz::Permission,
        rich_text::{
            POLICY_VERSION,
            integrity::{Verdict, verify},
        },
    },
    models::{
        content_serve::{ContentServing, ReadMetrics},
        users::Model as User,
    },
};
use loco_rs::app::AppContext;
use serde_json::{Value, json};

use super::{
    admin_authors_write::{assert_envelope, granted, send, write},
    admin_pages_write::{LIST, body, create, editor, history, id_of, stored, totals},
    admin_posts_body::{count, failed},
    admin_posts_content::{canary_count, held_run, one_permit},
};
use crate::support::{trash::call, with_server};

/// A body with what the sanitiser removes: a script, an image without a
/// usable source and an embed of a host that the policy refuses.
const DIRTY: &str = "<p>Tájékoztató<script>alert(1)</script></p><p><img src=\"x\"></p>\
     <p><iframe src=\"https://evil.example/embed\"></iframe></p>";

/// What the sanitiser makes of [`DIRTY`] (editor.md §7.3, §7.5).
const CLEAN: &str = "<p>Tájékoztató</p><p></p><p></p>";

/// An uploaded image of the media library, which content-v1 accepts.
const IMAGE: &str = "/storage/uploads/pages/felveteli.jpg";

/// Creates a hidden page titled `title` through the API as `user` and
/// returns its id and its slug.
async fn new_page(
    server: &TestServer,
    ctx: &AppContext,
    user: &User,
    title: &str,
) -> (i64, String) {
    let page = create(server, ctx, user, &body(title, None)).await;
    let slug = page["slug"].as_str().expect("a slug").to_owned();
    (id_of(&page), slug)
}

/// The body of an edit of the page with `slug`, titled `title`, with
/// `content`.
fn with_content(title: &str, slug: &str, content: &str) -> Value {
    let mut edit = body(title, Some(slug));
    edit["content"] = json!(content);
    edit
}

/// `PUT {LIST}/{id}` as `user` with `edit`, at the page's stored version.
async fn save(
    server: &TestServer,
    ctx: &AppContext,
    user: &User,
    id: i64,
    edit: &Value,
) -> axum_test::TestResponse {
    send(
        server,
        ctx,
        &Method::PUT,
        &format!("{LIST}/{id}"),
        user,
        edit,
    )
    .await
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

/// The body that `GET {LIST}/{id}/content` answers, after checking that it
/// has that one member: no `refusal`.
async fn body_of(server: &TestServer, ctx: &AppContext, user: &User, id: i64) -> Value {
    let answer = answer_of(server, ctx, user, id).await;
    let members = answer.as_object().expect("an object");
    assert_eq!(members.len(), 1, "{answer}");
    answer["content"].clone()
}

/// The app's count of reads of unverified page bodies.
fn resanitized(ctx: &AppContext) -> u64 {
    count(
        ctx,
        "backend3_rich_text_read_resanitized_total{entity=\"pages\"}",
    )
}

/// The verdict on the stored body of page `id` under the app's key ring:
/// `Current` for a body that the content write service stored in this row.
async fn verdict(ctx: &AppContext, id: i64) -> Verdict {
    let sanitising = content_sanitising(ctx).expect("the app's");
    verify(&stored(ctx, id).await.stored_body(), sanitising.integrity())
}

/// Sets page `id`'s body to `content` by SQL, as an out-of-band write would,
/// leaving its policy and its tag as they were.
async fn out_of_band(ctx: &AppContext, id: i64, content: &str) {
    write(
        ctx,
        &format!("UPDATE pages SET content = '{content}' WHERE id = {id}"),
    )
    .await;
}

/// Appends revision `number` of page `id` by SQL: revision 1's fields with
/// `content` as its body, which no sanitiser has seen.
async fn revision_with(ctx: &AppContext, id: i64, number: i32, content: &str) {
    write(
        ctx,
        &format!(
            "INSERT INTO revisions (entity_type, entity_id, revision_no, reason, \
             schema_version, snapshot) SELECT entity_type, entity_id, {number}, 'update', \
             schema_version, jsonb_set(snapshot, '{{content}}', to_jsonb('{content}'::text)) \
             FROM revisions WHERE entity_type = 'pages' AND entity_id = {id} \
             AND revision_no = 1"
        ),
    )
    .await;
}

/// The `content` field of revision `number` of page `id` as the history
/// sends it to `user`, after checking that no other field has a `refusal`.
async fn body_field(
    server: &TestServer,
    ctx: &AppContext,
    user: &User,
    id: i64,
    number: i32,
) -> Value {
    let path = format!("{LIST}/{id}/revisions/{number}");
    let response = call(server, ctx, Method::GET, &path, Some(user)).await;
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
}

/// The value of the `content` field of revision `number` of page `id` as
/// the history sends it to `user`, after checking that it has no `refusal`
/// beside it (research: DECISIONS R70 (D327)).
async fn shown(server: &TestServer, ctx: &AppContext, user: &User, id: i64, number: i32) -> Value {
    let body = body_field(server, ctx, user, id, number).await;
    assert_eq!(body.get("refusal"), None, "{number}: {body}");
    body["value"].clone()
}

#[tokio::test]
async fn a_body_is_stored_as_the_sanitiser_writes_it_and_the_canary_names_the_removals() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let (id, slug) = new_page(&server, &ctx, &user, "Felvételi").await;
        // A new page has the empty body, tagged for it like any other.
        assert_eq!(stored(&ctx, id).await.content, "");
        assert_eq!(verdict(&ctx, id).await, Verdict::Current);
        let sent = r#"<h2 class="cim">Cím</h2><p onclick="x()">Első&nbsp;sor<!-- jegyzet --></p>"#;
        let response = save(
            &server,
            &ctx,
            &user,
            id,
            &with_content("Felvételi", &slug, sent),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK);

        let row = stored(&ctx, id).await;
        assert_eq!(row.content, "<h2>Cím</h2><p>Első&nbsp;sor</p>");
        assert_eq!(row.content_policy.as_deref(), Some(POLICY_VERSION));
        // The tag of the body in this page, under the app's current key.
        assert_eq!(verdict(&ctx, id).await, Verdict::Current);
        assert_eq!(canary_count(&ctx, "attribute_not_allowed"), 1);
        assert_eq!(canary_count(&ctx, "comment_removed"), 1);

        // The drift canary names the stored body; the answer holds no other.
        let answer = response.json::<Value>();
        assert_eq!(answer.get("content"), None, "{answer}");
        assert_eq!(answer["normalized"]["content"], json!(row.content));
        let mut rules: Vec<_> = answer["normalized"]["rules"]
            .as_array()
            .expect("rules")
            .iter()
            .map(|rule| {
                (
                    rule["rule"].as_str().expect("a name").to_owned(),
                    rule["count"].clone(),
                )
            })
            .collect();
        rules.sort_unstable_by(|left, right| left.0.cmp(&right.0));
        assert_eq!(
            rules,
            [
                ("attribute_not_allowed".to_owned(), json!(2)),
                ("comment_removed".to_owned(), json!(1)),
            ]
        );

        // The revision holds the stored body, the entry names it, and the
        // history shows its display copy, which of a stored body, the
        // sanitiser's fixed point, is the body.
        let (revisions, entries) = history(&ctx, id).await;
        let revision = revisions.last().expect("a revision");
        assert_eq!(revision.schema_version, 2);
        assert_eq!(revision.snapshot["content"], json!(row.content));
        let entry = entries.last().expect("an entry");
        assert_eq!(entry.revision_id, Some(revision.id));
        assert_eq!(
            entry.details,
            Some(json!({ "changed_fields": ["content"] }))
        );
        assert_eq!(
            shown(&server, &ctx, &user, id, revision.revision_no).await,
            json!(row.content)
        );
        // Revision 1, the create's, shows the empty body.
        assert_eq!(shown(&server, &ctx, &user, id, 1).await, json!(""));
        // The editor reads it back verbatim.
        assert_eq!(body_of(&server, &ctx, &user, id).await, json!(row.content));
    })
    .await;
}

#[tokio::test]
async fn an_edit_without_a_body_keeps_it_and_the_empty_body_and_a_long_one_are_bodies() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let (id, slug) = new_page(&server, &ctx, &user, "Felvételi").await;
        let kept = format!(
            "<h2>Cím</h2><p>Szöveg</p><p><img src=\"{IMAGE}\" alt=\"A kapu\" width=\"350\" \
             height=\"495\" style=\"display: block; height: auto; margin: 0 auto; max-width: \
             100%\"></p>"
        );
        let response = save(
            &server,
            &ctx,
            &user,
            id,
            &with_content("Felvételi", &slug, &kept),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK);
        // A body that the sanitiser keeps byte for byte has no canary.
        assert_eq!(response.json::<Value>().get("normalized"), None);
        let saved = stored(&ctx, id).await;
        assert_eq!(saved.content, kept);

        // Without `content`, an edit keeps the body, its policy and its tag,
        // and its entry does not name it.
        let response = save(&server, &ctx, &user, id, &body("Más", Some(&slug))).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.json::<Value>().get("normalized"), None);
        let after = stored(&ctx, id).await;
        assert_eq!(
            (&after.content, &after.content_policy, &after.content_mac),
            (&saved.content, &saved.content_policy, &saved.content_mac)
        );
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

        // The empty body is a body: stored empty, tagged like any other.
        let response = save(&server, &ctx, &user, id, &with_content("Más", &slug, "")).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let emptied = stored(&ctx, id).await;
        assert_eq!(
            (emptied.content.as_str(), emptied.content_policy.as_deref()),
            ("", Some(POLICY_VERSION))
        );
        assert_ne!(emptied.content_mac, saved.content_mac);
        assert_eq!(verdict(&ctx, id).await, Verdict::Current);
        assert_eq!(body_of(&server, &ctx, &user, id).await, json!(""));

        // A body over 64 KiB, the legacy column's limit, is stored whole and
        // read back whole: no limit of the page's own (ADR 0018 §2.1).
        let long = (0..2_000).fold(String::new(), |mut long, line| {
            let _ = write!(long, "<p>Bekezdés {line:04}: a felvételi tájékoztató.</p>");
            long
        });
        assert!(long.len() > 64 * 1024, "{}", long.len());
        let response = save(&server, &ctx, &user, id, &with_content("Más", &slug, &long)).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.json::<Value>().get("normalized"), None);
        assert_eq!(stored(&ctx, id).await.content, long);
        assert_eq!(verdict(&ctx, id).await, Verdict::Current);
        assert_eq!(body_of(&server, &ctx, &user, id).await, json!(long));
    })
    .await;
}

#[tokio::test]
async fn every_refusal_of_the_write_service_is_a_422_on_content_and_writes_nothing() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let (id, slug) = new_page(&server, &ctx, &user, "Felvételi").await;
        let response = save(
            &server,
            &ctx,
            &user,
            id,
            &with_content("Felvételi", &slug, "<p>Megmarad</p>"),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let before = (totals(&ctx).await, stored(&ctx, id).await);
        // The limits are config/test.yaml's: 2 MiB of input, 256 levels.
        let cases = [
            (
                format!(r#"<p><img src="{IMAGE}" alt=" " width="350" height="495"></p>"#),
                "image_alt_missing",
                json!({"index": 1, "src": IMAGE}),
            ),
            (
                r#"<p data-youtube-video=""><iframe src="https://kulso.example/embed/x" width="640" height="360" title="Videó"></iframe></p>"#
                    .to_owned(),
                "embed_rejected",
                json!({"index": 1, "src": "https://kulso.example/embed/x"}),
            ),
            (
                "a".repeat(2_097_153),
                "content_too_large",
                json!({"limit": 2_097_152, "actual": 2_097_153, "measured": "input"}),
            ),
            (
                "<blockquote>".repeat(300),
                "content_too_deep",
                json!({"limit": 256, "line": 1}),
            ),
        ];
        for (content, code, params) in cases {
            let response = save(&server, &ctx, &user, id, &with_content("Más", &slug, &content)).await;
            assert_envelope(
                &response,
                StatusCode::UNPROCESSABLE_ENTITY,
                code,
                &json!("content"),
                &params,
                code,
            );
            let mut detail = params.clone();
            let index = detail.as_object_mut().expect("an object").remove("index");
            assert_eq!(
                response.json::<Value>()["problems"],
                json!([{"code": code, "index": index, "detail": detail}]),
                "{code}"
            );
            assert_eq!(
                (totals(&ctx).await, stored(&ctx, id).await),
                before,
                "{code}"
            );
        }

        // A refused field answers first, and a refused body before the page
        // is looked up.
        let bad = "<blockquote>".repeat(300);
        let response = save(&server, &ctx, &user, id, &with_content(" ", &slug, &bad)).await;
        assert_eq!(response.status_code(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(response.json::<Value>()["field"], json!("title"));
        let missing = format!("{LIST}/{}", id + 1000);
        let response = send(
            &server,
            &ctx,
            &Method::PUT,
            &missing,
            &user,
            &with_content("Más", &slug, &bad),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(response.json::<Value>()["field"], json!("content"));
        assert_eq!(totals(&ctx).await, before.0);
    })
    .await;
}

#[tokio::test]
async fn the_editor_reads_a_stored_body_verbatim_and_any_other_as_the_sanitisers_copy() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let (id, slug) = new_page(&server, &ctx, &user, "Felvételi").await;
        // A new page's body is the empty one, never `null`. The create stores
        // it tagged for the page (`models::pages`), so the edit form's first
        // read serves it verbatim and is no fallback (editor.md §8.2).
        assert_eq!(body_of(&server, &ctx, &user, id).await, json!(""));
        assert_eq!(resanitized(&ctx), 0, "a new page's body is read verbatim");
        let stored_body = "<h2>Cím</h2><p>Szöveg</p>";
        let saved = save(
            &server,
            &ctx,
            &user,
            id,
            &with_content("Felvételi", &slug, stored_body),
        )
        .await;
        assert_eq!(saved.status_code(), StatusCode::OK);
        assert_eq!(body_of(&server, &ctx, &user, id).await, json!(stored_body));
        assert_eq!(resanitized(&ctx), 0, "the saved body is read verbatim");

        // Direct SQL leaves a stale tag: the sanitiser's copy, counted.
        out_of_band(&ctx, id, DIRTY).await;
        assert_eq!(body_of(&server, &ctx, &user, id).await, json!(CLEAN));
        assert_eq!(resanitized(&ctx), 1);

        // A body that the sanitiser refuses is served empty, with the
        // reason beside it, which the editor warns with before a save would
        // replace the stored body (research: DECISIONS R69 (D325)).
        out_of_band(&ctx, id, &"<div>".repeat(300)).await;
        assert_eq!(
            answer_of(&server, &ctx, &user, id).await,
            json!({"content": "", "refusal": "content_too_deep"})
        );
        assert_eq!(failed(&ctx, "content_too_deep"), 1);
    })
    .await;
}

#[tokio::test]
async fn a_page_that_is_missing_or_in_the_trash_has_no_body_to_read_and_edit_menu_reads_none() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let (id, _) = new_page(&server, &ctx, &user, "Felvételi").await;
        let (other, _) = new_page(&server, &ctx, &user, "Menza").await;
        // The menu form's account reads the page list, never a body.
        let menu = granted(&ctx, "menu@example.test", &[Permission::EditMenu]).await;
        let path = format!("{LIST}/{other}/content");
        let response = call(&server, &ctx, Method::GET, &path, Some(&menu)).await;
        assert_eq!(response.status_code(), StatusCode::FORBIDDEN);
        assert_eq!(response.json::<Value>()["error"], "forbidden");
        let record = format!("{LIST}/{other}");
        let response = call(&server, &ctx, Method::GET, &record, Some(&menu)).await;
        assert_eq!(response.status_code(), StatusCode::OK);

        write(
            &ctx,
            &format!("UPDATE pages SET deleted_at = CURRENT_TIMESTAMP WHERE id = {id}"),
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
async fn a_revisions_body_is_shown_only_as_its_display_copy() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let (id, _) = new_page(&server, &ctx, &user, "Felvételi").await;
        // A revision with revision 1's fields and a body with what the
        // sanitiser removes, and one of version 1, from before the snapshot
        // held the body, which reads with the empty body.
        revision_with(&ctx, id, 10, DIRTY).await;
        write(
            &ctx,
            &format!(
                "INSERT INTO revisions (entity_type, entity_id, revision_no, reason, \
                 schema_version, snapshot) SELECT entity_type, entity_id, 11, 'update', 1, \
                 snapshot - 'content' FROM revisions WHERE entity_type = 'pages' \
                 AND entity_id = {id} AND revision_no = 1"
            ),
        )
        .await;
        assert_eq!(shown(&server, &ctx, &user, id, 10).await, json!(CLEAN));
        // The empty body of version 1 is no refusal: it has no marker, and
        // the editor's own question about an empty copy covers its revert.
        assert_eq!(shown(&server, &ctx, &user, id, 11).await, json!(""));
        // Neither is a fallback of a stored row.
        assert_eq!(resanitized(&ctx), 0);

        // A body that the sanitiser refuses shows as `""` with the refusal's
        // reason beside it, as a post's does, which the history panel marks
        // and warns with before a revert loads it (research: DECISIONS R70
        // (D327)), counted but not as a fallback.
        revision_with(&ctx, id, 12, &"<div>".repeat(300)).await;
        assert_eq!(failed(&ctx, "content_too_deep"), 0);
        assert_eq!(
            body_field(&server, &ctx, &user, id, 12).await,
            json!({
                "name": "content",
                "value": "",
                "purged_ids": [],
                "refusal": "content_too_deep",
            })
        );
        assert_eq!(failed(&ctx, "content_too_deep"), 1);
        assert_eq!(resanitized(&ctx), 0);
        // The marker belongs to that revision alone.
        assert_eq!(shown(&server, &ctx, &user, id, 10).await, json!(CLEAN));
    })
    .await;
}

#[tokio::test]
async fn a_copy_s_body_is_its_source_s_as_served_tagged_for_the_copy() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let (id, slug) = new_page(&server, &ctx, &user, "Felvételi").await;
        let kept = "<h2>Cím</h2><p>Jelentkezés</p>";
        let saved = save(
            &server,
            &ctx,
            &user,
            id,
            &with_content("Felvételi", &slug, kept),
        )
        .await;
        assert_eq!(saved.status_code(), StatusCode::OK);
        let clone = format!("{LIST}/{id}/clone");
        let response = call(&server, &ctx, Method::POST, &clone, Some(&user)).await;
        assert_eq!(response.status_code(), StatusCode::CREATED);
        let copy = id_of(&response.json::<Value>());
        // Byte for byte, with a tag of its own that verifies for the copy.
        let (source, copied) = (stored(&ctx, id).await, stored(&ctx, copy).await);
        assert_eq!(copied.content, kept);
        assert_ne!(copied.content_mac, source.content_mac);
        assert_eq!(verdict(&ctx, copy).await, Verdict::Current);
        assert_eq!(body_of(&server, &ctx, &user, copy).await, json!(kept));
        assert_eq!(resanitized(&ctx), 0);

        // A body that direct SQL wrote: the copy holds the sanitiser's copy.
        out_of_band(&ctx, id, DIRTY).await;
        let response = call(&server, &ctx, Method::POST, &clone, Some(&user)).await;
        assert_eq!(response.status_code(), StatusCode::CREATED);
        let copy = id_of(&response.json::<Value>());
        assert_eq!(stored(&ctx, copy).await.content, CLEAN);
        assert_eq!(verdict(&ctx, copy).await, Verdict::Current);
        let (revisions, _) = history(&ctx, copy).await;
        assert_eq!(revisions[0].snapshot["content"], json!(CLEAN));
    })
    .await;
}

#[tokio::test]
async fn a_stored_body_larger_than_the_sanitisers_input_limit_is_copied_whole() {
    // The sanitiser bounds its input by `max_input_bytes` (2 MiB in
    // config/test.yaml) and its output only by the larger `max_output_bytes`,
    // and an `&` that it is sent comes out as `&amp;`, five bytes. So a body
    // that the service stored may be larger than any input it takes: a copy
    // that ran it through the sanitiser again would refuse a page whose every
    // read serves it. A verified body is copied as stored.
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let (id, slug) = new_page(&server, &ctx, &user, "Felvételi").await;
        let sent = format!("<p>{}</p>", "&".repeat(450_000));
        let response = save(
            &server,
            &ctx,
            &user,
            id,
            &with_content("Felvételi", &slug, &sent),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let source = stored(&ctx, id).await;
        // `assert!`, not `assert_eq!`: a failure would print megabytes.
        assert!(
            source.content == format!("<p>{}</p>", "&amp;".repeat(450_000)),
            "the stored body escapes every `&`"
        );
        assert!(
            source.content.len() > 2 * 1024 * 1024,
            "{}",
            source.content.len()
        );

        let clone = format!("{LIST}/{id}/clone");
        let response = call(&server, &ctx, Method::POST, &clone, Some(&user)).await;
        assert_eq!(
            response.status_code(),
            StatusCode::CREATED,
            "{}",
            response.text()
        );
        let copy = id_of(&response.json::<Value>());
        assert!(
            stored(&ctx, copy).await.content == source.content,
            "byte for byte"
        );
        assert_eq!(verdict(&ctx, copy).await, Verdict::Current);
        assert_eq!(resanitized(&ctx), 0);
    })
    .await;
}

#[tokio::test]
async fn a_source_whose_body_the_sanitiser_refuses_gives_no_copy_and_writes_nothing() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let (id, _) = new_page(&server, &ctx, &user, "Felvételi").await;
        out_of_band(&ctx, id, &"<div>".repeat(300)).await;
        let before = totals(&ctx).await;
        let clone = format!("{LIST}/{id}/clone");
        let response = call(&server, &ctx, Method::POST, &clone, Some(&user)).await;
        assert_envelope(
            &response,
            StatusCode::UNPROCESSABLE_ENTITY,
            "content_too_deep",
            &json!("content"),
            &json!({"limit": 256, "line": 1}),
            "a refused source body",
        );
        assert_eq!(
            response.json::<Value>()["problems"],
            json!([{"code": "content_too_deep", "index": null, "detail": {"limit": 256, "line": 1}}])
        );
        assert_eq!(totals(&ctx).await, before);
    })
    .await;
}

#[tokio::test]
async fn a_body_that_gets_no_turn_at_the_sanitiser_is_busy_and_writes_nothing() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        // A page whose body and revision 10 direct SQL wrote, so that its
        // read, its history and its copy need the sanitiser, and one whose
        // body the service stored, whose copy needs none.
        let (id, slug) = new_page(&server, &ctx, &user, "Felvételi").await;
        out_of_band(&ctx, id, DIRTY).await;
        revision_with(&ctx, id, 10, DIRTY).await;
        let (verified, verified_slug) = new_page(&server, &ctx, &user, "Menza").await;
        let kept = "<p>Heti menü</p>";
        let response = save(
            &server,
            &ctx,
            &user,
            verified,
            &with_content("Menza", &verified_slug, kept),
        )
        .await;
        assert_eq!(response.status_code(), StatusCode::OK);
        // The write service and the read path over one permit, for which a
        // request waits 20 ms.
        let sanitising = one_permit(&ctx, Duration::from_millis(20));
        ctx.shared_store.insert(ContentServing::new(
            sanitising.clone(),
            ReadMetrics::default(),
        ));
        let before = (totals(&ctx).await, stored(&ctx, id).await);
        let (work, has_started, release) = held_run();
        let (released, ()) = tokio::join!(sanitising.run(work), async {
            has_started.await.expect("the run started");
            // The save of a body, the copy of an unverified body, the read of
            // one and the history's display copy wait for the same permits.
            let edit = with_content("Más", &slug, "<p>Új szöveg</p>");
            let busy = save(&server, &ctx, &user, id, &edit).await;
            let clone = format!("{LIST}/{id}/clone");
            let copied = call(&server, &ctx, Method::POST, &clone, Some(&user)).await;
            let content = format!("{LIST}/{id}/content");
            let read = call(&server, &ctx, Method::GET, &content, Some(&user)).await;
            let revision = format!("{LIST}/{id}/revisions/10");
            let shown = call(&server, &ctx, Method::GET, &revision, Some(&user)).await;
            for (response, case) in [
                (busy, "save"),
                (copied, "clone"),
                (read, "content"),
                (shown, "revision"),
            ] {
                assert_envelope(
                    &response,
                    StatusCode::SERVICE_UNAVAILABLE,
                    "server_busy",
                    &json!(null),
                    &json!({}),
                    case,
                );
                assert_eq!(response.header("retry-after"), "1", "{case}");
            }
            assert_eq!(
                (totals(&ctx).await, stored(&ctx, id).await),
                before,
                "a busy request writes nothing"
            );
            // An edit without a body, a create, whose body is the empty one,
            // and the copy of a verified body need no turn.
            let saved = save(&server, &ctx, &user, id, &body("Más", Some(&slug))).await;
            assert_eq!(saved.status_code(), StatusCode::OK);
            let created = create(&server, &ctx, &user, &body("Ebéd", None)).await;
            assert_eq!(verdict(&ctx, id_of(&created)).await, Verdict::Current);
            let clone = format!("{LIST}/{verified}/clone");
            let response = call(&server, &ctx, Method::POST, &clone, Some(&user)).await;
            assert_eq!(
                response.status_code(),
                StatusCode::CREATED,
                "{}",
                response.text()
            );
            let copy = id_of(&response.json::<Value>());
            assert_eq!(stored(&ctx, copy).await.content, kept);
            assert_eq!(verdict(&ctx, copy).await, Verdict::Current);
            release.send(()).expect("the run still holds the permit");
        });
        assert_eq!(released.expect("no panic"), Ok(true));
        // Once the permit is free, the same read is answered and the body is
        // stored.
        assert_eq!(body_of(&server, &ctx, &user, id).await, json!(CLEAN));
        let edit = with_content("Más", &slug, "<p>Új szöveg</p>");
        assert_eq!(
            save(&server, &ctx, &user, id, &edit).await.status_code(),
            StatusCode::OK
        );
        assert_eq!(stored(&ctx, id).await.content, "<p>Új szöveg</p>");
    })
    .await;
}
