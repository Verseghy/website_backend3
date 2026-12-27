//! The error that a handler returns, and the one place where a
//! `loco_rs::Error` becomes an answer and its log line (ADR 0023 §9, "Logs";
//! ADR 0021 §4).
//!
//! Loco answers its error itself: `impl IntoResponse for loco_rs::Error`
//! (loco-rs 1.4.0 `src/controller/mod.rs`) logs every error it answers at
//! `ERROR` level as `controller_error`, with its `Display` form in
//! `error.msg` and its `Debug` form in `error.details`, then sends the
//! status and body of its variant. For a database error, the `Debug` form
//! is the driver's whole report of the failed statement, and the report's
//! `DETAIL` quotes the refused row of a CHECK or NOT NULL violation and the
//! key of a unique or foreign key violation: values that a request sent,
//! which ADR 0023 §9 keeps out of the log. Loco's own code cannot be changed
//! (backend3 never vendors a fix, research: DECISIONS R22), so backend3
//! answers such an error before Loco sees it:
//!
//! - **A handler returns [`HandlerResult`]**, never `loco_rs::Result`. Its
//!   error, [`HandlerError`], holds the `loco_rs::Error`, and `?` makes one
//!   from every error that `?` turns into a `loco_rs::Error`, so a handler
//!   is written as before. `tests/architecture/handler_results.rs` fails,
//!   in `src/controllers/`, on a `Result` of an answer (`Response`,
//!   `impl IntoResponse`, `Json<T>`, ...) with Loco's error, and on a
//!   `#[debug_handler]` function that returns another `Result` than this
//!   one.
//! - **[`loco_error_response`] answers it**, for a handler's error and for
//!   every `loco_rs::Error` that code outside a handler answers: the admin
//!   route table's guard, its `Origin` check (`admin::origin`) and the
//!   session's extractor (`admin::session`). An error that
//!   holds a database failure (`models::database_failure::of_error`) gets
//!   one `ERROR` line, `controller_error` as Loco's, whose fields name only
//!   the failure: `error.kind`, `error.sqlstate`, `error.constraint`,
//!   `error.table` and `error.column`, each when known
//!   (`domain::database_failure` says why there is nothing else, not even
//!   the server's message). Its answer is the one Loco gives every such
//!   error: `500` with Loco's body, built here, so that Loco does not log it
//!   a second time. Every other error is answered by Loco, with its log line
//!   and its answer as before.
//!
//! The answers stay exactly Loco's, so this changes no status and no body:
//! the admin's `500` and the public API's, which has the same bytes as the
//! public `internal_server_error` body (`dtos::v1::error`).
//!
//! One line stays Loco's own: the account lookup of its `JWTWithUser`
//! extractor, which `admin::session` opens every session with, logs a
//! database error itself, with the error's `Display` form, before it hands
//! back `InternalServerError` (loco-rs 1.4.0
//! `src/controller/extractor/auth.rs`). That lookup reads one account by
//! the `pid` of a signed token and writes no row.

use std::fmt;

use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use loco_rs::{Error, controller::ErrorDetail};

use crate::{
    domain::database_failure::{DatabaseFailure, Sqlstate},
    models::database_failure,
};

/// The result of a handler: its answer, or the [`HandlerError`] that
/// [`loco_error_response`] answers.
pub type HandlerResult<T = Response> = std::result::Result<T, HandlerError>;

/// The error of a handler: a `loco_rs::Error`, answered by
/// [`loco_error_response`] instead of Loco's own `IntoResponse`, so that a
/// database failure is logged without the values of its row (the module
/// documentation says why).
///
/// `?` converts every error that converts to a `loco_rs::Error` (a
/// `ModelError`, a `DbErr`, a `serde_json::Error`, ...) into one.
pub struct HandlerError(Error);

impl<E> From<E> for HandlerError
where
    Error: From<E>,
{
    fn from(error: E) -> Self {
        Self(Error::from(error))
    }
}

impl IntoResponse for HandlerError {
    fn into_response(self) -> Response {
        loco_error_response(self.0)
    }
}

impl fmt::Debug for HandlerError {
    /// Loco's error, or for a database failure the failure's facts only,
    /// so that even a `{:?}` of a handler's error shows no row's values.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match database_failure::of_error(&self.0) {
            Some(failure) => write!(formatter, "HandlerError(database failure: {failure})"),
            None => formatter
                .debug_tuple("HandlerError")
                .field(&self.0)
                .finish(),
        }
    }
}

/// The answer to `error`, with its log line: for an error that holds a
/// database failure, one `ERROR` line that names only the failure and
/// Loco's `500`; for every other error, Loco's own answer and line.
///
/// - `error`: what a handler, the admin route table's guard or an extractor
///   could not answer itself.
#[must_use]
pub fn loco_error_response(error: Error) -> Response {
    let Some(failure) = database_failure::of_error(&error) else {
        return error.into_response();
    };
    log_database_failure(&failure);
    internal_server_error()
}

/// Logs `failure` as Loco logs the error it answers, at `ERROR` level with
/// the message `controller_error`, so that a search for either finds both,
/// but with the failure's facts in place of `error.msg` and
/// `error.details`. A fact that is not known is left out of the line.
///
/// - `failure`: what failed.
fn log_database_failure(failure: &DatabaseFailure) {
    tracing::error!(
        error.kind = failure.kind.name(),
        error.sqlstate = failure.sqlstate.as_ref().map(Sqlstate::as_str),
        error.constraint = failure.constraint.as_deref(),
        error.table = failure.table.as_deref(),
        error.column = failure.column.as_deref(),
        "controller_error"
    );
}

