//! `GET /api/admin/dashboard`, the figures of the admin's landing page (parity
//! NEW-12, NAV-02; ADR 0007 §4, §5, ADR 0016 §2, ADR 0019 §6).
//!
//! Who may call it: every signed-in account, and nobody without a full session
//! (`401`). What it answers, `no-store`: one member per section that the
//! account may see and no word of the others, so `{}` to an account that may
//! see none, never a `403`. A section that the account may not see is not read
//! either. The published posts by month, author and label and the most-read
//! posts go to `edit posts`, the waiting drafts to `edit posts` with `publish
//! posts`, the canteen coverage to `edit canteens`, the most-read pages to
//! `edit pages`, what the uploads volume holds to `manage media`, and the edits
//! per user to the `admin` role alone, which no extra grant stands in for.
//!
//! The months and the days follow the app clock in Budapest. Behind the in-memory cache of
//! the other configurations the answers are those of the `Null` cache, and a
//! figure that an admin's request cached reaches nobody who may not see it. The
//! images that the admin uploads one by one count with the save that they
//! belong to, whichever route takes them.
//! It writes nothing. Every account and record is invented; which posts, reads,
//! edits and canteen days count is tested on the models
//! (`tests/models/dashboard.rs` and the files beside it), and many people who
//! open the dashboard at once in `super::admin_dashboard_turns`.

use std::sync::Arc;

use axum::http::{Method, StatusCode, header::COOKIE};
use axum_test::{TestResponse, TestServer};
use backend3::{
    controllers::admin::routes::routes,
    domain::{
        authz::{Permission, Role},
        session::SessionScope,
        session_cookie::SESSION_COOKIE_NAME,
    },
    models::users::Model as User,
};
use chrono::{DateTime, Utc};
use loco_rs::app::AppContext;
use serde_json::{Value, json};

use super::{
    admin_authors_trash::use_owned_volume,
    admin_entity_images::{OWNERS, create},
    admin_media_upload::post_parts,
    admin_posts_image::still_gif,
    admin_posts_write::{granted, totals, write},
};
use crate::support::{
    admin_probe::{account_with, probe_server, session_token},
    caches::memory_cache,
    trash::call,
    with_server_at,
};

/// The route.
const DASHBOARD: &str = "/api/admin/dashboard";

/// The names of the sections, as the answer has them.
const SECTIONS: [&str; 7] = [
    "waiting_drafts",
    "canteen_coverage",
    "post_statistics",
    "most_read_posts",
    "most_read_pages",
    "edits_per_user",
    "media_storage",
];

/// The published post 1 of December 2026 with a label and an author, and the
/// draft 2 without either; what the last good scan of the uploads volume
/// stored, after which one failed; a canteen day on every weekday from 22
/// December to 4 January but New Year's Day; a page; and reads of the post, the
/// draft and the page.
pub(super) const ROWS: &str = "INSERT INTO labels (id, name, color) VALUES (1, 'Hírek', '#123456'); \
     INSERT INTO authors (id, name) VALUES (7, 'Próba szakkör'); \
     INSERT INTO posts (id, title, date, color, published, author_id, index_image, \
     preview_token, created_at) VALUES \
     (1, 'Megjelent', '2026-11-30 23:00+00', '#123456', true, 7, 'index/a.jpg', 'token1', \
      '2026-11-02 08:00+00'), \
     (2, 'Vázlat', NULL, '#123456', false, NULL, NULL, 'token2', '2026-11-03 08:00+00'); \
     INSERT INTO post_labels (post_id, label_id) VALUES (1, 1); \
     INSERT INTO media_storage_scans (id, measured_at, failed_at) VALUES \
     (1, '2026-12-20 02:30+00', '2026-12-21 02:30+00'); \
     INSERT INTO media_storage_folders (kind, name, bytes, files) VALUES \
     ('trash', '', 9, 1), ('root', '', 5, 1), ('folder', 'uploads', 700, 3); \
     INSERT INTO canteen_days (date) SELECT day AT TIME ZONE 'Europe/Budapest' \
     FROM generate_series(TIMESTAMP '2026-12-22', '2027-01-04', '1 day') AS day \
     WHERE day <> '2027-01-01'; \
     INSERT INTO pages (id, title, slug, published) VALUES (3, 'Rólunk', 'rolunk', true); \
     INSERT INTO public_read_counts (day, resource, resource_id, reads) VALUES \
     ('2026-12-21 23:00+00', 'post', 1, 5), ('2026-12-09 23:00+00', 'post', 1, 20), \
     ('2026-12-21 23:00+00', 'post', 2, 99), ('2026-12-09 23:00+00', 'page', 3, 8)";

