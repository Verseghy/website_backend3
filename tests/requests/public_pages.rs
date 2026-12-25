//! `GET /api/v1/pages/{slug}`, one published information page (public-api.md
//! §6.9, §7.12; parity PUB-11, PAGE-02), one test per rule.
//!
//! §7.12's tests: a published page by its slug; a hidden page and a trashed
//! page give `404`; an upper-case variant of a slug gives `404`; `name`
//! equals `title` and the internal note appears nowhere in the body;
//! `extras` is `{}`; `template` is `page`.
//!
//! Beyond those, against the §17.1 fixtures of
//! `tests/support/fixtures/pages.rs`: the slug is compared byte for byte, so
//! an accent, a space at the end or a longer text finds nothing (DEC-14); a
//! slug that no page can have (over 191 characters, U+0000, bytes that are
//! not UTF-8) is a `404` before any query, never a `400` or a `500` (§2.5);
//! the trashed twin with the page's own slug is never the one answered; an
//! empty body is `""` and an empty description `null`; a body whose tag no
//! longer verifies is the sanitiser's copy, counted (editor.md §8.2 P7 (h)),
//! one that the sanitiser refuses is `""`, and one that gets no turn at it
//! is `503 server_busy` with `Retry-After`; and an edit is visible on the
//! next request with a new `ETag` (ADR 0016).
//!
//! Every `200` is checked against the schema that the served OpenAPI
//! document declares and for the headers of §16.2. The rules that every
//! public route shares (trailing slash, methods, unknown parameters, `304`,
//! twins anywhere in the answer) are the global suite's,
//! `tests/requests/public_global.rs`, whose route sample loads `Visible
//! page`. Every value is invented.

use std::time::Duration;

use axum::http::{
    StatusCode,
    header::{CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH, ORIGIN, RETRY_AFTER},
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    controllers::v1::pages::ROUTE,
    domain::etag::weak_etag,
    models::content_serve::{ContentServing, ReadMetrics},
};
use loco_rs::app::AppContext;
use serde_json::{Value, json};

use super::{
    admin_posts_body::{CLEAN, DIRTY, count, failed, held_run},
    admin_posts_content::one_permit,
    admin_posts_write::write,
    request_log::Log,
};
use crate::support::{
    SITE_ORIGIN, assert_public_cors, assert_public_not_found,
    fixtures::{
        self,
        pages::{
            HARD_CODED, HARD_CODED_SLUG, HARD_CODED_TITLE, HIDDEN, HIDDEN_SLUG, TRASHED,
            TRASHED_SLUG, UNLINKED, UNLINKED_HIDDEN_SLUG, UNLINKED_SLUG, VISIBLE, VISIBLE_BODY,
            VISIBLE_DESCRIPTION, VISIBLE_NOTE, VISIBLE_SLUG, VISIBLE_TITLE,
        },
        twin_ids_in,
    },
    header_text,
    openapi_schema::{assert_matches_operation, served_document},
    public_get, with_server,
};

