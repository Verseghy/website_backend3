//! The public read API under `/api/v1` (docs/design/public-api.md).
//!
//! [`routes`] is the one builder of every `/api/v1` route; `App::routes` adds
//! it once. It merges the routes of the modules below, then puts
//! [`public_layers`] on each of them:
//!
//! - **CORS** (ADR 0014, DEC-18): `Access-Control-Allow-Origin: *` on every
//!   response, errors included, and never credentials. Loco's global `cors`
//!   middleware stays off, so `/admin` and `/api/admin` send no CORS header.
//! - **Panics** (public-api.md §8): a panicking handler is answered with the
//!   public `500` body inside the CORS layer, so it carries the CORS header
//!   too. Loco's global `catch_panic` middleware would answer it outside the
//!   route layers, without that header.
//! - **Errors are never stored** (public-api.md §8, §9): every `4xx` and
//!   `5xx` of a route gets `Cache-Control: no-store` and no `ETag`, also
//!   the ones that axum and Loco build ([`caching::error_headers`]).
//!
//! Methods (public-api.md §2.1): a `GET` route answers `HEAD` too, as axum
//! does. Any other method gets axum's `405` with `Allow: GET,HEAD` and an
//! empty body, except `OPTIONS`: the `CorsLayer` answers every `OPTIONS`
//! request to a route itself as a CORS preflight, which allows `GET` and
//! `HEAD` and no request header. That is the settled answer, not a gap to
//! close with a `405`: the maintainer chose the preflight on 2026-10-25
//! (public-api.md §2.1 and open item O-10), so ADR 0014's `CorsLayer` stays.
//! The layer is on the routes only, so an unknown `/api/v1` path gets the
//! fallback's JSON `404` (below) for `OPTIONS` too.
//!
//! Loco and axum facts that shape [`routes`]:
//!
//! - `Routes::layer` wraps only the handlers that exist when it is called,
//!   so the layers go on after the last merge.
//! - `Routes::merge` drops the merged group's prefix, so the modules here
//!   write their paths in full, as their `#[utoipa::path]` does
//!   (docs/design/openapi-spike.md §3, rule 6), and a unit test checks them.
//! - axum's `MethodRouter::layer` also wraps the method router's fallback,
//!   which answers `405` and `OPTIONS`, so those answers get the layers too.
//!
//! Two answers come from Loco's middleware, outside the layers: an unknown
//! path, for every method, reaches the router fallback
//! (`crate::controllers::not_found`), which sets the CORS header itself from
//! [`ALLOW_ORIGIN`]; and a `304` from Loco's global `etag` middleware, which
//! builds a new response that keeps only the validator and freshness headers
//! of the `200`, so [`caching::NotModifiedCors`] adds the CORS header back
//! (public-api.md §9).
//!
//! Two errors are built by the framework and carry no `Cache-Control`:
//! axum's `405` and Loco's `500` for a `loco_rs::Error` that a handler
//! returns with `?`. public-api.md §9 gives every `4xx` and `5xx` `no-store`,
//! so [`caching::error_headers`], the innermost of [`public_layers`], adds it
//! to every error of a route and removes any `ETag`. backend3's own errors
//! carry `no-store` already: the `Error` body, the panic answer of
//! [`answer_panic`] and the fallback's `404`.
//!
//! - [`archive`]: `GET /api/v1/archive`, the months that have published
//!   posts, and `GET /api/v1/archive/{year}/{month}`, the posts of one
//!   (public-api.md §7.6, §7.7).
//! - [`authors`]: `GET /api/v1/authors/{id}`, one author, and
//!   `GET /api/v1/authors/{id}/posts`, the author's published posts a page at
//!   a time (public-api.md §7.4).
//! - [`banners`]: `GET /api/v1/banners`, the home page's partner banners in
//!   the editors' order (public-api.md §7.15).
//! - [`caching`]: the caching headers of public-api.md §9: the `200`
//!   helpers with `no-cache` and the weak `ETag` (or `no-store` for a
//!   preview), the error mapper and the `304` middleware.
//! - [`canteen`]: `GET /api/v1/canteen/{isoYear}/{isoWeek}`, one ISO week of
//!   the canteen's menus, and `GET /api/v1/canteen/current`, this week's and
//!   the next's (public-api.md §7.8, §7.9).
//! - [`colleagues`]: `GET /api/v1/colleagues`, the school's staff by name
//!   (public-api.md §7.13).
//! - [`diaktoll`]: `GET /api/v1/diaktoll`, the published issues of the
//!   student paper Diáktoll, the 100 newest (public-api.md §7.17).
//! - [`events`]: `GET /api/v1/events/{year}/{month}`, the events on a
//!   month's calendar grid (public-api.md §7.10).
//! - [`labels`]: `GET /api/v1/labels/{id}`, one label, and
//!   `GET /api/v1/labels/{id}/posts`, the published posts that carry it a page
//!   at a time (public-api.md §7.5).
//! - [`media`]: the base of every absolute media URL (public-api.md §2.3),
//!   the handle that `App::after_context` stores.
//! - [`menu`]: `GET /api/v1/menu`, the two-level menu of the information
//!   pages (public-api.md §7.11).
//! - [`notices`]: `GET /api/v1/notices`, the home page's notices that are
//!   visible now (public-api.md §7.14).
//! - [`openapi`]: the OpenAPI document and `GET /api/v1/openapi.json`
//!   (ADR 0005 §4).
//! - [`pages`]: `GET /api/v1/pages/{slug}`, one published information page
//!   (public-api.md §7.12).
//! - [`posts`]: `GET /api/v1/posts`, the newest published posts a page at
//!   a time, `GET /api/v1/posts/search`, those that contain a term, and
//!   `GET /api/v1/posts/{id}`, one published post, or a draft to the holder
//!   of its preview token (public-api.md §7.1 to §7.3).
//! - [`read_count`]: no route, but the layer that counts the reads of one post
//!   and of one page (public-api.md §15), which `App::after_routes` puts around
//!   Loco's middleware stack, and the note that the two handlers leave for it.
//! - [`site_settings`]: `GET /api/v1/settings`, the site settings
//!   (public-api.md §7.16).
//!
//! The search among the posts reads the database only under a place of the
//! searches' own ([`search_connections`], ADR 0130), so that it leaves
//! connections of the pool to the other routes.
//!
//! The once-log of the warnings that public answers log about stored values
//! they cannot send as stored is `super::row_warnings`, which the admin
//! shares.
//!
//! Each public endpoint slice (ADR 0025 §3, class (c)) merges its module's
//! routes in [`routes`] and adds its operation to the document.

