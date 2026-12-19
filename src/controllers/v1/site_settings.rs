//! `GET /api/v1/settings`: the site settings, which the public site's
//! footer shows (public-api.md §6.13, §7.16; parity NEW-03, ADR 0019 §5).
//!
//! The answer is one [`SiteSettings`] object: the site's single settings
//! record, which the admin edits on „Oldalbeállítások”, with the five fields
//! of §6.13 and nothing else of the stored row (the allow-list of ADR 0005).
//! The rules, and where each comes from:
//!
//! - **Visibility** (public-api.md §3): always the one record, which has no
//!   trash (ADR 0011 §1, ADR 0019 §5). The handler reads it through the
//!   table's live-row finder, `site_settings::Model::find_live_record`, as
//!   every public read does (ADR 0011 §3).
//! - **Before the first save** the table holds no row, and the answer is the
//!   empty record, [`SiteSettings::EMPTY`], `200` like any other: every text
//!   `null`, `phones` `[]`, as the admin API answers its empty record
//!   (research: DECISIONS R59 (D266)). The release-1 seed fills it at the
//!   cut-over (ADR 0019 §5).
//! - **Empty fields** are `null` and no phone is `[]` (§7.16). The save
//!   stores empty text as NULL (parity SHR-09), so a phone's empty label is
//!   `null` too; the handler sends the stored values as they are. So every
//!   writer of the record, the release-1 seed included, writes it through
//!   `site_settings::Model::save` with a checked `SiteSettingsInput`: the
//!   table's own checks do not refuse an empty text.
//! - **Phones** keep their display order, the order the editor gave them,
//!   which the stored array keeps (§6.13).
//! - **No parameters.** Unknown query parameters are ignored (§2.1).
//! - **Caching** is that of every public `200` (§9): `no-cache` and the weak
//!   `ETag` of the body, through `super::caching::cacheable_json`, so a
//!   client revalidates and an edit is visible on the next request (ADR
//!   0016: no server-side cache).
//! - **Errors**: only `500`, for a database failure or for stored phones
//!   that are no list of phones, which the save never writes
//!   (`site_settings::UnreadablePhones`). Both stay errors (`?`), logged by
//!   `crate::controllers::error`, and the `/api/v1` layers answer them with
//!   the public body, `no-store` and the CORS header (§8).
//!
//! The operation's published names, which docs/design/openapi-spike.md §3
//! rule 2 asks every operation to set: the tag `settings`, the first segment
//! of its path after `/api/v1`, and the id `getSettings`, a verb and the
//! resource in camel case. As the first public data endpoint, it sets that
//! convention for the others (recipe 3 step 5 of the project skill).

use loco_rs::prelude::*;

use super::caching;
use crate::{
    controllers::error::HandlerResult,
    dtos::v1::site_settings::{Phone, SiteSettings},
    models::site_settings,
};

/// The route of the site settings (public-api.md §7.16), written in full, as
/// every `/api/v1` route is (docs/design/openapi-spike.md §3, rule 6).
pub const ROUTE: &str = "/api/v1/settings";

/// The route of the site settings, without a prefix, for
/// `super::routes`, which adds the layers of every `/api/v1` route.
#[must_use]
pub fn routes() -> Routes {
    // `Routes::get` records the verb directly, so the route table and the
    // route-coverage test see `GET` (recipe 3 step 5 of the project skill).
    Routes::new().get(ROUTE, show)
}

/// The wire form of the stored record: the five fields of public-api.md
/// §6.13 as stored, the phones in their stored order, or the empty record
/// while the table holds no row.
///
/// - `record`: the stored row, or `None` before the first save.
///
/// # Errors
///
/// An internal error for stored phones that are no list of phones
/// (`site_settings::UnreadablePhones`), which the save never writes.
fn settings(record: Option<site_settings::Model>) -> Result<SiteSettings> {
    let Some(record) = record else {
        return Ok(SiteSettings::EMPTY);
    };
    let phones = record.phones()?;
    Ok(SiteSettings {
        address: record.address,
        phones: phones.into_iter().map(Phone::from).collect(),
        contact_email: record.contact_email,
        footer_email: record.footer_email,
        om_identifier: record.om_identifier,
    })
}

