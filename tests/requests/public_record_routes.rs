//! What the tests of a public record and of the posts under it share: the
//! author routes (public-api.md §7.4, `tests/requests/public_authors.rs`) and
//! the label routes (§7.5, `tests/requests/public_labels.rs`), whose rules are
//! the same but for how a post belongs to the record.
//!
//! [`RecordRoutes`] names the two routes. Its helpers send a request and
//! check what every such answer has, and its `assert_*` functions check the
//! rules that do not depend on the record: the refused parameters and their
//! order, the `404` of both routes, the `500`s and the queries of a request.
//! What a record shows, and which posts are under it, each test file asserts
//! itself.

use axum::http::{StatusCode, header::ETAG};
use axum_test::TestServer;
use loco_rs::app::AppContext;
use serde_json::{Value, json};

use super::{
    admin_posts_write::write,
    public_archive::{assert_cacheable, assert_internal_error, statements_of, with_counted_server},
    public_authors::assert_refused,
    public_posts_list::{encoded, ids_of},
};
use crate::support::{
    assert_public_cors, assert_public_not_found, header_text,
    openapi_schema::{assert_matches_operation, served_document},
    public_get,
};

/// An id that no fixture gives to an author or a label.
pub(super) const MISSING: i64 = 999;

/// The two routes of one kind of public record.
pub(super) struct RecordRoutes {
    /// The route of the record itself, `/api/v1/<records>/{id}`.
    pub(super) record: &'static str,
    /// The route of the posts under it, `/api/v1/<records>/{id}/posts`.
    pub(super) posts: &'static str,
    /// The record's table, which each route reads first.
    pub(super) table: &'static str,
}

/// The envelope of a page without posts (public-api.md §5.4).
pub(super) fn empty_page() -> Value {
    json!({ "items": [], "pageInfo": { "endCursor": null, "hasPreviousPage": false } })
}

impl RecordRoutes {
    /// The path of the record `id`, the segment as given.
    pub(super) fn record_path(&self, id: &str) -> String {
        self.record.replace("{id}", id)
    }

    /// The path of the posts of the record `id`, with `query`, a query
    /// string, or without one.
    pub(super) fn posts_path(&self, id: &str, query: &str) -> String {
        let path = self.posts.replace("{id}", id);
        if query.is_empty() {
            path
        } else {
            format!("{path}?{query}")
        }
    }

    /// The record `id`, checked by [`assert_cacheable`].
    pub(super) async fn record(&self, server: &TestServer, id: i64) -> Value {
        let path = self.record_path(&id.to_string());
        let response = public_get(server, &path).await;
        assert_cacheable(server, &response, self.record, &format!("GET {path}")).await
    }

    /// A page of the posts of the record `id`, checked by
    /// [`assert_cacheable`].
    pub(super) async fn page_of(&self, server: &TestServer, id: i64, query: &str) -> Value {
        let path = self.posts_path(&id.to_string(), query);
        let response = public_get(server, &path).await;
        assert_cacheable(server, &response, self.posts, &format!("GET {path}")).await
    }

    /// The ids of the posts of the record `id` below the cursor `before`, on
    /// one page of 100.
    pub(super) async fn ids_below(&self, server: &TestServer, id: i64, before: &str) -> Vec<i64> {
        let query = format!("limit=100&before={}", encoded(before));
        ids_of(&self.page_of(server, id, &query).await)
    }

    /// Asserts that both routes of the record `id` answer the public `404`,
    /// with the CORS header, without an `ETag`, and with a body that each
    /// operation declares; and returns the two answers' bytes.
    ///
    /// - `server`: the test server.
    /// - `id`: the record's id.
    /// - `context`: what a failure names.
    pub(super) async fn assert_both_not_found(
        &self,
        server: &TestServer,
        id: i64,
        context: &str,
    ) -> [Vec<u8>; 2] {
        let document = served_document(server).await;
        let mut bodies = [Vec::new(), Vec::new()];
        let id = id.to_string();
        let requests = [
            (self.record, self.record_path(&id)),
            (self.posts, self.posts_path(&id, "limit=2")),
        ];
        for (body, (route, path)) in bodies.iter_mut().zip(requests) {
            let response = public_get(server, &path).await;
            let context = format!("{context}: GET {path}");
            assert_public_not_found(&response, &context);
            assert_public_cors(&response, &context);
            assert_eq!(header_text(&response, &ETAG), None, "{context}");
            assert_matches_operation(
                &document,
                route,
                StatusCode::NOT_FOUND,
                &response.json(),
                &context,
            );
            *body = response.as_bytes().to_vec();
        }
        bodies
    }

