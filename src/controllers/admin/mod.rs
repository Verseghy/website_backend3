//! The admin API under `/api/admin` (ADR 0005, ADR 0021 §4).
//!
//! [`routes`] is the admin route table (ADR 0007 §4, §5): every admin route
//! with the requirement an account must meet to call it, and the one
//! builder of the admin API's router, which `App::routes` adds once. Its
//! guard answers `401 unauthorized` to a request without a valid session
//! and `403 forbidden` to an account that does not meet the requirement,
//! before the handler runs, renews a full session in the session cookie
//! that has less than an hour left (the passive sliding refresh, ADR 0006
//! §1), and every admin response carries `Cache-Control: no-store`
//! (ADR 0023 §6). A new admin route is one more
//! entry of [`routes::table`]; a route mounted any other way fails
//! `tests/requests/admin_routes.rs` (in `App::routes`) or
//! `tests/architecture/admin_mounts.rs` (in another hook, within the limits
//! of a text check that its documentation lists).
//!
//! Before it opens a session, the guard answers `403 origin_mismatch` to a
//! write that carries the session cookie (or the two-factor cookie) without
//! the admin's own origin in its `Origin` header ([`origin`], ADR 0006 §3 as
//! amended by ADR 0044): the control against pages on sibling hosts, which
//! `SameSite` does not stop. A Bearer request without a credential cookie is
//! exempt.
//!
//! A handler that needs a signed-in account takes [`session::AdminSession`],
//! which hands it the session that the guard opened and checked
//! (ADR 0006 §1), and never Loco's `JWT` or `JWTWithUser`, which skip those
//! checks.
//!
//! A handler that takes a JSON body takes it as
//! `Result<Json<T>, JsonRejection>` and answers a refused body with
//! [`json_rejection_response`], so every admin endpoint refuses a body that
//! is not its DTO the same way: `422 invalid_body`, or `413 body_too_large`
//! above the request body limit (research: DECISIONS R15 (D74)).
//!
//! A handler that writes an activity entry takes
//! [`client_context::ClientContext`] for the request id and, on a sign-in
//! or account entry, the client address, and passes them down to the model
//! (ADR 0011 §5, recipe 8 of the project skill).

use axum::{
    Extension, Json,
    extract::rejection::JsonRejection,
    http::{HeaderValue, StatusCode, header::RETRY_AFTER},
};
use chrono::{DateTime, Utc};
use loco_rs::{controller::middleware::request_id::LocoRequestId, prelude::*};

use crate::{
    controllers::{error::HandlerResult, metrics::logins::LoginMetrics},
    domain::{rich_text::ContentError, throttle::Locked},
    dtos::admin::{
        content::content_error_envelope,
        error::{ErrorCode, ErrorEnvelope},
        write::{field_error_envelope, record_changed_envelope, revert_of_envelope},
    },
    models::{
        content::ContentSanitising,
        content_serve::ContentServing,
        password_hashing::PasswordHashing,
        revisions::{refused_field, unknown_revert_of},
        sign_in_connections::SignInConnections,
        stale_save::record_changed,
    },
};

pub mod account;
pub mod activity;
pub mod auth;
pub mod authors;
pub mod authz;
pub mod banners;
pub mod canteen_days;
pub mod canteen_weeks;
pub mod client_context;
pub mod colleagues;
pub mod credentials;
pub mod dashboard;
pub mod diaktoll;
pub mod dishes;
pub mod editor_images;
pub mod events;
pub mod history;
pub mod labels;
pub mod media;
pub mod media_library;
pub mod media_trash;
pub mod menu_items;
pub mod notices;
pub mod origin;
pub mod pages;
pub mod post_links;
pub mod posts;
pub mod routes;
pub mod session;
pub mod sign_in_lock;
pub mod site_settings;
pub mod totp_reset;
pub mod totp_step;
pub mod trash;
pub mod two_factor;
pub mod users;

