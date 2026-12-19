//! `GET /api/v1/settings`, the site settings (public-api.md §6.13, §7.16;
//! parity NEW-03, ADR 0019 §5), one test per rule.
//!
//! §7.16 asks for three: the empty record, a filled record with two phone
//! numbers, one with a label, and the leading zero of `omIdentifier`. The
//! empty record is the table before its first save (research: DECISIONS
//! R59 (D266)) and a stored record whose every field was cleared; the filled
//! one is the `Site settings` fixture of §17.1
//! (`tests/support/fixtures/site_settings.rs`). Beyond §7.16: the answer
//! holds exactly the five fields of §6.13 (ADR 0005's allow-list), an edit
//! is visible on the next request with a new `ETag` (§1, §9: no server-side
//! cache), and stored phones that are no list of phones answer the public
//! `500` (§8).
//!
//! Every `200` is checked against the schema that the served OpenAPI
//! document declares (§16.2) and for the headers of §16.2. The record has no
//! trash, so there is no soft-deleted twin to look for (public-api.md §3).
//! The rules every public route shares (trailing slash, methods, unknown
//! and repeated parameters, `304`) are the global suite's,
//! `tests/requests/public_global.rs`, which loads the same fixture. Every
//! value is invented.

use axum::http::{
    StatusCode,
    header::{CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH, ORIGIN},
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    controllers::v1::site_settings::ROUTE,
    domain::{
        activity::Actor,
        etag::weak_etag,
        site_settings::{NEVER_SAVED_VERSION, PhoneDraft, SiteSettingsInput},
    },
    models::{site_settings, stale_save::BasedOn},
};
use loco_rs::app::AppContext;
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::{Value, json};

use crate::support::{
    SITE_ORIGIN, assert_public_cors, fixtures,
    fixtures::site_settings::{ADDRESS, CONTACT_EMAIL, FOOTER_EMAIL, OM_IDENTIFIER, PHONES},
    header_text,
    openapi_schema::{assert_matches_operation, served_document},
    public_get, with_server,
};

/// The body of the empty record, byte for byte: every field `null`, no
/// phone, in the order of public-api.md §6.13.
const EMPTY: &str =
    r#"{"address":null,"phones":[],"contactEmail":null,"footerEmail":null,"omIdentifier":null}"#;

/// Asserts what every `200` of the route carries (public-api.md §9, §16.2):
/// JSON, `no-cache`, the weak `ETag` of exactly its body and the CORS
/// header, and a body that matches the operation's declared schema; and
/// returns the body.
async fn assert_answer(server: &TestServer, response: &TestResponse, context: &str) -> Value {
    assert_eq!(response.status_code(), StatusCode::OK, "{context}");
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
    body
}

/// Saves `input` as the system, as the admin's save does
/// (`site_settings::begin_save`, then the model's save), based on the
/// stored version, or on the never-saved one while the table is empty.
async fn save(ctx: &AppContext, input: &SiteSettingsInput) {
    let based_on = match site_settings::Model::find_record(&ctx.db)
        .await
        .expect("read the record")
    {
        Some(record) => BasedOn::new(record.updated_at.to_utc(), false),
        None => BasedOn::new(NEVER_SAVED_VERSION, false),
    };
    let txn = site_settings::begin_save(&ctx.db).await.expect("begin");
    site_settings::Model::save(&txn, Actor::System, input, based_on, None, None)
        .await
        .expect("the save goes through");
    txn.commit().await.expect("commit");
}

/// The checked fields of a save with every field empty.
fn cleared() -> SiteSettingsInput {
    SiteSettingsInput::check(None, &[], None, None, None).expect("an empty save is valid")
}

/// The body that the `Site settings` fixture's record answers.
fn filled() -> Value {
    let phones: Vec<Value> = PHONES
        .iter()
        .map(|(number, label)| json!({ "label": label, "number": number }))
        .collect();
    json!({
        "address": ADDRESS,
        "phones": phones,
        "contactEmail": CONTACT_EMAIL,
        "footerEmail": FOOTER_EMAIL,
        "omIdentifier": OM_IDENTIFIER,
    })
}

