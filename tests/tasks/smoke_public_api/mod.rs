//! Tests of the `smoke_public_api` task (cutover.md §5.2, §7 G8;
//! data-migration.md §10 V14).
//!
//! The suite runs against the real application with the fixtures of
//! public-api.md §17.1, over a real socket. It passes there. Then one thing
//! is broken between the two at a time, and the run must fail, name the
//! check whose thing it is and no other, and still have run the others:
//! a smoke suite that has never been seen to fail says nothing when it
//! passes.
//!
//! Here each check is broken once. A check that holds several rules has a test
//! for each of the others in [`rules`]. The pure rules have their unit tests
//! in `domain::smoke`, the pace of the requests its tests in [`pace`], the
//! connections over TLS theirs in [`tls`], and the built binary's output and
//! exit code theirs in `tests/cli/smoke_public_api.rs`.

mod pace;
mod rules;
pub(crate) mod site;
mod tls;

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

use axum::{
    Router,
    body::{Body, Bytes},
    http::{
        StatusCode,
        header::{CACHE_CONTROL, CONTENT_TYPE, ETAG, LOCATION, RETRY_AFTER, SET_COOKIE},
    },
    response::{IntoResponse as _, Response},
};
use backend3::{
    app::App,
    controllers::v1::openapi::{DOCUMENT_ROUTE, document_json},
    domain::smoke::{
        TASK_NAME,
        checks::Check,
        content::{FILE_MEMBERS, HTML_MEMBER},
        contract::Contract,
        posts::PAGE_SIZE,
        report::{Outcome, PASSED, RunReport, SKIPPED},
        route::{Endpoint, Route},
    },
    tasks::smoke_public_api::client::{Limits, MOST_SILENT},
};
use futures_util::stream;
use loco_rs::{boot::run_task, task::Vars};
use serde_json::{Value, json};

use site::{
    Fault, answers, behind, bodies, check, limits, load_site, nothing, own_contract, run_against,
    while_serving,
};

use crate::support::{
    ScratchDir, hold_task_lock, public_routes, public_samples::suite_now, with_app, with_app_at,
};

/// The checks of `report` that ended in `outcome`.
fn ended(report: &RunReport, outcome: Outcome) -> Vec<Check> {
    Check::ALL
        .into_iter()
        .filter(|check| report.ledger.outcome(*check) == outcome)
        .collect()
}

/// Asserts that `report` fails `failed` and no other check, and that every
/// other check but those of `not_run` ran and passed.
fn assert_only(report: &RunReport, failed: Check, not_run: &[Check], words: &str) {
    let text = report.to_text();
    assert_eq!(ended(report, Outcome::Failed), [failed], "{text}");
    assert_eq!(ended(report, Outcome::NotRun), not_run, "{text}");
    assert!(text.contains(words), "{words}\n{text}");
    assert!(!report.passed() && !text.contains(PASSED), "{text}");
}

/// Runs the suite against a whole site with `fault` in front of it, and
/// asserts that it fails `failed`, with a line that has `words`, and nothing
/// else.
async fn breaks(fault: Fault, failed: Check, words: &str) {
    breaks_and_leaves_out(fault, failed, &[], words).await;
}

/// [`breaks`], when the checks `not_run` need what is broken.
async fn breaks_and_leaves_out(fault: Fault, failed: Check, not_run: &[Check], words: &str) {
    let report = run_against(fault, limits()).await;
    assert_only(&report, failed, not_run, words);
}

/// The path of `path` without its query.
fn route_of(path: &str) -> &str {
    path.split('?').next().unwrap_or(path)
}

/// Whether `path` asks for the home list, all of it.
fn is_home_list(path: &str) -> bool {
    route_of(path) == "/api/v1/posts" && !path.contains("featured")
}

/// The items of a post list.
fn items(list: &mut Value) -> &mut Vec<Value> {
    list["items"].as_array_mut().expect("a post list")
}

