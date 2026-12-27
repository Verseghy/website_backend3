//! `GET /api/v1/diaktoll`, the published issues of the student paper Diáktoll
//! (public-api.md §6.14, §7.17; ADR 0015 §1, ADR 0019 §5, ADR 0023 §4; parity
//! NEW-04), one test per rule.
//!
//! §7.17's tests, on the `Diáktoll issues` fixture of §17.1: the latest date
//! comes first, and of one date the higher id; an unpublished issue and one in
//! the trash are absent; with 101 published issues the oldest is missing;
//! `coverImage` is `null` without a cover; and the address of the legacy PDF
//! is byte for byte the one that the site's viewer has today.
//!
//! Beyond those: an issue is the five members of §6.14 and nothing else of the
//! row, not even the published flag; the addresses are percent-encoded, and
//! the media server answers each with the file, for any origin; an edit is in
//! the next answer with a new `ETag` (ADR 0016); no issue is `[]`; and the
//! `500`s: a missing handle, no database and no free connection. And rows that
//! the admin refuses but a hand could write: a PDF's path that no save accepts
//! leaves the issue out and such a cover is `null`, each logged once without
//! the path; a row that a CHECK of the table refuses is a `500` whose log line
//! names it, and so is a date that the CHECK lets by but that has no calendar
//! day to send; and a date that chrono cannot hold is a `500` too. Such rows
//! are written with SQL, those that a CHECK refuses after it is dropped from
//! the test's own database.
//!
//! Every `200` is checked against the schema that the served OpenAPI document
//! declares, for the headers of §16.2 and for the soft-deleted twins that the
//! fixture has beside its live rows. The rules that every public route shares
//! (trailing slash, methods and `HEAD`, unknown parameters, `304`) are the
//! global suites', whose route sample loads the same fixture. Every text is
//! invented.

use std::{cmp::Reverse, fs, time::Duration};

use axum::http::{
    StatusCode,
    header::{ACCESS_CONTROL_ALLOW_ORIGIN, CONTENT_TYPE, ETAG, IF_NONE_MATCH, ORIGIN},
};
use axum_test::TestServer;
use backend3::{
    controllers::{
        row_warnings::RowWarnings,
        storage::router_for,
        v1::{self, diaktoll::ROUTE, media::PublicMedia},
    },
    domain::{base_url::BaseUrl, public_diaktoll::MAX_ISSUES},
};
use loco_rs::app::AppContext;
use sea_orm::{ConnectOptions, TransactionTrait};
use serde_json::{Value, json};

use super::{
    admin_posts_write::write,
    public_archive::{assert_cacheable, assert_internal_error, statements_of, with_counted_server},
    request_log::Log,
};
use crate::support::{
    CLI_MEDIA_PUBLIC_BASE_URL, SITE_ORIGIN, TempMedia,
    admin_probe::probe_server,
    concurrent::with_pool,
    fixtures::{
        self,
        diaktoll_issues::{FixtureIssue, LEGACY, LISTED, SPECIAL, SPRING, TRASHED, UNPUBLISHED},
    },
    header_text, public_get, test_server, time_limit, with_server,
};

/// The host of every media URL in the test configuration, whose base is
/// `http://localhost/storage`.
const MEDIA_HOST: &str = "http://localhost";

/// The answer now, checked by [`assert_cacheable`].
async fn answer(server: &TestServer, context: &str) -> Value {
    let response = public_get(server, ROUTE).await;
    assert_cacheable(server, &response, ROUTE, context).await
}

/// The ids of the issues of `answer`, in order.
fn ids_in(answer: &Value) -> Vec<i64> {
    answer
        .as_array()
        .expect("an array")
        .iter()
        .map(|issue| issue["id"].as_i64().expect("an id"))
        .collect()
}

/// The ids of `issues`, in the order given.
fn ids(issues: &[FixtureIssue]) -> Vec<i64> {
    issues.iter().map(|issue| issue.id).collect()
}