/// The path of the page `slug`, given as a request line writes it
/// (percent-encoded where it must be).
fn path_of(slug: &str) -> String {
    ROUTE.replace("{slug}", slug)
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

/// The answer to the page `slug`, checked by [`assert_answer`].
async fn page_of(server: &TestServer, slug: &str) -> Value {
    let response = public_get(server, &path_of(slug)).await;
    assert_answer(server, &response, &format!("page {slug}")).await
}

/// Asserts that the page `slug` answers the public `404 not_found` that the
/// operation declares, with the CORS header.
async fn assert_missing(server: &TestServer, slug: &str, context: &str) {
    let response = public_get(server, &path_of(slug)).await;
    assert_public_not_found(&response, context);
    assert_public_cors(&response, context);
    let document = served_document(server).await;
    assert_matches_operation(
        &document,
        ROUTE,
        StatusCode::NOT_FOUND,
        &response.json(),
        context,
    );
}

/// Asserts that `response` is the public error `code` with `status`, as §8
/// writes every error: never stored, with the CORS header and a body that
/// the operation declares.
async fn assert_error(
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

/// The app's count of reads of unverified page bodies.
fn resanitized(ctx: &AppContext) -> u64 {
    count(
        ctx,
        "backend3_rich_text_read_resanitized_total{entity=\"pages\"}",
    )
}

/// Sets page `id`'s body to `content` by SQL, as an out-of-band write would,
/// leaving its policy and its tag as they were.
pub(super) async fn out_of_band(ctx: &AppContext, id: i64, content: &str) {
    write(
        ctx,
        &format!("UPDATE pages SET content = '{content}' WHERE id = {id}"),
    )
    .await;
}

#[tokio::test]
async fn a_published_page_answers_every_field_of_page() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Visible page"]).await;
        let response = public_get(&server, &path_of(VISIBLE_SLUG)).await;
        let body = assert_answer(&server, &response, "the visible page").await;
        // Every member of §6.9 and no other: `template` and `extras` are the
        // constants, `name` is the title.
        assert_eq!(
            body,
            json!({
                "id": VISIBLE,
                "template": "page",
                "name": VISIBLE_TITLE,
                "title": VISIBLE_TITLE,
                "slug": VISIBLE_SLUG,
                "content": VISIBLE_BODY,
                "extras": {},
                "seoDescription": VISIBLE_DESCRIPTION,
            })
        );
        // The internal note never leaves the admin API (ADR 0018 §2.6),
        // under no name and in no other member.
        assert!(
            !response.text().contains(VISIBLE_NOTE),
            "{}",
            response.text()
        );
        // The body's tag verified: no fallback of the read path.
        assert_eq!(resanitized(&ctx), 0);
    })
    .await;
}

#[tokio::test]
async fn hidden_trashed_and_unknown_pages_are_not_found() {
    with_server(|server, ctx| async move {
        fixtures::load(
            &ctx.db,
            &[
                "Visible page",
                "Hidden page",
                "Trashed page",
                "Unlinked page",
            ],
        )
        .await;
        for (slug, context) in [
            (HIDDEN_SLUG, "a hidden page"),
            (TRASHED_SLUG, "a page in the trash"),
            (UNLINKED_HIDDEN_SLUG, "a hidden page without a menu item"),
            ("nincs-ilyen", "a slug that no page has"),
        ] {
            assert_missing(&server, slug, context).await;
        }
        // A published page is served whether or not the menu links to it
        // (ADR 0019 §2, shape 16).
        assert_eq!(page_of(&server, UNLINKED_SLUG).await["id"], json!(UNLINKED));

        // Each of the two conditions decides on its own, on the next request:
        // publishing the hidden page and taking the trashed one out of the
        // trash shows them, and the reverse hides them again.
        write(
            &ctx,
            &format!("UPDATE pages SET published = true WHERE id = {HIDDEN}"),
        )
        .await;
        assert_eq!(page_of(&server, HIDDEN_SLUG).await["id"], json!(HIDDEN));
        write(
            &ctx,
            &format!("UPDATE pages SET deleted_at = NULL WHERE id = {TRASHED}"),
        )
        .await;
        assert_eq!(page_of(&server, TRASHED_SLUG).await["id"], json!(TRASHED));
        write(
            &ctx,
            &format!("UPDATE pages SET published = false WHERE id = {HIDDEN}"),
        )
        .await;
        assert_missing(&server, HIDDEN_SLUG, "a page hidden again").await;
        // The page's twin is already in the trash with the same slug.
        write(
            &ctx,
            &format!("UPDATE pages SET deleted_at = CURRENT_TIMESTAMP WHERE id = {VISIBLE}"),
        )
        .await;
        assert_missing(&server, VISIBLE_SLUG, "a page moved to the trash").await;
    })
    .await;
}