/// The name of the person whose edits [`EDITS`] holds.
const EDITOR: &str = "Szerkesztő Szilvia";

/// The account 900, [`EDITOR`], deactivated since, with an edit in the last 30
/// days and one more in the last 90.
pub(super) const EDITS: &str = "INSERT INTO users (id, pid, name, email, active) VALUES \
     (900, gen_random_uuid(), 'Szerkesztő Szilvia', 'szilvia@example.test', false); \
     INSERT INTO activity_log (actor_kind, actor_id, action, entity_type, entity_id, \
     occurred_at, request_id) VALUES \
     ('user', 900, 'update', 'posts', 1, '2026-12-01 08:00+00', 'r1'), \
     ('user', 900, 'update', 'posts', 1, '2026-10-10 08:00+00', 'r2')";

/// The instant at which the tests start: 22 December 2026 in Budapest.
pub(super) fn december() -> DateTime<Utc> {
    "2026-12-22T09:00:00Z".parse().expect("an instant")
}

/// The dashboard as `user` reads it, or without a session.
pub(super) async fn read(
    server: &TestServer,
    ctx: &AppContext,
    user: Option<&User>,
) -> TestResponse {
    call(server, ctx, Method::GET, DASHBOARD, user).await
}

/// The body of a successful, `no-store` answer.
pub(super) fn body(response: &TestResponse, case: &str) -> Value {
    assert_eq!(
        response.status_code(),
        StatusCode::OK,
        "{case}: {}",
        response.text()
    );
    assert_eq!(response.header("cache-control"), "no-store", "{case}");
    response.json()
}

/// The sections that an answer has, in [`SECTIONS`]' order; it fails on a
/// member that is no section.
pub(super) fn sections(body: &Value, case: &str) -> Vec<&'static str> {
    let members = body.as_object().expect("an object");
    let found: Vec<_> = SECTIONS
        .into_iter()
        .filter(|section| members.contains_key(*section))
        .collect();
    assert_eq!(members.len(), found.len(), "{case}: {body}");
    found
}

