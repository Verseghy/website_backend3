//! The `/admin` router: serves the built admin single-page app (ADR 0004 §3).
//!
//! Loco's `static` middleware is the wrong tool for an SPA with hashed assets:
//! it answers a missing file with the fallback file and status 200, and sets
//! one `Cache-Control` for every file. This router is built instead from
//! tower-http's `ServeDir` and `ServeFile` and follows the routing table of
//! ADR 0004 §3:
//!
//! | Request (GET or HEAD) | Response | `Cache-Control` |
//! |---|---|---|
//! | `/admin`, `/admin/` | `index.html`, 200 | `no-cache` |
//! | `/admin/assets/<file>` that exists | the file, 200 or 304 | `public, max-age=31536000, immutable` |
//! | `/admin/assets/<file>` that does not exist | 404, short plain text | `no-store` |
//! | `/admin/<name>.<ext>` that exists | the file, 200 | `no-cache` |
//! | `/admin/<name>.<ext>` that does not exist | 404 | `no-store` |
//! | `/admin/<path>` without a dot in its last segment | `index.html`, 200 | `no-cache` |
//! | any other method | 405 | none |
//!
//! The path decision is the pure function [`crate::domain::admin_path`]. This
//! module only does the file serving and sets the headers. A text file is
//! answered with `charset=utf-8` in its `Content-Type`, because the file
//! services send the bare media type and the build writes UTF-8 only.
//!
//! **Compressed copies (ADR 0055).** The build writes a Brotli and a gzip
//! copy beside each of its text files (`admin/scripts/precompress.mjs`), and
//! the file services send the one that `Accept-Encoding` asks for, with its
//! `Content-Length`. Nothing from the directory is compressed while a request
//! waits: a client that accepts neither copy or prefers `identity`, and a
//! file without one (a font), gets the plain file. What the file services
//! leave out is done here:
//!
//! - every answer with a file says `Vary: Accept-Encoding`;
//! - a range is cut from the plain file, as if the request named no
//!   encoding, and a compressed answer does not offer ranges;
//! - a range with `If-Range`, which continues an interrupted download, is
//!   answered with the whole file: all copies share one `Last-Modified`, so
//!   the condition cannot tell which of them the client holds a part of.
//!
//! The licence notices of the code bundled into the admin (ADR 0038) are
//! `dist/licenses.txt`, which the Vite build writes. The root-file row of the
//! table serves it at `/admin/licenses.txt`, as `text/plain; charset=utf-8`
//! with `no-cache`; the router needs no route of its own for it.
//!
//! `App::before_routes` mounts the router, so Loco wraps it in its whole
//! middleware stack: request id, logging and the global secure headers apply
//! to `/admin` exactly as to the API (loco-rs 1.4.0 `boot::setup_routes`),
//! and only compression passes its files by ([`SkipCompression`]). The
//! admin's own security headers (ADR 0023 §6) are set here with
//! `SetResponseHeaderLayer::overriding`; Loco's `secure_headers` never
//! overwrites a header that is already present, so these values win on
//! `/admin` while every other header of the preset is still added.

use std::{
    convert::Infallible,
    io,
    path::{Path, PathBuf},
};

use axum::{
    Router,
    body::{Body, Bytes, HttpBody},
    extract::{Request, State},
    http::{
        HeaderMap, HeaderName, HeaderValue, StatusCode, Uri,
        header::{
            ACCEPT_ENCODING, ACCEPT_RANGES, CACHE_CONTROL, CONTENT_ENCODING, CONTENT_TYPE,
            IF_RANGE, RANGE, VARY,
        },
    },
    response::{IntoResponse, Response},
    routing::get,
};
use tower::ServiceExt;
use tower_http::{
    services::{ServeDir, ServeFile},
    set_header::SetResponseHeaderLayer,
};