/// A fixture's issue as §6.14 writes it, all five members, with the day and
/// the encoded paths as the fixture spells them.
fn listed(issue: &FixtureIssue) -> Value {
    let url = |(_, encoded): (&str, &str)| format!("{MEDIA_HOST}/storage/{encoded}");
    json!({
        "id": issue.id,
        "title": issue.title,
        "issueDate": issue.date.1,
        "coverImage": issue.cover_image.map(url),
        "pdf": url(issue.pdf),
    })
}

/// Inserts an issue of 1 May 2026, later than every listed one of the
/// fixture, as SQL by hand would.
///
/// - `id`: its id.
/// - `columns`: further columns, each after a comma, and `values` theirs.
fn insert(id: i64, columns: &str, values: &str) -> String {
    format!(
        "INSERT INTO diaktoll_issues (id, title, published{columns}) VALUES \
         ({id}, 'Rossz', true{values})"
    )
}

/// The Budapest midnight of 1 May 2026, as an SQL literal.
const MAY_DAY: &str = "'2026-05-01 00:00:00+02'";

/// The warnings and errors among the lines that `log` took.
fn complaints(log: &Log) -> Vec<(String, Value)> {
    log.take()
        .into_iter()
        .filter(|(_, line)| line["level"] == "WARN" || line["level"] == "ERROR")
        .collect()
}

/// Asserts that the fixture's list is a `500` for as long as the table holds
/// the issue 401 with `values`, that an error line of the log has `named` and
/// that no line has the issue's title or its file's name.
///
/// - `server`, `ctx`: the app, with the `Diáktoll issues` fixture loaded.
/// - `columns`, `values`: the row, as [`insert`] takes them; the file's name
///   is `titkos`.
/// - `named`: the text of the log line, which names the row.
async fn assert_row_is_a_500(
    server: &TestServer,
    ctx: &AppContext,
    columns: &str,
    values: &str,
    named: &str,
) {
    write(ctx, &insert(401, columns, values)).await;
    let (log, guard) = Log::capture();
    assert_internal_error(server, ROUTE, ROUTE, named).await;
    drop(guard);
    let logged = complaints(&log);
    assert!(
        logged
            .iter()
            .any(|(text, line)| line["level"] == "ERROR" && text.contains(named)),
        "{named}: {logged:?}"
    );
    for (text, _) in &logged {
        assert!(!text.contains("titkos"), "{text}");
        assert!(!text.contains("Rossz"), "{text}");
    }
    // Without the row the list is there again.
    write(ctx, "DELETE FROM diaktoll_issues WHERE id = 401").await;
    assert_eq!(ids_in(&answer(server, named).await), ids(&LISTED));
}

#[tokio::test]
async fn the_published_issues_come_by_date_the_latest_first_and_then_by_id() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Diáktoll issues"]).await;
        let (log, guard) = Log::capture();
        // The whole answer, every member of each: neither the unpublished
        // one, nor the one in the trash, nor a twin.
        assert_eq!(
            answer(&server, "the fixture").await,
            Value::from_iter(LISTED.iter().map(listed))
        );
        // What an editor chose to hide is no fault to report.
        assert_eq!(complaints(&log), []);
        drop(guard);
        // Two issues of one date go by their ids.
        assert_eq!(SPRING.date, SPECIAL.date);

        // Each is hidden for its own reason alone: without it, the issue is
        // listed at its place, before the earlier ones.
        write(
            &ctx,
            &format!(
                "UPDATE diaktoll_issues SET published = true WHERE id = {}; \
                 UPDATE diaktoll_issues SET deleted_at = NULL WHERE id = {}",
                UNPUBLISHED.id, TRASHED.id
            ),
        )
        .await;
        assert_eq!(
            ids_in(&answer(&server, "nothing hidden").await),
            ids(&[TRASHED, UNPUBLISHED, SPRING, SPECIAL, LEGACY])
        );
    })
    .await;
}

