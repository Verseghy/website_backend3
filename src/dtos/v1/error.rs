//! The error body of the public read API (public-api.md §6.15, §8, DEC-11).
//!
//! Every `4xx` and `5xx` response under `/api/v1` except `405` carries
//! `{ "error": <code>, "description": <text> }`, the shape of Loco's
//! `ErrorDetail`. `error` is one of the [`ErrorCode`]s of public-api.md §8,
//! which clients and tests match on; `description` is English free text for
//! humans. The OpenAPI document publishes both types as the `Error` and
//! `ErrorCode` component schemas.
//!
//! An error that backend3 builds itself is answered through [`Error`]'s
//! `IntoResponse`: the code's status, the body written by Loco's
//! `ErrorDetail` (DEC-11) and `Cache-Control: no-store` (public-api.md §8).
//! A handler returns it as `Ok(error.into_response())`; the router fallback
//! and the panic handler of `crate::controllers::v1` use it too.
//!
//! A handler never turns a client error into a `loco_rs::Error`: Loco's
//! `IntoResponse` for its error logs every one at `ERROR` level as
//! `controller_error` (loco-rs 1.4.0, `src/controller/mod.rs`), so a client's
//! mistake would be logged as a server failure. A database failure stays an
//! error (`?`), which `crate::controllers::error` logs on purpose, by its
//! kind and constraint, and answers with the same bytes as
//! [`ErrorCode::InternalServerError`]'s body.
//!
//! A parameter that `crate::domain::v1_params` refuses becomes an [`Error`]
//! through `From`, so a handler answers it as
//! `Ok(Error::from(rejection).into_response())`.
//!
//! A read whose stored body needed the sanitiser's copy and got no permit in
//! time, and a search that got no connection in time, are answered by
//! [`server_busy_response`]: `503 server_busy` with `Retry-After`
//! (public-api.md §8, ADR 0108 §2, ADR 0130).
//!
//! `405` has no code: axum answers it with an empty body, which clients must
//! not rely on (public-api.md §8).

use axum::{
    Json,
    http::{
        HeaderValue, StatusCode,
        header::{CACHE_CONTROL, RETRY_AFTER},
    },
    response::{IntoResponse, Response},
};
use loco_rs::controller::ErrorDetail;
use serde::Serialize;
use utoipa::ToSchema;

use crate::domain::v1_params::{Rejection, SEARCH_PARAM};

/// A stable, machine-readable error code. Clients match on this value; the
/// `description` next to it is free text that may change.
// The doc comment above is published as the schema's description; Rust-only
// notes go here. The codes, their statuses and their meanings are the table
// of public-api.md §8, and a code is added there first. `ALL` lists every
// variant; a unit test compares it with the variants utoipa sees.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// `400`: `limit` is not digits or is outside 1 to 100.
    InvalidLimit,
    /// `400`: `before` is not a valid cursor.
    InvalidCursor,
    /// `400`: `q` is missing, empty, too long or contains U+0000, or
    /// `featured` is neither `true` nor `false`.
    InvalidQuery,
    /// `400`: a path `{id}` is not a positive integer up to 2^53 − 1.
    InvalidId,
    /// `400`: a path `{year}` or `{month}` is out of range.
    InvalidDate,
    /// `400`: a path `{isoYear}` or `{isoWeek}` is out of range, or the week
    /// does not exist in that year.
    InvalidWeek,
    /// `404`: the resource does not exist or is not visible, or the path is
    /// unknown.
    NotFound,
    /// `500`: a database failure or a bug; the description has no internal
    /// details.
    InternalServerError,
    /// `503`: the server could not prepare the answer in time, and the
    /// request may be repeated after the seconds of its `Retry-After` header.
    // public-api.md §8: a stored body whose integrity tag does not verify is
    // served as the sanitiser's copy, made under the permits that the admin's
    // writes share; a read that gets none in time answers this (ADR 0108 §2,
    // editor.md §8.2). So does a search that gets no place in the database in
    // time (ADR 0130).
    ServerBusy,
}

impl ErrorCode {
    /// Every code, in the order of public-api.md §8.
    pub const ALL: [Self; 9] = [
        Self::InvalidLimit,
        Self::InvalidCursor,
        Self::InvalidQuery,
        Self::InvalidId,
        Self::InvalidDate,
        Self::InvalidWeek,
        Self::NotFound,
        Self::InternalServerError,
        Self::ServerBusy,
    ];

    /// The HTTP status that goes with this code (public-api.md §8).
    #[must_use]
    pub const fn status(self) -> StatusCode {
        match self {
            Self::InvalidLimit
            | Self::InvalidCursor
            | Self::InvalidQuery
            | Self::InvalidId
            | Self::InvalidDate
            | Self::InvalidWeek => StatusCode::BAD_REQUEST,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::InternalServerError => StatusCode::INTERNAL_SERVER_ERROR,
            Self::ServerBusy => StatusCode::SERVICE_UNAVAILABLE,
        }
    }

