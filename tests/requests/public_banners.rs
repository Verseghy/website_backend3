//! `GET /api/v1/banners`, the partner banners of the home page
//! (public-api.md §6.12, §7.15; ADR 0019 §5, ADR 0082; parity NEW-02), one
//! test per rule.
//!
//! §7.15's tests, on the `Banners` fixture of §17.1: the order is the
//! editors', by position; a hidden banner and one in the trash are absent; and
//! an image path with spaces and accents is percent-encoded.
//!
//! Beyond those: the answer has exactly the five members of §6.12, so neither
//! the position nor the visible flag is on the wire; two banners at one
//! position go by their id; a move, an edit, a delete and a restore through
//! the admin's own writes are in the next answer (ADR 0016); the texts go out
//! as they are stored, markup included; any number of banners is one query;
//! and without a visible banner the answer is `[]`. And rows that the admin
//! refuses but a hand could write: a link of neither accepted form, an empty
//! alternative text and an image that names no file leave the banner out,
//! logged once without its text, and a row that the table's CHECKs refuse is a
//! `500` whose log line names it. Such rows are written with SQL, the last
//! after its CHECK is dropped from the test's own database, as the unique
//! index of the positions is.
//!
//! Every `200` is checked against the schema that the served OpenAPI document
//! declares, for the headers of §16.2 and for the soft-deleted twins that the
//! fixture has beside its live rows. The rules that every public route shares
//! (trailing slash, methods and `HEAD`, unknown parameters, `304`) are the
//! global suites', whose route sample loads the same fixture. Every partner is
//! invented.

use std::time::Duration;

use axum::http::{
    StatusCode,
    header::{ETAG, IF_NONE_MATCH, ORIGIN},
};
use axum_test::TestServer;
use backend3::{
    controllers::v1::{self, banners::ROUTE},
    domain::{activity::Actor, banners::BannerInput},
    models::banners::{ActiveModel, Model, begin_reorder},
};
use loco_rs::{app::AppContext, model::ModelResult};
use sea_orm::{ActiveValue, ConnectOptions, DatabaseTransaction, TransactionTrait};
use serde_json::{Value, json};

use super::{
    admin_posts_write::write,
    public_archive::{assert_cacheable, assert_internal_error, statements_of, with_counted_server},
    request_log::Log,
};
use crate::support::{
    SITE_ORIGIN,
    admin_probe::probe_server,
    concurrent::with_pool,
    fixtures::{
        self,
        banners::{FOUNDATION, FixtureBanner, HIDDEN, LIBRARY, LISTED, SPORTS, TRASHED},
    },
    header_text, public_get, time_limit, with_server,
};

/// The base of every media URL in the test configuration.
const MEDIA_BASE: &str = "http://localhost/storage";

/// The answer now, checked by [`assert_cacheable`].
async fn answer(server: &TestServer, context: &str) -> Value {
    let response = public_get(server, ROUTE).await;
    assert_cacheable(server, &response, ROUTE, context).await
}

/// The ids of the banners of `answer`, in order.
fn ids_in(answer: &Value) -> Vec<i64> {
    answer
        .as_array()
        .expect("an array")
        .iter()
        .map(|banner| banner["id"].as_i64().expect("an id"))
        .collect()
}

/// The ids of `banners`, in the order given.
fn ids(banners: &[FixtureBanner]) -> Vec<i64> {
    banners.iter().map(|banner| banner.id).collect()
}

/// A fixture's banner as §6.12 writes it, all five members, with the image's
/// path as the fixture states it for the URL.
fn listed(banner: &FixtureBanner) -> Value {
    json!({
        "id": banner.id,
        "image": format!("{MEDIA_BASE}/{}", banner.image.1),
        "alt": banner.alt,
        "link": banner.link,
        "height": banner.height,
    })
}

/// The warnings and errors among the lines that `log` took.
fn complaints(log: &Log) -> Vec<(String, Value)> {
    log.take()
        .into_iter()
        .filter(|(_, line)| line["level"] == "WARN" || line["level"] == "ERROR")
        .collect()
}

/// Banner `banner` as an active model that holds its id, which is all that
/// the model's writes read.
fn stored(banner: &FixtureBanner) -> ActiveModel {
    ActiveModel {
        id: ActiveValue::Unchanged(banner.id),
        ..Default::default()
    }
}

/// The checked input of a save that shows or hides `banner` and leaves its
/// other fields as they are.
fn input(banner: &FixtureBanner, visible: bool) -> BannerInput {
    BannerInput::check(
        banner.image.0,
        banner.alt,
        banner.link,
        banner.height.map(i64::from),
        visible,
    )
    .unwrap_or_else(|error| panic!("{}: {error}", banner.alt))
}

