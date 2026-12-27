//! backend3: the backend of the Verseghy Ferenc Gimnázium website.
//!
//! One Loco application serves three things on one host (ADR 0014): the admin
//! API under `/api/admin`, the built admin UI under `/admin` (ADR 0004), and
//! the public read API under `/api/v1` (docs/design/public-api.md). The
//! design lives in `docs/design/`; the ADRs there are the specification.
//!
//! Layout (ADR 0008):
//!
//! - [`app`]: the Loco hooks, and the app clock that is the one source of
//!   "now" ([`app::clock`], ADR 0010).
//! - [`controllers`]: thin HTTP handlers; they touch `AppContext`.
//! - [`domain`]: pure logic only, with unit tests and proptests.
//! - [`dtos`]: wire types, the API contract (ADR 0005).
//! - [`log_writer`]: where the log lines go (ADR 0023 §9).
//! - [`models`]: Sea-ORM entities and Active Record model logic.
//! - [`settings`]: the typed `settings:` section of the configuration.
//! - [`tasks`], [`workers`]: Loco tasks and background workers (ADR 0016).

pub mod app;
pub mod controllers;
pub mod domain;
pub mod dtos;
pub mod log_writer;
pub mod models;
pub mod settings;
pub mod tasks;
pub mod workers;

// The unit tests take the log lines of the code that they run in the same way
// as the tests in `tests/`, for the reasons in that file.
#[cfg(test)]
#[path = "../tests/support/log_capture.rs"]
mod log_capture;
