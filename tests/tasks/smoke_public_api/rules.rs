//! The rules that a check holds beside the one that its test in [`super`]
//! breaks.
//!
//! The rules themselves are pure functions with unit tests of their own.
//! Those tests go on passing when the suite no longer asks for something, or
//! no longer calls the rule on the answer. So each rule is also broken here,
//! between the server and the suite, and the output must have its line.
//!
//! Faults of one check share a run when each is in another answer, so that
//! none hides another: the line of each is asserted.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

use axum::{
    Json,
    body::{Body, Bytes},
    http::{StatusCode, header::ETAG},
    response::{IntoResponse as _, Response},
};
use backend3::{controllers::v1::openapi::DOCUMENT_ROUTE, domain::smoke::checks::Check};
use futures_util::stream;
use serde_json::{Value, json};

use super::{
    assert_only, breaks, breaks_and_leaves_out, is_home_list, items, route_of,
    site::{Fault, answers, bodies, limits, run_against, with_body},
};

/// An id that no fixture has.
const UNKNOWN: i64 = 999_999;

/// Runs the suite against a whole site with `fault` in front of it, and
/// asserts that it fails `failed` and nothing else, with a line for each of
/// `words`.
async fn breaks_each(fault: Fault, failed: Check, words: &[&str]) {
    let report = run_against(fault, limits()).await;
    for words in words {
        assert_only(&report, failed, &[], words);
    }
}

/// Puts a copy of the first post of `list` in front of it, under an id that
/// no post has.
fn add_unknown_post(list: &mut Value) {
    let mut post = items(list)[0].clone();
    post["id"] = json!(UNKNOWN);
    items(list).insert(0, post);
}

#[tokio::test]
async fn another_document_under_the_same_version_fails_the_contract() {
    let fault = bodies(|path, body| {
        if path == DOCUMENT_ROUTE {
            body["info"]["title"] = json!("titkos");
        }
    });
    let words = "the server has the same contract version with another content";
    breaks(fault, Check::Contract, words).await;
}

#[tokio::test]
async fn a_featured_post_or_an_incomplete_one_in_the_home_list_fails_the_paging() {
    let fault = bodies(|path, body| {
        if route_of(path) == "/api/v1/posts" && path.contains("featured") {
            add_unknown_post(body);
        } else if is_home_list(path) && !path.contains("before") {
            items(body)[0]["indexImage"] = Value::Null;
        }
    });
    breaks_each(
        fault,
        Check::HomePaging,
        &[
            "a featured post is not in the list of all posts (post 999999)",
            "a published post has no index image (post ",
        ],
    )
    .await;
}

#[tokio::test]
async fn an_index_that_counts_a_post_too_many_fails_the_archive() {
    let fault = bodies(|path, body| {
        if path == "/api/v1/archive" {
            body[0]["count"] = json!(body[0]["count"].as_u64().expect("a count") + 1);
        }
    });
    breaks_each(
        fault,
        Check::Archive,
        &[
            "GET /api/v1/archive: the posts of all months of the index together: ",
            "a month lists another number of posts than the index",
        ],
    )
    .await;
}

#[tokio::test]
async fn an_index_that_is_out_of_order_fails_the_archive_and_leaves_out_what_needs_it() {
    let fault = bodies(|path, body| {
        if path == "/api/v1/archive" {
            body.as_array_mut().expect("months").reverse();
        }
    });
    let words = "the months of the index are not each once, the newest first";
    // No month is asked for, so nobody can tell whether the home list has
    // every post, and the operation has no good answer whose caching could be
    // looked at.
    let not_run = [Check::HomePaging, Check::Caching];
    breaks_and_leaves_out(fault, Check::Archive, &not_run, words).await;
}

#[tokio::test]
async fn a_post_that_differs_from_its_lists_fails_the_posts() {
    let asked = AtomicU32::new(0);
    let fault = bodies(move |path, body| {
        if body.get("images").is_none() || !route_of(path).starts_with("/api/v1/posts/") {
            return;
        }
        // Three posts, each with another fault.
        match asked.fetch_add(1, Ordering::Relaxed) {
            0 => body["date"] = json!("1999-01-01"),
            1 => body["author"]["id"] = json!(UNKNOWN),
            2 => body["id"] = json!(UNKNOWN),
            _ => {}
        }
    });
    breaks_each(
        fault,
        Check::Posts,
        &[
            "a post has another date than in the lists (post ",
            "a post has another author than in the lists (post ",
            "the answer is another post than the one asked for (post ",
        ],
    )
    .await;
}

#[tokio::test]
async fn another_record_or_a_foreign_post_in_its_list_fails_the_authors_and_the_labels() {
    for (records, check) in [
        ("/api/v1/authors/", Check::Authors),
        ("/api/v1/labels/", Check::Labels),
    ] {
        let fault = bodies(move |path, body| {
            if !path.starts_with(records) {
                return;
            }
            if body.get("items").is_none() {
                body["id"] = json!(UNKNOWN);
            } else if !path.contains("before") {
                add_unknown_post(body);
            }
        });
        breaks_each(
            fault,
            check,
            &[
                "the answer is another record than the one asked for",
                "a post is in the list of a record that it does not name (post 999999)",
            ],
        )
        .await;
    }
}