#[tokio::test]
async fn the_empty_record_answers_before_the_first_save() {
    with_server(|server, ctx| async move {
        assert!(
            site_settings::Model::find_record(&ctx.db)
                .await
                .expect("read")
                .is_none(),
            "no row before the first save"
        );
        let response = public_get(&server, ROUTE).await;
        assert_answer(&server, &response, "the empty table").await;
        assert_eq!(response.text(), EMPTY);
    })
    .await;
}

#[tokio::test]
async fn a_record_whose_fields_were_all_cleared_reads_as_the_empty_record() {
    with_server(|server, ctx| async move {
        let never_saved = public_get(&server, ROUTE).await;
        fixtures::load(&ctx.db, &["Site settings"]).await;
        save(&ctx, &cleared()).await;
        let response = public_get(&server, ROUTE).await;
        assert_answer(&server, &response, "a cleared record").await;
        // The same bytes, so the same tag as before the first save: a stored
        // empty field reads like one that nobody filled (§7.16).
        assert_eq!(response.text(), EMPTY);
        assert_eq!(
            header_text(&response, &ETAG),
            header_text(&never_saved, &ETAG)
        );
    })
    .await;
}

#[tokio::test]
async fn the_filled_record_answers_every_field_as_stored() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Site settings"]).await;
        let response = public_get(&server, ROUTE).await;
        let body = assert_answer(&server, &response, "the filled record").await;
        assert_eq!(body, filled());
    })
    .await;
}

#[tokio::test]
async fn phones_keep_their_display_order_and_a_number_without_a_label_has_a_null_label() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Site settings"]).await;
        let response = public_get(&server, ROUTE).await;
        let body = assert_answer(&server, &response, "the filled record").await;
        // The fixture's order, which its numbers sort the other way round.
        assert_eq!(
            body["phones"],
            json!([
                { "label": "Titkárság", "number": "56/555-0100" },
                { "label": null, "number": "20/555-0199" },
            ])
        );
        // A new order is answered as saved, not sorted.
        let reversed = SiteSettingsInput::check(
            Some(ADDRESS),
            &[
                PhoneDraft {
                    number: "20/555-0199",
                    label: None,
                },
                PhoneDraft {
                    number: "56/555-0100",
                    label: Some("Titkárság"),
                },
                PhoneDraft {
                    number: "+36 (30) 555-0142",
                    label: Some("Portás"),
                },
            ],
            Some(CONTACT_EMAIL),
            Some(FOOTER_EMAIL),
            Some(OM_IDENTIFIER),
        )
        .expect("valid");
        save(&ctx, &reversed).await;
        let response = public_get(&server, ROUTE).await;
        let body = assert_answer(&server, &response, "three phones").await;
        assert_eq!(
            body["phones"],
            json!([
                { "label": null, "number": "20/555-0199" },
                { "label": "Titkárság", "number": "56/555-0100" },
                { "label": "Portás", "number": "+36 (30) 555-0142" },
            ])
        );
    })
    .await;
}

#[tokio::test]
async fn the_leading_zero_of_the_om_identifier_survives() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Site settings"]).await;
        let response = public_get(&server, ROUTE).await;
        let body = assert_answer(&server, &response, "the filled record").await;
        assert!(OM_IDENTIFIER.starts_with('0'), "the fixture's has one");
        // A JSON string with the zero, never the number 12345.
        assert_eq!(body["omIdentifier"], json!(OM_IDENTIFIER));
        assert!(
            response
                .text()
                .contains(&format!("\"omIdentifier\":\"{OM_IDENTIFIER}\"")),
            "{}",
            response.text()
        );
    })
    .await;
}