#[tokio::test]
async fn a_whole_site_passes_every_check() {
    let report = run_against(nothing(), limits()).await;
    let text = report.to_text();
    assert!(report.passed(), "{text}");
    assert_eq!(ended(&report, Outcome::Passed), Check::ALL, "{text}");
    // It has seen the site: more posts than one page holds, so the paging
    // was followed, and something in every check that counts.
    let json: Value = serde_json::from_str(&report.to_json()).expect("JSON");
    let counts: BTreeMap<&str, &Value> = json["checks"]
        .as_array()
        .expect("checks")
        .iter()
        .map(|check| (check["name"].as_str().expect("a name"), &check["counts"]))
        .collect();
    assert!(
        counts["home_paging"]["posts"].as_u64() > Some(u64::from(PAGE_SIZE)),
        "{text}"
    );
    assert_eq!(counts["home_paging"]["posts"], counts["archive"]["posts"]);
    assert_eq!(counts["home_paging"]["posts"], counts["posts"]["posts"]);
    for (check, what) in [
        ("home_paging", "featured posts"),
        ("authors", "records"),
        ("labels", "links to posts"),
        ("search", "posts found"),
        ("menu", "linked pages"),
        ("canteen", "days"),
        ("events", "events"),
        ("colleagues", "entries"),
        ("notices", "entries"),
        ("banners", "entries"),
        ("diaktoll", "entries"),
        ("media_addresses", "addresses"),
        ("html_bodies", "bodies"),
    ] {
        assert!(counts[check][what].as_u64() > Some(0), "{check}\n{text}");
    }
    // Every operation of the document, and the document itself.
    assert_eq!(counts["operations"]["operations asked for"], 19);
    assert_eq!(counts["caching"]["endpoints"], 20);
    assert_eq!(report.busy_retries, 0);
}

#[tokio::test]
async fn every_public_route_has_a_smoke_test_and_every_file_member_is_known() {
    with_app(|_router, ctx| async move {
        let known: BTreeSet<&str> = Route::ALL
            .iter()
            .map(|route| route.template())
            .chain([DOCUMENT_ROUTE])
            .collect();
        for route in public_routes(&ctx) {
            assert!(
                known.contains(route.as_str()),
                "no smoke test for GET {route}: add it to domain::smoke::route::Route, and the \
                 request to the check that it belongs to in tasks::smoke_public_api::suite"
            );
        }
    })
    .await;
    let contract = own_contract();
    let described: BTreeSet<&str> = contract.templates().iter().map(String::as_str).collect();
    let checked: BTreeSet<&str> = Route::ALL.iter().map(|route| route.template()).collect();
    assert_eq!(described, checked);
    assert_eq!(contract.other_operations(), &BTreeSet::new());
    assert_eq!(Endpoint::Document.template(), DOCUMENT_ROUTE);

    // Every member that the document calls an absolute URL or an HTML body is
    // looked at.
    let document: Value =
        serde_json::from_str(&document_json().expect("the document")).expect("JSON");
    let schemas = document["components"]["schemas"]
        .as_object()
        .expect("schemas");
    let described_as = |words: &str| -> BTreeSet<&str> {
        let mut members = BTreeSet::new();
        for schema in schemas.values() {
            for (name, property) in schema["properties"].as_object().into_iter().flatten() {
                let text = property["description"].as_str().unwrap_or_default();
                if text.replace('\n', " ").contains(words) {
                    members.insert(name.as_str());
                }
            }
        }
        members
    };
    assert_eq!(described_as("absolute URL"), BTreeSet::from(FILE_MEMBERS));
    assert_eq!(
        described_as("HTML that the server has sanitised"),
        BTreeSet::from([HTML_MEMBER])
    );
}