use std::any::Any;

use axum::{
    http::{HeaderName, Method},
    response::{IntoResponse, Response},
};
use loco_rs::{app::AppContext, controller::Routes};
use tower::{
    ServiceBuilder,
    layer::util::{Identity, Stack},
    util::MapResponseLayer,
};
use tower_http::{
    catch_panic::CatchPanicLayer,
    cors::{Any as AnyOrigin, CorsLayer},
};

use crate::{
    dtos::v1::error::{Error, ErrorCode},
    models::search_connections::SearchConnections,
};

pub mod archive;
pub mod authors;
pub mod banners;
pub mod caching;
pub mod canteen;
pub mod colleagues;
pub mod diaktoll;
pub mod events;
pub mod labels;
pub mod media;
pub mod menu;
pub mod notices;
pub mod openapi;
pub mod pages;
pub mod posts;
pub mod read_count;
pub mod site_settings;

/// The `Access-Control-Allow-Origin` value of every `/api/v1` response
/// (ADR 0014). [`cors_layer`] sends it through `Any`; the router fallback
/// sets it from this constant.
pub const ALLOW_ORIGIN: &str = "*";

/// The methods the public API answers (public-api.md §2.1).
pub const METHODS: [Method; 2] = [Method::GET, Method::HEAD];

/// The panic handler of [`public_layers`], as a function pointer so that the
/// layer type can be named.
pub type PanicHandler = fn(Box<dyn Any + Send + 'static>) -> Response;

/// The error mapper of [`public_layers`] ([`caching::error_headers`]), as a
/// function pointer so that the layer type can be named.
pub type ResponseMapper = fn(Response) -> Response;

/// The type of [`public_layers`].
pub type PublicLayers = ServiceBuilder<
    Stack<
        MapResponseLayer<ResponseMapper>,
        Stack<CatchPanicLayer<PanicHandler>, Stack<CorsLayer, Identity>>,
    >,
>;

/// Every route of `/api/v1`, with [`public_layers`] on each, for
/// `App::routes`.
#[must_use]
pub fn routes() -> Routes {
    Routes::new()
        .merge(openapi::routes())
        .merge(posts::routes())
        .merge(authors::routes())
        .merge(labels::routes())
        .merge(archive::routes())
        .merge(site_settings::routes())
        .merge(canteen::routes())
        .merge(pages::routes())
        .merge(menu::routes())
        .merge(events::routes())
        .merge(colleagues::routes())
        .merge(notices::routes())
        .merge(banners::routes())
        .merge(diaktoll::routes())
        // Last: `Routes::layer` wraps only the handlers merged above.
        .layer(public_layers())
}

/// The places under which the searches of this process use the database
/// ([`crate::models::search_connections`]).
///
/// - `ctx`: the request's app context.
///
/// # Errors
///
/// [`loco_rs::Error::Message`] when the context carries none: every context
/// Loco builds has them (`App::after_context`), one built by hand does not.
pub fn search_connections(ctx: &AppContext) -> loco_rs::Result<SearchConnections> {
    ctx.shared_store.get::<SearchConnections>().ok_or_else(|| {
        loco_rs::Error::string(
            "the search connections are missing from the shared store; App::after_context \
             registers them, so this context was not built by App::boot",
        )
    })
}

/// The layers of every `/api/v1` route, from the outside in:
///
/// 1. [`cors_layer`], so that it answers a preflight first and adds its
///    header to every answer;
/// 2. the panic handler [`answer_panic`], so that its `500` passes through
///    the CORS layer;
/// 3. [`caching::error_headers`], next to the handler and to axum's `405`,
///    whose answers it sees as they are built. The panic answer never passes
///    it, and needs not: it is an `Error`, which carries `no-store` itself.
///    Inside the panic handler its response type is axum's `Response`, so
///    the mapper can be a plain function.
#[must_use]
pub fn public_layers() -> PublicLayers {
    ServiceBuilder::new()
        .layer(cors_layer())
        .layer(CatchPanicLayer::custom(answer_panic as PanicHandler))
        .layer(MapResponseLayer::new(
            caching::error_headers as ResponseMapper,
        ))
}

/// The CORS layer of `/api/v1` (ADR 0014).
///
/// - Any origin, which tower-http sends as `*` on every response, with or
///   without an `Origin` header. tower-http refuses to combine it with
///   credentials: `CorsLayer::layer` panics, so a change that allowed them
///   would stop the application from starting.
/// - [`METHODS`] in a preflight answer, and no request or exposed header:
///   the public site sends simple requests and reads only CORS-safelisted
///   headers.
/// - No `Vary` header. tower-http's default `Vary: origin,
///   access-control-request-method, access-control-request-headers` is for
///   answers that depend on those headers; this one never does.
// No `#[must_use]` here: `CorsLayer` is `#[must_use]` itself, and clippy
// rejects the attribute twice (`double_must_use`).
pub fn cors_layer() -> CorsLayer {
    CorsLayer::new()
        .allow_origin(AnyOrigin)
        .allow_methods(METHODS)
        .vary(Vec::<HeaderName>::new())
}

/// The answer to a panicking `/api/v1` handler: the public `500` body
/// ([`ErrorCode::InternalServerError`], with no internal details) and
/// `no-store`. It logs the panic as Loco's own `catch_panic` handler does
/// (`server_panic` at `ERROR` level), so log searches find both.
///
/// - `payload`: what the handler panicked with. `CatchPanicLayer` hands it
///   over by value, so the signature takes it by value although only a
///   reference is read.
#[must_use]
#[expect(
    clippy::needless_pass_by_value,
    reason = "the signature that CatchPanicLayer::custom calls"
)]
pub fn answer_panic(payload: Box<dyn Any + Send + 'static>) -> Response {
    tracing::error!(err.msg = panic_message(payload.as_ref()), "server_panic");
    Error::new(ErrorCode::InternalServerError).into_response()
}

