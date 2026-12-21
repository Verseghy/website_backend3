//! `POST /api/admin/pages/{id}/clone`, the copy of a page (Clone; parity
//! PAGE-01; ADR 0007 §4, ADR 0011 §2-§7, ADR 0018 §2.4, ADR 0021 §4).
//!
//! Who may copy: `edit pages` only, because a copy is a create; `edit menu`,
//! which reads pages for the menu form's picker, gets `403` like any other
//! account without it, and nobody without a session gets past `401`. What a
//! copy answers: `201` with the new page, which has its source's title,
//! internal note, content and SEO description, starts hidden, and has the
//! source's slug with the first number that no page, live or trashed, has;
//! its revision 1 and its `create` entry, which names the source page, are
//! written in the same transaction, and the source stays as it was. The
//! request has no body to read and states no version: a body that is sent is
//! ignored. `404 not_found` answers an id that names no live page, and `409
//! page.clone_slug_taken` a copy whose made slug other saves took twice at
//! the same moment. A refused copy writes nothing. What the copy makes of
//! its source's body is `tests/requests/admin_pages_content.rs`'s.
//!
//! Every request carries the admin origin in `Origin`, as the admin UI's does
//! (ADR 0044). Every account and page is invented.

use axum::http::{Method, StatusCode};
use axum_test::TestServer;
use backend3::{
    domain::{
        activity::{Action, Actor},
        authz::{Permission, Role},
        pages::CLONE_SOURCE_KEY,
        revision::Reason,
    },
    models::{activity_log, pages, revisions, users::Model as User},
};
use loco_rs::app::AppContext;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseTransaction, DbBackend, EntityTrait, QueryFilter,
    QueryOrder, Statement, TransactionTrait,
};
use serde_json::{Value, json};

use super::admin_authors_write::{assert_envelope, granted, request_id, send, send_raw, write};
use crate::support::{
    admin_probe::account_with,
    concurrent::{backend_pid, until_blocked_by, with_second_pool},
    stale_save::unversioned,
    trash::call,
    with_server,
};

/// The list route, where a create posts.
const LIST: &str = "/api/admin/pages";

/// The public site address of the test configuration.
const SITE: &str = "http://localhost";

/// Ids that name no live page once [`source`] and [`trashed`] ran: a trashed
/// page (2), a missing one, zero, a negative one, text, one beyond the
/// public API's id range, and a path segment that is not UTF-8.
const NOT_LIVE: [&str; 7] = ["2", "3", "0", "-1", "abc", "9007199254740992", "%FF"];

/// The copy route of page `id`, as text so that a bad id can be sent.
fn clone_path(id: &str) -> String {
    format!("{LIST}/{id}/clone")
}

/// An account with `edit pages` as its only grant.
async fn editor(ctx: &AppContext) -> User {
    granted(ctx, "oldalak@example.test", &[Permission::EditPages]).await
}

/// Creates page 1, `Felvételi tájékoztató` with the slug `felveteli`,
/// published, with a note, an SEO description and a body, through the API
/// as `user`, and returns its answer.
async fn source(server: &TestServer, ctx: &AppContext, user: &User) -> Value {
    let page = json!({
        "title": "Felvételi tájékoztató",
        "slug": "felveteli",
        "internal_note": "A régi oldal helyett",
        "seo_description": "Minden a felvételiről.",
        "published": true,
    });
    let response = send(server, ctx, &Method::POST, LIST, user, &page).await;
    assert_eq!(response.status_code(), StatusCode::CREATED);
    let created = response.json::<Value>();
    assert_eq!(created["id"], json!(1));
    // A body that the content write service did not write, as an import
    // leaves it: the copy holds the sanitiser's output of it, the same bytes.
    write(
        ctx,
        "UPDATE pages SET content = '<p>Jelentkezés</p>' WHERE id = 1",
    )
    .await;
    created
}

/// Adds page 2, `felveteli-1`, in the trash, which no route can do yet.
async fn trashed(ctx: &AppContext) {
    write(
        ctx,
        "INSERT INTO pages (id, title, slug, published, deleted_at) \
         VALUES (2, 'Régi felvételi', 'felveteli-1', true, '2026-11-02 08:00+00'); \
         SELECT setval(pg_get_serial_sequence('pages', 'id'), 2)",
    )
    .await;
}

/// The stored page `id`.
async fn stored(ctx: &AppContext, id: i64) -> pages::Model {
    pages::Entity::find_by_id(id)
        .one(&ctx.db)
        .await
        .expect("read the page")
        .expect("the page exists")
}

/// What the scalar query `sql` answers.
async fn count(ctx: &AppContext, sql: &str) -> i64 {
    ctx.db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
        .expect("one row")
        .try_get_by_index(0)
        .expect("a count")
}

/// The number of pages, revisions and activity entries.
async fn totals(ctx: &AppContext) -> [i64; 3] {
    let mut counts = [0; 3];
    for (total, table) in counts
        .iter_mut()
        .zip(["pages", "revisions", "activity_log"])
    {
        *total = count(ctx, &format!("SELECT count(*) FROM {table}")).await;
    }
    counts
}

