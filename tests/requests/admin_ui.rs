//! Every row of the `/admin` routing table of ADR 0004 §3, against the
//! fixture in `tests/fixtures/admin-dist/`, plus HEAD, 405, the compressed
//! copies (ADR 0055) and path traversal.

use axum::{
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode},
};
use tower::ServiceExt;

use crate::support::{FIXTURE_ASSET, fixture, with_app, with_server};

const IMMUTABLE: &str = "public, max-age=31536000, immutable";

fn header(response: &axum_test::TestResponse, name: &str) -> Option<String> {
    response
        .maybe_header(name)
        .map(|value| value.to_str().expect("ASCII header").to_owned())
}

#[tokio::test]
async fn admin_root_serves_index_html() {
    with_server(|request, _ctx| async move {
        for path in ["/admin", "/admin/"] {
            let response = request.get(path).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{path}");
            assert_eq!(
                response.as_bytes().as_ref(),
                fixture("index.html"),
                "{path}"
            );
            assert_eq!(
                header(&response, "cache-control").as_deref(),
                Some("no-cache"),
                "{path}"
            );
            assert!(
                header(&response, "content-type")
                    .is_some_and(|value| value.starts_with("text/html")),
                "{path}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn head_requests_get_headers_without_a_body() {
    with_server(|request, _ctx| async move {
        let asset = format!("/admin/{FIXTURE_ASSET}");
        for (path, cache) in [
            ("/admin", "no-cache"),
            ("/admin/posts/12/show", "no-cache"),
            (asset.as_str(), IMMUTABLE),
        ] {
            let response = request.method(Method::HEAD, path).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{path}");
            assert!(response.as_bytes().is_empty(), "{path}");
            assert_eq!(
                header(&response, "cache-control").as_deref(),
                Some(cache),
                "{path}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn client_routes_serve_index_html() {
    with_server(|request, _ctx| async move {
        for path in [
            "/admin/posts",
            "/admin/posts/",
            "/admin/posts/12/show",
            "/admin/media?path=uploads/posts",
            "/admin/v1.2/posts",
        ] {
            let response = request.get(path).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{path}");
            assert_eq!(
                response.as_bytes().as_ref(),
                fixture("index.html"),
                "{path}"
            );
            assert_eq!(
                header(&response, "cache-control").as_deref(),
                Some("no-cache"),
                "{path}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn an_existing_asset_is_immutable() {
    with_server(|request, _ctx| async move {
        let path = format!("/admin/{FIXTURE_ASSET}");
        let response = request.get(&path).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.as_bytes().as_ref(), fixture(FIXTURE_ASSET));
        assert_eq!(
            header(&response, "cache-control").as_deref(),
            Some(IMMUTABLE)
        );
        assert!(
            header(&response, "content-type").is_some_and(|value| value.contains("javascript")),
            "a JavaScript MIME type, never text/html"
        );

        // Revalidation answers 304 and keeps the immutable lifetime.
        let last_modified = header(&response, "last-modified").expect("Last-Modified");
        let revalidated = request
            .get(&path)
            .add_header("if-modified-since", last_modified.as_str())
            .await;
        assert_eq!(revalidated.status_code(), StatusCode::NOT_MODIFIED);
        assert_eq!(
            header(&revalidated, "cache-control").as_deref(),
            Some(IMMUTABLE)
        );

        // A byte range is a success too.
        let ranged = request.get(&path).add_header("range", "bytes=0-9").await;
        assert_eq!(ranged.status_code(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(ranged.as_bytes().as_ref(), &fixture(FIXTURE_ASSET)[..10]);
        assert_eq!(header(&ranged, "cache-control").as_deref(), Some(IMMUTABLE));
    })
    .await;
}

#[tokio::test]
async fn a_missing_asset_is_a_plain_404_and_never_index_html() {
    with_server(|request, _ctx| async move {
        for path in [
            "/admin/assets/index-00000000.js",
            "/admin/assets/missing.css",
            "/admin/assets/no-extension",
            "/admin/assets/",
            "/admin/assets",
        ] {
            let response = request.get(path).await;
            assert_eq!(response.status_code(), StatusCode::NOT_FOUND, "{path}");
            assert_eq!(response.text(), "Not Found\n", "{path}");
            assert_eq!(
                header(&response, "cache-control").as_deref(),
                Some("no-store"),
                "{path}"
            );
            assert_eq!(
                header(&response, "content-type").as_deref(),
                Some("text/plain; charset=utf-8"),
                "{path}"
            );
        }
        // A range on a missing asset is not a success either.
        let ranged = request
            .get("/admin/assets/missing.js")
            .add_header("range", "bytes=0-9")
            .await;
        assert_eq!(ranged.status_code(), StatusCode::NOT_FOUND);
        assert_eq!(
            header(&ranged, "cache-control").as_deref(),
            Some("no-store")
        );
    })
    .await;
}

#[tokio::test]
async fn root_files_are_served_with_revalidation() {
    with_server(|request, _ctx| async move {
        let response = request.get("/admin/favicon.svg").await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.as_bytes().as_ref(), fixture("favicon.svg"));
        assert_eq!(
            header(&response, "cache-control").as_deref(),
            Some("no-cache")
        );
        assert_eq!(
            header(&response, "content-type").as_deref(),
            Some("image/svg+xml")
        );

        let index = request.get("/admin/index.html").await;
        assert_eq!(index.status_code(), StatusCode::OK);
        assert_eq!(header(&index, "cache-control").as_deref(), Some("no-cache"));
    })
    .await;
}

/// The licence notices of the bundled packages (ADR 0038) are a root file of
/// `dist/`: the root-file row serves them, with their charset stated so the
/// accented names and `©` signs are decoded as UTF-8.
#[tokio::test]
async fn the_licence_notices_are_served_as_utf8_text() {
    with_server(|request, _ctx| async move {
        let response = request.get("/admin/licenses.txt").await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.as_bytes().as_ref(), fixture("licenses.txt"));
        assert!(response.text().contains("Copyright © 2026"));
        assert_eq!(
            header(&response, "content-type").as_deref(),
            Some("text/plain; charset=utf-8")
        );
        assert_eq!(
            header(&response, "cache-control").as_deref(),
            Some("no-cache")
        );
        // The admin's own security headers apply, nosniff included, so the
        // browser keeps the stated type (ADR 0023 §6).
        assert_eq!(
            header(&response, "x-content-type-options").as_deref(),
            Some("nosniff")
        );
        assert!(header(&response, "content-security-policy").is_some());

        // HEAD answers with the same headers and no body.
        let head = request.method(Method::HEAD, "/admin/licenses.txt").await;
        assert_eq!(head.status_code(), StatusCode::OK);
        assert!(head.as_bytes().is_empty());
        for name in [
            "content-type",
            "cache-control",
            "x-content-type-options",
            "content-security-policy",
        ] {
            assert_eq!(header(&head, name), header(&response, name), "{name}");
        }
    })
    .await;
}

#[tokio::test]
async fn text_files_of_the_build_state_the_utf8_charset() {
    with_server(|request, _ctx| async move {
        let asset = format!("/admin/{FIXTURE_ASSET}");
        for (path, content_type) in [
            ("/admin", "text/html; charset=utf-8"),
            ("/admin/posts/12/show", "text/html; charset=utf-8"),
            ("/admin/index.html", "text/html; charset=utf-8"),
            (asset.as_str(), "text/javascript; charset=utf-8"),
            // SVG states its encoding itself and is not text/*.
            ("/admin/favicon.svg", "image/svg+xml"),
        ] {
            let response = request.get(path).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{path}");
            assert_eq!(
                header(&response, "content-type").as_deref(),
                Some(content_type),
                "{path}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn missing_root_files_are_a_404() {
    with_server(|request, _ctx| async move {
        for path in [
            "/admin/favicon.ico",
            "/admin/posts/12/show.json",
            "/admin/.env",
        ] {
            let response = request.get(path).await;
            assert_eq!(response.status_code(), StatusCode::NOT_FOUND, "{path}");
            assert_eq!(response.text(), "Not Found\n", "{path}");
            assert_eq!(
                header(&response, "cache-control").as_deref(),
                Some("no-store"),
                "{path}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn other_methods_get_405_without_cache_control() {
    with_server(|request, _ctx| async move {
        let asset = format!("/admin/{FIXTURE_ASSET}");
        for method in [Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
            for path in ["/admin", "/admin/", "/admin/posts/1", asset.as_str()] {
                let response = request.method(method.clone(), path).await;
                assert_eq!(
                    response.status_code(),
                    StatusCode::METHOD_NOT_ALLOWED,
                    "{method} {path}"
                );
                assert_eq!(header(&response, "cache-control"), None, "{method} {path}");
                let allow = header(&response, "allow").expect("Allow header");
                assert!(allow.contains("GET") && allow.contains("HEAD"), "{allow}");
            }
        }
    })
    .await;
}

/// What a browser sends over HTTPS.
const BROWSER: &str = "gzip, deflate, br, zstd";

/// An asset of the fixture with a gzip copy only.
const GZIP_ONLY: &str = "assets/gzip-only-C3dEf4Gh.js";

/// An asset of the fixture without copies.
const PLAIN: &str = "assets/plain-D5eFg6Hi.css";

/// Checks an answer with a file of the fixture: its encoding, the headers
/// that go with it, and that the body is the file once it is decoded.
fn assert_sends(
    response: &axum_test::TestResponse,
    file: &str,
    encoding: Option<&str>,
    context: &str,
) {
    assert_eq!(response.status_code(), StatusCode::OK, "{context}");
    let sent = header(response, "content-encoding");
    assert_eq!(sent.as_deref(), encoding, "{context}");

    let body = response.as_bytes();
    let decoded = match encoding {
        Some("br") => {
            let mut decoded = Vec::new();
            brotli_decompressor::BrotliDecompress(&mut body.as_ref(), &mut decoded)
                .expect("a Brotli stream");
            decoded
        }
        // zlib's gzip is ten bytes of header, a deflate stream and eight
        // bytes of trailer.
        Some("gzip") => miniz_oxide::inflate::decompress_to_vec(&body[10..body.len() - 8])
            .expect("a deflate stream"),
        _ => body.to_vec(),
    };
    assert_eq!(decoded, fixture(file), "{context}");

    // A length, so nothing was compressed on the way out.
    let length = body.len().to_string();
    assert_eq!(
        header(response, "content-length"),
        Some(length),
        "{context}"
    );
    let vary: Vec<_> = response.headers().get_all("vary").iter().collect();
    assert_eq!(vary, ["accept-encoding"], "{context}");
    let ranges = header(response, "accept-ranges");
    let offered = encoding.is_none().then_some("bytes");
    assert_eq!(ranges.as_deref(), offered, "{context}");
}

#[tokio::test]
async fn a_file_is_sent_as_the_copy_that_the_client_accepts() {
    with_server(|request, _ctx| async move {
        let asset = format!("/admin/{FIXTURE_ASSET}");
        for (accept, encoding) in [
            (BROWSER, Some("br")),
            ("br", Some("br")),
            ("gzip", Some("gzip")),
            ("gzip, br;q=0.5", Some("gzip")),
            ("gzip, br;q=0", Some("gzip")),
            ("identity;q=0.5, br", Some("br")),
            ("identity, gzip", Some("gzip")),
            // The client accepts a copy but would rather have the plain file.
            ("identity, gzip;q=0.5", None),
            ("br;q=0.8, identity;q=0.9, gzip;q=0.8", None),
            // Nothing that the build wrote: the plain file, and no encoding
            // that the server would have to compute.
            ("gzip;q=0, br;q=0", None),
            ("identity", None),
            ("zstd", None),
            ("deflate", None),
            ("compress", None),
            ("*", None),
            ("", None),
        ] {
            for (path, file, content_type, cache) in [
                (
                    asset.as_str(),
                    FIXTURE_ASSET,
                    "text/javascript; charset=utf-8",
                    IMMUTABLE,
                ),
                (
                    "/admin/posts/1",
                    "index.html",
                    "text/html; charset=utf-8",
                    "no-cache",
                ),
            ] {
                let context = format!("{path} for {accept:?}");
                let response = request
                    .get(path)
                    .add_header("accept-encoding", accept)
                    .await;
                assert_sends(&response, file, encoding, &context);
                assert_eq!(
                    header(&response, "content-type").as_deref(),
                    Some(content_type),
                    "{context}"
                );
                assert_eq!(
                    header(&response, "cache-control").as_deref(),
                    Some(cache),
                    "{context}"
                );

                let head = request
                    .method(Method::HEAD, path)
                    .add_header("accept-encoding", accept)
                    .await;
                assert!(head.as_bytes().is_empty(), "{context}");
                for name in [
                    "content-encoding",
                    "content-length",
                    "content-type",
                    "cache-control",
                    "vary",
                    "accept-ranges",
                    "last-modified",
                ] {
                    assert_eq!(
                        header(&head, name),
                        header(&response, name),
                        "{name} of HEAD {context}"
                    );
                }
            }
        }
    })
    .await;
}

#[tokio::test]
async fn a_missing_copy_falls_back_to_the_next_one_and_the_plain_file() {
    with_server(|request, _ctx| async move {
        for (file, accept, encoding) in [
            (GZIP_ONLY, BROWSER, Some("gzip")),
            (GZIP_ONLY, "br", None),
            (PLAIN, BROWSER, None),
            (PLAIN, "gzip", None),
            ("favicon.svg", BROWSER, None),
        ] {
            let response = request
                .get(&format!("/admin/{file}"))
                .add_header("accept-encoding", accept)
                .await;
            assert_sends(&response, file, encoding, &format!("{file} for {accept}"));
        }
    })
    .await;
}

#[tokio::test]
async fn a_compressed_copy_is_revalidated_like_the_plain_file() {
    with_server(|request, _ctx| async move {
        let path = format!("/admin/{FIXTURE_ASSET}");
        let response = request
            .get(&path)
            .add_header("accept-encoding", BROWSER)
            .await;
        let last_modified = header(&response, "last-modified").expect("Last-Modified");
        let revalidated = request
            .get(&path)
            .add_header("accept-encoding", BROWSER)
            .add_header("if-modified-since", last_modified.as_str())
            .await;
        assert_eq!(revalidated.status_code(), StatusCode::NOT_MODIFIED);
        for (name, value) in [
            ("cache-control", Some(IMMUTABLE)),
            ("vary", Some("accept-encoding")),
            ("content-encoding", None),
        ] {
            assert_eq!(header(&revalidated, name).as_deref(), value, "{name}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_range_is_cut_from_the_plain_file() {
    with_server(|request, _ctx| async move {
        let path = format!("/admin/{FIXTURE_ASSET}");
        let file = fixture(FIXTURE_ASSET);
        let ranged = request
            .get(&path)
            .add_header("accept-encoding", BROWSER)
            .add_header("range", "bytes=0-9")
            .await;
        assert_eq!(ranged.status_code(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(ranged.as_bytes().as_ref(), &file[..10]);
        let content_range = format!("bytes 0-9/{}", file.len());
        for (name, value) in [
            ("content-range", Some(content_range.as_str())),
            ("content-encoding", None),
            ("cache-control", Some(IMMUTABLE)),
            ("vary", Some("accept-encoding")),
        ] {
            assert_eq!(header(&ranged, name).as_deref(), value, "{name}");
        }

        // A browser continues an interrupted download with If-Range. It may
        // hold a part of any copy, so it gets a whole one.
        let plain = request.get(&path).await;
        let last_modified = header(&plain, "last-modified").expect("Last-Modified");
        let resumed = request
            .get(&path)
            .add_header("accept-encoding", BROWSER)
            .add_header("range", "bytes=10-")
            .add_header("if-range", last_modified.as_str())
            .await;
        assert_sends(&resumed, FIXTURE_ASSET, Some("br"), "If-Range");

        let unsatisfiable = request
            .get(&path)
            .add_header("accept-encoding", BROWSER)
            .add_header("range", "bytes=100000-")
            .await;
        assert_eq!(
            unsatisfiable.status_code(),
            StatusCode::RANGE_NOT_SATISFIABLE
        );
        assert_eq!(
            header(&unsatisfiable, "cache-control").as_deref(),
            Some("no-store")
        );
    })
    .await;
}

#[tokio::test]
async fn a_missing_file_is_a_404_whatever_the_client_accepts() {
    with_server(|request, _ctx| async move {
        let longest_name = "a".repeat(255);
        for path in [
            "/admin/assets/index-00000000.js".to_owned(),
            // Names that differ from a file of the build by an extension.
            format!("/admin/{FIXTURE_ASSET}.map"),
            "/admin/assets.js".to_owned(),
            // The copies are encodings, not files of their own.
            format!("/admin/{FIXTURE_ASSET}.br"),
            format!("/admin/{FIXTURE_ASSET}.gz"),
            "/admin/index.html.gz".to_owned(),
            // Names that leave a copy's suffix no room, or no file could have.
            format!("/admin/assets/{longest_name}"),
            format!("/admin/assets/{longest_name}a"),
            // A path longer than the 4,095 bytes that Linux looks up.
            format!("/admin/assets/{}x.js", "a/".repeat(2200)),
        ] {
            for accept in [BROWSER, "br, identity;q=0.5", "identity", ""] {
                let response = request
                    .get(&path)
                    .add_header("accept-encoding", accept)
                    .await;
                let context = format!("{path} for {accept:?}");
                assert_eq!(response.status_code(), StatusCode::NOT_FOUND, "{context}");
                assert_eq!(response.text(), "Not Found\n", "{context}");
                assert_eq!(
                    header(&response, "cache-control").as_deref(),
                    Some("no-store"),
                    "{context}"
                );
            }
        }
    })
    .await;
}

/// Raw request targets that try to leave `dist/`. They go through
/// `Router::oneshot` because HTTP clients normalise `..` (and `%2e%2e`)
/// before sending, which would hide the attempt.
#[tokio::test]
async fn path_traversal_never_leaves_the_dist_directory() {
    with_app(|router, _ctx| async move {
        let manifest =
            std::fs::read_to_string(crate::support::repository_root().join("Cargo.toml"))
                .expect("Cargo.toml");
        for target in [
            "/admin/../Cargo.toml",
            "/admin/assets/../../Cargo.toml",
            "/admin/assets/../../../Cargo.toml",
            "/admin/assets/%2e%2e/%2e%2e/Cargo.toml",
            "/admin/assets/%2E%2E%2F%2E%2E%2FCargo.toml",
            "/admin/..%2f..%2f..%2fCargo.toml",
            "/admin/assets/..%5c..%5cCargo.toml",
            "/admin/%2e%2e/%2e%2e/%2e%2e/Cargo.toml",
            "/admin/assets/%2e%2e/index.html",
        ] {
            let response = router
                .clone()
                .oneshot(Request::get(target).body(Body::empty()).expect("request"))
                .await
                .expect("infallible");
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{target}");
            assert_eq!(response.headers()["cache-control"], "no-store", "{target}");
            let body = to_bytes(response.into_body(), 1024 * 1024)
                .await
                .expect("body");
            assert_eq!(body, "Not Found\n", "{target}");
            assert!(
                !String::from_utf8_lossy(&body).contains(&manifest[..40]),
                "{target}"
            );
        }
    })
    .await;
}
