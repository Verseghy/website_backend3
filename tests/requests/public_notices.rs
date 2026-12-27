//! `GET /api/v1/notices`, the home page's notices that are visible now
//! (public-api.md §6.11, §7.14; ADR 0010, ADR 0019 §5; parity NEW-01), one
//! test per rule.
//!
//! §7.14's tests, on the `Notices` fixture of §17.1: an expired notice is
//! absent, and one whose end is exactly now; one without an end is present;
//! the order is `high`, `medium`, `low` and then the newest first; and the end
//! is in UTC with `Z`, in winter and in summer.
//!
//! Beyond those: a notice goes at the instant of its end and not before, on
//! one reading of the clock; the kept answer of a client is revalidated until
//! then and never after, although no row changes (§9); an edit is in the next
//! answer (ADR 0016); the message goes out as it is stored, markup included;
//! any number of notices is one query; and without a visible notice the answer
//! is `[]`. And rows that the admin refuses but a hand could write: a link in
//! a form that no save accepts and an end after the year 9999 leave the notice
//! out, logged once without its text; an end that chrono cannot hold, such as
//! `infinity`, is a `500`; and so is a priority that the table's CHECK
//! refuses, whose log line names the row. Such rows are written with SQL, the
//! last after its CHECK is dropped from the test's own database.
//!
//! Every `200` is checked against the schema that the served OpenAPI document
//! declares, for the headers of §16.2 and for the soft-deleted twins that the
//! fixture has beside its live rows. The rules that every public route shares
//! (trailing slash, methods and `HEAD`, unknown parameters, `304`) are the
//! global suites', whose route sample loads the same fixture. Every text is
//! invented.

use std::{sync::Arc, time::Duration};

use axum::http::{
    Method, StatusCode,
    header::{ETAG, IF_NONE_MATCH, ORIGIN},
};
use axum_test::TestServer;
use backend3::{
    app::set_clock,
    controllers::v1::{self, notices::ROUTE},
};
use chrono::{DateTime, TimeDelta, Utc};
use sea_orm::{ConnectOptions, TransactionTrait};
use serde_json::{Value, json};

use super::{
    admin_posts_write::write,
    public_archive::{assert_cacheable, assert_internal_error, statements_of, with_counted_server},
    request_log::Log,
};
use crate::support::{
    RunawayClock, SITE_ORIGIN,
    admin_probe::probe_server,
    concurrent::with_pool,
    fixtures::{
        self,
        notices::{
            ENDS_NEXT, ENDS_NOW, EXPIRED, FixtureNotice, LISTED, MINOR, STANDING, TRASHED, URGENT,
        },
    },
    header_text, public_get,
    public_samples::suite_now,
    time_limit, with_server, with_server_at,
};

/// The answer now, checked by [`assert_cacheable`].
async fn answer(server: &TestServer, context: &str) -> Value {
    let response = public_get(server, ROUTE).await;
    assert_cacheable(server, &response, ROUTE, context).await
}

/// The ids of the notices of `answer`, in order.
fn ids_in(answer: &Value) -> Vec<i64> {
    answer
        .as_array()
        .expect("an array")
        .iter()
        .map(|notice| notice["id"].as_i64().expect("an id"))
        .collect()
}

/// The ids of `notices`, in the order given.
fn ids(notices: &[FixtureNotice]) -> Vec<i64> {
    notices.iter().map(|notice| notice.id).collect()
}

/// A fixture's notice as §6.11 writes it, all five members, with the end as
/// the fixture states it in UTC.
fn listed(notice: &FixtureNotice) -> Value {
    json!({
        "id": notice.id,
        "message": notice.message,
        "link": notice.link,
        "priority": notice.priority,
        "visibleUntil": notice.visible_until.map(|(_, sent)| sent),
    })
}

/// The instant `text`, RFC 3339.
fn utc(text: &str) -> DateTime<Utc> {
    text.parse().expect(text)
}

/// The instant at which `notice` ends.
fn end_of(notice: &FixtureNotice) -> DateTime<Utc> {
    utc(notice.visible_until.expect("an end").1)
}