/// The largest JSON request body an admin endpoint reads: 4 MiB (4,194,304
/// bytes), the per-route limit of ADR 0023 §5. The largest stored body is
/// 892,455 bytes (research: SYNTHESIS §4.3.1), so a whole page or post fits
/// with room to spare, while a JSON body never gets the 128 MiB that
/// `server.middlewares.limit_payload` allows the uploads. A larger body is
/// answered `413 body_too_large` ([`json_rejection_response`]). The route
/// table puts it on every route that is not an upload route
/// ([`routes::RequestBody`]).
pub const JSON_BODY_LIMIT: usize = 4 * 1024 * 1024;

/// The admin error envelope for `code`, with the status that goes with it
/// (ADR 0021 §4).
///
/// - `code`: the error to report; its default English description is sent.
#[must_use]
pub fn error_response(code: ErrorCode) -> Response {
    envelope_response(ErrorEnvelope::new(code))
}

/// `envelope` as the answer, with the status of its code (ADR 0021 §4):
/// for an error that names its `field` or sends a description of its own,
/// such as a refused list request (`crate::dtos::admin::list`).
///
/// - `envelope`: the error to report.
#[must_use]
pub fn envelope_response(envelope: ErrorEnvelope) -> Response {
    // Every status `ErrorCode::status` returns is a valid status code; the
    // fallback only guards against a mistake in that table.
    let status =
        StatusCode::from_u16(envelope.error.status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    (status, Json(envelope)).into_response()
}

/// The envelope of a save that the model refused for what the request asked
/// (the write contract): the `422` of a field that only the database could
/// check or of a `revert_of` that names no revision of the record, and the
/// `409 record_changed` of a save based on a version that changed meanwhile
/// (ADR 0064).
///
/// - `error`: the error of the model's write method.
///
/// `None` for every other error.
#[must_use]
pub fn refusal_envelope(error: &ModelError) -> Option<ErrorEnvelope> {
    refused_field(error)
        .map(|field| field_error_envelope(&field))
        .or_else(|| unknown_revert_of(error).map(revert_of_envelope))
        .or_else(|| record_changed(error).map(record_changed_envelope))
}

/// Counts an attempt that the sign-in throttle refuses, and returns its
/// answer: `429 too_many_attempts` with `Retry-After` (ADR 0023 §3).
///
/// - `metrics`: the sign-in metrics, from [`login_metrics`]. An argument, so
///   that no handler can answer the refusal without counting it.
/// - `locked`: the running lock.
/// - `now`: the app clock's instant of the attempt.
#[must_use]
pub fn too_many_attempts_response(
    metrics: &LoginMetrics,
    locked: Locked,
    now: DateTime<Utc>,
) -> Response {
    metrics.throttled();
    let mut response = error_response(ErrorCode::TooManyAttempts);
    let seconds = HeaderValue::from(locked.retry_after_secs(now));
    response.headers_mut().insert(RETRY_AFTER, seconds);
    response
}

/// The answer to a sign-in, or another check of a password, whose turn did
/// not come in time, for the hashing ([`crate::models::password_hashing`]) or
/// for the database ([`crate::models::sign_in_connections`]), and to a write
/// whose rich-text body did not get its turn at the sanitiser
/// ([`crate::models::content`]): `503 server_busy` with `Retry-After`.
///
/// - `retry_after_secs`: the `retry_after_secs` of the refusal.
#[must_use]
pub fn server_busy_response(retry_after_secs: u64) -> Response {
    let mut response = error_response(ErrorCode::ServerBusy);
    let seconds = HeaderValue::from(retry_after_secs);
    response.headers_mut().insert(RETRY_AFTER, seconds);
    response
}

/// The sign-in metrics, which every handler that checks a secret behind the
/// sign-in throttle records (ADR 0023 §9).
///
/// - `ctx`: the request's app context.
///
/// # Errors
///
/// [`Error::Message`] when the context carries none: every context Loco
/// builds has them (`App::after_context`), one built by hand does not.
pub fn login_metrics(ctx: &AppContext) -> Result<LoginMetrics> {
    ctx.shared_store.get::<LoginMetrics>().ok_or_else(|| {
        Error::string(
            "the sign-in metrics are missing from the shared store; App::after_context registers \
             them, so this context was not built by App::boot",
        )
    })
}

/// The permits under which this process hashes passwords, which every
/// handler that checks or sets one passes down to its model.
///
/// - `ctx`: the request's app context.
///
/// # Errors
///
/// [`Error::Message`] when the context carries none: every context Loco
/// builds has them (`App::after_context`), one built by hand does not.
pub fn password_hashing(ctx: &AppContext) -> Result<PasswordHashing> {
    ctx.shared_store.get::<PasswordHashing>().ok_or_else(|| {
        Error::string(
            "the password hashing permits are missing from the shared store; App::after_context \
             registers them, so this context was not built by App::boot",
        )
    })
}

/// The sanitiser of this process and the permits under which it cleans
/// admin writes, which every handler that writes a rich-text body passes down
/// to the content write service ([`crate::models::content`]).
///
/// - `ctx`: the request's app context.
///
/// # Errors
///
/// [`Error::Message`] when the context carries none: every context Loco
/// builds has it (`App::after_context`), one built by hand does not.
pub fn content_sanitising(ctx: &AppContext) -> Result<ContentSanitising> {
    ctx.shared_store.get::<ContentSanitising>().ok_or_else(|| {
        Error::string(
            "the content sanitiser is missing from the shared store; App::after_context \
             registers it, so this context was not built by App::boot",
        )
    })
}

/// The read path of this process, which every handler that answers a stored
/// rich-text body serves it through (`crate::models::content_serve`,
/// editor.md §8.2), with `ctx.cache` beside it.
///
/// - `ctx`: the request's app context.
///
/// # Errors
///
/// [`Error::Message`] when the context carries none: every context Loco
/// builds has it (`App::after_context`), one built by hand does not.
pub fn content_serving(ctx: &AppContext) -> Result<ContentServing> {
    ctx.shared_store.get::<ContentServing>().ok_or_else(|| {
        Error::string(
            "the content read path is missing from the shared store; App::after_context \
             registers it, so this context was not built by App::boot",
        )
    })
}

/// The answer to a write whose rich-text body the server refused: `422`
/// with the [`ContentErrorEnvelope`](crate::dtos::admin::content::ContentErrorEnvelope)
/// of its findings (ADR 0094).
///
/// - `findings`: the findings, at least one.
///
/// # Errors
///
/// An internal error (`500`) for no findings, which the content write service
/// never gives for a refusal.
pub fn content_refusal_response(findings: &[ContentError]) -> HandlerResult {
    let envelope = content_error_envelope(findings)
        .ok_or_else(|| Error::string("a refused rich-text body came without a finding"))?;
    Ok((StatusCode::UNPROCESSABLE_ENTITY, Json(envelope)).into_response())
}

/// The places under which the sign-ins of this process use the database,
/// which every handler that checks a password behind the sign-in throttle
/// takes ([`crate::models::sign_in_connections`]).
///
/// - `ctx`: the request's app context.
///
/// # Errors
///
/// [`Error::Message`] when the context carries none: every context Loco
/// builds has them (`App::after_context`), one built by hand does not.
pub fn sign_in_connections(ctx: &AppContext) -> Result<SignInConnections> {
    ctx.shared_store.get::<SignInConnections>().ok_or_else(|| {
        Error::string(
            "the sign-in connections are missing from the shared store; App::after_context \
             registers them, so this context was not built by App::boot",
        )
    })
}

/// The request id that a write's revision and activity entry record, so the
/// rows of one request can be grouped (ADR 0011 §4, §5).
///
/// - `request_id`: the id that Loco's `request_id` middleware put into the
///   request's extensions, the one the response's `x-request-id` header
///   carries; `None` only where that middleware is off.
///
/// The handlers take the extension as an `Option`, so a write never fails
/// for a missing id: the revision and the entry then leave the column empty,
/// as a task's do.
fn request_id_of(request_id: Option<Extension<LocoRequestId>>) -> Option<String> {
    request_id.map(|Extension(id)| id.get().to_owned())
}

/// The admin error envelope for a request body that axum's `Json` extractor
/// refused (ADR 0021 §4; the maintainer's answer of 2026-10-25, research:
/// DECISIONS R15 (D74)).
///
/// - `rejection`: why the extractor refused the body.
///
/// A body above the request body limit answers `413 body_too_large`. Every
/// other refusal answers `422 invalid_body`: a body that is not JSON, one sent
/// without the `application/json` content type, and one with a field that is
/// missing, unknown or of the wrong type. axum itself would answer these with
/// 400, 415 or 422 and a plain-text body; the admin UI reads only the
/// envelope. ADR 0021 §4 has no 400, 413 or 415 row, so this is a reading of
/// it: a body that is not JSON, or not sent as JSON, counts as submitted
/// values that fail validation (`422`), and the size limit answers `413`, as
/// ADR 0015 §6's upload limit does. `field` stays `null`: serde's message names the field in the
/// wire spelling only for some of these cases, and ADR 0021 §4's per-field
/// errors are the validation of fields that did parse.
#[must_use]
pub fn json_rejection_response(rejection: &JsonRejection) -> Response {
    // axum gives the length-limit refusal, and only that one, the status
    // 413 (axum-core 0.5.6 `LengthLimitError`), so the status is the test.
    // A body that the client cut off answers 400 there and `invalid_body`
    // here.
    let code = if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
        ErrorCode::BodyTooLarge
    } else {
        ErrorCode::InvalidBody
    };
    error_response(code)
}