/// Runs one of the model's writes in a transaction of its own at `READ
/// COMMITTED`, which a move and a delete need, and commits it.
async fn commit<F>(ctx: &AppContext, step: F)
where
    F: AsyncFnOnce(&DatabaseTransaction) -> ModelResult<Model>,
{
    let txn = begin_reorder(&ctx.db).await.expect("begin");
    step(&txn).await.expect("the write");
    txn.commit().await.expect("commit");
}

#[tokio::test]
async fn the_visible_banners_come_in_the_editors_order_with_encoded_image_urls() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Banners"]).await;
        let (log, guard) = Log::capture();
        // The whole answer, every member of each: neither the hidden one, nor
        // the one in the trash, nor a twin.
        assert_eq!(
            answer(&server, "the fixture").await,
            Value::from_iter(LISTED.iter().map(listed))
        );
        // What an editor hides is no fault to report.
        assert_eq!(complaints(&log), []);
        drop(guard);

        // Each is hidden for its own reason alone: without it, the banner is
        // listed at its place.
        for (shown, change, expected) in [
            (
                HIDDEN,
                "visible = true",
                [FOUNDATION, HIDDEN, LIBRARY, SPORTS].as_slice(),
            ),
            (
                TRASHED,
                "deleted_at = NULL",
                &[FOUNDATION, HIDDEN, LIBRARY, TRASHED, SPORTS],
            ),
        ] {
            write(
                &ctx,
                &format!("UPDATE banners SET {change} WHERE id = {}", shown.id),
            )
            .await;
            assert_eq!(
                answer(&server, change).await,
                Value::from_iter(expected.iter().map(listed)),
                "{change}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn a_banner_has_exactly_the_five_members_of_section_6_12() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Banners"]).await;
        let answer = answer(&server, "the fixture").await;
        for banner in answer.as_array().expect("an array") {
            let mut members: Vec<&str> = banner
                .as_object()
                .expect("an object")
                .keys()
                .map(String::as_str)
                .collect();
            members.sort_unstable();
            // No position, no visible flag, no audit column.
            assert_eq!(
                members,
                ["alt", "height", "id", "image", "link"],
                "{banner}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn two_banners_at_one_position_go_by_their_id() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Banners"]).await;
        // The index of the live positions keeps this out of the table, so the
        // test's own database loses it first. FOUNDATION, which has the
        // higher id of the two at one position, is written last, and then
        // LIBRARY is, so that neither order of the rows can give both answers.
        write(&ctx, "DROP INDEX banners_live_position").await;
        for order in [[LIBRARY, FOUNDATION], [FOUNDATION, LIBRARY]] {
            for banner in order {
                write(
                    &ctx,
                    &format!("UPDATE banners SET position = 9 WHERE id = {}", banner.id),
                )
                .await;
            }
            assert_eq!(
                ids_in(&answer(&server, "one position").await),
                ids(&[SPORTS, LIBRARY, FOUNDATION])
            );
        }
    })
    .await;
}

#[tokio::test]
async fn every_write_of_the_admin_is_in_the_next_answer_with_a_new_tag() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Banners"]).await;
        let mut tag = header_text(&public_get(&server, ROUTE).await, &ETAG).expect("a tag");
        for (change, expected) in [
            ("move", [SPORTS, FOUNDATION, LIBRARY].as_slice()),
            ("show", &[SPORTS, FOUNDATION, HIDDEN, LIBRARY]),
            ("hide", &[SPORTS, HIDDEN, LIBRARY]),
            ("delete", &[HIDDEN, LIBRARY]),
            // ADR 0082 §3: a restored banner is the last.
            ("restore", &[HIDDEN, LIBRARY, SPORTS]),
        ] {
            commit(&ctx, async |txn| {
                let by = Actor::System;
                match change {
                    "move" => stored(&SPORTS).move_to(txn, by, 0, None).await,
                    "show" => {
                        let shown = input(&HIDDEN, true);
                        stored(&HIDDEN).edit(txn, by, &shown, None, None).await
                    }
                    "hide" => {
                        let hidden = input(&FOUNDATION, false);
                        stored(&FOUNDATION).edit(txn, by, &hidden, None, None).await
                    }
                    "delete" => stored(&SPORTS).move_to_trash(txn, by, None).await,
                    _ => stored(&SPORTS).restore(txn, by, None).await,
                }
            })
            .await;
            // ADR 0016: no server-side cache, so the old tag no longer
            // matches and the whole new answer comes.
            let response = server
                .get(ROUTE)
                .add_header(ORIGIN, SITE_ORIGIN)
                .add_header(IF_NONE_MATCH, tag.clone())
                .await;
            let body = assert_cacheable(&server, &response, ROUTE, change).await;
            assert_eq!(
                body,
                Value::from_iter(expected.iter().map(listed)),
                "{change}"
            );
            let next = header_text(&response, &ETAG).expect("a tag");
            assert_ne!(next, tag, "{change}");
            tag = next;
        }
    })
    .await;
}