    /// The code as it is written on the wire, the same text serde writes.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidLimit => "invalid_limit",
            Self::InvalidCursor => "invalid_cursor",
            Self::InvalidQuery => "invalid_query",
            Self::InvalidId => "invalid_id",
            Self::InvalidDate => "invalid_date",
            Self::InvalidWeek => "invalid_week",
            Self::NotFound => "not_found",
            Self::InternalServerError => "internal_server_error",
            Self::ServerBusy => "server_busy",
        }
    }

    /// The English description sent with this code when the caller has no
    /// more specific text.
    #[must_use]
    pub const fn default_description(self) -> &'static str {
        match self {
            Self::InvalidLimit => "limit must be an integer between 1 and 100",
            // backend2's text for the same error (public-api.md §8).
            Self::InvalidCursor => "Wrong cursor format",
            Self::InvalidQuery => "A query parameter is invalid",
            Self::InvalidId => "id must be a positive integer",
            Self::InvalidDate => "year must be between 1 and 9999 and month between 1 and 12",
            Self::InvalidWeek => {
                "isoYear must be between 1 and 9999 and isoWeek must exist in that year"
            }
            // Loco's own texts, so that every 404 and 500 under /api/v1
            // reads the same, whoever built it.
            Self::NotFound => "Resource was not found",
            Self::InternalServerError => "Internal Server Error",
            // The admin API's text for the same code.
            Self::ServerBusy => {
                "The server is busy and did not complete the request; try again after the \
                 seconds in the Retry-After header"
            }
        }
    }
}

/// The body of every error response, except `405`, which has no body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Error {
    /// The error code.
    pub error: ErrorCode,
    /// English free text for humans. Clients match on `error` only.
    pub description: String,
}

impl Error {
    /// An error body for `code` with the code's default description.
    ///
    /// - `code`: the error to report.
    #[must_use]
    pub fn new(code: ErrorCode) -> Self {
        Self::with_description(code, "")
    }

    /// An error body for `code` with a specific description, such as
    /// `week 53 does not exist in 2025`.
    ///
    /// - `code`: the error to report.
    /// - `description`: English text for humans. An empty text is replaced by
    ///   the code's default description: the schema requires a description,
    ///   and Loco's `ErrorDetail` would leave an empty one out of the body.
    #[must_use]
    pub fn with_description(code: ErrorCode, description: impl Into<String>) -> Self {
        let description = description.into();
        Self {
            error: code,
            description: if description.is_empty() {
                code.default_description().to_owned()
            } else {
                description
            },
        }
    }

    /// The HTTP status of the response that carries this body.
    #[must_use]
    pub const fn status(&self) -> StatusCode {
        self.error.status()
    }
}

/// The status of the code, the body through Loco's `ErrorDetail` (DEC-11),
/// which has the same bytes as [`Error`]'s own serialization, and
/// `Cache-Control: no-store`, because an error is never cached
/// (public-api.md §8). The CORS header comes from the `/api/v1` layers.
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let status = self.status();
        let body = ErrorDetail::new(self.error.as_str(), self.description);
        let mut response = (status, Json(body)).into_response();
        response
            .headers_mut()
            .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
        response
    }
}

/// The answer to a read whose stored body needed the sanitiser's copy and
/// got no permit in time (editor.md §8.2, ADR 0108 §2), and to a search that
/// got no database connection in time (ADR 0130): `503 server_busy`,
/// `no-store`, and `Retry-After` with the seconds after which the client
/// repeats the request (public-api.md §8).
///
/// - `retry_after_secs`: the `retry_after_secs` of the refusal
///   (`crate::models::content::Busy`,
///   `crate::models::connection_places::NoConnection`).
#[must_use]
pub fn server_busy_response(retry_after_secs: u64) -> Response {
    let mut response = Error::new(ErrorCode::ServerBusy).into_response();
    response
        .headers_mut()
        .insert(RETRY_AFTER, HeaderValue::from(retry_after_secs));
    response
}

/// The description of a refused `featured` (public-api.md §7.1). The code's
/// default names no parameter, because `invalid_query` is also `q`'s.
pub const FEATURED_DESCRIPTION: &str = "featured must be true or false";

/// The description of a refused path `{year}`. `invalid_date` is also the
/// month's code, so each says which of the two is wrong (public-api.md §8).
pub const YEAR_DESCRIPTION: &str = "year must be between 1 and 9999";

/// The description of a refused path `{month}` (public-api.md §8, whose
/// example it is).
pub const MONTH_DESCRIPTION: &str = "month must be between 1 and 12";