    /// Asserts the `400` of each refused parameter (public-api.md §2.5, §5.2)
    /// and §8's order: the id on both routes, then `limit`, then `before`;
    /// and that `featured` is ignored (DEC-8).
    ///
    /// - `server`: the test server.
    /// - `id`: a public record with posts.
    /// - `posts`: the ids of its published posts, in the list's order.
    pub(super) async fn assert_refusals(&self, server: &TestServer, id: i64, posts: &[i64]) {
        let invalid_id = ("invalid_id", "id must be a positive integer");
        let invalid_limit = (
            "invalid_limit",
            "limit must be an integer between 1 and 100",
        );
        // §2.5: anything but digits of the range, on both routes, whether a
        // record has a like id or not. `%FF` is not UTF-8, which axum refuses.
        for segment in [
            "0".to_owned(),
            format!("-{id}"),
            format!("%2B{id}"),
            format!("{id}%20"),
            format!("{id}.0"),
            "abc".to_owned(),
            "9007199254740992".to_owned(),
            format!("{id}%00"),
            "%FF".to_owned(),
        ] {
            let path = self.record_path(&segment);
            let response = public_get(server, &path).await;
            assert_refused(server, &response, self.record, invalid_id, &path).await;
            // The id is the first check of §8.
            let path = self.posts_path(&segment, "before=x&limit=0");
            let response = public_get(server, &path).await;
            assert_refused(server, &response, self.posts, invalid_id, &path).await;
        }
        // The largest id is a missing record, not a refused id.
        self.assert_both_not_found(server, 9_007_199_254_740_991, "the largest id")
            .await;
        for (query, expected) in [
            ("limit=0", invalid_limit),
            ("limit=101", invalid_limit),
            ("limit=%2B5", invalid_limit),
            ("limit=", invalid_limit),
            ("before=x&limit=0", invalid_limit),
            (
                "before=2026-10-05",
                ("invalid_cursor", "Wrong cursor format"),
            ),
            (
                "before=2026-13-05%23221",
                ("invalid_cursor", "Wrong date format in cursor"),
            ),
            (
                "before=2026-10-05%230",
                ("invalid_cursor", "Invalid id in cursor"),
            ),
        ] {
            // A refused parameter is reported for a record that does not
            // exist, too: it is checked before the database is asked (§8).
            for id in [id, MISSING] {
                let path = self.posts_path(&id.to_string(), query);
                let response = public_get(server, &path).await;
                assert_refused(server, &response, self.posts, expected, &path).await;
            }
        }
        // DEC-8: no `featured`. A value that `/posts` acts on or refuses is
        // ignored here, like every other unknown parameter (§2.1).
        for query in ["limit=100&featured=true", "limit=100&featured=yes"] {
            let page = self.page_of(server, id, query).await;
            assert_eq!(ids_of(&page), posts, "{query}");
        }
    }

    /// Asserts that a database failure is the public `500` without internal
    /// details on both routes, and that a refused parameter, which needs no
    /// database, stays its `400` (public-api.md §8). It closes the app's
    /// pool, so it is the last check of a test.
    ///
    /// - `server`, `ctx`: the test server and its app context.
    /// - `id`: any id.
    pub(super) async fn assert_database_failure(
        &self,
        server: &TestServer,
        ctx: &AppContext,
        id: i64,
    ) {
        // Closed until the test's end, which closes it again.
        ctx.db.close_by_ref().await.expect("close the pool");
        let id = id.to_string();
        assert_internal_error(server, &self.record_path(&id), self.record, "the record").await;
        assert_internal_error(server, &self.posts_path(&id, ""), self.posts, "the posts").await;
        for path in [self.record_path("0"), self.posts_path(&id, "limit=0")] {
            let refused = public_get(server, &path).await;
            assert_eq!(refused.status_code(), StatusCode::BAD_REQUEST, "{path}");
        }
    }

    /// Asserts that a failure of the posts' read, after the record was found,
    /// is a `500` too, and neither the empty page nor the `404`. It breaks the
    /// `posts` table, so it is the last check of a test.
    ///
    /// - `server`, `ctx`: the test server and its app context.
    /// - `id`: a public record with posts.
    pub(super) async fn assert_failure_after_the_record(
        &self,
        server: &TestServer,
        ctx: &AppContext,
        id: i64,
    ) {
        write(ctx, "ALTER TABLE posts RENAME COLUMN color TO colour").await;
        assert_eq!(self.record(server, id).await["id"], id);
        let path = self.posts_path(&id.to_string(), "");
        assert_internal_error(server, &path, self.posts, "the posts").await;
    }

    /// Asserts the queries of each answer: the record alone takes one, a page
    /// of its posts four whatever its limit, the posts themselves in one of
    /// them, and an answer without posts fewer.
    ///
    /// - `ctx`: the app context, whose database the counted pool reads.
    /// - `busy`: a public record with more than one post.
    /// - `idle`: a public record without a published post.
    pub(super) async fn assert_queries(&self, ctx: &AppContext, busy: i64, idle: i64) {
        with_counted_server(ctx, |server, statements| async move {
            let from = |table: &str| format!(r#"FROM "{table}""#);
            let busy = busy.to_string();
            // The record, by its id alone.
            let path = self.record_path(&busy);
            let sent = statements_of(&server, &statements, &path, StatusCode::OK).await;
            assert_eq!(sent.len(), 1, "{sent:#?}");
            assert!(sent[0].contains(&from(self.table)), "{sent:#?}");
            // The record, then the posts, their authors and their labels,
            // each in one query, for a page of 1 and for every post at once.
            for query in ["limit=1", "limit=100"] {
                let path = self.posts_path(&busy, query);
                let sent = statements_of(&server, &statements, &path, StatusCode::OK).await;
                assert_eq!(sent.len(), 4, "{path}: {sent:#?}");
                for (statement, table) in
                    sent.iter().zip([self.table, "posts", "authors", "labels"])
                {
                    assert!(statement.contains(&from(table)), "{path}: {sent:#?}");
                }
            }
            // Without a post, the record and the posts alone; without a
            // record, only that is asked.
            let path = self.posts_path(&idle.to_string(), "");
            let sent = statements_of(&server, &statements, &path, StatusCode::OK).await;
            assert_eq!(sent.len(), 2, "{sent:#?}");
            let missing = MISSING.to_string();
            for path in [self.record_path(&missing), self.posts_path(&missing, "")] {
                let sent = statements_of(&server, &statements, &path, StatusCode::NOT_FOUND).await;
                assert_eq!(sent.len(), 1, "{path}: {sent:#?}");
            }
            // A refused parameter reads nothing.
            for path in [self.record_path("0"), self.posts_path(&busy, "limit=0")] {
                let sent =
                    statements_of(&server, &statements, &path, StatusCode::BAD_REQUEST).await;
                assert_eq!(sent, Vec::<String>::new(), "{path}");
            }
        })
        .await;
    }
}