/// The revisions of page `id`, oldest first, and its activity entries,
/// oldest first.
async fn history(ctx: &AppContext, id: i64) -> (Vec<revisions::Model>, Vec<activity_log::Model>) {
    let entries = activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("pages"))
        .filter(activity_log::Column::EntityId.eq(id))
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the entries");
    let revisions = revisions::Model::for_record(&ctx.db, "pages", id)
        .await
        .expect("read the revisions");
    (revisions, entries)
}

#[tokio::test]
async fn a_copy_answers_201_with_the_hidden_copy_and_writes_its_own_history() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        source(&server, &ctx, &user).await;
        trashed(&ctx).await;
        let before = stored(&ctx, 1).await;
        let response = call(&server, &ctx, Method::POST, &clone_path("1"), Some(&user)).await;
        assert_eq!(
            response.status_code(),
            StatusCode::CREATED,
            "{}",
            response.text()
        );
        assert_eq!(response.header("cache-control"), "no-store");
        let copied = response.json::<Value>();
        let version = copied["version"].clone();
        assert_eq!(copied["updated_at"], version);
        // The trashed page keeps its slug for a restore (ADR 0018 §2.1).
        assert_eq!(
            unversioned(copied),
            json!({
                "id": 3,
                "title": "Felvételi tájékoztató",
                "slug": "felveteli-2",
                "internal_note": "A régi oldal helyett",
                "seo_description": "Minden a felvételiről.",
                "published": false,
                "public_url": format!("{SITE}/information/felveteli-2"),
                "updated_at": version,
                "has_menu_item": false,
            })
        );

        // The copy's body is the source's; its audit columns are its own.
        let row = stored(&ctx, 3).await;
        assert_eq!(
            (
                row.content.as_str(),
                row.created_by,
                row.updated_by,
                row.deleted_at
            ),
            ("<p>Jelentkezés</p>", Some(user.id), Some(user.id), None)
        );
        assert_eq!(row.created_at, row.updated_at);
        // The source is as it was.
        assert_eq!(stored(&ctx, 1).await, before);

        // ADR 0011 §5, ADR 0018 §2.4: revision 1 and one `create` entry that
        // records the source page, in the same transaction and request.
        let (revisions, entries) = history(&ctx, 3).await;
        let ([revision], [entry]) = (&revisions[..], &entries[..]) else {
            panic!("{revisions:?} {entries:?}");
        };
        assert_eq!(
            (revision.revision_no, revision.reason()),
            (1, Ok(Reason::Create))
        );
        assert_eq!(revision.created_by, Some(user.id));
        assert_eq!(revision.created_at, row.created_at);
        assert_eq!(
            revision.snapshot,
            json!({
                "title": "Felvételi tájékoztató",
                "slug": "felveteli-2",
                "internal_note": "A régi oldal helyett",
                "seo_description": "Minden a felvételiről.",
                "published": false,
                "content": "<p>Jelentkezés</p>",
            })
        );
        assert_eq!(entry.action(), Ok(Action::Create));
        assert_eq!(entry.actor(), Ok(Actor::User(user.id)));
        assert_eq!(entry.revision_id, Some(revision.id));
        assert_eq!(
            (entry.label.as_deref(), entry.client_address()),
            (Some("Felvételi tájékoztató"), None)
        );
        assert_eq!(entry.details, Some(json!({ CLONE_SOURCE_KEY: 1 })));
        assert_eq!(entry.request_id, Some(request_id(&response)));
        assert_eq!(revision.request_id, Some(request_id(&response)));
        // The source's history has nothing new.
        assert_eq!(history(&ctx, 1).await.1.len(), 1);

        // The next copy takes the next number.
        let next = call(&server, &ctx, Method::POST, &clone_path("1"), Some(&user)).await;
        assert_eq!(next.status_code(), StatusCode::CREATED);
        assert_eq!(next.json::<Value>()["slug"], json!("felveteli-3"));
    })
    .await;
}

#[tokio::test]
async fn every_account_with_edit_pages_may_copy_and_every_other_is_refused_first() {
    // ADR 0007 §4: "Clone is a create", so the create's permission; the
    // guard answers before the handler runs.
    with_server(|server, ctx| async move {
        let writer = editor(&ctx).await;
        source(&server, &ctx, &writer).await;
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        for user in [&writer, &admin] {
            let response = call(&server, &ctx, Method::POST, &clone_path("1"), Some(user)).await;
            assert_eq!(
                response.status_code(),
                StatusCode::CREATED,
                "{:?}",
                user.email
            );
        }
        let before = totals(&ctx).await;
        let refused = [
            granted(&ctx, "menu@example.test", &[Permission::EditMenu]).await,
            account_with(
                &ctx,
                "fo@example.test",
                &[Role::Supervisor, Role::Secretary],
                &[],
                |_| {},
            )
            .await,
            granted(&ctx, "senki@example.test", &[]).await,
        ];
        let sessions = refused
            .iter()
            .map(|user| (Some(user), StatusCode::FORBIDDEN, "forbidden"))
            .chain([(None, StatusCode::UNAUTHORIZED, "unauthorized")]);
        for (user, status, code) in sessions {
            for id in ["1", "abc"] {
                assert_envelope(
                    &call(&server, &ctx, Method::POST, &clone_path(id), user).await,
                    status,
                    code,
                    &Value::Null,
                    &json!({}),
                    &format!("{:?} {id}", user.map(|user| &user.email)),
                );
            }
        }
        assert_eq!(totals(&ctx).await, before, "a refused copy writes nothing");
    })
    .await;
}