#[cfg(test)]
mod tests {
    use axum::{
        body::{Body, to_bytes},
        extract::DefaultBodyLimit,
        http::{Request, header::CONTENT_TYPE},
    };
    use prometheus_client::{encoding::text::encode, registry::Registry};
    use serde::Deserialize;
    use tower::ServiceExt;

    use super::*;

    /// The body limit of the probe router: small, so the boundary is cheap.
    const LIMIT: usize = 64;

    /// A stand-in DTO, refusing unknown fields like the admin request DTOs.
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Probe {
        name: String,
    }

    /// A handler that reads its body the way the admin handlers do.
    async fn probe(body: Result<Json<Probe>, JsonRejection>) -> Response {
        match body {
            Ok(Json(probe)) => (StatusCode::OK, probe.name).into_response(),
            Err(rejection) => json_rejection_response(&rejection),
        }
    }

    /// POSTs `body` with `content_type` through axum's body limit of
    /// [`LIMIT`] bytes, and returns the status and the body.
    async fn send(content_type: Option<&str>, body: String) -> (StatusCode, Vec<u8>) {
        let router = axum::Router::new()
            .route("/", axum::routing::post(probe))
            .layer(DefaultBodyLimit::max(LIMIT));
        let mut request = Request::post("/");
        if let Some(content_type) = content_type {
            request = request.header(CONTENT_TYPE, content_type);
        }
        let response = router
            .oneshot(request.body(Body::from(body)).expect("request"))
            .await
            .expect("infallible");
        let status = response.status();
        let body = to_bytes(response.into_body(), 4096).await.expect("body");
        (status, body.to_vec())
    }

