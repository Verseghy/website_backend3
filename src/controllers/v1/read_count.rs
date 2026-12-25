//! Counting the public reads of posts and pages (ADR 0019 §6, public-api.md
//! §15, parity NEW-13).
//!
//! What counts is decided in one place, `crate::domain::read_count::counted`,
//! from the route, the method, whether a preview was asked for, and the status
//! that the client gets. No single place in the request path knows all four, so
//! two parts bring them together:
//!
//! - **The handler** of a post and of a page knows the record: a page's id, for
//!   the address has only its slug, and whether a post was opened with a
//!   preview token. It notes both on the [`AnsweredRecord`] that it takes as an
//!   extractor, as soon as it has found the row.
//! - **[`count_reads`]** knows the rest. `App::after_routes` puts it around
//!   Loco's whole middleware stack, so it sees the final answer: the `304` that
//!   the `etag` middleware makes of the handler's `200`, the `503` of a page
//!   whose body got no turn, the `500` of a panic, and any other status that a
//!   layer in between may give one day.
//!
//! **A client that has gone.** When the connection closes before the answer
//! is ready, hyper drops the request's future, so the code after the answer
//! never runs and nothing is counted: nobody read anything.
//!
//! **The answer stays as it is.** The layer reads the status and hands the
//! answer on: no header, no cookie, no byte of the body and no `ETag` changes,
//! and there is nothing to configure or to wait for. Without the layer, as in a
//! test of one handler, the note goes nowhere.
//!
//! **It cannot fail a request.** The note is a write into memory that the
//! request itself owns, and the count one increment under a lock that is never
//! held for I/O (`crate::models::public_read_counts` has the cost). The clock
//! that says which day it is was checked when the router was built.

use std::{
    convert::Infallible,
    future::ready,
    sync::{Arc, OnceLock},
};

use axum::{
    Router as AxumRouter,
    extract::{FromRequestParts, MatchedPath, Request, State},
    http::request::Parts,
    middleware::{self, Next},
    response::Response,
};
use loco_rs::app::AppContext;

use super::{pages, posts};
use crate::{
    app::clock,
    domain::read_count::{Answered, Route, counted},
    models::public_read_counts::ReadCounts,
};

/// The record that the handler of a post or a page found, for
/// [`count_reads`]: an empty note that the layer puts into the request, that
/// the handler takes as an extractor and fills in, and that the layer reads
/// after the answer.
///
/// It never refuses a request. Without the layer it is a note that nobody
/// reads.
#[derive(Debug, Clone, Default)]
pub struct AnsweredRecord(Arc<OnceLock<Record>>);

/// What the handler knows about the record of its answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Record {
    id: i64,
    preview: bool,
}

impl AnsweredRecord {
    /// Notes the record that the answer shows. It is only a note: whether the
    /// request counts as a read is not the handler's to say. A second note of
    /// one request changes nothing.
    ///
    /// - `id`: the record's id.
    /// - `preview`: whether the request opened it with a preview token.
    pub fn note(&self, id: i64, preview: bool) {
        let _ = self.0.set(Record { id, preview });
    }
}