#[tokio::test]
async fn an_alternative_text_and_a_link_go_out_as_they_are_stored() {
    with_server(|server, ctx| async move {
        // Plain text that looks like markup, with a `\u{a0}` and white space
        // at the end: nothing is escaped, decoded, stripped or trimmed on the
        // way. The image is no image by its name, which a save refuses: its
        // file has an address like any other of the library.
        write(
            &ctx,
            "INSERT INTO banners (id, image, alt, link, height, position, visible) VALUES \
             (1, 'uploads/logó?1#a.svg', E'<b>Próba</b> & Társa\u{a0}\"Kft.\" &amp; ', \
              '/pages/próba?a=1&b=<2>#ő', 1000, 7, true)",
        )
        .await;
        let response = public_get(&server, ROUTE).await;
        assert_eq!(
            assert_cacheable(&server, &response, ROUTE, "markup").await,
            json!([{
                "id": 1,
                "image": "http://localhost/storage/uploads/log%C3%B3%3F1%23a.svg",
                "alt": "<b>Próba</b> & Társa\u{a0}\"Kft.\" &amp; ",
                "link": "/pages/próba?a=1&b=<2>#ő",
                "height": 1000,
            }])
        );
        // §2.1: UTF-8 on the wire, not `\u` escapes.
        let text = response.text();
        assert!(text.contains("<b>Próba</b> & Társa"), "{text}");
    })
    .await;
}