/// The message of a panic payload: the text of `panic!("...")`, formatted or
/// not, or a fixed text for a payload of any other type.
fn panic_message(payload: &(dyn Any + Send)) -> &str {
    payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
        .unwrap_or("no error details")
}

#[cfg(test)]
mod tests {
    use axum::{
        Router,
        body::{Body, to_bytes},
        http::{
            Request, StatusCode,
            header::{ACCESS_CONTROL_ALLOW_ORIGIN, CACHE_CONTROL, ETAG, VARY},
        },
        routing::get,
    };
    use tower::ServiceExt as _;

    use super::*;
    use crate::domain::api_path::{ApiFamily, api_family};

    /// Sends `GET /` to a route that answers with `handler`'s response
    /// behind [`public_layers`], put on the method router as `Routes::layer`
    /// does. The request tests cover the methods and the preflight through
    /// the real router; these cases need handlers no route has yet.
    async fn through_layers<F, R>(handler: F) -> (StatusCode, Vec<(String, String)>, Vec<u8>)
    where
        F: FnOnce() -> R + Clone + Send + Sync + 'static,
        R: IntoResponse + 'static,
    {
        let router = Router::new().route(
            "/",
            get(move || async move { handler().into_response() }).layer(public_layers()),
        );
        let response = router
            .oneshot(Request::get("/").body(Body::empty()).expect("a request"))
            .await
            .expect("the router is infallible");
        let status = response.status();
        let headers = response
            .headers()
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_str().expect("ASCII").to_owned()))
            .collect();
        let body = to_bytes(response.into_body(), 64 * 1024)
            .await
            .expect("body");
        (status, headers, body.to_vec())
    }

    /// The values of header `name`, in order.
    fn header<'a>(headers: &'a [(String, String)], name: &HeaderName) -> Vec<&'a str> {
        headers
            .iter()
            .filter(|(key, _)| key == name.as_str())
            .map(|(_, value)| value.as_str())
            .collect()
    }

    #[tokio::test]
    async fn a_handler_error_gets_cors_and_no_store() {
        let (status, headers, body) = through_layers(|| Error::new(ErrorCode::InvalidLimit)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(header(&headers, &ACCESS_CONTROL_ALLOW_ORIGIN), ["*"]);
        assert_eq!(header(&headers, &CACHE_CONTROL), ["no-store"]);
        assert_eq!(header(&headers, &VARY), [] as [&str; 0]);
        assert_eq!(
            body,
            br#"{"error":"invalid_limit","description":"limit must be an integer between 1 and 100"}"#
        );
    }

    #[tokio::test]
    async fn a_loco_500_gets_cors_no_store_and_the_public_body() {
        let (status, headers, body) = through_layers(|| -> loco_rs::Result<String> {
            Err(loco_rs::Error::InternalServerError)
        })
        .await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(header(&headers, &ACCESS_CONTROL_ALLOW_ORIGIN), ["*"]);
        // Loco sets no `Cache-Control`; the error mapper adds `no-store`
        // (public-api.md §9).
        assert_eq!(header(&headers, &CACHE_CONTROL), ["no-store"]);
        // Loco's own 500 has the bytes of the public `Error` body.
        assert_eq!(
            body,
            serde_json::to_vec(&Error::new(ErrorCode::InternalServerError)).expect("serializes")
        );
    }

    #[tokio::test]
    async fn a_panicking_handler_gets_the_public_500_with_cors() {
        let (status, headers, body) = through_layers(|| -> Response {
            panic!("a bug in a public handler");
        })
        .await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(header(&headers, &ACCESS_CONTROL_ALLOW_ORIGIN), ["*"]);
        assert_eq!(header(&headers, &CACHE_CONTROL), ["no-store"]);
        assert_eq!(
            body,
            br#"{"error":"internal_server_error","description":"Internal Server Error"}"#
        );
    }

    #[tokio::test]
    async fn an_error_built_with_caching_headers_loses_them() {
        // A handler that answered an error through the 200 helper by mistake:
        // the error still goes out uncached and without a validator.
        let (status, headers, _) = through_layers(|| {
            let mut response = caching::cacheable_json_bytes(b"{}".to_vec()).expect("a response");
            *response.status_mut() = StatusCode::NOT_FOUND;
            response
        })
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(header(&headers, &CACHE_CONTROL), ["no-store"]);
        assert_eq!(header(&headers, &ETAG), [] as [&str; 0]);
        assert_eq!(header(&headers, &ACCESS_CONTROL_ALLOW_ORIGIN), ["*"]);
    }

    #[tokio::test]
    async fn a_cacheable_answer_keeps_its_tag_and_gets_cors() {
        let (status, headers, body) =
            through_layers(|| caching::cacheable_json_bytes(b"[]".to_vec())).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(header(&headers, &CACHE_CONTROL), ["no-cache"]);
        assert_eq!(
            header(&headers, &ETAG),
            [crate::domain::etag::weak_etag(b"[]").as_str()]
        );
        assert_eq!(header(&headers, &VARY), ["accept-encoding"]);
        assert_eq!(header(&headers, &ACCESS_CONTROL_ALLOW_ORIGIN), ["*"]);
        assert_eq!(body, b"[]");
    }

    #[tokio::test]
    async fn a_success_keeps_its_headers_and_gets_cors() {
        let (status, headers, body) =
            through_layers(|| ([(CACHE_CONTROL, "no-cache")], "ok")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(header(&headers, &CACHE_CONTROL), ["no-cache"]);
        assert_eq!(
            header(&headers, &ACCESS_CONTROL_ALLOW_ORIGIN),
            [ALLOW_ORIGIN]
        );
        assert_eq!(body, b"ok");
    }

    #[test]
    fn panic_messages_are_read_from_both_payload_types() {
        let formatted: Box<dyn Any + Send> = Box::new(format!("id {}", 7));
        let literal: Box<dyn Any + Send> = Box::new("plain");
        let other: Box<dyn Any + Send> = Box::new(42_u8);
        assert_eq!(panic_message(formatted.as_ref()), "id 7");
        assert_eq!(panic_message(literal.as_ref()), "plain");
        assert_eq!(panic_message(other.as_ref()), "no error details");
    }

    #[test]
    fn every_route_is_written_in_full_under_the_public_api() {
        let routes = routes();
        assert_eq!(routes.prefix, None);
        for handler in &routes.handlers {
            assert_eq!(
                api_family(&handler.uri),
                Some(ApiFamily::V1),
                "{}",
                handler.uri
            );
            assert!(!handler.actions.is_empty(), "{}", handler.uri);
        }
        assert!(
            routes
                .handlers
                .iter()
                .any(|handler| handler.uri == openapi::DOCUMENT_ROUTE
                    && handler.actions == [Method::GET])
        );
        assert!(
            routes
                .handlers
                .iter()
                .any(|handler| handler.uri == site_settings::ROUTE
                    && handler.actions == [Method::GET])
        );
        assert!(
            routes
                .handlers
                .iter()
                .any(|handler| handler.uri == canteen::ROUTE && handler.actions == [Method::GET])
        );
        assert!(
            routes
                .handlers
                .iter()
                .any(|handler| handler.uri == posts::ROUTE && handler.actions == [Method::GET])
        );
        assert_eq!(METHODS, [Method::GET, Method::HEAD]);
    }
}