impl<S> FromRequestParts<S> for AnsweredRecord
where
    S: Send + Sync,
{
    type Rejection = Infallible;

    /// The note that [`count_reads`] put into the request.
    ///
    /// - `parts`: the request's head.
    /// - `_state`: the router state, unused.
    fn from_request_parts(
        parts: &mut Parts,
        _state: &S,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> + Send {
        ready(Ok(parts.extensions.get().cloned().unwrap_or_default()))
    }
}

/// The counter of this process, which `App::after_context` stored.
///
/// - `ctx`: the app context.
///
/// # Errors
///
/// [`loco_rs::Error::Message`] when the context carries none: every context
/// Loco builds has it, one built by hand does not.
pub fn read_counts(ctx: &AppContext) -> loco_rs::Result<ReadCounts> {
    ctx.shared_store.get::<ReadCounts>().ok_or_else(|| {
        loco_rs::Error::string(
            "the public read counts are missing from the shared store; App::after_context \
             registers them, so this context was not built by App::boot",
        )
    })
}

/// What the layer needs for a count.
struct Counting {
    counts: ReadCounts,
    /// For the clock, which is looked up for each count, as every handler
    /// looks it up, because a test may set another one (`app::set_clock`).
    ctx: AppContext,
}

/// Wraps `router` in the layer that counts its public reads.
///
/// - `router`: Loco's router with its whole middleware stack. axum runs a
///   router's layers after routing, which is what makes the matched route
///   available here, as in `controllers::metrics::with_http_metrics`.
/// - `ctx`: the app context, which holds the counter and the clock.
///
/// # Errors
///
/// [`loco_rs::Error::Message`] when the context carries no counter or no
/// clock, so that a server without them does not start, rather than counting
/// nothing.
pub fn count_reads(router: AxumRouter, ctx: &AppContext) -> loco_rs::Result<AxumRouter> {
    clock(ctx)?;
    let counting = Arc::new(Counting {
        counts: read_counts(ctx)?,
        ctx: ctx.clone(),
    });
    Ok(router.layer(middleware::from_fn_with_state(counting, count_answer)))
}

/// Which of the counted routes `matched` is.
///
/// - `matched`: the route template that axum matched, `None` when no route
///   did.
fn route(matched: Option<&str>) -> Route {
    match matched {
        Some(posts::ROUTE) => Route::Post,
        Some(pages::ROUTE) => Route::Page,
        _ => Route::Other,
    }
}

/// The middleware behind [`count_reads`].
async fn count_answer(
    State(counting): State<Arc<Counting>>,
    matched: Option<MatchedPath>,
    mut request: Request,
    next: Next,
) -> Response {
    let route = route(matched.as_ref().map(MatchedPath::as_str));
    let method = request.method().clone();
    let answered = AnsweredRecord::default();
    request.extensions_mut().insert(answered.clone());
    let response = next.run(request).await;
    // A handler that found no record noted none, and there is nothing to
    // count.
    if let Some(Record { id, preview }) = answered.0.get().copied()
        && let Some(resource) = counted(Answered {
            route,
            method: method.as_str(),
            preview,
            status: response.status().as_u16(),
        })
        // `count_reads` has checked that there is a clock, and nothing takes
        // it out of the store. An answer would not fail on it either way.
        && let Ok(clock) = clock(&counting.ctx)
    {
        counting.counts.count_read(clock.now(), resource, id);
    }
    response
}

#[cfg(test)]
mod tests {
    use axum::http::Request as HttpRequest;

    use super::*;

    // What the layer counts, and that it changes no answer, is in
    // tests/requests/public_read_counts.rs.

    #[test]
    fn only_the_two_routes_of_one_record_are_told_apart() {
        assert_eq!(route(Some("/api/v1/posts/{id}")), Route::Post);
        assert_eq!(route(Some("/api/v1/pages/{slug}")), Route::Page);
        for other in [
            None,
            Some("/api/v1/posts"),
            Some("/api/v1/posts/search"),
            Some("/api/v1/authors/{id}/posts"),
            Some("/api/v1/archive/{year}/{month}"),
            Some("/api/admin/posts/{id}"),
            Some("/api/admin/pages/{id}"),
        ] {
            assert_eq!(route(other), Route::Other, "{other:?}");
        }
    }

    #[tokio::test]
    async fn a_handler_notes_its_record_on_the_layer_s_note() {
        let note = AnsweredRecord::default();
        let (mut parts, ()) = HttpRequest::new(()).into_parts();
        parts.extensions.insert(note.clone());
        let Ok(taken) = AnsweredRecord::from_request_parts(&mut parts, &()).await;
        assert_eq!(note.0.get(), None);
        taken.note(12, true);
        taken.note(13, false);
        let first = Record {
            id: 12,
            preview: true,
        };
        assert_eq!(note.0.get(), Some(&first), "the first note stands");

        // Without the layer the handler gets a note of its own.
        let (mut parts, ()) = HttpRequest::new(()).into_parts();
        let Ok(alone) = AnsweredRecord::from_request_parts(&mut parts, &()).await;
        alone.note(1, false);
    }
}