/// The warnings and errors among the lines that `log` took.
fn complaints(log: &Log) -> Vec<(String, Value)> {
    log.take()
        .into_iter()
        .filter(|(_, line)| line["level"] == "WARN" || line["level"] == "ERROR")
        .collect()
}

#[tokio::test]
async fn the_visible_notices_come_by_priority_and_then_the_newest_first() {
    with_server_at(suite_now(), |server, ctx, _clock| async move {
        fixtures::load(&ctx.db, &["Notices"]).await;
        let (log, guard) = Log::capture();
        // The whole answer, every member of each: neither the expired one, nor
        // the one whose end is exactly now, nor the one in the trash, nor a
        // twin.
        assert_eq!(
            answer(&server, "the fixture").await,
            Value::from_iter(LISTED.iter().map(listed))
        );
        // What an editor chose to end is no fault to report.
        assert_eq!(complaints(&log), []);
        drop(guard);

        // Each is hidden for its own reason alone: without it, the notice is
        // listed at its place, before the others of its priority by its id.
        write(
            &ctx,
            &format!(
                "UPDATE notices SET visible_until = NULL WHERE id IN ({}, {}); \
                 UPDATE notices SET deleted_at = NULL WHERE id = {}",
                EXPIRED.id, ENDS_NOW.id, TRASHED.id
            ),
        )
        .await;
        assert_eq!(
            ids_in(&answer(&server, "nothing hidden").await),
            ids(&[
                TRASHED, ENDS_NOW, EXPIRED, URGENT, ENDS_NEXT, STANDING, MINOR
            ])
        );
    })
    .await;
}

#[tokio::test]
async fn a_notice_is_listed_until_the_instant_of_its_end() {
    let step = TimeDelta::milliseconds(1);
    with_server_at(end_of(&EXPIRED) - step, |server, ctx, clock| async move {
        fixtures::load(&ctx.db, &["Notices"]).await;
        let mut shown = vec![ENDS_NOW, EXPIRED, URGENT, ENDS_NEXT, STANDING, MINOR];
        // The ends in the order in which they come. Just before each, the
        // notice is there, and at it, it is gone; nothing else changes.
        for ending in [EXPIRED, ENDS_NOW, ENDS_NEXT, URGENT, MINOR] {
            clock.set(end_of(&ending) - step);
            let context = format!("just before the end of {}", ending.id);
            assert_eq!(ids_in(&answer(&server, &context).await), ids(&shown));
            clock.set(end_of(&ending));
            shown.retain(|notice| *notice != ending);
            let context = format!("at the end of {}", ending.id);
            assert_eq!(ids_in(&answer(&server, &context).await), ids(&shown));
        }
        // One without an end stays.
        clock.set(utc("2099-12-31T00:00:00Z"));
        assert_eq!(
            answer(&server, "much later").await,
            json!([listed(&STANDING)])
        );
    })
    .await;
}

