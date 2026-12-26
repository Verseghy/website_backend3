//! A running backend3 for the smoke suite's tests: the real application with
//! the fixtures of public-api.md §17.1, on a loopback port, and between it
//! and the suite a place that can break one thing.

use std::{net::SocketAddr, sync::Arc, time::Duration};

use axum::{
    Router, ServiceExt,
    body::{Body, to_bytes},
    extract::Request,
    http::header::CONTENT_LENGTH,
    middleware::{Next, from_fn},
    response::Response,
};
use backend3::{
    app::{clock, trim_trailing_slash},
    domain::{
        base_url::BaseUrl,
        import_mysql::pages::SITE_LINKED_SLUGS,
        smoke::{contract::Contract, options::ServerAddress, report::RunReport},
    },
    models::pages,
    settings::Settings,
    tasks::smoke_public_api::{
        client::{ApiClient, Limits},
        suite,
        tls::public_roots,
    },
};
use futures_util::{FutureExt as _, future::BoxFuture};
use loco_rs::app::AppContext;
use sea_orm::{ActiveModelTrait as _, ActiveValue::Set};
use serde_json::Value;
use tokio::{net::TcpListener, sync::oneshot};

use crate::support::{
    fixtures::{self, pages::HARD_CODED_SLUG},
    public_samples::suite_now,
    time_limit, with_app_at,
};

/// What breaks one thing: it gets the path with the query of a request, and
/// backend3's answer, and gives the answer that the suite sees.
pub(super) type Fault = Arc<dyn Fn(String, Response) -> BoxFuture<'static, Response> + Send + Sync>;

/// A fault in whole answers.
pub(super) fn answers<F, Fut>(change: F) -> Fault
where
    F: Fn(String, Response) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Response> + Send + 'static,
{
    Arc::new(move |path, response| change(path, response).boxed())
}

/// A fault in the JSON of the good answers. Their headers stay as they are.
///
/// - `change`: gets the path with the query, and the body to change.
pub(super) fn bodies(change: impl Fn(&str, &mut Value) + Send + Sync + 'static) -> Fault {
    let change = Arc::new(change);
    answers(move |path, response| {
        let change = Arc::clone(&change);
        async move {
            if response.status() != 200 || !path.starts_with("/api/v1/") {
                return response;
            }
            with_body(response, |body| change(&path, body)).await
        }
    })
}

/// `response` with `change` made in its JSON body. Its status and its headers
/// stay as they are.
pub(super) async fn with_body(response: Response, change: impl FnOnce(&mut Value)) -> Response {
    let (mut head, body) = response.into_parts();
    let bytes = to_bytes(body, usize::MAX).await.expect("a whole body");
    let mut value: Value = serde_json::from_slice(&bytes).expect("a JSON body");
    change(&mut value);
    head.headers.remove(CONTENT_LENGTH);
    Response::from_parts(head, Body::from(value.to_string()))
}

/// No fault.
pub(super) fn nothing() -> Fault {
    answers(|_, response| async move { response })
}

/// Limits for a server on this machine: no pause, and waits that a test can
/// afford.
pub(super) fn limits() -> Limits {
    Limits {
        pause: Duration::ZERO,
        request: time_limit(Duration::from_secs(20)),
        run: time_limit(Duration::from_mins(10)),
        busy_wait: Duration::ZERO,
        busy_wait_most: Duration::ZERO,
        ..Limits::TASK
    }
}

/// `router` with `fault` in front of it.
pub(super) fn behind(router: Router, fault: Fault) -> Router {
    router.layer(from_fn(move |request: Request, next: Next| {
        let fault = Arc::clone(&fault);
        async move {
            let path = request
                .uri()
                .path_and_query()
                .map_or_else(String::new, ToString::to_string);
            fault(path, next.run(request).await).await
        }
    }))
}

/// Serves `router` as `App::serve` does on a free loopback port while
/// `client` runs with its address, then stops the server and gives what
/// `client` gave.
///
/// The server and the client run in this task with `tokio::join!`, never
/// `tokio::spawn`, which `clippy.toml` bans everywhere.
pub(crate) async fn while_serving<F, Fut, T>(router: Router, client: F) -> T
where
    F: FnOnce(String) -> Fut,
    Fut: Future<Output = T>,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = format!("http://{}", listener.local_addr().expect("an address"));
    let (stop, stopped) = oneshot::channel::<()>();
    let service = ServiceExt::<Request>::into_make_service_with_connect_info::<SocketAddr>(
        trim_trailing_slash(router),
    );
    let server = axum::serve(listener, service).with_graceful_shutdown(async {
        let _ = stopped.await;
    });
    let client = async move {
        let value = client(address).await;
        let _ = stop.send(());
        value
    };
    let (outcome, value) = tokio::join!(server.into_future(), client);
    outcome.expect("the server stops cleanly");
    value
}

/// Writes a whole site: every fixture, and the pages with the site's fixed
/// slugs that no fixture has.
pub(crate) async fn load_site(ctx: &AppContext) {
    fixtures::load(&ctx.db, &fixtures::fixture_names()).await;
    for (place, slug) in (0..).zip(SITE_LINKED_SLUGS) {
        if slug != HARD_CODED_SLUG {
            let page = pages::ActiveModel {
                id: Set(900 + place),
                title: Set(format!("Kötött oldal {place}")),
                slug: Set(slug.to_owned()),
                published: Set(true),
                ..Default::default()
            };
            page.insert(&ctx.db).await.expect("a page");
        }
    }
}

/// This binary's own document, as the task gets it.
pub(super) fn own_contract() -> Contract {
    let text = backend3::controllers::v1::openapi::document_json().expect("the document");
    Contract::parse(&text).expect("a document that can judge")
}

/// `settings.media.public_base_url` of the test configuration.
pub(super) fn media_base(ctx: &AppContext) -> BaseUrl {
    Settings::from_section(ctx.config.settings.as_ref())
        .expect("the test settings")
        .media
        .public_base_url
}

/// Runs the whole suite against the server at `address`.
///
/// - `ctx`: the test's context, for the clock and the media base.
/// - `address`: the server's.
/// - `contract`: what the answers are held to.
/// - `limits`: how much the run may ask and wait.
pub(super) async fn check(
    ctx: &AppContext,
    address: &str,
    contract: &Contract,
    limits: Limits,
) -> RunReport {
    let server = ServerAddress::parse(address).expect("a server address");
    let client = ApiClient::new(server, public_roots(), limits).expect("a client");
    let clock = clock(ctx).expect("a clock");
    suite::run(client, contract, &media_base(ctx), &*clock, limits).await
}

/// Runs the whole suite against a whole site with `fault` in front of it.
pub(super) async fn run_against(fault: Fault, limits: Limits) -> RunReport {
    with_app_at(suite_now(), |router, ctx, _clock| async move {
        load_site(&ctx).await;
        while_serving(behind(router, fault), |address| async move {
            check(&ctx, &address, &own_contract(), limits).await
        })
        .await
    })
    .await
}
