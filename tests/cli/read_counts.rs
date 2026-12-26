//! The public read counts of the built `backend3-cli` (public-api.md §15,
//! parity NEW-13): `App::serve` joins the requests, the counts in memory and
//! the loop that writes them. The other tests of the loop build it themselves
//! (`tests/workers/read_count_flush.rs`), so they would stay green if a
//! running server never wrote what it counts.

use crate::{
    cli::log_writer::{Server, get},
    support::{
        fixtures::{self, posts::GALLERY},
        read_counts::stored_reads,
        wait_for_children_to_disconnect, with_app,
    },
};

#[tokio::test]
async fn a_server_that_was_told_to_stop_has_written_the_reads_that_it_served() {
    with_app(|_router, ctx| async move {
        fixtures::load(&ctx.db, &["Gallery"]).await;
        let server = Server::start(&ctx, "info").await;
        let path = format!("/api/v1/posts/{GALLERY}");
        for _ in 0..2 {
            let answer = get(server.http, &path).await.expect("an answer");
            assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");
        }
        let (status, log) = server.stop().await;
        assert!(status.success(), "{status}: {log}");
        wait_for_children_to_disconnect(&ctx).await;
        assert_eq!(stored_reads(&ctx.db).await, 2, "{log}");
    })
    .await;
}