#[tokio::test]
async fn an_operation_without_a_smoke_test_fails_the_run() {
    with_app_at(suite_now(), |router, ctx, _clock| async move {
        load_site(&ctx).await;
        let mut document: Value =
            serde_json::from_str(&document_json().expect("the document")).expect("JSON");
        document["paths"]["/api/v1/something-new"] = document["paths"]["/api/v1/notices"].clone();
        let contract = Contract::parse(&document.to_string()).expect("a document");
        // The server is of the same new release.
        let fault = bodies(move |path, body| {
            if path == DOCUMENT_ROUTE {
                *body = document.clone();
            }
        });
        while_serving(behind(router, fault), |address| async move {
            let report = check(&ctx, &address, &contract, limits()).await;
            let words = "no smoke test for GET /api/v1/something-new";
            assert_only(&report, Check::Operations, &[], words);
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_server_that_is_not_ready_fails_readiness() {
    let fault = answers(|path, response| async move {
        if path == "/_readiness" {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
        response
    });
    breaks(fault, Check::Readiness, "answered 500 instead of 200").await;
}

#[tokio::test]
async fn another_contract_version_fails_with_both_versions() {
    let own = own_contract().version().to_owned();
    let fault = bodies(|path, body| {
        if path == DOCUMENT_ROUTE {
            body["info"]["version"] = json!("99.0.1");
        }
    });
    let words = format!("the server has contract version 99.0.1, this binary {own}");
    breaks(fault, Check::Contract, &words).await;
}

#[tokio::test]
async fn a_post_that_the_paging_loses_fails_the_paging() {
    let fault = bodies(|path, body| {
        if is_home_list(path) && !path.contains("before") {
            items(body).remove(3);
        }
    });
    let words = "a post of the archive is not in the list (post ";
    breaks(fault, Check::HomePaging, words).await;
}

#[tokio::test]
async fn a_post_that_the_paging_lists_twice_fails_the_paging() {
    let fault = bodies(|path, body| {
        if is_home_list(path) && path.contains("before") {
            let first = items(body)[0].clone();
            items(body).insert(1, first);
        }
    });
    breaks(fault, Check::HomePaging, "a post is listed twice (post ").await;
}

#[tokio::test]
async fn an_archive_that_loses_a_post_fails_the_archive() {
    // The first month of the index: its list is one short, and so is its
    // count, as if the query left the post out.
    let fault = bodies(|path, body| {
        let route = route_of(path);
        if route == "/api/v1/archive" {
            for month in body.as_array_mut().expect("months") {
                if month["count"].as_u64() > Some(1) {
                    month["count"] = json!(month["count"].as_u64().expect("a count") - 1);
                }
            }
        } else if route.starts_with("/api/v1/archive/") {
            let posts = body.as_array_mut().expect("posts");
            if posts.len() > 1 {
                posts.pop();
            }
        }
    });
    let words = "a post of the home list is in no month";
    breaks(fault, Check::Archive, words).await;
}

#[tokio::test]
async fn a_post_without_an_author_fails_the_posts() {
    let fault = bodies(|path, body| {
        if body.get("images").is_some() && route_of(path).starts_with("/api/v1/posts/") {
            body["author"] = Value::Null;
        }
    });
    breaks(
        fault,
        Check::Posts,
        "a published post has no author (posts ",
    )
    .await;
}

#[tokio::test]
async fn an_authors_list_without_one_of_the_posts_fails_the_authors() {
    let fault = bodies(|path, body| {
        if path.starts_with("/api/v1/authors/") && body.get("items").is_some() {
            items(body).truncate(1);
            body["pageInfo"]["hasPreviousPage"] = json!(false);
        }
    });
    let words = "a post names the record, but is not in the record's list";
    breaks(fault, Check::Authors, words).await;
}

#[tokio::test]
async fn a_label_that_does_not_answer_fails_the_labels() {
    let fault = answers(|path, response| async move {
        let route = route_of(&path);
        if route.starts_with("/api/v1/labels/")
            && !route.ends_with("/posts")
            && response.status() == 200
        {
            return error(StatusCode::NOT_FOUND, "not_found");
        }
        response
    });
    let words = "GET /api/v1/labels/{id}: answered 404 instead of 200";
    breaks_and_leaves_out(fault, Check::Labels, &[Check::Caching], words).await;
}

#[tokio::test]
async fn a_search_that_finds_nothing_fails_the_search() {
    let fault = bodies(|path, body| {
        if path.starts_with("/api/v1/posts/search") {
            *body = json!({
                "items": [], "pageInfo": { "endCursor": null, "hasPreviousPage": false },
            });
        }
    });
    let words = "a search for a word of its title does not find a post";
    breaks(fault, Check::Search, words).await;
}

#[tokio::test]
async fn a_missing_page_of_the_templates_fails_the_site_pages() {
    let fault = answers(|path, response| async move {
        if path == "/api/v1/pages/hatartalanul" {
            return error(StatusCode::NOT_FOUND, "not_found");
        }
        response
    });
    let words = "the page `hatartalanul`, which the site's templates link to";
    breaks(fault, Check::SitePages, words).await;
}

#[tokio::test]
async fn a_menu_item_of_a_hidden_page_fails_the_menu() {
    let fault = bodies(|path, body| {
        if path == "/api/v1/menu" {
            let link = body
                .as_array_mut()
                .expect("items")
                .iter_mut()
                .find(|item| item["type"] == "page_link")
                .expect("a page link");
            link["slug"] = json!(crate::support::fixtures::pages::HIDDEN_SLUG);
        }
    });
    let words = "the page that a menu item links to does not answer 200 (number ";
    breaks(fault, Check::Menu, words).await;
}

#[tokio::test]
async fn two_canteen_days_of_one_date_fail_the_canteen() {
    let fault = bodies(|path, body| {
        if path.starts_with("/api/v1/canteen/20") {
            let days = body.as_array_mut().expect("days");
            if let Some(day) = days.first().cloned() {
                days.insert(0, day);
            }
        }
    });
    let words = "a week has two days of one date (number ";
    breaks(fault, Check::Canteen, words).await;
}

#[tokio::test]
async fn an_event_of_another_month_fails_the_events() {
    let fault = bodies(|path, body| {
        if path == "/api/v1/events/2026/9" {
            body[0]["dateFrom"] = json!("2027-01-01 08:00:00");
            body[0]["dateTo"] = json!("2027-01-01 09:00:00");
        }
    });
    let words = "an event is outside the month that was asked for (number ";
    breaks(fault, Check::Events, words).await;
}

#[tokio::test]
async fn a_body_that_breaks_its_schema_fails_the_check_of_the_route_alone() {
    for (path, check, member) in [
        ("/api/v1/colleagues", Check::Colleagues, "name"),
        ("/api/v1/notices", Check::Notices, "message"),
        ("/api/v1/banners", Check::Banners, "link"),
        ("/api/v1/diaktoll", Check::Diaktoll, "title"),
    ] {
        let fault = bodies(move |asked, body| {
            if asked == path {
                body[0][member] = json!(["titkos"]);
            }
        });
        let report = run_against(fault, limits()).await;
        let words = format!("GET {path}: the body of the 200 breaks the document's schema at ");
        assert_only(&report, check, &[], &words);
        assert!(!report.to_text().contains("titkos"));
    }
}

#[tokio::test]
async fn a_redirect_is_not_followed_and_fails_its_check() {
    let fault = answers(|path, response| async move {
        if path == "/api/v1/settings" {
            let mut moved = StatusCode::FOUND.into_response();
            let there = "/api/v1/notices".parse().expect("a header value");
            moved.headers_mut().insert(LOCATION, there);
            return moved;
        }
        response
    });
    let words = "GET /api/v1/settings: answered 302, a redirect";
    breaks_and_leaves_out(fault, Check::Settings, &[Check::Caching], words).await;
}

#[tokio::test]
async fn an_address_of_another_media_server_fails_the_media_addresses() {
    let fault = bodies(|path, body| {
        if path == "/api/v1/banners" {
            body[0]["image"] = json!("https://media.example.org/storage/uploads/a/b.png");
        }
    });
    let words = "GET /api/v1/banners: an address of a file does not start with `media_base_url`";
    breaks(fault, Check::MediaAddresses, words).await;
}

#[tokio::test]
async fn a_script_in_a_body_fails_the_html_bodies() {
    let fault = bodies(|path, body| {
        if path == "/api/v1/pages/beiskolazas" {
            body["content"] = json!("<p>titkos</p><script>titkos()</script>");
        }
    });
    let report = run_against(fault, limits()).await;
    let words = "GET /api/v1/pages/{slug}: a body has a `script` element";
    assert_only(&report, Check::HtmlBodies, &[], words);
    assert!(!report.to_text().contains("titkos"));
}

#[tokio::test]
async fn a_missing_etag_fails_the_caching() {
    let fault = answers(|path, mut response| async move {
        if path == "/api/v1/menu" {
            response.headers_mut().remove(ETAG);
        }
        response
    });
    let words = "GET /api/v1/menu: it has not exactly one weak `ETag`";
    breaks(fault, Check::Caching, words).await;
}

#[tokio::test]
async fn an_error_that_may_be_cached_fails_the_errors() {
    let fault = answers(|path, mut response| async move {
        if path == "/api/v1/events/2026/13" {
            response.headers_mut().remove(CACHE_CONTROL);
        }
        response
    });
    let words =
        "GET /api/v1/events/{year}/{month}: it has not exactly one `Cache-Control: no-store`";
    breaks(fault, Check::Errors, words).await;
}

/// An error of the public API, as backend3 sends it but for its headers.
fn error(status: StatusCode, code: &str) -> Response {
    let body = json!({ "error": code, "description": "x" });
    (status, axum::Json(body)).into_response()
}

#[tokio::test]
async fn every_kind_of_unreadable_answer_fails_its_check_with_words_of_its_own() {
    /// Puts `answer` in the place of the settings.
    fn settings(answer: fn() -> Response) -> Fault {
        answers(move |path, response| async move {
            if path == "/api/v1/settings" {
                answer()
            } else {
                response
            }
        })
    }
    /// A `200` of this type and body.
    fn of_type(content_type: &'static str, body: Body) -> Response {
        ([(CONTENT_TYPE, content_type)], body).into_response()
    }
    for (answer, words) in [
        (
            (|| of_type("application/json", Body::from("titkos"))) as fn() -> Response,
            "the body is not JSON",
        ),
        (
            || of_type("text/html", Body::from("<html>titkos</html>")),
            "the answer is not declared as `application/json`",
        ),
        (
            || of_type("application/json", Body::from(vec![b' '; 2 * 1024 * 1024])),
            "the answer is larger than the suite reads",
        ),
        (
            || {
                let broken = stream::iter([
                    Ok(Bytes::from_static(b"{\"titkos\":")),
                    Err(std::io::Error::other("cut off")),
                ]);
                of_type("application/json", Body::from_stream(broken))
            },
            "the connection was lost before the whole answer came",
        ),
        (
            || StatusCode::IM_A_TEAPOT.into_response(),
            "answered 418 instead of 200",
        ),
    ] {
        let limits = Limits {
            body_bytes: 1024 * 1024,
            ..limits()
        };
        let report = run_against(settings(answer), limits).await;
        assert_only(&report, Check::Settings, &[Check::Caching], words);
        assert!(!report.to_text().contains("titkos"));
    }
}

#[tokio::test]
async fn a_slow_answer_fails_its_check_and_the_run_goes_on() {
    let fault = answers(|path, response| async move {
        if path == "/api/v1/notices" {
            tokio::time::sleep(Duration::from_hours(1)).await;
        }
        response
    });
    let limits = Limits {
        request: limits().request / 4,
        ..limits()
    };
    let report = run_against(fault, limits).await;
    let words = "GET /api/v1/notices: no whole answer in the time";
    assert_only(&report, Check::Notices, &[Check::Caching], words);
}

/// A fault that answers `503 server_busy` for the settings, the first
/// `times` times.
fn busy(times: u32) -> Fault {
    let asked = Arc::new(AtomicU32::new(0));
    answers(move |path, response| {
        let asked = Arc::clone(&asked);
        async move {
            if path == "/api/v1/settings" && asked.fetch_add(1, Ordering::Relaxed) < times {
                let mut busy = error(StatusCode::SERVICE_UNAVAILABLE, "server_busy");
                let wait = "1".parse().expect("a header value");
                busy.headers_mut().insert(RETRY_AFTER, wait);
                return busy;
            }
            response
        }
    })
}

#[tokio::test]
async fn a_busy_server_is_asked_again_and_only_one_that_stays_busy_fails() {
    let report = run_against(busy(3), limits()).await;
    let text = report.to_text();
    assert!(report.passed(), "{text}");
    assert_eq!(report.busy_retries, 3);
    assert!(text.contains("3 of them repeated after a 503"), "{text}");

    let report = run_against(busy(u32::MAX), limits()).await;
    let words = "GET /api/v1/settings: answered 503 `server_busy` 4 times in a row";
    assert_only(&report, Check::Settings, &[Check::Caching], words);
    // A `503` of another kind is no reason to wait.
    let fault = answers(|path, response| async move {
        if path == "/api/v1/settings" {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        response
    });
    let report = run_against(fault, limits()).await;
    assert_only(
        &report,
        Check::Settings,
        &[Check::Caching],
        "answered 503 instead of 200",
    );
    assert_eq!(report.busy_retries, 0);
}

#[tokio::test]
async fn an_empty_site_is_no_pass() {
    with_app_at(suite_now(), |router, ctx, _clock| async move {
        while_serving(router, |address| async move {
            let report = check(&ctx, &address, &own_contract(), limits()).await;
            let text = report.to_text();
            assert!(!report.passed(), "{text}");
            // The pages of the templates are missing, and that is wrong. The
            // rest has nothing to look at, and says so.
            assert_eq!(
                ended(&report, Outcome::Failed),
                [Check::SitePages],
                "{text}"
            );
            assert!(text.contains("not looked at: the site has no published post"));
            for check in [
                Check::HomePaging,
                Check::Archive,
                Check::Posts,
                Check::Authors,
                Check::Labels,
                Check::Search,
                Check::Menu,
                Check::Canteen,
                Check::Events,
                Check::MediaAddresses,
            ] {
                assert_eq!(report.ledger.outcome(check), Outcome::NotRun, "{text}");
            }
            // An empty list of these is what most days have.
            assert_eq!(report.ledger.outcome(Check::Notices), Outcome::Passed);
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_server_that_is_gone_or_hangs_ends_the_run_soon_with_a_reason() {
    with_app_at(suite_now(), |_router, ctx, _clock| async move {
        // Nobody listens: the port was free a moment ago.
        let gone = while_serving(Router::new(), |address| async move { address }).await;
        let report = check(&ctx, &gone, &own_contract(), limits()).await;
        assert_eq!(report.requests, 1);
        assert_eq!(ended(&report, Outcome::Failed), [Check::Readiness]);
        assert_eq!(ended(&report, Outcome::NotRun).len(), Check::ALL.len() - 1);
        let text = report.to_text();
        assert!(text.contains("no connection to the server"), "{text}");
        assert!(text.contains("not looked at: the server could not be reached"));

        // Somebody listens and never answers.
        let hangs = answers(|_, _| std::future::pending());
        let short = Limits {
            request: Duration::from_millis(50),
            ..limits()
        };
        while_serving(behind(Router::new(), hangs), |address| async move {
            let report = check(&ctx, &address, &own_contract(), short).await;
            let text = report.to_text();
            assert_eq!(report.requests, u64::from(MOST_SILENT), "{text}");
            assert!(ended(&report, Outcome::Passed).is_empty(), "{text}");
            let words = "not looked at: the server had stopped giving usable answers";
            assert!(text.contains(words), "{text}");

            // The time for the whole run is over before the first request.
            let over = Limits {
                run: Duration::ZERO,
                ..limits()
            };
            let report = check(&ctx, &address, &own_contract(), over).await;
            assert_eq!(report.requests, 0);
            assert!(
                report
                    .to_text()
                    .contains("the time for the whole run was over")
            );
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn every_request_is_a_bare_get_to_the_public_api() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    let router = |router: Router| {
        router.layer(axum::middleware::from_fn(
            move |request: axum::extract::Request, next: axum::middleware::Next| {
                let log = Arc::clone(&log);
                async move {
                    let headers: BTreeSet<String> =
                        request.headers().keys().map(ToString::to_string).collect();
                    let path = request.uri().path().to_owned();
                    let line = (request.method().clone(), path, headers);
                    log.lock().expect("the log").push(line);
                    let mut response = next.run(request).await;
                    // A cookie that the suite must not send back.
                    let cookie = "session=titkos".parse().expect("a header value");
                    response.headers_mut().insert(SET_COOKIE, cookie);
                    response
                }
            },
        ))
    };
    with_app_at(suite_now(), |app, ctx, _clock| async move {
        load_site(&ctx).await;
        while_serving(router(app), |address| async move {
            let report = check(&ctx, &address, &own_contract(), limits()).await;
            assert!(report.passed(), "{}", report.to_text());
            let seen = seen.lock().expect("the log");
            assert_eq!(u64::try_from(seen.len()).ok(), Some(report.requests));
            for (method, path, headers) in seen.iter() {
                assert_eq!(method, "GET");
                assert!(
                    path == "/_readiness" || path.starts_with("/api/v1/"),
                    "{path}"
                );
                for name in headers {
                    assert!(
                        ["accept", "host", "if-none-match", "user-agent"].contains(&name.as_str()),
                        "{path}: {name}"
                    );
                }
            }
        })
        .await;
    })
    .await;
}

/// Every text of `value` that an output must not hold: each string of an
/// answer but the words of the API itself.
fn texts(value: &Value, found: &mut BTreeSet<String>) {
    match value {
        Value::Object(members) => {
            for (name, member) in members {
                if !["type", "priority", "template", "error"].contains(&name.as_str()) {
                    texts(member, found);
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| texts(item, found)),
        Value::String(text) if !text.trim().is_empty() => {
            found.insert(text.clone());
        }
        _ => {}
    }
}

#[tokio::test]
async fn no_text_of_an_answer_is_in_the_output_or_in_a_report_file() {
    let seen = Arc::new(Mutex::new(BTreeSet::new()));
    let log = Arc::clone(&seen);
    // Every answer is kept, and then broken in everything that a rule or a
    // schema looks at, so that as many problems as possible are said.
    let fault = bodies(move |path, body| {
        if path == DOCUMENT_ROUTE {
            body["info"]["version"] = json!("titkos");
            return;
        }
        texts(body, &mut log.lock().expect("the log"));
        break_all(body);
    });
    let report = run_against(fault, limits()).await;
    let failed = ended(&report, Outcome::Failed);
    assert!(failed.len() > 12, "{failed:?}\n{}", report.to_text());
    let seen = seen.lock().expect("the log");
    assert!(seen.len() > 100, "{seen:?}");
    let slugs = backend3::domain::import_mysql::pages::SITE_LINKED_SLUGS;
    for output in [report.to_text(), report.to_json(), report.to_markdown()] {
        assert!(!output.contains("titkos"), "{output}");
        for text in seen.iter() {
            // The slugs of the templates are the code's own.
            if !slugs.contains(&text.as_str()) {
                assert!(!holds(&output, text), "{text:?} in\n{output}");
            }
        }
    }
}

/// Whether `output` has `text` as words of its own: a one-letter title is in
/// every output, but only as a part of other words.
fn holds(output: &str, text: &str) -> bool {
    output.match_indices(text).any(|(start, _)| {
        let outside = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
        outside(output[..start].chars().next_back())
            && outside(output[start + text.len()..].chars().next())
    })
}

/// Breaks every rule that one answer can break, and keeps its texts.
fn break_all(value: &mut Value) {
    match value {
        Value::Object(members) => {
            for (name, member) in members.iter_mut() {
                match (name.as_str(), &*member) {
                    ("title" | "message" | "description", Value::String(text)) => {
                        *member = json!([text]);
                    }
                    ("content", Value::String(text)) => {
                        *member = json!(format!("{text}<script>{text}</script><img src=\"a\">"));
                    }
                    ("image" | "indexImage" | "coverImage" | "pdf", Value::String(text)) => {
                        *member = json!(format!("{text}/"));
                    }
                    ("slug", Value::String(text)) => *member = json!(format!("{text}-titkos")),
                    ("date" | "dateFrom", Value::String(_)) => *member = json!("1999-01-01"),
                    _ => break_all(member),
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(break_all),
        _ => {}
    }
}

#[tokio::test]
async fn the_task_refuses_its_arguments_before_it_asks_or_writes_anything() {
    with_app(|_router, ctx| async move {
        let scratch = ScratchDir::new("smoke-arguments");
        let used = scratch.path().join("used");
        std::fs::create_dir_all(used.join("a")).expect("a directory");
        let (used, new) = (
            used.to_str().expect("UTF-8").to_owned(),
            scratch
                .path()
                .join("new")
                .to_str()
                .expect("UTF-8")
                .to_owned(),
        );
        let base = ("base_url", "http://127.0.0.1:9");
        let media = ("media_base_url", "http://127.0.0.1:9/storage");
        for (arguments, words) in [
            (vec![], "`base_url` is missing"),
            (vec![base, media], "`report` is missing"),
            (
                vec![
                    ("base_url", "http://a:titkos@127.0.0.1"),
                    media,
                    ("report", &new),
                ],
                "`base_url` holds a user name or password",
            ),
            (
                vec![base, media, ("report", &new), ("cookie", "x")],
                "it takes no argument \"cookie\"",
            ),
            (vec![base, media, ("report", &used)], "which is not empty"),
        ] {
            let arguments = arguments
                .into_iter()
                .map(|(key, value)| (key.to_owned(), value.to_owned()))
                .collect();
            let vars = Vars::from_cli_args(arguments);
            let refusal = run_task::<App>(&ctx, Some(&TASK_NAME.to_owned()), &vars)
                .await
                .expect_err("refused")
                .to_string();
            assert!(refusal.contains(words), "{refusal}");
            assert!(refusal.contains("Nothing was requested."), "{refusal}");
            assert!(!refusal.contains("titkos"), "{refusal}");
        }
        assert!(!scratch.path().join("new").exists());
    })
    .await;
}

#[tokio::test]
async fn a_run_that_finds_the_lock_held_fails_and_asks_nothing() {
    with_app(|_router, ctx| async move {
        let scratch = ScratchDir::new("smoke-lock");
        let report = scratch.path().join("run");
        let holder = hold_task_lock(&ctx.db, TASK_NAME).await;
        let vars = Vars::from_cli_args(vec![
            ("base_url".to_owned(), "http://127.0.0.1:9".to_owned()),
            (
                "media_base_url".to_owned(),
                "http://127.0.0.1:9/storage".to_owned(),
            ),
            (
                "report".to_owned(),
                report.to_str().expect("UTF-8").to_owned(),
            ),
        ]);
        let task = Some(TASK_NAME.to_owned());
        let run = || run_task::<App>(&ctx, task.as_ref(), &vars);
        let refusal = run().await.expect_err("held").to_string();
        assert!(refusal.contains(SKIPPED.trim_end()), "{refusal}");
        assert!(!report.exists());

        // The lock is free again: the same call asks, finds nobody, and says
        // so in its report.
        holder.rollback().await.expect("released");
        let failure = run().await.expect_err("nobody listens").to_string();
        assert!(
            failure.contains("1 checks failed, 21 were not run"),
            "{failure}"
        );
        let summary = std::fs::read_to_string(report.join("summary.json")).expect("a report");
        let summary: Value = serde_json::from_str(&summary).expect("JSON");
        assert_eq!(summary["outcome"], "failed");
        assert!(report.join("summary.md").exists());
    })
    .await;
}
