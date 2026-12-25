//! HTTP handlers (ADR 0008): thin, they parse, call a model or a domain
//! function, and render a DTO.
//!
//! - [`admin`]: the admin API under `/api/admin`, every response
//!   `Cache-Control: no-store` (ADR 0023 §6), JSON bodies limited to 4 MiB,
//!   and in `admin::media` what every upload endpoint shares.
//! - [`admin_ui`]: the `/admin` static router (ADR 0004 §3).
//! - [`compression`]: Loco's compression of answers, except those that a
//!   handler marks, such as the files of the admin build (ADR 0055).
//! - [`error`]: the error that a handler returns, [`error::HandlerError`],
//!   and the one place where a `loco_rs::Error` becomes an answer, which logs
//!   a database failure by its kind and constraint, never with the values of
//!   its row (ADR 0023 §9).
//! - [`logger`]: Loco's logger of requests, which gets the address of a
//!   preview without its token (ADR 0023 §9) and that of a public search or
//!   of any request to the admin without its query (ADR 0141).
//! - [`metrics`]: `/metrics` on its own port, and the HTTP request metrics
//!   (ADR 0023 §9).
//! - [`not_found`]: the fallback for unknown paths, with the JSON `404` of
//!   `/api/admin`, `/api/v1` and backend1's retired REST routes.
//! - [`request_id`]: the layer that drops a client's `x-request-id`, so
//!   every request's id is one the server made (research: DECISIONS R23
//!   (D119)).
//! - [`request_log`]: one log line for each request, and the client address
//!   on every line that a request logs (ADR 0023 §2, §9).
//! - [`row_warnings`]: the once-log of the warnings that the public API's
//!   and the admin's answers log about stored values they cannot send as
//!   stored, each once per row, kind and process, the handle that
//!   `App::after_context` stores (research: DECISIONS R77 (D358) for the
//!   admin's).
//! - [`site`]: `/` and `/robots.txt` (ADR 0014).
//! - [`storage`]: `/storage/**` served by backend3 itself, the fallback of
//!   ADR 0015 §4, mounted only when `settings.media.serve_storage` is on.
//! - [`v1`]: the public read API under `/api/v1`: the one builder of its
//!   routes, with CORS (ADR 0014), and so far its OpenAPI document
//!   (ADR 0005 §4).
//!
//! The other admin endpoints and the public endpoints arrive with their
//! slices.

pub mod admin;
pub mod admin_ui;
pub mod compression;
pub mod error;
pub mod logger;
pub mod metrics;
pub mod not_found;
pub mod request_id;
pub mod request_log;
pub mod row_warnings;
pub mod site;
pub mod storage;
pub mod v1;