#[tokio::test]
async fn an_issue_has_exactly_the_five_members_and_no_published_flag() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Diáktoll issues"]).await;
        let answer = answer(&server, "the members").await;
        for issue in answer.as_array().expect("an array") {
            let mut members: Vec<&str> = issue
                .as_object()
                .expect("an object")
                .keys()
                .map(String::as_str)
                .collect();
            members.sort_unstable();
            assert_eq!(
                members,
                ["coverImage", "id", "issueDate", "pdf", "title"],
                "{issue}"
            );
        }
        // §2.1: without a cover the member is `null`, never left out.
        assert_eq!(answer[2].get("coverImage"), Some(&Value::Null));
    })
    .await;
}

#[tokio::test]
async fn only_the_100_newest_issues_are_listed_by_one_query_that_caps_them() {
    with_server(|_server, ctx| async move {
        // The rows go in through the app's own pool, not the counted one.
        let app = &ctx;
        with_counted_server(app, |server, statements| async move {
            // 101 published issues. The date of each is some days after the
            // first of 2020, in an order that is not that of the ids, and the
            // two earliest share one. Two later ones are hidden, and take no
            // place of the 100.
            let days_after = |id: i64| (id * 37 % 101).max(1);
            write(
                app,
                "INSERT INTO diaktoll_issues (id, title, date, pdf, published, deleted_at) \
                 SELECT id, 'Szám ' || id, \
                 (TIMESTAMP '2020-01-01 00:00:00' + greatest(id * 37 % 101, 1) * INTERVAL '1 day') \
                 AT TIME ZONE 'Europe/Budapest', \
                 'uploads/diaktoll/' || id || '.pdf', id <> 201, \
                 CASE WHEN id = 202 THEN TIMESTAMPTZ '2026-10-01 10:00:00+00' END \
                 FROM generate_series(1, 202) AS id WHERE id <= 101 OR id > 200; \
                 UPDATE diaktoll_issues SET date = '2026-05-01 00:00:00+02' WHERE id > 200",
            )
            .await;
            let mut newest_first: Vec<i64> = (1..=101).collect();
            newest_first.sort_unstable_by_key(|&id| Reverse((days_after(id), id)));

            // The cap is the query's, so no more rows than that are read.
            let sent = statements_of(&server, &statements, ROUTE, StatusCode::OK).await;
            assert_eq!(sent.len(), 1, "{sent:#?}");
            assert!(sent[0].contains(r#"FROM "diaktoll_issues""#), "{sent:#?}");
            assert!(sent[0].contains("LIMIT"), "{sent:#?}");

            // public-api.md §7.17, §10: the 100 newest, and the oldest is the
            // one that is missing: of the earliest date, the lower id.
            assert_eq!(MAX_ISSUES, 100);
            let oldest = newest_first.pop().expect("101 issues");
            assert_eq!(oldest, 71);
            assert_eq!(newest_first.last(), Some(&101));
            assert_eq!(newest_first.len(), 100);
            assert_eq!(ids_in(&answer(&server, "101 issues").await), newest_first);

            // The cap alone kept it out: with one issue fewer it is the last.
            let newest = newest_first.remove(0);
            write(
                app,
                &format!("UPDATE diaktoll_issues SET published = false WHERE id = {newest}"),
            )
            .await;
            newest_first.push(oldest);
            assert_eq!(ids_in(&answer(&server, "100 issues").await), newest_first);
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn the_legacy_pdf_has_the_address_that_the_sites_viewer_has_today() {
    /// The `src` of the site's viewer, as it is written in
    /// `website_frontend@f74c765:apps/frontend/src/app/modules/misc/modules/diaktoll-viewer/components/viewer/viewer.component.html`.
    const VIEWER_SRC: &str = "https://backend.microshift.verseghy-gimnazium.net/storage/uploads/diaktoll/ujsag_final_2021osz.pdf";
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Diáktoll issues"]).await;
        // The media base of production (public-api.md §2.3).
        let base = BaseUrl::parse(CLI_MEDIA_PUBLIC_BASE_URL).expect("a base");
        ctx.shared_store.insert(PublicMedia { base });
        let response = public_get(&server, ROUTE).await;
        let issues = assert_cacheable(&server, &response, ROUTE, "production's base").await;
        assert_eq!(issues[2]["id"], LEGACY.id);
        assert_eq!(issues[2]["pdf"], VIEWER_SRC);
        // The bytes of the body too: JSON could escape a `/`.
        let member = format!(r#""pdf":"{VIEWER_SRC}""#);
        assert!(response.text().contains(&member), "{}", response.text());
    })
    .await;
}

#[tokio::test]
async fn the_media_server_answers_each_address_with_the_file_for_any_origin() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Diáktoll issues"]).await;
        let media = TempMedia::new();
        let root = &media.settings().root;
        // Each file holds its own path, so that a wrong file shows.
        for issue in &LISTED {
            for (stored, _) in [Some(issue.pdf), issue.cover_image].into_iter().flatten() {
                let file = root.join(stored);
                fs::create_dir_all(file.parent().expect("a folder")).expect("the folder");
                fs::write(&file, stored).expect("the file");
            }
        }
        // backend3's own media server, which keeps the contract of ADR 0015
        // §1 as nginx does (`tests/media_contract/`).
        let storage = test_server(router_for(root));
        let answer = answer(&server, "the addresses").await;
        for (issue, sent) in LISTED.iter().zip(answer.as_array().expect("an array")) {
            for (stored, address, content_type) in [
                (Some(issue.pdf), &sent["pdf"], "application/pdf"),
                (issue.cover_image, &sent["coverImage"], "image/jpeg"),
            ] {
                let Some((stored, _)) = stored else {
                    continue;
                };
                let address = address.as_str().expect("an address");
                let path = address.strip_prefix(MEDIA_HOST).expect(address);
                // As the viewer loads it: a cross-origin `GET` (§6.14).
                let file = storage.get(path).add_header(ORIGIN, SITE_ORIGIN).await;
                assert_eq!(file.status_code(), StatusCode::OK, "{address}");
                assert_eq!(file.text(), stored, "{address}");
                assert_eq!(
                    header_text(&file, &ACCESS_CONTROL_ALLOW_ORIGIN).as_deref(),
                    Some("*"),
                    "{address}"
                );
                assert_eq!(
                    header_text(&file, &CONTENT_TYPE).as_deref(),
                    Some(content_type),
                    "{address}"
                );
            }
        }
    })
    .await;
}

#[tokio::test]
async fn an_edit_and_a_withdrawal_are_in_the_next_answer_with_a_new_tag() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Diáktoll issues"]).await;
        let revalidate = |tag: String| {
            server
                .get(ROUTE)
                .add_header(ORIGIN, SITE_ORIGIN)
                .add_header(IF_NONE_MATCH, tag)
        };
        let first = public_get(&server, ROUTE).await;
        let mut tag = header_text(&first, &ETAG).expect("a tag");

        // A change that no answer shows leaves the tag alone.
        write(
            &ctx,
            &format!(
                "UPDATE diaktoll_issues SET title = 'Más' WHERE id = {}; \
                 UPDATE diaktoll_issues SET updated_at = updated_at + interval '1 day' \
                 WHERE id = {}",
                UNPUBLISHED.id, SPRING.id
            ),
        )
        .await;
        let same = revalidate(tag.clone()).await;
        assert_eq!(same.status_code(), StatusCode::NOT_MODIFIED);

        for (change, id, expected) in [
            // A later date moves the issue up.
            (
                "date = '2026-04-18 00:00:00+02'",
                SPECIAL.id,
                vec![SPECIAL, SPRING, LEGACY],
            ),
            ("published = false", SPRING.id, vec![SPECIAL, LEGACY]),
            ("deleted_at = now()", SPECIAL.id, vec![LEGACY]),
            // One that was withdrawn comes back to its place.
            ("published = true", SPRING.id, vec![SPRING, LEGACY]),
        ] {
            write(
                &ctx,
                &format!("UPDATE diaktoll_issues SET {change} WHERE id = {id}"),
            )
            .await;
            let changed = revalidate(tag.clone()).await;
            let body = assert_cacheable(&server, &changed, ROUTE, change).await;
            assert_eq!(ids_in(&body), ids(&expected), "{change}");
            let new_tag = header_text(&changed, &ETAG).expect("a tag");
            assert_ne!(new_tag, tag, "{change}");
            tag = new_tag;
            let fresh = revalidate(tag.clone()).await;
            assert_eq!(fresh.status_code(), StatusCode::NOT_MODIFIED, "{change}");
        }
    })
    .await;
}