use super::compression::SkipCompression;
use crate::{
    domain::admin_path::{self, AdminRequest},
    settings::{ADMIN_UI_DIST_DIR_KEY, AdminUiSettings},
};

/// The path prefix of the admin UI (ADR 0014).
pub const ADMIN_PREFIX: &str = "/admin";

/// The routes of the admin UI, each [`ADMIN_PREFIX`] or below it: [`router`]
/// mounts these and no other. The address of a screen can hold what somebody
/// searched for, so `super::logger` hides the query of each of them.
pub const ROUTES: [&str; 3] = ["/admin", "/admin/", "/admin/{*path}"];

/// The file every client route and `/admin` itself answer with.
pub const INDEX_FILE: &str = "index.html";

/// The `Content-Security-Policy` of every `/admin` response (ADR 0023 §6).
///
/// - Scripts are never inline.
/// - `style-src 'unsafe-inline'` is a deliberate exception: the rich-text
///   editor and the UI kit set `style` attributes.
/// - `img-src` has no `data:`. ADR 0023 §6 kept it only if the UI kit itself
///   uses `data:` images; the built admin contains no `data:` URL and the E2E
///   suite, which fails on any CSP violation, passes without it, so the
///   bootstrap PR removed it as that section directs. `blob:` covers previews
///   of files chosen for upload.
/// - `frame-src` matches the editor's embed allow-list (ADR 0013).
pub const ADMIN_CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self'; \
     style-src 'self' 'unsafe-inline'; img-src 'self' blob:; font-src 'self'; \
     connect-src 'self'; frame-src https://www.youtube-nocookie.com https://www.youtube.com \
     https://padlet.com; media-src 'self'; object-src 'none'; base-uri 'none'; \
     form-action 'self'; frame-ancestors 'none'";

/// The security headers that every `/admin` response carries, overriding the
/// global API values (ADR 0023 §6).
///
/// The referrer policy is `strict-origin` (ADR 0141): the address of a list
/// holds what somebody searched for, and a browser would otherwise send it
/// in `Referer` with each request to the admin's own host, where the media
/// server answers `/storage`. Never `no-referrer`: the `Origin` of the
/// admin's writes would be `null`, and each would be refused (ADR 0044).
pub const ADMIN_SECURITY_HEADERS: &[(&str, &str)] = &[
    ("content-security-policy", ADMIN_CONTENT_SECURITY_POLICY),
    ("x-frame-options", "DENY"),
    ("referrer-policy", "strict-origin"),
    (
        "permissions-policy",
        "camera=(), microphone=(), geolocation=(), payment=()",
    ),
    ("cross-origin-opener-policy", "same-origin"),
    ("x-robots-tag", "noindex, nofollow"),
];

/// Whether the router may be built when the admin UI directory is missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DistRequirement {
    /// The directory and its `index.html` must exist, or building the router
    /// fails. Production uses this, so a broken image never starts serving.
    Required,
    /// A missing directory is logged and every `/admin` request answers
    /// `404`. Development uses this, because there the Vite dev server serves
    /// the UI (ADR 0004 §4).
    Optional,
}

/// Why the admin UI router could not be built.
#[derive(Debug, thiserror::Error)]
pub enum AdminUiError {
    /// The configured directory does not exist or is not a directory.
    #[error(
        "Refusing to start: the admin UI directory '{path}' (setting {key}) does not exist or is \
         not a directory: {source}. Build the admin UI (`npm run build` in admin/) into that \
         directory, or point {key} at the directory that holds it."
    )]
    MissingDirectory {
        /// The configured directory.
        path: PathBuf,
        /// The setting key, [`ADMIN_UI_DIST_DIR_KEY`].
        key: &'static str,
        /// The underlying file-system error.
        source: io::Error,
    },
    /// The directory exists but has no `index.html` file.
    #[error(
        "Refusing to start: the admin UI directory '{path}' (setting {key}) has no index.html. \
         Build the admin UI (`npm run build` in admin/) into that directory, or point {key} at \
         the directory that holds it."
    )]
    MissingIndex {
        /// The configured directory.
        path: PathBuf,
        /// The setting key, [`ADMIN_UI_DIST_DIR_KEY`].
        key: &'static str,
    },
}