#[tokio::test]
async fn a_copy_of_a_page_that_is_trashed_missing_or_unnamable_is_404_and_writes_nothing() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        source(&server, &ctx, &user).await;
        trashed(&ctx).await;
        let before = totals(&ctx).await;
        for id in NOT_LIVE {
            assert_envelope(
                &call(&server, &ctx, Method::POST, &clone_path(id), Some(&user)).await,
                StatusCode::NOT_FOUND,
                "not_found",
                &Value::Null,
                &json!({}),
                id,
            );
        }
        assert_eq!(totals(&ctx).await, before, "a refused copy writes nothing");
    })
    .await;
}

#[tokio::test]
async fn a_body_of_a_copy_is_never_read() {
    // A copy takes nothing from the form (ADR 0018 §2.4): neither a body
    // that is not JSON nor one that names other values changes it, and it
    // states no version (ADR 0064, recipe 12 step 10).
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        source(&server, &ctx, &user).await;
        let bodies = [
            "not JSON".to_owned(),
            json!({"title": "Más", "slug": "mas", "published": true, "version": "x"}).to_string(),
        ];
        for (number, raw) in bodies.into_iter().enumerate() {
            let response = send_raw(
                &server,
                &ctx,
                &Method::POST,
                &clone_path("1"),
                Some(&user),
                raw,
            )
            .await;
            assert_eq!(response.status_code(), StatusCode::CREATED, "{number}");
            let copied = response.json::<Value>();
            assert_eq!(
                (&copied["title"], &copied["slug"], &copied["published"]),
                (
                    &json!("Felvételi tájékoztató"),
                    &json!(format!("felveteli-{}", number + 1)),
                    &json!(false)
                ),
                "{number}"
            );
        }
    })
    .await;
}

/// Inserts a page with `slug` in `txn`, uncommitted, as another save would.
async fn hold_slug(txn: &DatabaseTransaction, slug: &str) {
    let sql = format!("INSERT INTO pages (title, slug, published) VALUES ('Más', '{slug}', true)");
    txn.execute_unprepared(&sql).await.expect(&sql);
}

#[tokio::test]
async fn a_copy_whose_made_slug_other_saves_took_twice_is_a_409_and_writes_nothing() {
    // The one retry of ADR 0018 §2.4: the copy makes `felveteli-1`, waits
    // for the save that holds it, makes `felveteli-2` once that commits, and
    // waits for the save that holds that one; once that commits too, the
    // copy gives up with the slug that it made last.
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        source(&server, &ctx, &user).await;
        let before = totals(&ctx).await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| {
            let (server, ctx, user) = (&server, &ctx, &user);
            async move {
                let first = pool.begin().await.expect("begin the first save");
                hold_slug(&first, "felveteli-1").await;
                let second = pool.begin().await.expect("begin the second save");
                hold_slug(&second, "felveteli-2").await;
                let (first_pid, second_pid) =
                    (backend_pid(&first).await, backend_pid(&second).await);
                let end_others = async {
                    until_blocked_by(&ctx.db, first_pid).await;
                    first.commit().await.expect("commit the first save");
                    until_blocked_by(&ctx.db, second_pid).await;
                    second.commit().await.expect("commit the second save");
                };
                let path = clone_path("1");
                let (response, ()) = tokio::join!(
                    call(server, ctx, Method::POST, &path, Some(user)),
                    end_others
                );
                assert_envelope(
                    &response,
                    StatusCode::CONFLICT,
                    "page.clone_slug_taken",
                    &Value::Null,
                    &json!({"slug": "felveteli-2"}),
                    "taken twice",
                );
            }
        })
        .await;
        // The two other saves wrote their pages (without a history, as raw
        // inserts); the copy wrote nothing.
        assert_eq!(totals(&ctx).await, [before[0] + 2, before[1], before[2]]);
        // Copied again, it takes the next free number.
        let response = call(&server, &ctx, Method::POST, &clone_path("1"), Some(&user)).await;
        assert_eq!(response.status_code(), StatusCode::CREATED);
        assert_eq!(response.json::<Value>()["slug"], json!("felveteli-3"));
    })
    .await;
}