#[tokio::test]
async fn without_a_published_issue_the_answer_is_an_empty_array_and_no_404() {
    with_server(|server, ctx| async move {
        assert_eq!(answer(&server, "no issues").await, json!([]));
        fixtures::load(&ctx.db, &["Diáktoll issues"]).await;
        write(&ctx, "UPDATE diaktoll_issues SET published = false").await;
        assert_eq!(answer(&server, "none published").await, json!([]));
    })
    .await;
}

#[tokio::test]
async fn a_path_that_no_save_accepts_is_never_sent_and_logged_once_without_its_text() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Diáktoll issues"]).await;
        // The table's CHECKs look at the folder alone, so SQL can write these:
        // a PDF that is the folder itself, one that climbs out of it, one that
        // is another kind of file, and a cover that is no image. One that is
        // not published is not looked at.
        let columns = ", date, pdf, cover_image";
        let rows = [
            (301, "'uploads/diaktoll/'", "NULL"),
            (302, "'uploads/diaktoll/../titkos.pdf'", "NULL"),
            (
                303,
                "'uploads/diaktoll/titkos.docx'",
                "'uploads/titkos.txt'",
            ),
            (304, "'uploads/diaktoll/majus.pdf'", "'uploads/titkos.txt'"),
            (305, "'uploads/diaktoll/titkos.docx'", "NULL"),
        ];
        for (id, pdf, cover) in rows {
            let values = format!(", {MAY_DAY}, {pdf}, {cover}");
            write(&ctx, &insert(id, columns, &values)).await;
        }
        write(
            &ctx,
            "UPDATE diaktoll_issues SET published = false WHERE id = 305",
        )
        .await;
        let mut expected = vec![json!({
            "id": 304,
            "title": "Rossz",
            "issueDate": "2026-05-01",
            "coverImage": null,
            "pdf": "http://localhost/storage/uploads/diaktoll/majus.pdf",
        })];
        expected.extend(LISTED.iter().map(listed));
        let (log, guard) = Log::capture();
        for _ in 0..2 {
            // The other issues are all there.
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
                assert_eq!(line["fields"]["table"], "diaktoll_issues", "{text}");
                for stored in ["titkos", "majus", "Rossz"] {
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
                (301, "unusable_pdf".to_owned()),
                (302, "unusable_pdf".to_owned()),
                (303, "unusable_pdf".to_owned()),
                (304, "unusable_cover".to_owned()),
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn a_row_that_the_checks_refuse_is_a_500_that_names_the_row_in_the_log() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Diáktoll issues"]).await;
        // The CHECKs keep these out of the table, so the test's own database
        // loses them first.
        write(
            &ctx,
            "ALTER TABLE diaktoll_issues \
             DROP CONSTRAINT diaktoll_issues_date_budapest_midnight, \
             DROP CONSTRAINT diaktoll_issues_pdf_in_folder, \
             DROP CONSTRAINT diaktoll_issues_cover_image_in_uploads",
        )
        .await;
        for (columns, values, named) in [
            (
                ", date, pdf",
                format!(", {MAY_DAY}, 'uploads/titkos.pdf'"),
                "Diáktoll issue 401 has a PDF outside uploads/diaktoll/, which the \
                 diaktoll_issues_pdf_in_folder CHECK refuses",
            ),
            (
                ", date, pdf, cover_image",
                format!(", {MAY_DAY}, 'uploads/diaktoll/titkos.pdf', 'titkos.png'"),
                "Diáktoll issue 401 has a cover outside uploads/, which the \
                 diaktoll_issues_cover_image_in_uploads CHECK refuses",
            ),
            (
                ", date, pdf",
                ", '2026-05-01 00:00:00+00', 'uploads/diaktoll/titkos.pdf'".to_owned(),
                "Diáktoll issue 401: the stored date has no calendar day to send",
            ),
        ] {
            assert_row_is_a_500(&server, &ctx, columns, &values, named).await;
        }
    })
    .await;
}