/// Loco's answer to every error that holds a database failure, as loco-rs
/// 1.4.0 builds it for `Error::DB`, `Error::Sqlx`, `Error::Any` and the
/// failures of `Error::Model`: `500` with
/// `{"error":"internal_server_error","description":"Internal Server Error"}`.
fn internal_server_error() -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(ErrorDetail::new(
            "internal_server_error",
            "Internal Server Error",
        )),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use std::{
        io,
        sync::{Arc, Mutex},
    };

    use axum::body::to_bytes;
    use loco_rs::{
        logger::{Format, init_layer},
        model::ModelError,
    };
    use sea_orm::{ConnAcquireErr, DbErr, RuntimeErr};
    use serde_json::{Value, json};
    use tracing_subscriber::{layer::SubscriberExt, registry};

    use super::*;
    use crate::log_capture::capture;

    /// The log lines that Loco's JSON layer writes, as production writes
    /// them.
    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Log {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().expect("the log").write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// Runs `answer` under Loco's JSON log layer, and returns its status,
    /// headers and body with the parsed lines it logged.
    async fn answered(answer: impl FnOnce() -> Response) -> (Parts, Vec<Value>) {
        let log = Log::default();
        let writer = log.clone();
        let subscriber = registry().with(init_layer(move || writer.clone(), &Format::Json, false));
        let capture = capture(subscriber);
        let response = answer();
        drop(capture);
        let text = String::from_utf8(log.0.lock().expect("the log").clone()).expect("UTF-8");
        let lines = text
            .lines()
            .map(|line| serde_json::from_str(line).expect(line))
            .collect();
        (parts(response).await, lines)
    }

    /// What a client receives of an answer.
    type Parts = (StatusCode, Vec<(String, String)>, Vec<u8>);

    /// What a client receives of `response`.
    async fn parts(response: Response) -> Parts {
        let status = response.status();
        let headers = response
            .headers()
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_str().expect("text").to_owned()))
            .collect();
        let body = to_bytes(response.into_body(), 64 * 1024)
            .await
            .expect("the body");
        (status, headers, body.to_vec())
    }

    /// Errors that hold a database failure, and the kind each is logged as.
    fn database_errors() -> Vec<(Error, &'static str)> {
        let timeout = || DbErr::ConnectionAcquire(ConnAcquireErr::Timeout);
        vec![
            (Error::DB(timeout()), "connection_timeout"),
            (
                Error::Model(ModelError::DbErr(DbErr::Exec(RuntimeErr::Internal(
                    "Titkos érték".to_owned(),
                )))),
                "orm",
            ),
            (
                Error::Model(ModelError::Any(Box::new(DbErr::Type(
                    "Titkos érték".to_owned(),
                )))),
                "decode",
            ),
            (Error::wrap(timeout()), "connection_timeout"),
            (
                Error::Sqlx(sea_orm::SqlxError::Protocol("Titkos érték".to_owned())),
                "connection",
            ),
        ]
    }

    #[tokio::test]
    async fn a_database_failure_is_answered_with_loco_s_500_and_logged_by_its_kind() {
        let (loco, _) = answered(|| Error::InternalServerError.into_response()).await;
        assert_eq!(loco.0, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(
            serde_json::from_slice::<Value>(&loco.2).expect("JSON"),
            json!({ "error": "internal_server_error", "description": "Internal Server Error" })
        );
        for (error, kind) in database_errors() {
            let (answer, lines) = answered(|| HandlerError::from(error).into_response()).await;
            assert_eq!(answer, loco, "{kind}");
            let [line] = &lines[..] else {
                panic!("{kind}: one line expected, got {lines:?}");
            };
            assert_eq!(line["level"], "ERROR", "{line}");
            assert_eq!(
                line["fields"],
                json!({ "message": "controller_error", "error.kind": kind }),
                "{line}"
            );
            assert!(!line.to_string().contains("Titkos"), "{line}");
        }
    }

    #[tokio::test]
    async fn every_other_error_keeps_loco_s_answer_and_line() {
        let errors: [fn() -> Error; 8] = [
            || Error::NotFound,
            || Error::Unauthorized("lejárt".to_owned()),
            || Error::BadRequest("rossz".to_owned()),
            || Error::string("nincs beállítás"),
            || Error::Model(ModelError::EntityNotFound),
            || Error::Model(ModelError::EntityAlreadyExists),
            || Error::wrap(io::Error::other("nincs fájl")),
            || {
                Error::CustomError(
                    StatusCode::IM_A_TEAPOT,
                    ErrorDetail::new("teapot", "short and stout"),
                )
            },
        ];
        for error in errors {
            let loco = answered(|| error().into_response()).await;
            let ours = answered(|| HandlerError::from(error()).into_response()).await;
            let mut stripped = ours.1.clone();
            let mut expected = loco.1.clone();
            for line in stripped.iter_mut().chain(expected.iter_mut()) {
                // The instant of the line differs between two runs.
                line.as_object_mut().expect("an object").remove("timestamp");
            }
            assert_eq!(ours.0, loco.0, "{:?}", error());
            assert_eq!(stripped, expected, "{:?}", error());
        }
    }

    #[test]
    fn the_debug_form_of_a_database_failure_names_only_its_facts() {
        for (error, kind) in database_errors() {
            let debug = format!("{:?}", HandlerError(error));
            assert_eq!(debug, format!("HandlerError(database failure: {kind})"));
        }
        assert_eq!(
            format!("{:?}", HandlerError(Error::NotFound)),
            "HandlerError(NotFound)"
        );
    }
}
