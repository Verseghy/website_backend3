//! Loco's `logger` middleware with one exception: the address of a request
//! is logged without a query that holds a preview token or what a person
//! searched for.
//!
//! The middleware opens a span around each request, whose field `http.uri` is
//! the whole URI, the query included (loco-rs 1.4.0
//! `src/controller/middleware/logger.rs`), and the JSON format writes the
//! open spans on every event. At the `info` level of production a request
//! that goes well logs nothing inside that span, but a warning about a stored
//! value, a `503` and a `500` do: the framework logs every answer of 500 or
//! above there ("response failed"). Two things stay out of it:
//!
//! - **A preview's token** (`GET /api/v1/posts/{id}?token=`, public-api.md
//!   §7.3) is a secret, because whoever holds it reads the draft, and no
//!   token reaches a log (ADR 0023 §9).
//! - **What a person types into a search box**, public or in the admin, is
//!   that person's own text, perhaps somebody's name (ADR 0141). A fault that
//!   only one search causes is found with the help of who searched.
//!
//! Loco's middleware takes no setting but `enable` and builds the span from
//! the request it is given, so `App::middlewares` puts [`Logger`] in its
//! place, which gives it another address and changes nothing else:
//!
//! 1. Outside Loco's layers, such a request gets the address
//!    `{path}?token=redacted` or `{path}?redacted`, and keeps the one it was
//!    sent with as an extension.
//! 2. Inside them, before every other middleware and the handler, it gets the
//!    sent address back. axum has matched the route by then, and
//!    `controllers::request_log` logs the route's template, so nothing outside
//!    needs it.
//!
//! **A search is found by its route**, the one that axum matched, and its
//! query is hidden whole, whatever is in it (`hides_whole_query`). So no
//! spelling of the parameter (percent-encoded, repeated, in capitals, behind
//! a `;`) and none of the path that is still answered as a search (a trailing
//! slash) brings the words into the log. The path stays, which says which list
//! or search it was. These are the routes:
//!
//! - the public search (`GET /api/v1/posts/search?q=`, public-api.md §7.2);
//! - every route under `/api/admin`, not only the lists with a search box and
//!   the dish picker, whose parameter is `q`. So a new list is covered without
//!   a word here, and so is another parameter that carries what somebody
//!   typed, as the media library's `path` does with the name of a folder;
//! - the admin UI under `/admin`: ra-core keeps the search of a list in the
//!   address of its screen (`?filter=`), which a browser asks the server for
//!   on a reload or from a bookmark. `admin_ui::ADMIN_SECURITY_HEADERS` keeps
//!   that address out of the `Referer` that other servers get.
//!
//! The page, the sort and the filters of an admin list are hidden with its
//! search, although they could help to find a fault that only one page causes.
//! To keep them, the query would have to be read and written again for the
//! log, and every spelling that this missed would show the words. A stored row
//! that is wrong is found without them: its warning names the row's id.
//!
//! **A token is found by its name**, on every other path. It is what the
//! handler takes for one: the query is read by the same
//! `domain::v1_params::Query`, so a name that is percent-encoded (`%74oken=`)
//! counts too. The log still says that the request asked for a preview, and
//! for which post. The other parameters of such a request are left out as
//! well, because there is no reason to rebuild a query for the log.
//!
//! Every other request keeps its address in the span. The other parameters of
//! the public API are ids, days, cursors, numbers, a flag and the slug of a
//! page, which say nothing about the visitor. An address that no route matches
//! keeps its query too, but for a token, also when it looks like a search: its
//! `404` logs nothing inside the span but the framework's lines at `debug`,
//! which production does not write. A `405` comes from the route, so its query
//! is hidden like that of the route's other answers.

use axum::{
    Router as AxumRouter,
    extract::{MatchedPath, Request},
    http::{Uri, uri::PathAndQuery},
    middleware::map_request,
};
use loco_rs::{
    Result,
    app::AppContext,
    controller::middleware::{
        Config as MiddlewaresConfig, MiddlewareLayer,
        logger::{self, Config as LoggerConfig, Middleware as LocoLogger},
    },
    environment::Environment,
};