#[tokio::test]
async fn any_number_of_banners_is_listed_whole_and_in_order_by_one_query() {
    /// More than any page of the API has.
    const BANNERS: i64 = 151;
    with_server(|_server, ctx| async move {
        // The rows go in through the app's own pool, not the counted one.
        let app = &ctx;
        with_counted_server(app, |server, statements| async move {
            let sent = statements_of(&server, &statements, ROUTE, StatusCode::OK).await;
            assert_eq!(sent.len(), 1, "no banners: {sent:#?}");

            // The positions run against the ids, and every fifth is hidden.
            write(
                app,
                &format!(
                    "INSERT INTO banners (id, image, alt, link, position, visible) \
                     SELECT id, 'uploads/' || id || '.png', 'Próba ' || id, '/', \
                            {BANNERS} - id, id % 5 <> 0 \
                     FROM generate_series(1, {BANNERS}) AS id"
                ),
            )
            .await;
            let sent = statements_of(&server, &statements, ROUTE, StatusCode::OK).await;
            assert_eq!(sent.len(), 1, "{BANNERS} banners: {sent:#?}");
            assert!(sent[0].contains(r#"FROM "banners""#), "{sent:#?}");

            let expected: Vec<i64> = (1..=BANNERS).rev().filter(|id| id % 5 != 0).collect();
            assert_eq!(ids_in(&answer(&server, "many banners").await), expected);
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn without_a_visible_banner_the_answer_is_an_empty_array_and_no_404() {
    with_server(|server, ctx| async move {
        assert_eq!(answer(&server, "no banners").await, json!([]));
        write(
            &ctx,
            "INSERT INTO banners (id, image, alt, link, position, visible, deleted_at) VALUES \
             (1, 'uploads/a.png', 'Rejtett', '/', 0, false, NULL), \
             (2, 'uploads/a.png', 'Törölt', '/', 1, true, '2026-10-01 10:00:00+00')",
        )
        .await;
        assert_eq!(answer(&server, "none visible").await, json!([]));
    })
    .await;
}

#[tokio::test]
async fn a_row_that_no_save_would_store_is_left_out_and_logged_once_without_its_text() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Banners"]).await;
        // No constraint of the table looks at a link's form, at the characters
        // of the alternative text or at the image's path behind `uploads/`, so
        // SQL can write these: a link that a browser would run as code, one
        // that it would read as a path of the page, two texts with nothing to
        // read, a folder in the image's place and a path that leaves the
        // library. A hidden one is not looked at.
        write(
            &ctx,
            "INSERT INTO banners (id, image, alt, link, position, visible) VALUES \
             (301, 'uploads/rossz.png', 'Rossz', 'javascript:alert(1)', 11, true), \
             (302, 'uploads/rossz.png', 'Rossz', 'www.example.org', 12, true), \
             (303, 'uploads/rossz.png', '', '/pages/rossz', 13, true), \
             (304, 'uploads/rossz.png', E' \u{a0}\\n', '/pages/rossz', 14, true), \
             (305, 'uploads/rossz/', 'Rossz', '/pages/rossz', 15, true), \
             (306, 'uploads/../rossz.png', 'Rossz', '/pages/rossz', 16, true), \
             (307, 'uploads/rossz.png', 'Rossz', 'javascript:alert(1)', 17, false)",
        )
        .await;
        let (log, guard) = Log::capture();
        for _ in 0..2 {
            // The other banners are all there.
            assert_eq!(
                answer(&server, "wrong rows").await,
                Value::from_iter(LISTED.iter().map(listed))
            );
        }
        drop(guard);
        let mut named: Vec<(i64, String)> = complaints(&log)
            .iter()
            .map(|(text, line)| {
                assert_eq!(line["level"], "WARN", "{text}");
                assert_eq!(line["fields"]["table"], "banners", "{text}");
                for stored in ["javascript", "www", "Rossz", "rossz"] {
                    assert!(!text.contains(stored), "{text}");
                }
                (
                    line["fields"]["id"].as_i64().expect(text),
                    line["fields"]["reason"].as_str().expect(text).to_owned(),
                )
            })
            .collect();
        named.sort_unstable();
        assert_eq!(
            named,
            [
                (301, "unusable_link".to_owned()),
                (302, "unusable_link".to_owned()),
                (303, "empty_alt".to_owned()),
                (304, "empty_alt".to_owned()),
                (305, "unusable_image".to_owned()),
                (306, "unusable_image".to_owned()),
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn a_row_that_the_checks_refuse_is_a_500_that_names_it_in_the_log() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Banners"]).await;
        for (check, change, reported) in [
            (
                "banners_image_in_uploads",
                "image = 'partnerek/sport.webp'",
                "has an image outside uploads/",
            ),
            (
                "banners_height_in_range",
                "image = 'uploads/sport.webp', height = 2000",
                "has the height 2000",
            ),
        ] {
            write(
                &ctx,
                &format!(
                    "ALTER TABLE banners DROP CONSTRAINT {check}; \
                     UPDATE banners SET {change} WHERE id = {}",
                    SPORTS.id
                ),
            )
            .await;
            let (log, guard) = Log::capture();
            assert_internal_error(&server, ROUTE, ROUTE, check).await;
            drop(guard);
            let lines = complaints(&log);
            let named = format!("banner {} {reported}", SPORTS.id);
            assert!(
                lines.iter().any(|(text, line)| line["level"] == "ERROR"
                    && text.contains(&named)
                    && text.contains(check)),
                "{check}: {lines:?}"
            );
            for stored in ["sport.webp", SPORTS.alt, SPORTS.link] {
                assert!(
                    lines.iter().all(|(text, _)| !text.contains(stored)),
                    "{check}: {lines:?}"
                );
            }
        }
    })
    .await;
}

#[tokio::test]
async fn a_database_failure_is_a_500_without_internal_details() {
    with_server(|server, ctx| async move {
        // The app's pool stays closed until the test's end, which closes it
        // again.
        ctx.db.close_by_ref().await.expect("close the pool");
        assert_internal_error(&server, ROUTE, ROUTE, "a closed pool").await;
    })
    .await;
}

#[tokio::test]
async fn a_pool_without_a_free_connection_is_a_500_until_one_is_free() {
    with_server(|_server, ctx| async move {
        fixtures::load(&ctx.db, &["Banners"]).await;
        // Short, because a request waits it out. `with_pool` opens the pool
        // again when its first connection takes longer.
        let wait = time_limit(Duration::from_secs(2));
        let mut options = ConnectOptions::new(ctx.config.database.uri.clone());
        options.max_connections(1).acquire_timeout(wait);
        Box::pin(with_pool(options, |pool| async move {
            let mut busy = ctx.clone();
            busy.db = pool.clone();
            let server = probe_server(&busy, v1::routes());
            let other = pool.begin().await.expect("the only connection");
            assert_internal_error(&server, ROUTE, ROUTE, "a busy pool").await;
            other.rollback().await.expect("give the connection back");
            assert_eq!(
                ids_in(&answer(&server, "a free connection").await),
                ids(&LISTED)
            );
        }))
        .await;
    })
    .await;
}