/// A parameter that the rules of public-api.md §2.5 refused, as the error
/// the client gets: the `400` code of the parameter, or `404 not_found` for
/// a slug or a preview token that no stored one can equal (§2.5, §8). The
/// description is the code's default, which already names the parameter's
/// rule, but for the parameters that share their code or have more than one
/// reason: a cursor's is backend2's text for its mistake (§5.2), a year's, a
/// month's and `featured`'s name the parameter ([`YEAR_DESCRIPTION`],
/// [`MONTH_DESCRIPTION`], [`FEATURED_DESCRIPTION`]), and `q`'s is the
/// parameter with the reason. No description repeats what the client sent.
impl From<Rejection> for Error {
    fn from(rejection: Rejection) -> Self {
        match rejection {
            Rejection::Id => Self::new(ErrorCode::InvalidId),
            Rejection::Week => Self::new(ErrorCode::InvalidWeek),
            Rejection::Year => Self::with_description(ErrorCode::InvalidDate, YEAR_DESCRIPTION),
            Rejection::Month => Self::with_description(ErrorCode::InvalidDate, MONTH_DESCRIPTION),
            Rejection::Limit => Self::new(ErrorCode::InvalidLimit),
            Rejection::Cursor(reason) => {
                Self::with_description(ErrorCode::InvalidCursor, reason.to_string())
            }
            Rejection::Featured => {
                Self::with_description(ErrorCode::InvalidQuery, FEATURED_DESCRIPTION)
            }
            Rejection::Search(reason) => {
                Self::with_description(ErrorCode::InvalidQuery, format!("{SEARCH_PARAM} {reason}"))
            }
            Rejection::Slug | Rejection::Token => Self::new(ErrorCode::NotFound),
        }
    }
}

#[cfg(test)]
mod tests {
    use axum::{
        body::to_bytes,
        http::header::{CONTENT_TYPE, HeaderName},
    };
    use proptest::prelude::*;
    use serde_json::{Value, json};
    use utoipa::PartialSchema;

    use super::*;
    use crate::domain::{
        cursor::CursorError, search_term::SearchTermError, v1_params::SearchRejection,
    };

    #[test]
    fn not_found_serializes_exactly() {
        assert_eq!(
            serde_json::to_string(&Error::new(ErrorCode::NotFound)).expect("serializes"),
            r#"{"error":"not_found","description":"Resource was not found"}"#
        );
    }

    #[test]
    fn codes_have_the_statuses_and_spellings_of_the_spec() {
        let table = [
            (ErrorCode::InvalidLimit, 400, "invalid_limit"),
            (ErrorCode::InvalidCursor, 400, "invalid_cursor"),
            (ErrorCode::InvalidQuery, 400, "invalid_query"),
            (ErrorCode::InvalidId, 400, "invalid_id"),
            (ErrorCode::InvalidDate, 400, "invalid_date"),
            (ErrorCode::InvalidWeek, 400, "invalid_week"),
            (ErrorCode::NotFound, 404, "not_found"),
            (ErrorCode::InternalServerError, 500, "internal_server_error"),
            (ErrorCode::ServerBusy, 503, "server_busy"),
        ];
        assert_eq!(
            table.map(|(code, _, _)| code),
            ErrorCode::ALL,
            "ALL follows the order of public-api.md §8"
        );
        for (code, status, wire) in table {
            assert_eq!(code.status().as_u16(), status, "{wire}");
            assert_eq!(code.as_str(), wire);
            assert_eq!(serde_json::to_value(code).expect("serializes"), json!(wire));
            assert!(!code.default_description().is_empty(), "{wire}");
        }
    }

    #[test]
    fn the_schema_lists_exactly_the_codes_of_all() {
        let schema = serde_json::to_value(ErrorCode::schema()).expect("serializes");
        let listed: Vec<Value> = ErrorCode::ALL
            .iter()
            .map(|code| json!(code.as_str()))
            .collect();
        assert_eq!(schema["type"], "string");
        assert_eq!(schema["enum"], Value::Array(listed));
    }

    #[test]
    fn a_specific_description_is_kept() {
        let error =
            Error::with_description(ErrorCode::InvalidWeek, "week 53 does not exist in 2025");
        assert_eq!(error.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            serde_json::to_value(&error).expect("serializes"),
            json!({ "error": "invalid_week", "description": "week 53 does not exist in 2025" })
        );
    }