#[tokio::test]
async fn a_search_that_finds_nonsense_or_takes_a_term_that_is_too_long_fails_the_search() {
    // The newest answer with a post in it, for the search that must find none.
    let found = Arc::new(Mutex::new(Value::Null));
    let fault = answers(move |path, response| {
        let found = Arc::clone(&found);
        async move {
            if !path.starts_with("/api/v1/posts/search?q=") {
                return response;
            }
            if response.status() == StatusCode::BAD_REQUEST {
                return Json(json!({})).into_response();
            }
            // A `304` has no body.
            if response.status() != StatusCode::OK {
                return response;
            }
            with_body(response, |body| {
                let mut found = found.lock().expect("the answer");
                if items(body).is_empty() {
                    assert!(found.is_object(), "no search found a post before");
                    *body = found.clone();
                } else {
                    // Without a further page, which the copy would not have.
                    *found = body.clone();
                    found["pageInfo"]["hasPreviousPage"] = json!(false);
                }
            })
            .await
        }
    });
    breaks_each(
        fault,
        Check::Search,
        &[
            "GET /api/v1/posts/search: a search for a word that no text has finds posts",
            "GET /api/v1/posts/search: answered 200 instead of 400",
        ],
    )
    .await;
}

#[tokio::test]
async fn another_page_under_a_slug_of_the_templates_fails_the_site_pages() {
    let fault = bodies(|path, body| {
        if path == "/api/v1/pages/hatartalanul" {
            body["slug"] = json!("titkos");
        }
    });
    let words = "the page `hatartalanul`, which the site's templates link to";
    breaks(fault, Check::SitePages, words).await;
}

#[tokio::test]
async fn other_weeks_than_the_current_and_the_next_fail_the_canteen() {
    let fault = bodies(|path, body| {
        if path == "/api/v1/canteen/current" {
            body["weeks"].as_array_mut().expect("weeks").reverse();
        }
    });
    let words = "GET /api/v1/canteen/current: the two weeks are not the current and the next one";
    breaks(fault, Check::Canteen, words).await;
}

#[tokio::test]
async fn a_picture_of_a_body_from_elsewhere_fails_the_media_addresses() {
    let fault = bodies(|path, body| {
        if path == "/api/v1/pages/beiskolazas" {
            body["content"] = json!("<p><img src=\"https://titkos.example/a.png\" alt=\"\"></p>");
        }
    });
    let words = "GET /api/v1/pages/{slug}: a picture of a body is not a file below \
                 `/storage/uploads/`";
    let report = run_against(fault, limits()).await;
    assert_only(&report, Check::MediaAddresses, &[], words);
    assert!(!report.to_text().contains("titkos"));
}

#[tokio::test]
async fn a_revalidation_that_is_no_304_of_the_same_tag_fails_the_caching() {
    let fault = answers(|path, mut response| async move {
        if response.status() != StatusCode::NOT_MODIFIED {
            return response;
        }
        match path.as_str() {
            "/api/v1/menu" => Json(json!([])).into_response(),
            "/api/v1/notices" => {
                let other = "W/\"other\"".parse().expect("a header value");
                response.headers_mut().insert(ETAG, other);
                response
            }
            "/api/v1/banners" => {
                let broken = stream::iter([
                    Ok(Bytes::from_static(b"[")),
                    Err(std::io::Error::other("cut off")),
                ]);
                Response::new(Body::from_stream(broken))
            }
            _ => response,
        }
    });
    breaks_each(
        fault,
        Check::Caching,
        &[
            "GET /api/v1/menu: an unchanged answer is not `304` for its own `ETag`",
            "GET /api/v1/notices: the `304` has not the `ETag` that was asked for",
            "GET /api/v1/banners: the connection was lost before the whole answer came",
        ],
    )
    .await;
}

#[tokio::test]
async fn a_refusal_that_is_none_or_another_one_fails_the_errors() {
    let fault = answers(|path, response| async move {
        match path.as_str() {
            "/api/v1/events/2026/13" => Json(json!([])).into_response(),
            "/api/v1/canteen/2025/53" => {
                with_body(response, |body| body["error"] = json!("invalid_date")).await
            }
            "/api/v1/pages/smoke-no-such-page" => {
                let unnamed = |body: &mut Value| {
                    body.as_object_mut()
                        .expect("an error")
                        .remove("description");
                };
                with_body(response, unnamed).await
            }
            _ => response,
        }
    });
    breaks_each(
        fault,
        Check::Errors,
        &[
            "GET /api/v1/events/{year}/{month}: answered 200 instead of 400",
            "GET /api/v1/canteen/{isoYear}/{isoWeek}: an error has another `error` code than \
             the documented one",
            "GET /api/v1/pages/{slug}: the body of the 404 breaks the document's schema at ",
        ],
    )
    .await;
}