#[tokio::test]
async fn a_kept_answer_is_never_revalidated_once_a_notice_has_ended() {
    // §9: a client may keep the answer, but asks before every use. The answer
    // changes at the end of a notice although no row does, so its tag must
    // change then, and the 304 that kept it valid must end.
    with_server_at(suite_now(), |server, ctx, clock| async move {
        fixtures::load(&ctx.db, &["Notices"]).await;
        let kept = public_get(&server, ROUTE).await;
        let before = assert_cacheable(&server, &kept, ROUTE, "before the end").await;
        let tag = header_text(&kept, &ETAG).expect("a 200 carries an ETag");
        let revalidate = |method: Method, tag: &str| {
            server
                .method(method, ROUTE)
                .add_header(ORIGIN, SITE_ORIGIN)
                .add_header(IF_NONE_MATCH, tag)
        };

        // The same tag, and a 304 for it, until just before the end.
        clock.set(end_of(&ENDS_NEXT) - TimeDelta::milliseconds(1));
        let same = public_get(&server, ROUTE).await;
        assert_eq!(header_text(&same, &ETAG).as_ref(), Some(&tag));
        let unchanged = revalidate(Method::GET, &tag).await;
        assert_eq!(unchanged.status_code(), StatusCode::NOT_MODIFIED);
        // Nothing in the 304 lets a client use the answer without asking.
        for header in ["last-modified", "expires", "age"] {
            assert_eq!(kept.maybe_header(header), None, "{header}");
            assert_eq!(unchanged.maybe_header(header), None, "{header}");
        }

        // At the end the whole new answer, for GET and for HEAD.
        clock.set(end_of(&ENDS_NEXT));
        let head = revalidate(Method::HEAD, &tag).await;
        assert_eq!(head.status_code(), StatusCode::OK);
        let renewed = revalidate(Method::GET, &tag).await;
        let after = assert_cacheable(&server, &renewed, ROUTE, "at the end").await;
        assert_eq!(
            [ids_in(&before), ids_in(&after)],
            [ids(&LISTED), ids(&[URGENT, STANDING, MINOR])]
        );
        let new_tag = header_text(&renewed, &ETAG).expect("a 200 carries an ETag");
        assert_ne!(new_tag, tag);
        assert_eq!(header_text(&head, &ETAG).as_ref(), Some(&new_tag));

        // The new answer is current until the next end.
        clock.set(end_of(&URGENT) - TimeDelta::milliseconds(1));
        let unchanged = revalidate(Method::GET, &new_tag).await;
        assert_eq!(unchanged.status_code(), StatusCode::NOT_MODIFIED);
        clock.set(end_of(&URGENT));
        let changed = revalidate(Method::GET, &new_tag).await;
        assert_eq!(changed.status_code(), StatusCode::OK);
    })
    .await;
}

#[tokio::test]
async fn one_reading_of_the_clock_decides_the_whole_answer() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Notices"]).await;
        // The first reading is a second before the end of `ENDS_NOW`, and any
        // further one after it.
        let step = TimeDelta::seconds(1);
        let clock = Arc::new(RunawayClock::new(end_of(&ENDS_NOW) - step, step));
        set_clock(&ctx, clock.clone());
        let response = public_get(&server, ROUTE).await;
        assert_eq!(clock.readings(), 1);
        assert_eq!(
            ids_in(&response.json()),
            ids(&[ENDS_NOW, URGENT, ENDS_NEXT, STANDING, MINOR])
        );
    })
    .await;
}

#[tokio::test]
async fn an_edit_and_a_move_to_the_trash_are_in_the_next_answer_with_a_new_tag() {
    with_server_at(suite_now(), |server, ctx, _clock| async move {
        fixtures::load(&ctx.db, &["Notices"]).await;
        let mut tag = header_text(&public_get(&server, ROUTE).await, &ETAG).expect("a tag");
        for (change, id, expected) in [
            // The edits reach the order and the visibility too.
            (
                "priority = 'high'",
                MINOR.id,
                [MINOR, URGENT, ENDS_NEXT, STANDING].as_slice(),
            ),
            (
                "visible_until = '2026-10-14 10:00:00+00'",
                URGENT.id,
                &[MINOR, ENDS_NEXT, STANDING],
            ),
            ("deleted_at = now()", MINOR.id, &[ENDS_NEXT, STANDING]),
        ] {
            write(
                &ctx,
                &format!("UPDATE notices SET {change} WHERE id = {id}"),
            )
            .await;
            // ADR 0016: no server-side cache, so the old tag no longer
            // matches and the whole new answer comes.
            let response = server
                .get(ROUTE)
                .add_header(ORIGIN, SITE_ORIGIN)
                .add_header(IF_NONE_MATCH, tag.clone())
                .await;
            let body = assert_cacheable(&server, &response, ROUTE, change).await;
            assert_eq!(ids_in(&body), ids(expected), "{change}");
            let next = header_text(&response, &ETAG).expect("a tag");
            assert_ne!(next, tag, "{change}");
            tag = next;
        }
    })
    .await;
}