use super::{admin_ui, v1::posts::SEARCH_ROUTE};
use crate::domain::{
    api_path::{ApiFamily, api_family},
    v1_params::{Query, TOKEN_PARAM},
};

/// The query that the log shows instead of one with a token.
const TOKEN_QUERY: &str = "token=redacted";

/// The query that the log shows instead of one that is hidden whole. It names
/// no parameter, because the request may have been sent without the search's.
const HIDDEN_QUERY: &str = "redacted";

/// Loco's `logger` middleware, which never sees a preview token or what a
/// person searched for (the module documentation). It has the same name,
/// setting and place in the stack.
#[derive(Debug)]
pub struct Logger(LocoLogger);

impl Logger {
    /// Reads the switch that Loco's own middleware reads.
    ///
    /// - `middlewares`: the `server.middlewares` section. Without a `logger`
    ///   key the middleware is on, as in Loco (loco-rs 1.4.0
    ///   `default_middleware_stack`).
    /// - `environment`: the environment that the span names.
    #[must_use]
    pub fn new(middlewares: &MiddlewaresConfig, environment: &Environment) -> Self {
        let config = middlewares
            .logger
            .clone()
            .unwrap_or(LoggerConfig { enable: true });
        Self(logger::new(&config, environment))
    }
}

impl MiddlewareLayer for Logger {
    fn name(&self) -> &'static str {
        self.0.name()
    }

    fn is_enabled(&self) -> bool {
        self.0.is_enabled()
    }

    fn config(&self) -> serde_json::Result<serde_json::Value> {
        self.0.config()
    }

    fn apply(&self, app: AxumRouter<AppContext>) -> Result<AxumRouter<AppContext>> {
        // The layer added last is the outermost.
        let app = app.layer(map_request(restore_uri));
        Ok(self.0.apply(app)?.layer(map_request(hide_query)))
    }
}

/// The address that a request with a hidden query was sent to, a request
/// extension while Loco's layers run. It is private and has no `Debug`, so
/// nothing logs it by mistake. That does not take the query out of the
/// request: axum keeps the sent address in its own extension,
/// `axum::extract::OriginalUri`, from before the first layer runs, so no
/// middleware or handler may log that one.
#[derive(Clone)]
struct SentUri(Uri);

/// Gives a request whose query may not be logged the address that may be.
///
/// - `matched`: the route that axum matched, `None` for an unknown path.
/// - `request`: the request as the outer middlewares pass it on.
async fn hide_query(matched: Option<MatchedPath>, mut request: Request) -> Request {
    let route = matched.as_ref().map(MatchedPath::as_str);
    if let Some(logged) = uri_to_log(route, request.uri()) {
        let sent = std::mem::replace(request.uri_mut(), logged);
        request.extensions_mut().insert(SentUri(sent));
    }
    request
}

/// Gives a request that [`hide_query`] changed its own address back.
///
/// - `request`: the request as Loco's logger passes it on.
async fn restore_uri(mut request: Request) -> Request {
    if let Some(SentUri(sent)) = request.extensions_mut().remove::<SentUri>() {
        *request.uri_mut() = sent;
    }
    request
}

/// Whether the log shows nothing of a query that `route` is asked with,
/// because it can hold what a person searched for or typed: the public search,
/// every route of the admin API and every route of the admin UI. The module
/// documentation has the reasons.
///
/// - `route`: the template of the route that axum matched.
fn hides_whole_query(route: &str) -> bool {
    route == SEARCH_ROUTE
        || api_family(route) == Some(ApiFamily::Admin)
        || admin_ui::ROUTES.contains(&route)
}

