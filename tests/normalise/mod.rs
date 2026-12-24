//! Tests of the import normaliser through its public API
//! (data-migration.md §7.1, §12).
//!
//! The unit tests and proptests of each step, P4 (idempotence) among them,
//! live next to the code in `src/domain/normalise/`. These tests run the
//! hand-written before-and-after fixtures of `tests/fixtures/normalise/`,
//! one or more per rule, which reproduce the production shapes the
//! normaliser meets, and the bodies that the admin's editor stored
//! (`editor_bodies`). No expected output may hold legacy markup
//! (`legacy_markup`, check V6). Reading them needs the file system, so these
//! tests cannot live in the pure `src/domain/` (ADR 0008).

use backend3::domain::rich_text::{SanitizePolicy, Sanitizer};

mod editor_bodies;
mod fixtures;
mod legacy_markup;

/// The content-v1 sanitiser, which N7 runs.
fn sanitizer() -> Sanitizer {
    Sanitizer::new(SanitizePolicy::content_v1()).expect("content-v1 is a valid policy")
}