    fn envelope(code: ErrorCode) -> (StatusCode, Vec<u8>) {
        (
            StatusCode::from_u16(code.status()).expect("a status"),
            serde_json::to_vec(&ErrorEnvelope::new(code)).expect("serializes"),
        )
    }

    /// A JSON `Probe` body of exactly `len` bytes: `{"name":"x"}` padded with
    /// spaces, which JSON allows between tokens.
    fn probe_body_of(len: usize) -> String {
        let head = r#"{"name":"x""#;
        format!("{head}{}}}", " ".repeat(len - head.len() - 1))
    }

    #[tokio::test]
    async fn a_body_that_is_not_the_dto_answers_invalid_body() {
        let json = Some("application/json");
        for (case, content_type, body) in [
            ("not JSON", json, "name=x"),
            ("cut-off JSON", json, r#"{"name":"#),
            ("empty", json, ""),
            // Whether an array is refused is the DTO's choice: a derived one
            // like `Probe` reads `["x"]` as its fields in order, and
            // `LoginRequest` refuses it (its own tests).
            ("a JSON number", json, "5"),
            ("missing field", json, "{}"),
            ("unknown field", json, r#"{"name":"x","admin":true}"#),
            ("wrong type", json, r#"{"name":5}"#),
            ("text/plain", Some("text/plain"), r#"{"name":"x"}"#),
            ("no content type", None, r#"{"name":"x"}"#),
        ] {
            assert_eq!(
                send(content_type, body.to_owned()).await,
                envelope(ErrorCode::InvalidBody),
                "{case}"
            );
        }
    }

    #[tokio::test]
    async fn a_body_above_the_limit_answers_body_too_large() {
        // At the limit the body is read; one byte more is refused.
        assert_eq!(
            send(Some("application/json"), probe_body_of(LIMIT)).await,
            (StatusCode::OK, b"x".to_vec())
        );
        assert_eq!(
            send(Some("application/json"), probe_body_of(LIMIT + 1)).await,
            envelope(ErrorCode::BodyTooLarge)
        );
        // axum checks the content type before it reads the body, so an
        // oversized body of another type is `invalid_body`.
        assert_eq!(
            send(Some("text/plain"), probe_body_of(LIMIT + 1)).await,
            envelope(ErrorCode::InvalidBody)
        );
    }

    #[tokio::test]
    async fn an_envelope_response_sends_the_envelope_as_given_with_its_code_s_status() {
        let envelope = ErrorEnvelope {
            description: "perPage must appear at most once, as 10, 25, 50 or 100".to_owned(),
            field: Some("perPage".to_owned()),
            ..ErrorEnvelope::new(ErrorCode::InvalidPerPage)
        };
        let response = envelope_response(envelope.clone());
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let body = to_bytes(response.into_body(), 4096).await.expect("body");
        assert_eq!(body, serde_json::to_vec(&envelope).expect("serializes"));
    }

    #[tokio::test]
    async fn a_throttled_attempt_is_told_how_long_to_wait() {
        let now = DateTime::from_timestamp(1_796_630_400, 0).expect("in range");
        let locked = Locked {
            until: now + chrono::TimeDelta::milliseconds(59_001),
        };
        let mut registry = Registry::default();
        let metrics = LoginMetrics::register(&mut registry);
        let response = too_many_attempts_response(&metrics, locked, now);
        let mut exposition = String::new();
        encode(&mut exposition, &registry).expect("encodes");
        assert!(
            exposition.contains("\nbackend3_login_throttled_total 1\n"),
            "{exposition}"
        );
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(response.headers()[RETRY_AFTER], "60");
        let body = to_bytes(response.into_body(), 4096).await.expect("body");
        assert_eq!(
            (StatusCode::TOO_MANY_REQUESTS, body.to_vec()),
            envelope(ErrorCode::TooManyAttempts)
        );
    }

    #[tokio::test]
    async fn a_busy_server_says_when_to_try_again() {
        let response = server_busy_response(5);
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(response.headers()[RETRY_AFTER], "5");
        let body = to_bytes(response.into_body(), 4096).await.expect("body");
        assert_eq!(
            (StatusCode::SERVICE_UNAVAILABLE, body.to_vec()),
            envelope(ErrorCode::ServerBusy)
        );
    }

    #[tokio::test]
    async fn a_refused_body_answers_422_with_its_findings_and_none_is_a_bug() {
        let findings = [ContentError::IframeContent {
            index: std::num::NonZeroUsize::new(2),
        }];
        let response = content_refusal_response(&findings).expect("a refusal");
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let body = to_bytes(response.into_body(), 4096).await.expect("body");
        let expected = content_error_envelope(&findings).expect("one finding");
        assert_eq!(body, serde_json::to_vec(&expected).expect("serializes"));

        let bug = content_refusal_response(&[]).expect_err("no finding");
        let response = bug.into_response();
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    }

    #[tokio::test]
    async fn an_error_response_has_the_code_s_status_and_envelope() {
        for code in [
            ErrorCode::NotFound,
            ErrorCode::InvalidCredentials,
            ErrorCode::InvalidBody,
            ErrorCode::BodyTooLarge,
            ErrorCode::Unauthorized,
            ErrorCode::Forbidden,
        ] {
            let response = error_response(code);
            assert_eq!(response.status().as_u16(), code.status(), "{code:?}");
            let body = to_bytes(response.into_body(), 4096).await.expect("body");
            assert_eq!(
                body,
                serde_json::to_vec(&ErrorEnvelope::new(code)).expect("serializes")
            );
        }
    }
}