/// Checks that the admin UI directory and its `index.html` exist.
///
/// - `dist_dir`: the configured directory of the built admin UI.
///
/// # Errors
///
/// Returns an [`AdminUiError`] that names the configured path and the
/// setting key.
pub fn check_dist_dir(dist_dir: &Path) -> Result<(), AdminUiError> {
    let missing_directory = |source| AdminUiError::MissingDirectory {
        path: dist_dir.to_path_buf(),
        key: ADMIN_UI_DIST_DIR_KEY,
        source,
    };
    let metadata = std::fs::metadata(dist_dir).map_err(missing_directory)?;
    if !metadata.is_dir() {
        return Err(missing_directory(io::Error::new(
            io::ErrorKind::NotADirectory,
            "it is a file",
        )));
    }
    if !dist_dir.join(INDEX_FILE).is_file() {
        return Err(AdminUiError::MissingIndex {
            path: dist_dir.to_path_buf(),
            key: ADMIN_UI_DIST_DIR_KEY,
        });
    }
    Ok(())
}

/// The file services of one admin UI directory.
#[derive(Clone)]
struct AdminUi {
    /// Serves file requests from the directory. Directories are not answered
    /// with their `index.html`: a directory is never a file request.
    files: ServeDir,
    /// Serves `index.html` for `/admin` and for client routes.
    index: ServeFile,
}

/// Builds the `/admin` router for one admin UI directory.
///
/// - `settings`: the admin UI settings; only `dist_dir` is used.
/// - `requirement`: whether a missing directory fails the build
///   ([`DistRequirement::Required`], production) or is only logged.
///
/// The returned router has no state of its own, so it merges into any
/// router, `Router<AppContext>` included.
///
/// # Errors
///
/// With [`DistRequirement::Required`], returns the [`AdminUiError`] of
/// [`check_dist_dir`].
pub fn router<S>(
    settings: &AdminUiSettings,
    requirement: DistRequirement,
) -> Result<Router<S>, AdminUiError>
where
    S: Clone + Send + Sync + 'static,
{
    let dist_dir = &settings.dist_dir;
    if let Err(error) = check_dist_dir(dist_dir) {
        match requirement {
            DistRequirement::Required => return Err(error),
            DistRequirement::Optional => {
                tracing::warn!(%error, "admin UI not available; /admin answers 404");
            }
        }
    }

    let ui = AdminUi {
        files: ServeDir::new(dist_dir)
            .append_index_html_on_directories(false)
            .precompressed_br()
            .precompressed_gzip(),
        index: ServeFile::new(dist_dir.join(INDEX_FILE))
            .precompressed_br()
            .precompressed_gzip(),
    };

    // `get` also answers HEAD; every other method gets axum's 405 with an
    // `Allow` header and no `Cache-Control`, as the routing table requires.
    let mut router = ROUTES
        .into_iter()
        .fold(Router::new(), |router, route| {
            router.route(route, get(serve))
        })
        .with_state(ui);
    for (name, value) in ADMIN_SECURITY_HEADERS {
        router = router.layer(SetResponseHeaderLayer::overriding(
            HeaderName::from_static(name),
            HeaderValue::from_static(value),
        ));
    }
    Ok(router)
}