/// The address to log for `uri` when it is not `uri` itself: the same one with
/// [`HIDDEN_QUERY`] as its query where [`hides_whole_query`] says so, and with
/// [`TOKEN_QUERY`] for any other request with a token. `None` when the address
/// is logged as it is.
///
/// - `route`: the template of the route that axum matched, if any.
/// - `uri`: the address that the request was sent to.
fn uri_to_log(route: Option<&str>, uri: &Uri) -> Option<Uri> {
    let sent = uri.query()?;
    let query = if route.is_some_and(hides_whole_query) {
        // Whatever the query holds, a token included.
        HIDDEN_QUERY
    } else {
        Query::parse(Some(sent)).first(TOKEN_PARAM)?;
        TOKEN_QUERY
    };
    let mut parts = uri.clone().into_parts();
    let logged = PathAndQuery::try_from(format!("{}?{query}", uri.path()))
        .ok()
        .and_then(|path_and_query| {
            parts.path_and_query = Some(path_and_query);
            Uri::from_parts(parts).ok()
        });
    // The path was read from a URI, so it always makes one again. If it ever
    // did not, the log would show `/` and never the query.
    Some(logged.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use proptest::prelude::*;
    use url::form_urlencoded;

    use super::*;

    fn uri(text: &str) -> Uri {
        text.parse().expect("a URI")
    }

    #[test]
    fn the_switch_and_the_name_are_locos() {
        let by_default = Logger::new(&MiddlewaresConfig::default(), &Environment::Test);
        assert!(by_default.is_enabled());
        for enable in [true, false] {
            let layer = Logger::new(
                &MiddlewaresConfig {
                    logger: Some(LoggerConfig { enable }),
                    ..MiddlewaresConfig::default()
                },
                &Environment::Test,
            );
            assert_eq!(layer.name(), "logger");
            assert_eq!(layer.is_enabled(), enable);
            assert_eq!(
                layer.config().expect("JSON"),
                logger::new(&LoggerConfig { enable }, &Environment::Test)
                    .config()
                    .expect("JSON")
            );
        }
    }

    #[test]
    fn a_query_with_a_token_is_replaced_and_any_other_address_is_kept() {
        for (sent, logged) in [
            (
                "/api/v1/posts/612?token=Titkos",
                "/api/v1/posts/612?token=redacted",
            ),
            // The parameters around it, and a repeated one.
            ("/a?x=1&token=Titkos&y=2", "/a?token=redacted"),
            ("/a?token=&token=Titkos", "/a?token=redacted"),
            // Every spelling that the handler reads as a token.
            ("/a?%74oken=Titkos", "/a?token=redacted"),
            ("/a?token", "/a?token=redacted"),
            // On every path, the encoded one kept as it is, and in the
            // absolute form that a proxy or HTTP/2 sends.
            ("/posts/%C3%A1?token=Titkos", "/posts/%C3%A1?token=redacted"),
            (
                "https://example.org/a?token=Titkos",
                "https://example.org/a?token=redacted",
            ),
        ] {
            for route in [None, Some("/api/v1/posts/{id}")] {
                assert_eq!(uri_to_log(route, &uri(sent)), Some(uri(logged)), "{sent}");
            }
        }
        for kept in [
            "/api/v1/posts/612",
            "/api/v1/posts/612?",
            "/api/v1/posts?before=2026-05-04%23612&limit=5",
            // The handler reads none of these as a token either.
            "/a?Token=x&tokens=y&q=token=z",
            "*",
        ] {
            for route in [None, Some("/api/v1/posts")] {
                assert_eq!(uri_to_log(route, &uri(kept)), None, "{kept}");
            }
        }
    }

    #[test]
    fn a_search_is_logged_without_its_query_in_every_spelling() {
        let logged = |sent: &str| uri_to_log(Some(SEARCH_ROUTE), &uri(sent));
        let hidden = "/api/v1/posts/search?redacted";
        for query in [
            "q=Titkos",
            "limit=5&q=Titkos&before=2026-05-04%23612",
            // The name encoded, in capitals, repeated and missing, and a
            // separator that is none (public-api.md §2.1).
            "%71=Titkos",
            "Q=Titkos",
            "q=&q=Titkos",
            "Titkos",
            "limit=5;q=Titkos",
            // A token does not bring the rest back.
            "q=Titkos&token=Titkos",
            "",
        ] {
            let sent = format!("{SEARCH_ROUTE}?{query}");
            assert_eq!(logged(&sent), Some(uri(hidden)), "{sent}");
        }
        assert_eq!(
            logged("https://example.org/api/v1/posts/search?q=Titkos"),
            Some(uri("https://example.org/api/v1/posts/search?redacted"))
        );
        // The route decides, not the way the path is written.
        assert_eq!(
            logged("//api/v1/posts/search/?q=Titkos").map(|uri| uri.to_string()),
            Some("//api/v1/posts/search/?redacted".to_owned())
        );
        // Nothing to hide.
        assert_eq!(logged(SEARCH_ROUTE), None);
    }

    #[test]
    fn every_query_of_the_admin_is_hidden_whole() {
        for route in [
            "/api/admin/labels",
            "/api/admin/dishes/picker",
            "/api/admin/media",
            "/api/admin/posts/{id}",
            // The admin's own address holds the search of a list too.
            "/admin",
            "/admin/",
            "/admin/{*path}",
        ] {
            let logged = |query: &str| uri_to_log(Some(route), &uri(&format!("/x/?{query}")));
            for query in [
                "q=Titkos",
                "page=2&perPage=25&sort=name&order=ASC&q=Titkos&trashed=true",
                // The name encoded, in capitals, repeated and missing, and a
                // separator that is none.
                "%71=Titkos",
                "Q=Titkos",
                "q=&q=Titkos",
                "Titkos",
                "page=2;q=Titkos",
                // Another parameter, and a token beside it.
                "path=uploads%2FTitkos",
                "filter=%7B%22q%22%3A%22Titkos%22%7D",
                "q=Titkos&token=Titkos",
                "page=2",
                "",
            ] {
                assert_eq!(logged(query), Some(uri("/x/?redacted")), "{route}: {query}");
            }
            // Nothing to hide.
            assert_eq!(uri_to_log(Some(route), &uri("/x")), None, "{route}");
        }
        // The route decides: not a path that no route answers, nor a route
        // whose name only starts the same.
        let sent = uri("/api/admin/labels?q=Titkos");
        for route in [None, Some("/api/adminx"), Some("/administrators")] {
            assert_eq!(uri_to_log(route, &sent), None, "{route:?}");
        }
    }

    #[tokio::test]
    async fn the_sent_address_comes_back_and_leaves_no_copy() {
        for (sent, logged) in [
            ("/a?token=Titkos&x=1", "/a?token=redacted"),
            ("/a?x=1", "/a?x=1"),
        ] {
            let request = Request::builder()
                .uri(sent)
                .body(Body::empty())
                .expect("a request");
            let hidden = hide_query(None, request).await;
            assert_eq!(hidden.uri(), &uri(logged));
            let restored = restore_uri(hidden).await;
            assert_eq!(restored.uri(), &uri(sent));
            assert!(restored.extensions().get::<SentUri>().is_none());
        }
    }

    proptest! {
        /// Whatever the query holds, the logged address has a token only as
        /// the fixed text, and the path stays.
        #[test]
        fn no_token_is_ever_in_the_logged_address(
            before in proptest::collection::vec(("[a-z]{1,5}", any::<String>()), 0..3),
            token in "[A-Za-z0-9 +%&=]{12,40}",
            after in proptest::collection::vec(("[a-z]{1,5}", any::<String>()), 0..3),
        ) {
            let query: String = form_urlencoded::Serializer::new(String::new())
                .extend_pairs(&before)
                .append_pair(TOKEN_PARAM, &token)
                .extend_pairs(&after)
                .finish();
            let sent = uri(&format!("/api/v1/posts/7?{query}"));
            let logged = uri_to_log(None, &sent).expect("a token");
            prop_assert_eq!(logged.path(), "/api/v1/posts/7");
            prop_assert_eq!(logged.query(), Some(TOKEN_QUERY));
        }

        /// Whatever a search is sent with, public or in the admin, its
        /// logged address is one text.
        #[test]
        fn no_term_is_ever_in_the_logged_address(
            pairs in proptest::collection::vec((any::<String>(), any::<String>()), 0..4),
            raw in "[!$-;=?-~]{0,40}",
        ) {
            let encoded: String = form_urlencoded::Serializer::new(String::new())
                .extend_pairs(&pairs)
                .finish();
            for query in [encoded, raw] {
                for route in [SEARCH_ROUTE, "/api/admin/labels", "/admin/{*path}"] {
                    let sent = uri(&format!("/x?{query}"));
                    let logged = uri_to_log(Some(route), &sent).expect("a query");
                    prop_assert_eq!(logged.to_string(), format!("/x?{HIDDEN_QUERY}"));
                }
            }
        }
    }
}
