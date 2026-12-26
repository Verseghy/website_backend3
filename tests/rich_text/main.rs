//! Tests of the rich-text sanitiser through its public API (editor.md §13.6).
//!
//! The unit tests and proptests of each part live next to the code in
//! `src/domain/rich_text/`. These tests treat the sanitiser as a black box,
//! as every write path will: the properties P1 (idempotence) and P5
//! (determinism across instances) over generated HTML, the runner of the
//! permanent regression fixtures under `tests/fixtures/regressions/`, P2
//! and P3 over the editor's golden files under `tests/fixtures/e1/`
//! (`golden`), the snapshot of `css-vectors.jsonl`, and the admin-write
//! validator and the search text over the generated HTML and the fixtures
//! (`validate`). The fixture runners, the snapshot and the validator's
//! fixture tests read files and therefore cannot live in the pure
//! `src/domain/` (ADR 0008).
//!
//! They are a test binary of their own, not a module of `tests/mod.rs`,
//! because two more jobs build them and nothing else: the `E2E` job and the
//! nightly run write the outputs of P1 (`outputs`) for the test of the live
//! sink chain (editor.md §13.6, P6). None of these tests boots the app, so
//! this binary has none of `tests/support/` and compiles in a fraction of
//! the time.

mod css_vectors;
mod golden;
mod manifest;
mod oracle;
mod outputs;
mod properties;
mod regressions;
mod validate;

use std::path::PathBuf;

use backend3::domain::rich_text::{SanitizePolicy, Sanitizer};

/// A sanitiser with the content-v1 policy. Every call builds a new instance,
/// with its own hash seeds, which is what P5 compares.
fn sanitizer() -> Sanitizer {
    Sanitizer::new(SanitizePolicy::content_v1()).expect("content-v1 is a valid policy")
}

/// The package root, which is also the working directory of the tests.
fn repository_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}