#[tokio::test]
async fn a_message_and_a_link_go_out_as_they_are_stored() {
    with_server_at(suite_now(), |server, ctx, _clock| async move {
        // Plain text that looks like markup, with a line break and a `\u{a0}`:
        // nothing is escaped, decoded, stripped or trimmed on the way.
        write(
            &ctx,
            "INSERT INTO notices (id, message, link, priority, visible_until) VALUES \
             (1, E'<b>Fizika</b> & kémia: 3 < 5, \"szakkör\" &amp; <script>\\n\u{a0}Őszi kör ', \
              '/pages/szakkor?a=1&b=<2>#ő', 'low', '2026-10-14 10:00:00.25+00')",
        )
        .await;
        let response = public_get(&server, ROUTE).await;
        assert_eq!(
            assert_cacheable(&server, &response, ROUTE, "markup").await,
            json!([{
                "id": 1,
                "message":
                    "<b>Fizika</b> & kémia: 3 < 5, \"szakkör\" &amp; <script>\n\u{a0}Őszi kör ",
                "link": "/pages/szakkor?a=1&b=<2>#ő",
                "priority": "low",
                // A fraction of a second, which no save stores, is a part of
                // the instant and is never rounded away.
                "visibleUntil": "2026-10-14T10:00:00.250Z",
            }])
        );
        // §2.1: UTF-8 on the wire, not `\u` escapes.
        let text = response.text();
        assert!(text.contains("<b>Fizika</b> & kémia: 3 < 5"), "{text}");
        assert!(text.contains("#ő"), "{text}");
    })
    .await;
}