    #[test]
    fn every_parameter_rejection_has_the_code_of_section_8() {
        // public-api.md §2.5: `{id}`, the week and `limit` are `400`s with
        // their own code; a slug or a token that no stored one can equal is
        // a plain `404`.
        for (rejection, code) in [
            (Rejection::Id, ErrorCode::InvalidId),
            (Rejection::Week, ErrorCode::InvalidWeek),
            (Rejection::Limit, ErrorCode::InvalidLimit),
            (Rejection::Slug, ErrorCode::NotFound),
            (Rejection::Token, ErrorCode::NotFound),
        ] {
            assert_eq!(Error::from(rejection), Error::new(code), "{rejection:?}");
        }
        assert_eq!(
            Error::from(Rejection::Limit).description,
            "limit must be an integer between 1 and 100"
        );
        assert_eq!(
            Error::from(Rejection::Token).status(),
            StatusCode::NOT_FOUND
        );
        // A cursor's mistake keeps backend2's text (§5.2), one per reason.
        for (reason, text) in [
            (CursorError::WrongFormat, "Wrong cursor format"),
            (CursorError::WrongDate, "Wrong date format in cursor"),
            (CursorError::InvalidId, "Invalid id in cursor"),
        ] {
            assert_eq!(
                Error::from(Rejection::Cursor(reason)),
                Error::with_description(ErrorCode::InvalidCursor, text),
                "{reason:?}"
            );
        }
        assert_eq!(
            Error::from(Rejection::Featured),
            Error::with_description(ErrorCode::InvalidQuery, "featured must be true or false")
        );
        assert_eq!(
            Error::from(Rejection::Featured).status(),
            StatusCode::BAD_REQUEST
        );
        // A year and a month share one code, and each names itself (§8).
        for (rejection, text) in [
            (Rejection::Year, "year must be between 1 and 9999"),
            (Rejection::Month, "month must be between 1 and 12"),
        ] {
            let error = Error::from(rejection);
            assert_eq!(
                error,
                Error::with_description(ErrorCode::InvalidDate, text),
                "{rejection:?}"
            );
            assert_eq!(error.status(), StatusCode::BAD_REQUEST, "{rejection:?}");
        }
        // `q`'s name the parameter and the reason, the first as §8 has it.
        for (reason, text) in [
            (SearchRejection::Missing, "q must not be empty"),
            (
                SearchTermError::TooLong.into(),
                "q is longer than 200 characters once trimmed",
            ),
            (
                SearchTermError::InvalidCharacter.into(),
                "q holds the character U+0000, which no text contains",
            ),
        ] {
            assert_eq!(
                Error::from(Rejection::Search(reason)),
                Error::with_description(ErrorCode::InvalidQuery, text),
                "{reason:?}"
            );
        }
        // The checks above cover every rejection there is.
        assert_eq!(Rejection::CHECK_ORDER.len(), 10);
        assert_eq!(
            Error::from(Rejection::Week).description,
            "isoYear must be between 1 and 9999 and isoWeek must exist in that year"
        );
    }

    /// The values of header `name` in `response`.
    fn values(response: &Response, name: &HeaderName) -> Vec<String> {
        response
            .headers()
            .get_all(name)
            .iter()
            .map(|value| value.to_str().expect("ASCII").to_owned())
            .collect()
    }

    #[tokio::test]
    async fn every_code_renders_its_status_body_and_no_store() {
        for code in ErrorCode::ALL {
            // A specific, non-ASCII text, which `ErrorDetail` must keep as it is.
            let error = Error::with_description(code, "the term “é” is too long");
            let expected = serde_json::to_vec(&error).expect("serializes");
            let response = error.into_response();
            assert_eq!(response.status(), code.status(), "{}", code.as_str());
            assert_eq!(values(&response, &CACHE_CONTROL), ["no-store"]);
            assert_eq!(values(&response, &CONTENT_TYPE), ["application/json"]);
            let body = to_bytes(response.into_body(), 64 * 1024)
                .await
                .expect("body");
            assert_eq!(body.as_ref(), expected.as_slice(), "{}", code.as_str());
        }
    }

    #[tokio::test]
    async fn a_busy_read_is_a_503_with_retry_after_and_no_store() {
        let response = server_busy_response(5);
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(values(&response, &RETRY_AFTER), ["5"]);
        assert_eq!(values(&response, &CACHE_CONTROL), ["no-store"]);
        let body = to_bytes(response.into_body(), 64 * 1024)
            .await
            .expect("body");
        assert_eq!(
            serde_json::from_slice::<Value>(&body).expect("JSON"),
            json!({
                "error": "server_busy",
                "description": ErrorCode::ServerBusy.default_description()
            })
        );
    }

    proptest! {
        #[test]
        fn the_description_is_never_empty(description in any::<String>()) {
            let error = Error::with_description(ErrorCode::InvalidQuery, description.clone());
            prop_assert!(!error.description.is_empty());
            if !description.is_empty() {
                prop_assert_eq!(error.description, description);
            }
        }
    }
}