#[tokio::test]
async fn a_date_without_a_day_to_send_is_a_500_that_names_the_row_although_the_check_takes_it() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Diáktoll issues"]).await;
        // PostgreSQL's midnights, which the CHECK asks for, so no constraint
        // is dropped here. After 2099 chrono-tz knows no summer time (ADR
        // 0041 §2), and a year of five digits has no `YYYY-MM-DD`.
        for (date, named) in [
            (
                "2150-07-01 00:00:00+02",
                "Diáktoll issue 401: the stored date has no calendar day to send: \
                 2150-06-30 22:00:00 UTC is 2150-06-30 23:00:00 in Budapest",
            ),
            (
                "10000-01-01 00:00:00+01",
                "Diáktoll issue 401: the stored date has no calendar day to send: \
                 year 10000 is outside 0001 to 9999",
            ),
        ] {
            let values = format!(", '{date}', 'uploads/diaktoll/titkos.pdf'");
            assert_row_is_a_500(&server, &ctx, ", date, pdf", &values, named).await;
        }
        // The last summer that both sides know, and a winter day after it,
        // are days like any other.
        for (id, date) in [
            (403, "2099-07-01 00:00:00+02"),
            (404, "2150-01-01 00:00:00+01"),
        ] {
            let values = format!(", '{date}', 'uploads/diaktoll/a.pdf'");
            write(&ctx, &insert(id, ", date, pdf", &values)).await;
        }
        let answer = answer(&server, "days that both sides know").await;
        assert_eq!(answer[0]["issueDate"], "2150-01-01");
        assert_eq!(answer[1]["issueDate"], "2099-07-01");
    })
    .await;
}