#[tokio::test]
async fn any_number_of_notices_is_listed_whole_and_in_order_by_one_query() {
    /// More than any page of the API has.
    const NOTICES: i64 = 151;
    with_server_at(suite_now(), |_server, ctx, _clock| async move {
        // The rows go in through the app's own pool, not the counted one.
        let app = &ctx;
        with_counted_server(app, |server, statements| async move {
            let sent = statements_of(&server, &statements, ROUTE, StatusCode::OK).await;
            assert_eq!(sent.len(), 1, "no notices: {sent:#?}");

            // The priorities take turns, so that each has ids all over.
            write(
                app,
                &format!(
                    "INSERT INTO notices (id, message, priority) \
                     SELECT id, 'Próba ' || id, (ARRAY['medium', 'low', 'high'])[id % 3 + 1] \
                     FROM generate_series(1, {NOTICES}) AS id"
                ),
            )
            .await;
            let sent = statements_of(&server, &statements, ROUTE, StatusCode::OK).await;
            assert_eq!(sent.len(), 1, "{NOTICES} notices: {sent:#?}");
            assert!(sent[0].contains(r#"FROM "notices""#), "{sent:#?}");

            let expected: Vec<i64> = [2, 0, 1]
                .into_iter()
                .flat_map(|rest| (1..=NOTICES).rev().filter(move |id| id % 3 == rest))
                .collect();
            assert_eq!(ids_in(&answer(&server, "many notices").await), expected);
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn without_a_visible_notice_the_answer_is_an_empty_array_and_no_404() {
    with_server_at(suite_now(), |server, ctx, _clock| async move {
        assert_eq!(answer(&server, "no notices").await, json!([]));
        write(
            &ctx,
            "INSERT INTO notices (id, message, priority, visible_until, deleted_at) VALUES \
             (1, 'Lejárt', 'high', '2026-10-14 10:00:00+00', NULL), \
             (2, 'Törölt', 'high', NULL, '2026-10-01 10:00:00+00')",
        )
        .await;
        assert_eq!(answer(&server, "none visible").await, json!([]));
    })
    .await;
}

#[tokio::test]
async fn a_row_that_no_save_would_store_is_left_out_and_logged_once_without_its_text() {
    with_server_at(suite_now(), |server, ctx, _clock| async move {
        fixtures::load(&ctx.db, &["Notices"]).await;
        // No constraint of the table looks at a link's form or at the year of
        // the end, so SQL can write these: a link that a browser would run as
        // code, one that it would read as a path of the page, an end whose
        // year has no text of the wire's form, and an empty link, which is
        // none. An expired one is not looked at.
        write(
            &ctx,
            "INSERT INTO notices (id, message, link, priority, visible_until) VALUES \
             (301, 'Rossz', 'javascript:alert(1)', 'high', NULL), \
             (302, 'Rossz', 'www.example.org', 'low', '2026-12-01 10:00:00+00'), \
             (303, 'Rossz', NULL, 'high', '10000-01-01 00:00:00+00'), \
             (304, 'Link nélkül', '', 'high', NULL), \
             (305, 'Rossz', 'javascript:alert(1)', 'high', '2026-10-01 10:00:00+00')",
        )
        .await;
        let mut expected = vec![json!({
            "id": 304,
            "message": "Link nélkül",
            "link": null,
            "priority": "high",
            "visibleUntil": null,
        })];
        expected.extend(LISTED.iter().map(listed));
        let (log, guard) = Log::capture();
        for _ in 0..2 {
            // The other notices are all there.
            assert_eq!(
                answer(&server, "wrong rows").await,
                Value::from(expected.clone())
            );
        }
        drop(guard);
        let mut named: Vec<(i64, String)> = complaints(&log)
            .iter()
            .map(|(text, line)| {
                assert_eq!(line["level"], "WARN", "{text}");
                assert_eq!(line["fields"]["table"], "notices", "{text}");
                for stored in ["javascript", "www", "Rossz"] {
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
                (303, "unusable_end".to_owned()),
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn an_end_that_chrono_cannot_hold_is_a_500_until_it_is_mended() {
    with_server_at(suite_now(), |server, ctx, _clock| async move {
        fixtures::load(&ctx.db, &["Notices"]).await;
        let set_end = async |end: &str| {
            write(
                &ctx,
                &format!(
                    "UPDATE notices SET visible_until = '{end}' WHERE id = {}",
                    MINOR.id
                ),
            )
            .await;
        };
        // The database holds more than chrono does: `infinity`, and the years
        // up to 294276. The row is not read at all, so it cannot be left out
        // as one that ends after the year 9999 is (public-api.md §7.14).
        for end in ["infinity", "262143-01-01 00:00:00+00"] {
            set_end(end).await;
            let (log, guard) = Log::capture();
            assert_internal_error(&server, ROUTE, ROUTE, end).await;
            drop(guard);
            let lines = complaints(&log);
            assert!(
                lines.iter().any(|(_, line)| line["level"] == "ERROR"
                    && line["fields"]["error.kind"] == "decode"),
                "{end}: {lines:?}"
            );
            assert!(
                lines.iter().all(|(text, _)| !text.contains(MINOR.message)),
                "{end}: {lines:?}"
            );
        }
        // The last day that chrono holds is read, so only its own notice is
        // left out; and with an end of the usual kind every notice is back.
        set_end("262142-12-31 23:59:59+00").await;
        assert_eq!(
            ids_in(&answer(&server, "chrono's last day").await),
            ids(&[URGENT, ENDS_NEXT, STANDING])
        );
        set_end(end_of(&MINOR).to_rfc3339().as_str()).await;
        assert_eq!(ids_in(&answer(&server, "mended").await), ids(&LISTED));
    })
    .await;
}

#[tokio::test]
async fn a_priority_that_the_check_refuses_is_a_500_that_names_the_row_in_the_log() {
    with_server_at(suite_now(), |server, ctx, _clock| async move {
        fixtures::load(&ctx.db, &["Notices"]).await;
        write(
            &ctx,
            &format!(
                "ALTER TABLE notices DROP CONSTRAINT notices_priority_known; \
                 UPDATE notices SET priority = 'urgent' WHERE id = {}",
                MINOR.id
            ),
        )
        .await;
        let (log, guard) = Log::capture();
        assert_internal_error(&server, ROUTE, ROUTE, "an unknown priority").await;
        drop(guard);
        let lines = complaints(&log);
        let named = format!("notice {} has the priority", MINOR.id);
        assert!(
            lines.iter().any(|(text, line)| line["level"] == "ERROR"
                && text.contains(&named)
                && text.contains("notices_priority_known")),
            "{lines:?}"
        );
        assert!(
            lines.iter().all(|(text, _)| !text.contains(MINOR.message)),
            "{lines:?}"
        );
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
    with_server_at(suite_now(), |_server, ctx, _clock| async move {
        fixtures::load(&ctx.db, &["Notices"]).await;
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