/// Answers one GET or HEAD request below `/admin`.
async fn serve(State(ui): State<AdminUi>, mut request: Request) -> Response {
    let rest = request
        .uri()
        .path()
        .strip_prefix(ADMIN_PREFIX)
        .unwrap_or_default()
        .to_owned();
    let class = admin_path::classify(&rest);
    prepare_headers(request.headers_mut());

    let response = match class {
        AdminRequest::Rejected => not_found(),
        AdminRequest::Index | AdminRequest::ClientRoute => {
            into_axum(ui.index.oneshot(request).await)
        }
        AdminRequest::Asset | AdminRequest::File => {
            // ServeDir resolves the request path below its directory, so hand
            // it the path without the `/admin` prefix. It percent-decodes the
            // path and refuses `..` itself as a second line of defence.
            let (mut parts, body) = request.into_parts();
            parts.uri = match Uri::builder().path_and_query(rest.as_str()).build() {
                Ok(uri) => uri,
                Err(_) => return with_cache_control(not_found(), class),
            };
            into_axum(ui.files.oneshot(Request::from_parts(parts, body)).await)
        }
    };

    // A missing file gets the short plain-text body of the routing table
    // instead of ServeDir's empty one.
    let response = if response.status() == StatusCode::NOT_FOUND {
        not_found()
    } else {
        with_settled_encoding(with_utf8_charset(response))
    };
    with_cache_control(response, class)
}

/// Leaves in the request's headers what the file services should act on.
///
/// - `headers`: the request's headers. `Range` goes when `If-Range` comes
///   with it, and `Accept-Encoding` when a `Range` stays, for the reasons in
///   the module documentation. [`admin_path::preferred_to_identity`] says
///   why `Accept-Encoding` loses `identity` and what is wanted less.
fn prepare_headers(headers: &mut HeaderMap) {
    if headers.contains_key(IF_RANGE) {
        headers.remove(RANGE);
    }
    let accepted = headers
        .get_all(ACCEPT_ENCODING)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect::<Vec<_>>()
        .join(",");
    let accepted = admin_path::preferred_to_identity(&accepted);
    headers.remove(ACCEPT_ENCODING);
    if !headers.contains_key(RANGE)
        && !accepted.is_empty()
        && let Ok(accepted) = HeaderValue::from_str(&accepted)
    {
        headers.insert(ACCEPT_ENCODING, accepted);
    }
}

/// Completes an answer of the file services, whose encoding is final.
///
/// It is marked for the compression middleware to leave alone. A success says
/// that it depends on `Accept-Encoding`, the `304` included, as RFC 9110
/// §15.4.5 asks. A compressed copy loses the `Accept-Ranges` that the file
/// services add, because ranges are cut from the plain file only.
fn with_settled_encoding(mut response: Response) -> Response {
    response.extensions_mut().insert(SkipCompression);
    let success = admin_path::is_cacheable_success(response.status().as_u16());
    let headers = response.headers_mut();
    if success {
        headers.insert(VARY, HeaderValue::from_static("accept-encoding"));
    }
    if headers.contains_key(CONTENT_ENCODING) {
        headers.remove(ACCEPT_RANGES);
    }
    response
}

/// States `charset=utf-8` on a text response of the file services.
///
/// `ServeDir` and `ServeFile` send the bare media type of the file name, so
/// the licence notices file `licenses.txt` (ADR 0038) would otherwise reach a
/// browser as `text/plain` without a charset and be decoded with a
/// locale-dependent default rather than UTF-8.
/// [`admin_path::utf8_text_content_type`] says which values change and why
/// every text file of the build is UTF-8.
fn with_utf8_charset(mut response: Response) -> Response {
    let content_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(admin_path::utf8_text_content_type);
    if let Some(value) = content_type.and_then(|value| HeaderValue::from_str(&value).ok()) {
        response.headers_mut().insert(CONTENT_TYPE, value);
    }
    response
}

/// Converts a tower-http file response into an axum response.
fn into_axum<B>(result: Result<axum::http::Response<B>, Infallible>) -> Response
where
    B: HttpBody<Data = Bytes> + Send + 'static,
    B::Error: Into<axum::BoxError>,
{
    // The file services never fail: their error type is `Infallible`.
    let Ok(response) = result;
    response.map(Body::new)
}