/// The accounts of the four roles, of no role and of the extra grants that
/// matter, each with the sections that it sees.
pub(super) async fn viewers(ctx: &AppContext) -> Vec<(User, &'static [&'static str])> {
    let edit = Permission::EditPosts;
    let publish = Permission::PublishPosts;
    let media = Permission::ManageMedia;
    let canteens = Permission::EditCanteens;
    let pages = Permission::EditPages;
    let others: Vec<_> = Permission::ALL
        .into_iter()
        .filter(|permission| ![edit, media, canteens, pages].contains(permission))
        .collect();
    vec![
        (
            account_with(ctx, "iro@example.test", &[Role::Writer], &[], |_| {}).await,
            &["post_statistics", "most_read_posts", "media_storage"][..],
        ),
        (
            account_with(ctx, "titkar@example.test", &[Role::Secretary], &[], |_| {}).await,
            &["canteen_coverage"],
        ),
        (
            account_with(ctx, "fo@example.test", &[Role::Supervisor], &[], |_| {}).await,
            &[
                "waiting_drafts",
                "post_statistics",
                "most_read_posts",
                "media_storage",
            ],
        ),
        (
            account_with(ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await,
            &SECTIONS,
        ),
        (granted(ctx, "senki@example.test", &[]).await, &[]),
        (
            granted(ctx, "bejegyzesek@example.test", &[edit]).await,
            &["post_statistics", "most_read_posts"],
        ),
        (
            granted(ctx, "mindketto@example.test", &[edit, publish]).await,
            &["waiting_drafts", "post_statistics", "most_read_posts"],
        ),
        (
            granted(ctx, "media@example.test", &[media]).await,
            &["media_storage"],
        ),
        (
            granted(ctx, "menza@example.test", &[canteens]).await,
            &["canteen_coverage"],
        ),
        (
            granted(ctx, "oldalak@example.test", &[pages]).await,
            &["most_read_pages"],
        ),
        // Every permission there is and no role: all but the people's edits.
        (
            granted(ctx, "minden@example.test", &Permission::ALL).await,
            &[
                "waiting_drafts",
                "canteen_coverage",
                "post_statistics",
                "most_read_posts",
                "most_read_pages",
                "media_storage",
            ],
        ),
        // `publish posts` without `edit posts`, `view logs`, and every other
        // permission that no section asks for.
        (granted(ctx, "minden-mas@example.test", &others).await, &[]),
    ]
}

#[tokio::test]
async fn each_account_gets_the_sections_of_its_permissions_and_no_word_of_the_others() {
    with_server_at(december(), |server, ctx, _clock| async move {
        write(&ctx, ROWS).await;
        write(&ctx, EDITS).await;
        let viewers = viewers(&ctx).await;
        let before = totals(&ctx).await;
        for (user, expected) in &viewers {
            let case = format!("{:?}", user.email);
            let answer = body(&read(&server, &ctx, Some(user)).await, &case);
            assert_eq!(sections(&answer, &case), *expected, "{case}");
            // The person is named to the `admin` role and to nobody else.
            assert_eq!(
                answer.to_string().contains(EDITOR),
                expected.contains(&"edits_per_user"),
                "{case}"
            );
        }
        assert_eq!(totals(&ctx).await, before, "a read writes nothing");

        // Without a session, and with one that may only change its password.
        let refused = read(&server, &ctx, None).await;
        assert_eq!(refused.status_code(), StatusCode::UNAUTHORIZED);
        assert_eq!(refused.json::<Value>()["error"], "unauthorized");
        let token = session_token(&ctx, &viewers[3].0, SessionScope::PasswordChange);
        let refused = server
            .get(DASHBOARD)
            .add_header(COOKIE, format!("{SESSION_COOKIE_NAME}={token}"))
            .await;
        assert_eq!(refused.status_code(), StatusCode::UNAUTHORIZED);
    })
    .await;
}

#[tokio::test]
async fn the_figures_have_the_documented_form_and_follow_the_app_clock() {
    with_server_at(december(), |server, ctx, clock| async move {
        write(&ctx, ROWS).await;
        write(&ctx, EDITS).await;
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let answer = body(&read(&server, &ctx, Some(&admin)).await, "december");
        let ranking = |id: i64, name: &str| {
            json!({ "rows": [{ "id": id, "name": name, "posts": 1 }], "others": 0 })
        };
        let months: Vec<Value> = (1..=12)
            .rev()
            .map(|month| {
                json!({
                    "month": format!("2026-{month:02}-01"),
                    "posts": i64::from(month == 12),
                })
            })
            .collect();
        assert_eq!(
            answer,
            json!({
                "waiting_drafts": {
                    "total": 1,
                    "oldest": [{
                        "id": 2,
                        "title": "Vázlat",
                        "author_name": null,
                        "created_at": "2026-11-03T08:00:00Z",
                    }],
                },
                "canteen_coverage": {
                    "first": "2026-12-22",
                    "last": "2027-01-04",
                    "weeks": [{
                        "week": { "iso_year": 2026, "iso_week": 53 },
                        "days": ["2027-01-01"],
                    }],
                },
                "post_statistics": {
                    "months": months,
                    "authors": ranking(7, "Próba szakkör"),
                    "labels": ranking(1, "Hírek"),
                },
                "most_read_posts": {
                    "last_7_days": [{ "id": 1, "title": "Megjelent", "reads": 5 }],
                    "last_30_days": [{ "id": 1, "title": "Megjelent", "reads": 25 }],
                },
                "most_read_pages": {
                    "last_7_days": [],
                    "last_30_days": [{ "id": 3, "title": "Rólunk", "reads": 8 }],
                },
                "edits_per_user": {
                    "rows": [{
                        "id": 900,
                        "name": EDITOR,
                        "active": false,
                        "last_90_days": 2,
                        "last_30_days": 1,
                    }],
                    "others": 0,
                },
                "media_storage": {
                    "measurement": {
                        "measured_at": "2026-12-20T02:30:00Z",
                        "total_bytes": 714,
                        "total_files": 5,
                        "places": [
                            { "kind": "folder", "name": "uploads", "bytes": 700, "files": 3 },
                            { "kind": "root", "name": "", "bytes": 5, "files": 1 },
                            { "kind": "trash", "name": "", "bytes": 9, "files": 1 },
                        ],
                        "other_folders": 0,
                    },
                    "failed_at": "2026-12-21T02:30:00Z",
                },
            })
        );

        // The new year begins in Budapest at 23:00 UTC.
        clock.set("2026-12-31T23:00:00Z".parse().expect("an instant"));
        let answer = body(&read(&server, &ctx, Some(&admin)).await, "january");
        let months = &answer["post_statistics"]["months"];
        assert_eq!(months[0], json!({ "month": "2027-01-01", "posts": 0 }));
        assert_eq!(months[1], json!({ "month": "2026-12-01", "posts": 1 }));
        assert_eq!(months.as_array().map(Vec::len), Some(12));
        // So does the new day of the other sections.
        assert_eq!(answer["canteen_coverage"]["first"], "2027-01-01");
        assert_eq!(
            answer["canteen_coverage"]["weeks"][0]["days"],
            json!(["2027-01-01"])
        );
        assert_eq!(answer["most_read_posts"]["last_7_days"], json!([]));
        assert_eq!(answer["most_read_posts"]["last_30_days"][0]["reads"], 25);
        let person = &answer["edits_per_user"]["rows"][0];
        assert_eq!((&person["last_90_days"], &person["last_30_days"]), (&json!(2), &json!(0)));
    })
    .await;
}

#[tokio::test]
async fn behind_a_warm_cache_every_account_still_gets_its_own_sections() {
    with_server_at(december(), |server, ctx, _clock| async move {
        write(&ctx, ROWS).await;
        write(&ctx, EDITS).await;
        let viewers = viewers(&ctx).await;
        // The same application over the in-memory cache of the other
        // configurations; `ctx` has the `Null` one.
        let mut cached = ctx.clone();
        cached.cache = Arc::new(memory_cache());
        let behind_cache = probe_server(&cached, routes());
        let admin = &viewers[3].0;
        body(&read(&behind_cache, &cached, Some(admin)).await, "warm");
        for (user, _) in &viewers {
            let case = format!("{:?}", user.email);
            assert_eq!(
                body(&read(&behind_cache, &cached, Some(user)).await, &case),
                body(&read(&server, &ctx, Some(user)).await, &case),
                "{case}"
            );
        }

        // What the cache keeps is not read again: the published draft shows
        // only without it.
        write(
            &ctx,
            "UPDATE posts SET published = true, author_id = 7, index_image = 'index/b.jpg', \
             date = '2026-11-30 23:00+00' WHERE id = 2",
        )
        .await;
        for (server, ctx, total) in [(&behind_cache, &cached, 1), (&server, &ctx, 0)] {
            let answer = body(&read(server, ctx, Some(admin)).await, "published");
            assert_eq!(answer["waiting_drafts"]["total"], total);
        }
    })
    .await;
}

#[tokio::test]
async fn before_the_first_scan_the_media_storage_has_no_figures() {
    with_server_at(december(), |server, ctx, _clock| async move {
        let editor = granted(&ctx, "media@example.test", &[Permission::ManageMedia]).await;
        assert_eq!(
            body(&read(&server, &ctx, Some(&editor)).await, "no scan"),
            json!({ "media_storage": { "measurement": null, "failed_at": null } })
        );
    })
    .await;
}

#[tokio::test]
async fn a_section_that_the_account_may_not_see_is_not_read() {
    with_server_at(december(), |server, ctx, _clock| async move {
        let viewers = viewers(&ctx).await;
        write(
            &ctx,
            "ALTER TABLE posts RENAME TO posts_away; \
             ALTER TABLE pages RENAME TO pages_away; \
             ALTER TABLE canteen_days RENAME TO days_away; \
             ALTER TABLE media_storage_scans RENAME TO scans_away",
        )
        .await;
        for (user, sections) in &viewers {
            let case = format!("{:?}", user.email);
            let response = read(&server, &ctx, Some(user)).await;
            if sections.is_empty() {
                assert_eq!(body(&response, &case), json!({}), "{case}");
            } else {
                assert_eq!(
                    response.status_code(),
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "{case}"
                );
                assert_eq!(response.header("cache-control"), "no-store", "{case}");
            }
        }
    })
    .await;
}

#[tokio::test]
async fn the_edits_of_the_people_are_read_for_the_admin_role_alone() {
    with_server_at(december(), |server, ctx, _clock| async move {
        write(&ctx, ROWS).await;
        let viewers = viewers(&ctx).await;
        // With the table of the edits away, and nothing else, only the answers
        // that hold them fail: for anybody else the server does not even ask,
        // so no error says anything about them.
        write(&ctx, "ALTER TABLE activity_log RENAME TO log_away").await;
        for (user, expected) in &viewers {
            let case = format!("{:?}", user.email);
            let response = read(&server, &ctx, Some(user)).await;
            if expected.contains(&"edits_per_user") {
                assert_eq!(
                    response.status_code(),
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "{case}"
                );
            } else {
                let answer = body(&response, &case);
                assert_eq!(sections(&answer, &case), *expected, "{case}");
            }
        }
    })
    .await;
}

#[tokio::test]
async fn the_images_that_a_save_uploads_one_by_one_are_no_edits_of_their_own() {
    with_server_at(december(), |server, ctx, _clock| async move {
        let app = (&server, &ctx);
        let _volume = use_owned_volume(&ctx);
        let creator = account_with(&ctx, "a@example.test", &[Role::Admin], &[], |_| {}).await;
        let helper = account_with(&ctx, "b@example.test", &[Role::Admin], &[], |_| {}).await;
        // Every column with an image of a record's own: one person creates the
        // record and uploads an image in a request of its own, as the admin's
        // form does; another uploads two images and does nothing else.
        for owner in OWNERS {
            let id = create(app, &creator, owner).await;
            let path = format!("{}/{id}/{}", owner.list, owner.upload);
            for user in [&creator, &helper, &helper] {
                let response = post_parts(app, Some(user), &path, &[still_gif()]).await;
                assert_eq!(response.status_code(), StatusCode::OK, "{path}");
            }
        }
        // The database stamps an entry by its own clock, which may pass
        // midnight between two requests, and nothing changes a written entry.
        // So the figures are read of copies that lie in one day; the entries
        // themselves are later than the app clock's today.
        write(
            &ctx,
            "INSERT INTO activity_log (actor_kind, actor_id, action, entity_type, entity_id, \
             details, request_id, occurred_at) \
             SELECT actor_kind, actor_id, action, entity_type, entity_id, details, request_id, \
             '2026-12-10 09:00+00' FROM activity_log",
        )
        .await;
        let answer = body(&read(&server, &ctx, Some(&creator)).await, "images");
        let rows = answer["edits_per_user"]["rows"].as_array().expect("rows");
        let edits: Vec<_> = rows
            .iter()
            .map(|row| (row["id"].as_i64(), row["last_90_days"].as_i64()))
            .collect();
        // One edit for each record: the creation with its images, and the
        // images alone.
        let records = i64::try_from(OWNERS.len()).ok();
        assert_eq!(
            edits,
            [(Some(creator.id), records), (Some(helper.id), records)]
        );
    })
    .await;
}