#[tokio::test]
async fn a_slug_is_matched_byte_for_byte() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Hard-coded slug"]).await;
        // The site's templates link to this very address (§3).
        let page = page_of(&server, HARD_CODED_SLUG).await;
        assert_eq!(page["id"], json!(HARD_CODED));
        assert_eq!(page["slug"], HARD_CODED_SLUG);
        // backend2's collation found the page for the first four (DEC-14).
        for (slug, context) in [
            ("Beiskolazas", "a capital letter"),
            ("BEISKOLAZAS", "upper case"),
            ("beiskol%C3%A1z%C3%A1s", "accents"),
            ("beiskolazas%20", "a space at the end"),
            ("%20beiskolazas", "a space at the start"),
            ("beiskolaza", "a part of the slug"),
            ("beiskolazas-1", "a longer slug"),
            ("beiskolaza_", "a wildcard of LIKE"),
            ("%25", "the other wildcard of LIKE"),
            ("beiskolazas%2F", "an encoded slash"),
        ] {
            assert_missing(&server, slug, context).await;
        }
        // An escape of a plain letter is that letter.
        let escaped = public_get(&server, &path_of("%62eiskolazas")).await;
        assert_eq!(assert_answer(&server, &escaped, "an escape").await, page);
    })
    .await;
}

#[tokio::test]
async fn a_slug_that_no_page_can_have_is_not_found_without_a_query() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Visible page"]).await;
        page_of(&server, VISIBLE_SLUG).await;
        // The longest slug passes the rule and is looked for.
        let longest = "a".repeat(191);
        write(
            &ctx,
            &format!("UPDATE pages SET slug = '{longest}' WHERE id = {VISIBLE}"),
        )
        .await;
        assert_eq!(page_of(&server, &longest).await["slug"], json!(longest));

        // Without a database, a request that asks it is a 500. The app's
        // pool stays closed until the test's end, which closes it again.
        ctx.db.close_by_ref().await.expect("close the pool");
        let response = public_get(&server, &path_of(VISIBLE_SLUG)).await;
        assert_error(
            &server,
            &response,
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_server_error",
            "a slug that is looked for",
        )
        .await;
        // §2.5: these answer without it: over 191 characters, U+0000, and
        // bytes that are not UTF-8.
        for (slug, context) in [
            ("a".repeat(192), "192 characters"),
            ("%C3%A9".repeat(192), "192 accented characters"),
            ("%00".to_owned(), "U+0000"),
            (format!("{VISIBLE_SLUG}%00"), "a slug with U+0000"),
            ("%FF".to_owned(), "no UTF-8"),
            (format!("{VISIBLE_SLUG}%C3"), "a cut UTF-8 sequence"),
        ] {
            assert_missing(&server, &slug, context).await;
        }
    })
    .await;
}

#[tokio::test]
async fn a_page_without_a_body_or_a_description_answers_an_empty_text_and_null() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Hard-coded slug"]).await;
        assert_eq!(
            page_of(&server, HARD_CODED_SLUG).await,
            json!({
                "id": HARD_CODED,
                "template": "page",
                "name": HARD_CODED_TITLE,
                "title": HARD_CODED_TITLE,
                "slug": HARD_CODED_SLUG,
                "content": "",
                "extras": {},
                "seoDescription": null,
            })
        );
        assert_eq!(resanitized(&ctx), 0, "the empty body is stored tagged");
    })
    .await;
}

