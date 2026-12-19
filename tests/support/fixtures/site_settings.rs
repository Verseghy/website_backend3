//! The `Site settings` fixture of public-api.md §17.1: the filled settings
//! record, with two phone numbers (one labelled) and an OM identifier with a
//! leading zero (parity NEW-03; §6.13, §7.16).
//!
//! The record is written through the model's own save,
//! `site_settings::Model::save`, as the system, on the fixtures'
//! transaction: so the stored row, its `phones` array included, is exactly
//! what a save stores, with its revision 1 and its `create` entry, and the
//! values pass the admin's checks (`SiteSettingsInput::check`). Its id is
//! the record's, `RECORD_ID` (1), the only id the table takes; the revision
//! and the entry take ids from their sequences, the one exception to the
//! explicit ids of `tests/support/fixtures.rs`.
//!
//! **No twin.** The record has no trash (ADR 0011 §1, ADR 0019 §5: it cannot
//! be deleted), so the table has no `deleted_at`, and `FixtureWriter::twin`
//! refuses it: there is no trashed settings row for a public read to leak.
//! The global suite's samples of `GET /api/v1/settings` say so
//! (`Rows::NoIds`, `tests/support/public_samples.rs`).
//!
//! **The empty record** of §17.1 is the table without a row, as it is
//! before the first save, which every test that does not load this fixture
//! has; `tests/requests/public_settings.rs` also stores a record whose every
//! field was cleared, which reads the same. Both cannot be one fixture: the
//! table holds one record.
//!
//! Every value is invented (public-api.md §16.2). The phones are in an order
//! that neither their numbers nor their labels sort into, so a test sees
//! that the display order is kept.

use backend3::{
    domain::{
        activity::Actor,
        site_settings::{NEVER_SAVED_VERSION, PhoneDraft, SiteSettingsInput},
    },
    models::{site_settings, stale_save::BasedOn},
};
use sea_orm::DbErr;

use super::{FixtureWriter, LoadFuture};

/// The fixture's postal address.
pub const ADDRESS: &str = "9999 Próbafalva, Minta utca 5.";

/// The fixture's phones in display order, as `(number, label)`: the
/// labelled one first, although its number sorts after the other's.
pub const PHONES: [(&str, Option<&str>); 2] =
    [("56/555-0100", Some("Titkárság")), ("20/555-0199", None)];

/// The fixture's contact e-mail address.
pub const CONTACT_EMAIL: &str = "iroda@example.test";

/// The fixture's website-feedback e-mail address.
pub const FOOTER_EMAIL: &str = "honlap@example.test";

/// The fixture's OM identifier, with its leading zero.
pub const OM_IDENTIFIER: &str = "012345";

/// The fixture's fields, checked as the admin's save checks them.
///
/// # Panics
///
/// When a value breaks a rule of `SiteSettingsInput::check`: the fixture
/// would then hold a record that no save can store.
#[must_use]
pub fn input() -> SiteSettingsInput {
    let phones: Vec<PhoneDraft<'_>> = PHONES
        .iter()
        .map(|(number, label)| PhoneDraft {
            number,
            label: *label,
        })
        .collect();
    SiteSettingsInput::check(
        Some(ADDRESS),
        &phones,
        Some(CONTACT_EMAIL),
        Some(FOOTER_EMAIL),
        Some(OM_IDENTIFIER),
    )
    .expect("the fixture's values pass the admin's checks")
}

/// Writes the filled record, the first save of the empty table.
///
/// - `writer`: the fixtures' writer; the record goes on its transaction.
pub fn load<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        site_settings::Model::save(
            writer.db(),
            Actor::System,
            &input(),
            // The first save, based on the never-saved version (ADR 0064).
            BasedOn::new(NEVER_SAVED_VERSION, false),
            None,
            None,
        )
        .await
        .map_err(|error| DbErr::Custom(format!("the site settings record: {error}")))?;
        Ok(())
    })
}