#[tokio::test]
async fn a_date_that_chrono_cannot_hold_is_a_500_until_it_is_mended() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Diáktoll issues"]).await;
        // The CHECK of the midnight lets PostgreSQL's `infinity` by.
        let values = ", 'infinity', 'uploads/diaktoll/a.pdf'";
        write(&ctx, &insert(402, ", date, pdf", values)).await;
        assert_internal_error(&server, ROUTE, ROUTE, "infinity").await;
        write(
            &ctx,
            &format!("UPDATE diaktoll_issues SET date = {MAY_DAY} WHERE id = 402"),
        )
        .await;
        let answer = answer(&server, "mended").await;
        assert_eq!(answer[0]["id"], 402);
        assert_eq!(answer[0]["issueDate"], "2026-05-01");
    })
    .await;
}

#[tokio::test]
async fn a_missing_handle_and_a_closed_pool_are_a_500_without_internal_details() {
    with_server(|server, ctx| async move {
        let media = ctx.shared_store.remove::<PublicMedia>().expect("stored");
        assert_internal_error(&server, ROUTE, ROUTE, "without the media handle").await;
        ctx.shared_store.insert(media);
        let warnings = ctx.shared_store.remove::<RowWarnings>().expect("stored");
        assert_internal_error(&server, ROUTE, ROUTE, "without the once-log").await;
        ctx.shared_store.insert(warnings);
        assert_eq!(answer(&server, "with both").await, json!([]));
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
        fixtures::load(&ctx.db, &["Diáktoll issues"]).await;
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
            // One connection is all that the route needs.
            assert_eq!(
                ids_in(&answer(&server, "a free connection").await),
                ids(&LISTED)
            );
        }))
        .await;
    })
    .await;
}