/// The site settings: the contact details that the site's footer shows.
///
/// One object, the site's single settings record: the postal address, the
/// phone numbers in display order, the school's contact e-mail address, the
/// e-mail address for feedback about the website and the OM identifier. A
/// field that nobody filled is `null`, and `phones` is then `[]`; until the
/// record is first saved, every field is empty. The endpoint takes no
/// parameters.
// The doc comment above is published as the operation's summary (its first
// paragraph) and description (docs/design/openapi-spike.md §3, rule 5), so
// the Rust-only notes are here. `pub(crate)`, not `pub`: `PublicApi` in
// `super::openapi` lists it, and `routes` mounts it; nothing outside the
// crate calls it.
//
// Errors: a database failure, and stored phones that are no list, are
// `500`s through `?` (the module documentation). `ctx` gives the database.
#[utoipa::path(
    get,
    path = ROUTE,
    tag = "settings",
    operation_id = "getSettings",
    responses(
        (status = 200, description = "The site settings.", body = SiteSettings),
        (
            status = 500,
            description = "A database failure or a bug; the body has no internal details.",
            body = crate::dtos::v1::error::Error
        ),
    )
)]
#[debug_handler]
pub(crate) async fn show(State(ctx): State<AppContext>) -> HandlerResult {
    let record = site_settings::Model::find_live_record(&ctx.db).await?;
    caching::cacheable_json(&settings(record)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::api_path::{ApiFamily, api_family};

    // The handler's answers are pinned by tests/requests/public_settings.rs
    // and the global suite; the document by the OpenAPI snapshot.

    #[test]
    fn the_route_is_the_published_path_under_the_public_api() {
        assert_eq!(ROUTE, "/api/v1/settings");
        assert_eq!(api_family(ROUTE), Some(ApiFamily::V1));
        let routes = routes();
        assert_eq!(routes.prefix, None);
        assert_eq!(routes.handlers.len(), 1);
        assert_eq!(routes.handlers[0].uri, ROUTE);
        assert_eq!(routes.handlers[0].actions, [axum::http::Method::GET]);
    }

    #[test]
    fn no_row_is_the_empty_record() {
        assert_eq!(settings(None).expect("no row to read"), SiteSettings::EMPTY);
    }

    /// A stored row with `phones` as its `phones` value and the other
    /// fields filled; every value is invented.
    fn row(phones: serde_json::Value) -> site_settings::Model {
        let instant =
            chrono::DateTime::parse_from_rfc3339("2026-10-14T10:00:00+00:00").expect("RFC 3339");
        site_settings::Model {
            created_at: instant,
            updated_at: instant,
            id: 1,
            address: Some("9999 Próbafalva, Minta utca 5.".to_owned()),
            phones,
            contact_email: Some("iroda@example.test".to_owned()),
            footer_email: None,
            om_identifier: Some("012345".to_owned()),
            created_by: Some(7),
            updated_by: Some(8),
        }
    }

    #[test]
    fn a_row_gives_its_five_fields_and_its_phones_in_order() {
        let phones = serde_json::json!([
            { "number": "56/555-0100", "label": "Titkárság" },
            { "number": "20/555-0199", "label": null },
        ]);
        assert_eq!(
            settings(Some(row(phones))).expect("a readable row"),
            SiteSettings {
                address: Some("9999 Próbafalva, Minta utca 5.".to_owned()),
                phones: vec![
                    Phone {
                        label: Some("Titkárság".to_owned()),
                        number: "56/555-0100".to_owned(),
                    },
                    Phone {
                        label: None,
                        number: "20/555-0199".to_owned(),
                    },
                ],
                contact_email: Some("iroda@example.test".to_owned()),
                footer_email: None,
                om_identifier: Some("012345".to_owned()),
            }
        );
    }

    #[test]
    fn stored_phones_that_are_no_list_of_phones_are_an_error() {
        for phones in [
            serde_json::json!([{ "number": 5 }]),
            serde_json::json!([{ "label": "Titkárság" }]),
            serde_json::json!({ "number": "56/555-0100" }),
            serde_json::json!(["56/555-0100"]),
        ] {
            assert!(settings(Some(row(phones.clone()))).is_err(), "{phones}");
        }
    }
}