/// The `404` of the routing table: a short plain-text body, never
/// `index.html`.
fn not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        [(CONTENT_TYPE, "text/plain; charset=utf-8")],
        "Not Found\n",
    )
        .into_response()
}

/// Sets the `Cache-Control` that the routing table assigns to `class` and the
/// response's status.
fn with_cache_control(mut response: Response, class: AdminRequest) -> Response {
    let value = admin_path::cache_control(class, response.status().as_u16());
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static(value));
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn security_headers_are_valid_header_values() {
        for (name, value) in ADMIN_SECURITY_HEADERS {
            assert!(HeaderName::from_bytes(name.as_bytes()).is_ok(), "{name}");
            assert!(HeaderValue::from_str(value).is_ok(), "{name}");
            assert_eq!(
                *name,
                name.to_ascii_lowercase(),
                "header names must be lowercase"
            );
        }
    }

    #[test]
    fn every_route_is_the_prefix_or_below_it() {
        assert_eq!(ROUTES[0], ADMIN_PREFIX);
        for route in ROUTES {
            let rest = route.strip_prefix(ADMIN_PREFIX);
            assert!(
                rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/')),
                "{route}"
            );
        }
    }

    #[test]
    fn the_csp_matches_adr_0023() {
        // ADR 0023 §6's value, with `data:` dropped from img-src as §6 directs
        // once the CSP-violation E2E passes without it.
        assert_eq!(
            ADMIN_CONTENT_SECURITY_POLICY,
            "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src \
             'self' blob:; font-src 'self'; connect-src 'self'; frame-src \
             https://www.youtube-nocookie.com https://www.youtube.com https://padlet.com; \
             media-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; \
             frame-ancestors 'none'"
        );
    }

    #[test]
    fn the_other_security_headers_match_adr_0023() {
        // The rest of ADR 0023 §6's table, whose referrer policy ADR 0141
        // amends. The request tests compare the answers with the constant, so
        // the values are written out here.
        let (csp, others) = ADMIN_SECURITY_HEADERS.split_first().expect("headers");
        assert_eq!(
            *csp,
            ("content-security-policy", ADMIN_CONTENT_SECURITY_POLICY)
        );
        assert_eq!(
            others,
            [
                ("x-frame-options", "DENY"),
                ("referrer-policy", "strict-origin"),
                (
                    "permissions-policy",
                    "camera=(), microphone=(), geolocation=(), payment=()"
                ),
                ("cross-origin-opener-policy", "same-origin"),
                ("x-robots-tag", "noindex, nofollow"),
            ]
        );
    }

    #[test]
    fn missing_directory_is_reported_with_path_and_key() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/no-such-dist");
        let error = check_dist_dir(&path).expect_err("missing");
        let message = error.to_string();
        assert!(matches!(error, AdminUiError::MissingDirectory { .. }));
        assert!(message.contains(&path.display().to_string()), "{message}");
        assert!(message.contains(ADMIN_UI_DIST_DIR_KEY), "{message}");
    }

    #[test]
    fn a_file_is_not_a_directory() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        assert!(matches!(
            check_dist_dir(&path),
            Err(AdminUiError::MissingDirectory { .. })
        ));
    }

    #[test]
    fn a_directory_without_index_is_reported() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/admin-dist/assets");
        let error = check_dist_dir(&path).expect_err("no index");
        assert!(matches!(error, AdminUiError::MissingIndex { .. }));
        assert!(error.to_string().contains("has no index.html"));
    }

    #[test]
    fn the_fixture_directory_is_complete() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/admin-dist");
        check_dist_dir(&path).expect("fixture has index.html");
    }

    #[test]
    fn required_fails_and_optional_builds_without_the_directory() {
        let settings = AdminUiSettings {
            dist_dir: Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/no-such-dist"),
        };
        assert!(router::<()>(&settings, DistRequirement::Required).is_err());
        assert!(router::<()>(&settings, DistRequirement::Optional).is_ok());
    }

    #[test]
    fn text_responses_state_the_utf8_charset() {
        let text = with_utf8_charset(([(CONTENT_TYPE, "text/plain")], "notices").into_response());
        assert_eq!(text.headers()[CONTENT_TYPE], "text/plain; charset=utf-8");

        // Another type, or a response that names its charset, keeps its value.
        for value in ["image/svg+xml", "text/plain; charset=utf-8"] {
            let response = with_utf8_charset(([(CONTENT_TYPE, value)], "body").into_response());
            assert_eq!(response.headers()[CONTENT_TYPE], value);
        }

        // A response without a Content-Type (a 304) gets none.
        let not_modified = with_utf8_charset(StatusCode::NOT_MODIFIED.into_response());
        assert!(not_modified.headers().get(CONTENT_TYPE).is_none());
    }

    #[test]
    fn the_file_services_get_only_the_headers_they_should_act_on() {
        let prepared = |given: &[(HeaderName, &str)]| {
            let mut headers = HeaderMap::new();
            for (name, value) in given {
                headers.append(name, value.parse().expect("a header value"));
            }
            prepare_headers(&mut headers);
            [ACCEPT_ENCODING, RANGE].map(|name| {
                let value = headers.get(name)?;
                Some(value.to_str().expect("ASCII").to_owned())
            })
        };
        let some = |value: &str| Some(value.to_owned());
        let range = (RANGE, "bytes=0-9");

        assert_eq!(prepared(&[]), [None, None]);
        assert_eq!(prepared(&[(ACCEPT_ENCODING, "identity")]), [None, None]);
        assert_eq!(
            prepared(&[(ACCEPT_ENCODING, "gzip, identity"), (ACCEPT_ENCODING, "br")]),
            [some("gzip,br"), None]
        );
        // `identity` counts against the other lines of the header as well.
        assert_eq!(
            prepared(&[(ACCEPT_ENCODING, "identity"), (ACCEPT_ENCODING, "br;q=0.5")]),
            [None, None]
        );
        // A range is cut from the plain file ...
        assert_eq!(
            prepared(&[(ACCEPT_ENCODING, "br"), range.clone()]),
            [None, some("bytes=0-9")]
        );
        // ... unless it continues a download, which starts again.
        let if_range = (IF_RANGE, "Tue, 08 Dec 2026 00:00:00 GMT");
        assert_eq!(
            prepared(&[(ACCEPT_ENCODING, "br"), range, if_range]),
            [some("br"), None]
        );
    }

    #[test]
    fn every_answer_of_the_file_services_settles_its_encoding() {
        for (status, varies) in [(200, true), (206, true), (304, true), (416, false)] {
            let status = StatusCode::from_u16(status).expect("a status");
            let answer = (status, [(ACCEPT_RANGES, "bytes")]).into_response();
            let settled = with_settled_encoding(answer);
            assert!(settled.extensions().get::<SkipCompression>().is_some());
            assert_eq!(settled.headers().contains_key(VARY), varies, "{status}");
            assert_eq!(settled.headers()[ACCEPT_RANGES], "bytes", "{status}");
        }
        let copy = [(ACCEPT_RANGES, "bytes"), (CONTENT_ENCODING, "br")].into_response();
        assert!(
            !with_settled_encoding(copy)
                .headers()
                .contains_key(ACCEPT_RANGES)
        );
    }

    #[test]
    fn cache_control_is_set_from_the_class() {
        let response = with_cache_control(not_found(), AdminRequest::Asset);
        assert_eq!(response.headers()[CACHE_CONTROL], "no-store");
        let ok = with_cache_control(StatusCode::OK.into_response(), AdminRequest::Asset);
        assert_eq!(ok.headers()[CACHE_CONTROL], admin_path::CACHE_IMMUTABLE);
    }
}