#[tokio::test]
async fn a_body_whose_tag_does_not_verify_is_answered_as_the_sanitisers_copy() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Visible page"]).await;
        // P7 (h): direct SQL leaves a stale tag, and the answer is the
        // sanitiser's copy, counted on every read, logged once and never
        // with the body.
        out_of_band(&ctx, VISIBLE, DIRTY).await;
        let (log, guard) = Log::capture();
        for _ in 0..2 {
            assert_eq!(page_of(&server, VISIBLE_SLUG).await["content"], CLEAN);
        }
        drop(guard);
        assert_eq!(resanitized(&ctx), 2);
        let warned: Vec<(String, Value)> = log
            .take()
            .into_iter()
            .filter(|(_, line)| line["level"] == "WARN")
            .collect();
        let [(text, line)] = &warned[..] else {
            panic!("one warning expected: {warned:?}");
        };
        assert_eq!(line["fields"]["entity"], "pages", "{text}");
        assert_eq!(line["fields"]["id"], json!(VISIBLE), "{text}");
        assert!(!text.contains("script"), "the body is never logged: {text}");

        // A body that the sanitiser refuses is served empty (D97), never as
        // stored, and without the reason, which is the admin's (D325): the
        // answer still has exactly the declared members.
        out_of_band(&ctx, VISIBLE, &"<div>".repeat(300)).await;
        let response = public_get(&server, &path_of(VISIBLE_SLUG)).await;
        let refused = assert_answer(&server, &response, "a refused body").await;
        assert_eq!(refused["content"], "");
        assert_eq!(refused.as_object().expect("an object").len(), 8);
        assert!(
            !response.text().contains("content_too_deep"),
            "{}",
            response.text()
        );
        assert_eq!(failed(&ctx, "content_too_deep"), 1);
    })
    .await;
}

#[tokio::test]
async fn a_body_that_gets_no_turn_at_the_sanitiser_is_a_503_with_retry_after() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Visible page", "Hard-coded slug"]).await;
        out_of_band(&ctx, VISIBLE, DIRTY).await;
        // A read path over one permit, for which a read waits 20 ms.
        let sanitising = one_permit(&ctx, Duration::from_millis(20));
        ctx.shared_store.insert(ContentServing::new(
            sanitising.clone(),
            ReadMetrics::default(),
        ));
        let (work, has_started, release) = held_run();
        let (released, ()) = tokio::join!(sanitising.run(work), async {
            has_started.await.expect("the run started");
            let response = public_get(&server, &path_of(VISIBLE_SLUG)).await;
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
            // A body that verifies needs no permit.
            page_of(&server, HARD_CODED_SLUG).await;
            release.send(()).expect("the run still holds the permit");
        });
        assert_eq!(released.expect("no panic"), Ok(true));
        // With the permit free, the same read is answered.
        assert_eq!(page_of(&server, VISIBLE_SLUG).await["content"], CLEAN);
    })
    .await;
}

#[tokio::test]
async fn a_missing_read_path_is_a_500_and_never_the_stored_body() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Visible page"]).await;
        assert!(ctx.shared_store.remove::<ContentServing>().is_some());
        let response = public_get(&server, &path_of(VISIBLE_SLUG)).await;
        assert_error(
            &server,
            &response,
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_server_error",
            "no read path",
        )
        .await;
    })
    .await;
}

#[tokio::test]
async fn an_edit_is_visible_on_the_next_request_with_a_new_etag() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Visible page"]).await;
        let path = path_of(VISIBLE_SLUG);
        let before = public_get(&server, &path).await;
        assert_answer(&server, &before, "before the edit").await;
        let old_tag = header_text(&before, &ETAG).expect("a tag");
        write(
            &ctx,
            &format!("UPDATE pages SET title = 'Új cím' WHERE id = {VISIBLE}"),
        )
        .await;
        // No server-side cache (ADR 0016): the next request reads the edit,
        // in both members that hold the title.
        let after = public_get(&server, &path).await;
        let body = assert_answer(&server, &after, "after the edit").await;
        assert_eq!(body["title"], "Új cím");
        assert_eq!(body["name"], "Új cím");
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
        // A page under a new slug is gone from the old address (§7.12: no
        // redirect).
        write(
            &ctx,
            &format!("UPDATE pages SET slug = 'nyilt-nap' WHERE id = {VISIBLE}"),
        )
        .await;
        assert_missing(&server, VISIBLE_SLUG, "the old slug").await;
        assert_eq!(page_of(&server, "nyilt-nap").await["id"], json!(VISIBLE));
    })
    .await;
}