#[tokio::test]
async fn the_answer_holds_exactly_the_five_public_fields() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Site settings"]).await;
        let response = public_get(&server, ROUTE).await;
        let body = assert_answer(&server, &response, "the filled record").await;
        // ADR 0005: the fields of §6.13 only, so neither the record's id, its
        // version nor its audit columns reach the public site.
        let mut members: Vec<&String> = body.as_object().expect("an object").keys().collect();
        members.sort();
        assert_eq!(
            members,
            [
                "address",
                "contactEmail",
                "footerEmail",
                "omIdentifier",
                "phones"
            ]
        );
        for phone in body["phones"].as_array().expect("a list") {
            let mut members: Vec<&String> = phone.as_object().expect("an object").keys().collect();
            members.sort();
            assert_eq!(members, ["label", "number"], "{phone}");
        }
    })
    .await;
}

#[tokio::test]
async fn an_edit_is_visible_on_the_next_request() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Site settings"]).await;
        let before = public_get(&server, ROUTE).await;
        let old_tag = header_text(&before, &ETAG).expect("a tag");
        let moved = SiteSettingsInput::check(
            Some("9998 Mintaváros, Próba tér 2."),
            &[],
            None,
            Some(FOOTER_EMAIL),
            Some(OM_IDENTIFIER),
        )
        .expect("valid");
        save(&ctx, &moved).await;
        // No server-side cache (ADR 0016): the next request reads the edit.
        let after = public_get(&server, ROUTE).await;
        let body = assert_answer(&server, &after, "after the edit").await;
        assert_eq!(
            body,
            json!({
                "address": "9998 Mintaváros, Próba tér 2.",
                "phones": [],
                "contactEmail": null,
                "footerEmail": FOOTER_EMAIL,
                "omIdentifier": OM_IDENTIFIER,
            })
        );
        let new_tag = header_text(&after, &ETAG).expect("a tag");
        assert_ne!(new_tag, old_tag);
        // A client that revalidates the old answer gets the new one, and the
        // new tag gets a 304 (§9).
        let stale = server
            .get(ROUTE)
            .add_header(ORIGIN, SITE_ORIGIN)
            .add_header(IF_NONE_MATCH, old_tag.as_str())
            .await;
        assert_eq!(stale.status_code(), StatusCode::OK);
        assert_eq!(stale.json::<Value>(), body);
        let fresh = server
            .get(ROUTE)
            .add_header(ORIGIN, SITE_ORIGIN)
            .add_header(IF_NONE_MATCH, new_tag.as_str())
            .await;
        assert_eq!(fresh.status_code(), StatusCode::NOT_MODIFIED);
        assert!(fresh.as_bytes().is_empty());
        assert_public_cors(&fresh, "the 304");
    })
    .await;
}

#[tokio::test]
async fn stored_phones_that_are_no_list_of_phones_answer_the_public_500() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Site settings"]).await;
        // A value that the table's CHECK takes (an array) but no save writes:
        // a phone whose number is not text.
        ctx.db
            .execute_raw(Statement::from_string(
                DbBackend::Postgres,
                r#"UPDATE site_settings SET phones = '[{"number": 5, "label": null}]'"#,
            ))
            .await
            .expect("write the stored value");
        let response = public_get(&server, ROUTE).await;
        let context = "unreadable phones";
        assert_eq!(
            response.status_code(),
            StatusCode::INTERNAL_SERVER_ERROR,
            "{context}"
        );
        // §8: the public body without internal details, never stored, with
        // the CORS header.
        let body: Value = response.json();
        assert_eq!(
            body,
            json!({ "error": "internal_server_error", "description": "Internal Server Error" })
        );
        assert_eq!(
            header_text(&response, &CACHE_CONTROL).as_deref(),
            Some("no-store"),
            "{context}"
        );
        assert_eq!(header_text(&response, &ETAG), None, "{context}");
        assert_public_cors(&response, context);
        let document = served_document(&server).await;
        assert_matches_operation(
            &document,
            ROUTE,
            StatusCode::INTERNAL_SERVER_ERROR,
            &body,
            context,
        );
    })
    .await;
}
