//! `POST /api/admin/pages` and `PUT /api/admin/pages/{id}`, and the history
//! of a page (parity PAGE-01, PAGE-02, SHR-09, SHR-10, SHR-13; ADR 0007 §4,
//! ADR 0011 §2-§8, ADR 0018 §2, ADR 0021 §4, ADR 0064).
//!
//! Who may write: `edit pages` only; `edit menu`, which reads pages for the
//! menu form's picker, gets `403` like any other account without it, and
//! nobody without a session gets past `401`, before the body is read. What a
//! write answers: the saved page, trimmed, with its public address (`201`
//! for a create, `200` for an edit), with its audit columns, its revision and
//! its one activity entry, labelled with its title, written in one
//! transaction; `422 invalid_body` for a body that is not the page request;
//! a `422` on the first field that cannot be stored, with its `params`; `409
//! page.slug_taken` on the slug for a slug that a live page has; and `404`
//! for an edit of a page that is missing or in the trash. A refused write
//! writes nothing.
//!
//! The slug: a typed one is stored as typed, an empty one of a create is made
//! from the title, an empty one of an edit is `422 field_required` (ADR 0018
//! §2.3), and a title edit never changes a slug that the form sends back
//! (parity PAGE-01).
//!
//! Every request carries the admin origin in `Origin`, as the admin UI's does
//! (ADR 0044). Every account and page is invented.

use axum::http::{Method, StatusCode};
use axum_test::TestServer;
use backend3::{
    controllers::admin::JSON_BODY_LIMIT,
    domain::{
        activity::{Action, Actor, CHANGED_FIELDS_KEY},
        authz::{Permission, Role},
        revision::{REVERT_OF_KEY, Reason},
    },
    models::{activity_log, pages, revisions, users::Model as User},
};
use loco_rs::app::AppContext;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, QueryOrder, Statement,
};
use serde_json::{Value, json};

use super::admin_authors_write::{assert_envelope, granted, request_id, send, send_raw, write};
use crate::support::{
    admin_probe::account_with, history::assert_history_routes, stale_save::unversioned, with_server,
};

/// The list route, where a create posts.
pub(super) const LIST: &str = "/api/admin/pages";

/// The public site address of the test configuration.
const SITE: &str = "http://localhost";

/// An account with `edit pages` as its only grant.
pub(super) async fn editor(ctx: &AppContext) -> User {
    granted(ctx, "oldalak@example.test", &[Permission::EditPages]).await
}

/// A page body with `title` and `slug`, hidden, without a note or a
/// description.
pub(super) fn body(title: &str, slug: Option<&str>) -> Value {
    json!({"title": title, "slug": slug, "internal_note": null, "seo_description": null, "published": false})
}

/// Creates a page through the API as `user` and returns its answer.
pub(super) async fn create(
    server: &TestServer,
    ctx: &AppContext,
    user: &User,
    page: &Value,
) -> Value {
    let response = send(server, ctx, &Method::POST, LIST, user, page).await;
    assert_eq!(response.status_code(), StatusCode::CREATED, "{page}");
    response.json::<Value>()
}

/// The id of a page answer.
pub(super) fn id_of(page: &Value) -> i64 {
    page["id"].as_i64().expect("an id")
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
pub(super) async fn totals(ctx: &AppContext) -> [i64; 3] {
    let mut counts = [0; 3];
    for (total, table) in counts
        .iter_mut()
        .zip(["pages", "revisions", "activity_log"])
    {
        *total = count(ctx, &format!("SELECT count(*) FROM {table}")).await;
    }
    counts
}

/// The stored page `id`.
pub(super) async fn stored(ctx: &AppContext, id: i64) -> pages::Model {
    pages::Entity::find_by_id(id)
        .one(&ctx.db)
        .await
        .expect("read the page")
        .expect("the page exists")
}

/// The revisions of page `id`, oldest first, and its activity entries,
/// oldest first.
pub(super) async fn history(
    ctx: &AppContext,
    id: i64,
) -> (Vec<revisions::Model>, Vec<activity_log::Model>) {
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
async fn every_account_with_edit_pages_may_create_and_edit_pages() {
    // ADR 0007 §2: only the admin role holds it among the roles.
    with_server(|server, ctx| async move {
        let accounts = [
            editor(&ctx).await,
            account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await,
        ];
        for (number, user) in accounts.iter().enumerate() {
            let page = create(&server, &ctx, user, &body(&format!("Oldal {number}"), None)).await;
            let path = format!("{LIST}/{}", id_of(&page));
            let mut edit = body("Új cím", page["slug"].as_str());
            edit["published"] = json!(true);
            let edited = send(&server, &ctx, &Method::PUT, &path, user, &edit).await;
            assert_eq!(edited.status_code(), StatusCode::OK, "{:?}", user.email);
        }
    })
    .await;
}

#[tokio::test]
async fn every_account_without_edit_pages_is_refused_before_the_body_is_read() {
    // ADR 0007 §4, §5: the picker's `edit menu` reads pages but never
    // writes one; the guard answers before the handler runs.
    with_server(|server, ctx| async move {
        let id = id_of(&create(&server, &ctx, &editor(&ctx).await, &body("Menza", None)).await);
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
            for (method, path) in [
                (Method::POST, LIST.to_owned()),
                (Method::PUT, format!("{LIST}/{id}")),
            ] {
                for raw in [body("Tilos", None).to_string(), "not JSON".to_owned()] {
                    assert_envelope(
                        &send_raw(&server, &ctx, &method, &path, user, raw).await,
                        status,
                        code,
                        &Value::Null,
                        &json!({}),
                        &format!("{:?} {method}", user.map(|user| &user.email)),
                    );
                }
            }
        }
        assert_eq!(totals(&ctx).await, before, "a refused write writes nothing");
    })
    .await;
}

#[tokio::test]
async fn a_create_answers_201_with_the_trimmed_page_and_writes_its_safety_net() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let page = json!({
            "title": " \u{feff}Felvételi tájékoztató \n",
            "slug": "  felveteli-2026 ",
            "internal_note": "\tA régi oldal\n\nhelyett  ",
            "seo_description": " Minden a felvételiről. ",
            "published": true,
        });
        let response = send(&server, &ctx, &Method::POST, LIST, &user, &page).await;
        assert_eq!(response.status_code(), StatusCode::CREATED);
        assert_eq!(response.header("cache-control"), "no-store");
        let saved = response.json::<Value>();
        let id = id_of(&saved);
        let version = saved["version"].clone();
        assert_eq!(saved["updated_at"], version);
        assert_eq!(
            unversioned(saved),
            json!({
                "id": id,
                "title": "Felvételi tájékoztató",
                "slug": "felveteli-2026",
                "internal_note": "A régi oldal\n\nhelyett",
                "seo_description": "Minden a felvételiről.",
                "published": true,
                "public_url": format!("{SITE}/information/felveteli-2026"),
                "updated_at": version,
                "has_menu_item": false,
            })
        );

        // ADR 0011 §2: the actor in both audit columns, one instant.
        let row = stored(&ctx, id).await;
        assert_eq!(
            (
                row.created_by,
                row.updated_by,
                row.deleted_at,
                row.content.as_str()
            ),
            (Some(user.id), Some(user.id), None, "")
        );
        assert_eq!(row.created_at, row.updated_at);

        // ADR 0011 §4, §5: revision 1 and one `create` entry labelled with
        // the title, in the same transaction and request.
        let (revisions, entries) = history(&ctx, id).await;
        let ([revision], [entry]) = (&revisions[..], &entries[..]) else {
            panic!("{revisions:?} {entries:?}");
        };
        assert_eq!((revision.revision_no, revision.schema_version), (1, 2));
        assert_eq!(revision.reason(), Ok(Reason::Create));
        assert_eq!(revision.created_by, Some(user.id));
        assert_eq!(revision.created_at, row.created_at);
        assert_eq!(
            revision.snapshot,
            json!({
                "title": "Felvételi tájékoztató",
                "slug": "felveteli-2026",
                "internal_note": "A régi oldal\n\nhelyett",
                "seo_description": "Minden a felvételiről.",
                "published": true,
                "content": "",
            })
        );
        assert_eq!(entry.action(), Ok(Action::Create));
        assert_eq!(entry.actor(), Ok(Actor::User(user.id)));
        assert_eq!(entry.revision_id, Some(revision.id));
        assert_eq!(
            (entry.label.as_deref(), entry.client_address()),
            (Some("Felvételi tájékoztató"), None)
        );
        assert_eq!(entry.request_id, Some(request_id(&response)));
        assert_eq!(revision.request_id, Some(request_id(&response)));
    })
    .await;
}

#[tokio::test]
async fn an_edit_answers_200_keeps_the_slug_and_the_content_and_writes_the_next_revision() {
    with_server(|server, ctx| async move {
        let author = editor(&ctx).await;
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let id = id_of(&create(&server, &ctx, &author, &body("Menza", None)).await);
        write(&ctx, "UPDATE pages SET content = '<p>Törzs</p>'").await;
        let created = stored(&ctx, id).await;
        let path = format!("{LIST}/{id}");
        let edit = json!({
            "title": " Ebédlő ",
            "slug": "menza",
            "internal_note": "Átnevezve",
            "seo_description": null,
            "published": true,
        });
        let response = send(&server, &ctx, &Method::PUT, &path, &admin, &edit).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");
        let saved = unversioned(response.json::<Value>());
        assert_eq!(
            (&saved["title"], &saved["slug"], &saved["public_url"]),
            (
                &json!("Ebédlő"),
                &json!("menza"),
                &json!(format!("{SITE}/information/menza"))
            )
        );

        // ADR 0011 §2: the editor in `updated_by`; the creation and the
        // content untouched.
        let row = stored(&ctx, id).await;
        assert_eq!(
            (
                row.created_by,
                row.created_at,
                row.updated_by,
                row.content.as_str()
            ),
            (
                Some(author.id),
                created.created_at,
                Some(admin.id),
                "<p>Törzs</p>"
            )
        );
        let (revisions, entries) = history(&ctx, id).await;
        let ([_, revision], [_, entry]) = (&revisions[..], &entries[..]) else {
            panic!("{revisions:?} {entries:?}");
        };
        assert_eq!(revision.reason(), Ok(Reason::Update));
        assert_eq!(revision.created_at, row.updated_at);
        assert_eq!(entry.action(), Ok(Action::Update));
        assert_eq!(entry.actor(), Ok(Actor::User(admin.id)));
        assert_eq!(entry.label.as_deref(), Some("Ebédlő"));
        // The names of the changed fields, never their values. The body is
        // among them: the revision holds the body as the row has it, and
        // the SQL above changed it after revision 1.
        assert_eq!(
            entry.details,
            Some(json!({ CHANGED_FIELDS_KEY: ["content", "internal_note", "published", "title"] }))
        );
        assert_eq!(revision.snapshot["content"], json!("<p>Törzs</p>"));
        assert_eq!(entry.request_id, Some(request_id(&response)));
    })
    .await;
}

#[tokio::test]
async fn an_empty_slug_of_a_create_is_made_from_the_title_and_empty_texts_are_stored_as_null() {
    // ADR 0018 §2.3 and SHR-09, end to end: the columns are read in SQL, so
    // that `''` cannot pass for NULL.
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        create(&server, &ctx, &user, &body("Menza", Some("menza"))).await;
        for (number, empty) in [
            json!(null),
            json!(""),
            json!(" \t\r\n"),
            json!("\u{a0}\u{feff}"),
        ]
        .into_iter()
        .enumerate()
        {
            let title = format!("Menza {number}");
            let page = json!({
                "title": title,
                "slug": empty,
                "internal_note": empty,
                "seo_description": empty,
                "published": false,
            });
            let saved = create(&server, &ctx, &user, &page).await;
            assert_eq!(saved["slug"], json!(format!("menza-{number}")), "{page}");
            let id = id_of(&saved);
            // An edit states the slug; its empty texts are stored as NULL too.
            let path = format!("{LIST}/{id}");
            let mut edit = page.clone();
            edit["slug"] = saved["slug"].clone();
            let edited = send(&server, &ctx, &Method::PUT, &path, &user, &edit).await;
            assert_eq!(edited.status_code(), StatusCode::OK, "{edit}");
            assert_eq!(edited.json::<Value>()["slug"], saved["slug"], "{edit}");
            let null = format!(
                "SELECT count(*) FROM pages WHERE id = {id} AND internal_note IS NULL \
                 AND seo_description IS NULL"
            );
            assert_eq!(count(&ctx, &null).await, 1, "{page}");
            let (revisions, _) = history(&ctx, id).await;
            let snapshot = &revisions.last().expect("a revision").snapshot;
            assert_eq!(
                (&snapshot["internal_note"], &snapshot["seo_description"]),
                (&Value::Null, &Value::Null),
                "{page}"
            );
        }
        // The two optional texts may be left out.
        let saved = create(
            &server,
            &ctx,
            &user,
            &json!({"title": "Hírek", "slug": null, "published": true}),
        )
        .await;
        assert_eq!(
            (&saved["slug"], &saved["internal_note"], &saved["published"]),
            (&json!("hirek"), &Value::Null, &json!(true))
        );
    })
    .await;
}

#[tokio::test]
async fn an_edit_with_an_empty_slug_is_refused_at_the_slug_and_writes_nothing() {
    // ADR 0018 §2.3 makes a slug from the title only "if the slug is left
    // empty on create": an edit states it, and `null` or blank text is a
    // required field left empty.
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let page = create(&server, &ctx, &user, &body("Menza", Some("ebed"))).await;
        let path = format!("{LIST}/{}", id_of(&page));
        let before = totals(&ctx).await;
        for empty in [None, Some(""), Some(" \t\r\n"), Some("\u{a0}\u{feff}")] {
            let response = send(
                &server,
                &ctx,
                &Method::PUT,
                &path,
                &user,
                &body("Menza", empty),
            )
            .await;
            assert_envelope(
                &response,
                StatusCode::UNPROCESSABLE_ENTITY,
                "field_required",
                &json!("slug"),
                &json!({}),
                &format!("{empty:?}"),
            );
        }
        // The fields are checked in the order of the form: a refused title
        // comes first, and the empty slug before a note that is too long.
        let long_note = json!({
            "title": "Menza",
            "slug": null,
            "internal_note": "x".repeat(256),
            "seo_description": null,
            "published": false,
        });
        for (sent, code, field, params) in [
            (
                body("M", None),
                "field_too_short",
                "title",
                json!({"min": 2}),
            ),
            (long_note, "field_required", "slug", json!({})),
        ] {
            let response = send(&server, &ctx, &Method::PUT, &path, &user, &sent).await;
            assert_envelope(
                &response,
                StatusCode::UNPROCESSABLE_ENTITY,
                code,
                &json!(field),
                &params,
                &format!("{sent}"),
            );
        }
        assert_eq!(totals(&ctx).await, before, "a refused edit writes nothing");
        assert_eq!(stored(&ctx, id_of(&page)).await.slug, "ebed");
    })
    .await;
}

#[tokio::test]
async fn a_title_edit_never_changes_the_slug_that_the_form_sends() {
    // Parity PAGE-01: "Changing the title never changes the slug".
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let page = create(&server, &ctx, &user, &body("Menza", None)).await;
        let path = format!("{LIST}/{}", id_of(&page));
        for title in ["Ebédlő", "Étkezés 2027", "??"] {
            let edited = send(
                &server,
                &ctx,
                &Method::PUT,
                &path,
                &user,
                &body(title, Some("menza")),
            )
            .await;
            assert_eq!(edited.status_code(), StatusCode::OK, "{title}");
            assert_eq!(edited.json::<Value>()["slug"], json!("menza"), "{title}");
        }
    })
    .await;
}

#[tokio::test]
async fn every_field_is_accepted_up_to_its_limit_counted_in_characters() {
    // ADR 0018 §2.1: 255, 191, 255 and 300 characters, also inside white
    // space; the title takes two.
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let (title, slug, note, description) = (
            "Ő".repeat(255),
            "a".repeat(191),
            "ű".repeat(255),
            "é".repeat(300),
        );
        let page = json!({
            "title": format!(" {title} "),
            "slug": format!("{slug}\n"),
            "internal_note": format!(" {note}"),
            "seo_description": format!("{description} "),
            "published": true,
        });
        let id = id_of(&create(&server, &ctx, &user, &body("Ős", None)).await);
        for (method, path, status) in [
            (Method::PUT, format!("{LIST}/{id}"), StatusCode::OK),
            // The same slug for a second page is taken: give it another.
            (Method::POST, LIST.to_owned(), StatusCode::CREATED),
        ] {
            let mut page = page.clone();
            if method == Method::POST {
                page["slug"] = json!(format!("{}b", "a".repeat(190)));
            }
            let response = send(&server, &ctx, &method, &path, &user, &page).await;
            assert_eq!(response.status_code(), status, "{method}");
            let saved = response.json::<Value>();
            assert_eq!(saved["title"], json!(title), "{method}");
            assert_eq!(saved["internal_note"], json!(note), "{method}");
            assert_eq!(saved["seo_description"], json!(description), "{method}");
        }
        assert_eq!(stored(&ctx, id).await.slug, slug);
        assert_eq!(
            create(&server, &ctx, &user, &body("Ős", Some("ab"))).await["title"],
            json!("Ős")
        );
    })
    .await;
}

/// One refused page save of `every_field_rule_is_a_422_on_its_field_and_writes_nothing`:
/// the body, and the code, the field and the params of its refusal.
type FieldRuleCase = (Value, &'static str, &'static str, Value);

/// Every field rule of a page save, each broken once, and the fields
/// checked in the form's order.
// One row per case: the table reads better than what rustfmt makes of it.
#[rustfmt::skip]
fn field_rule_cases() -> Vec<FieldRuleCase> {
    let long = |count| "x".repeat(count);
    let page = |title: &str, slug: Option<&str>, note: Option<&str>, description: Option<&str>| {
        json!({
            "title": title,
            "slug": slug,
            "internal_note": note,
            "seo_description": description,
            "published": true,
        })
    };
    let (none, min, max) = (json!({}), |n| json!({ "min": n }), |n| json!({ "max": n }));
    vec![
        (page("", None, None, None), "field_required", "title", none.clone()),
        (page(" \t\n", None, None, None), "field_required", "title", none.clone()),
        (page(" Ő ", None, None, None), "field_too_short", "title", min(2)),
        (page(&long(256), None, None, None), "field_too_long", "title", max(255)),
        (page("Me\0nza", None, None, None), "field_invalid_character", "title", none.clone()),
        (page("Menza", Some("Menza"), None, None), "page.slug_invalid", "slug", none.clone()),
        (page("Menza", Some("ebéd"), None, None), "page.slug_invalid", "slug", none.clone()),
        (page("Menza", Some("a b"), None, None), "page.slug_invalid", "slug", none.clone()),
        (page("Menza", Some(&long(192)), None, None), "field_too_long", "slug", max(191)),
        (page("Menza", Some("me\0nza"), None, None), "field_invalid_character", "slug", none.clone()),
        (page("Menza", Some("menza"), Some(&long(256)), None), "field_too_long", "internal_note", max(255)),
        (page("Menza", Some("menza"), None, Some(&long(301))), "field_too_long", "seo_description", max(300)),
        (page("Menza", Some("menza"), None, Some("a\0")), "field_invalid_character", "seo_description", none.clone()),
        // The fields are checked in the form's order: one field each.
        (page("a", Some("Rossz"), Some(&long(256)), None), "field_too_short", "title", min(2)),
        (page("Menza", Some("Rossz"), Some(&long(256)), None), "page.slug_invalid", "slug", none),
    ]
}

#[tokio::test]
async fn every_field_rule_is_a_422_on_its_field_and_writes_nothing() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let id = id_of(&create(&server, &ctx, &user, &body("Menza", None)).await);
        let before = totals(&ctx).await;
        for (sent, code, field, params) in field_rule_cases() {
            for (method, path) in [
                (Method::POST, LIST.to_owned()),
                (Method::PUT, format!("{LIST}/{id}")),
                // Checked before the page is looked up.
                (Method::PUT, format!("{LIST}/999999")),
            ] {
                assert_envelope(
                    &send(&server, &ctx, &method, &path, &user, &sent).await,
                    StatusCode::UNPROCESSABLE_ENTITY,
                    code,
                    &json!(field),
                    &params,
                    &format!("{method} {path} {code} {field}"),
                );
            }
        }
        assert_eq!(totals(&ctx).await, before, "a refused write writes nothing");
        assert_eq!(stored(&ctx, id).await.title, "Menza");
    })
    .await;
}

#[tokio::test]
async fn a_slug_that_a_live_page_has_is_a_409_that_names_it_and_a_trashed_ones_is_free() {
    // ADR 0018 §2.1, ADR 0021 §4's 409 row: the live-slug index decides.
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        create(&server, &ctx, &user, &body("Menza", None)).await;
        let other = id_of(&create(&server, &ctx, &user, &body("Csengetés", None)).await);
        let trashed = id_of(&create(&server, &ctx, &user, &body("Lomtár", None)).await);
        write(
            &ctx,
            &format!("UPDATE pages SET deleted_at = CURRENT_TIMESTAMP WHERE id = {trashed}"),
        )
        .await;
        let before = totals(&ctx).await;
        for (method, path) in [
            (Method::POST, LIST.to_owned()),
            (Method::PUT, format!("{LIST}/{other}")),
        ] {
            assert_envelope(
                &send(
                    &server,
                    &ctx,
                    &method,
                    &path,
                    &user,
                    &body("Ebéd", Some(" menza ")),
                )
                .await,
                StatusCode::CONFLICT,
                "page.slug_taken",
                &json!("slug"),
                &json!({"slug": "menza"}),
                &format!("{method}"),
            );
        }
        assert_eq!(totals(&ctx).await, before, "a refused write writes nothing");
        assert_eq!(stored(&ctx, other).await.slug, "csengetes");
        // A trashed page's slug may be typed; a made one skips it.
        let typed = create(&server, &ctx, &user, &body("Új lomtár", Some("lomtar"))).await;
        assert_eq!(typed["slug"], json!("lomtar"));
        let made = create(&server, &ctx, &user, &body("Lomtár", None)).await;
        assert_eq!(made["slug"], json!("lomtar-1"));
    })
    .await;
}

#[tokio::test]
async fn a_hidden_page_has_its_address_too() {
    // „Megnyitás a honlapon” is the admin's to disable for a hidden page
    // (ADR 0018 §2.5); the address follows the stored slug.
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let page = create(&server, &ctx, &user, &body("Terv", Some("terv-2027"))).await;
        assert_eq!(
            (&page["published"], &page["public_url"]),
            (
                &json!(false),
                &json!(format!("{SITE}/information/terv-2027"))
            )
        );
        let path = format!("{LIST}/{}", id_of(&page));
        let moved = send(
            &server,
            &ctx,
            &Method::PUT,
            &path,
            &user,
            &body("Terv", Some("uj-terv")),
        )
        .await;
        assert_eq!(
            moved.json::<Value>()["public_url"],
            json!(format!("{SITE}/information/uj-terv"))
        );
    })
    .await;
}

#[tokio::test]
async fn a_body_that_is_not_the_page_request_is_refused_whole() {
    // SHR-10: the id, the address and the audit and trash columns are not
    // writable, and a body is never `null` or anything but a string; a
    // create takes no body at all, which only an edit sends (D292).
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let id = id_of(&create(&server, &ctx, &user, &body("Menza", None)).await);
        let before = totals(&ctx).await;
        let invalid = (StatusCode::UNPROCESSABLE_ENTITY, "invalid_body");
        // Above the admin API's 4 MiB JSON limit (ADR 0023 §5).
        let head = r#"{"title":"Menza""#;
        let oversized = format!("{head}{}}}", " ".repeat(JSON_BODY_LIMIT - head.len()));
        let with = |member: &str, value: Value| {
            let mut page = body("Menza", None);
            page[member] = value;
            page.to_string()
        };
        let without = |member: &str| {
            let mut page = body("Menza", None);
            page.as_object_mut().expect("an object").remove(member);
            page.to_string()
        };
        for (raw, (status, code)) in [
            (with("id", json!(id)), invalid),
            (with("content", Value::Null), invalid),
            (with("content", json!(5)), invalid),
            (with("content", json!(["<p>Törzs</p>"])), invalid),
            (with("public_url", json!("http://localhost/x")), invalid),
            (with("deleted_at", Value::Null), invalid),
            (with("title", Value::Null), invalid),
            (with("slug", json!(5)), invalid),
            (with("published", json!("true")), invalid),
            // Left out, a slug would move the page and `published` hide it.
            (without("slug"), invalid),
            (without("published"), invalid),
            (without("title"), invalid),
            (json!(["Menza"]).to_string(), invalid),
            (r#"{"title":"Menza","title":"Más"}"#.to_owned(), invalid),
            (r#"{"title":"#.to_owned(), invalid),
            (String::new(), invalid),
            (oversized, (StatusCode::PAYLOAD_TOO_LARGE, "body_too_large")),
        ] {
            for (method, path) in [
                (Method::POST, LIST.to_owned()),
                (Method::PUT, format!("{LIST}/{id}")),
            ] {
                // With its version, an edit is refused for what the case says.
                let raw = if method == Method::PUT {
                    raw.replacen('{', r#"{"version":"2000-01-01T00:00:00Z","#, 1)
                } else {
                    raw.clone()
                };
                let start: String = raw.chars().take(60).collect();
                assert_envelope(
                    &send_raw(&server, &ctx, &method, &path, Some(&user), raw).await,
                    status,
                    code,
                    &Value::Null,
                    &json!({}),
                    &format!("{method} {start}"),
                );
            }
        }
        // A create states no version: it has none to be based on.
        let mut versioned = body("Menza", None);
        versioned["version"] = json!("2000-01-01T00:00:00Z");
        assert_envelope(
            &send_raw(
                &server,
                &ctx,
                &Method::POST,
                LIST,
                Some(&user),
                versioned.to_string(),
            )
            .await,
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_body",
            &Value::Null,
            &json!({}),
            "a create with a version",
        );
        // A create takes no body: the page form saves one only once the page
        // exists, as the post form does.
        let mut with_body = body("Menza", None);
        with_body["content"] = json!("<p>Törzs</p>");
        assert_envelope(
            &send_raw(
                &server,
                &ctx,
                &Method::POST,
                LIST,
                Some(&user),
                with_body.to_string(),
            )
            .await,
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_body",
            &Value::Null,
            &json!({}),
            "a create with a body",
        );
        assert_eq!(totals(&ctx).await, before, "a refused body writes nothing");
    })
    .await;
}

#[tokio::test]
async fn an_edit_of_a_page_that_is_missing_trashed_or_unnamable_is_404() {
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let trashed = id_of(&create(&server, &ctx, &user, &body("Lomtár", None)).await);
        write(&ctx, "UPDATE pages SET deleted_at = CURRENT_TIMESTAMP").await;
        let before = totals(&ctx).await;
        let trashed = trashed.to_string();
        // With a version: the body is read before the record (ADR 0064).
        let valid =
            r#"{"title":"Új cím","slug":"uj-cim","published":false,"version":"2000-01-01T00:00:00Z"}"#;
        for (id, raw) in [
            (trashed.as_str(), valid),
            ("999999", valid),
            ("0", valid),
            ("-1", valid),
            ("abc", valid),
            ("9007199254740992", valid),
            ("%FF", valid),
            // An id that names no page answers before the body is read.
            ("abc", "not JSON"),
        ] {
            let path = format!("{LIST}/{id}");
            assert_envelope(
                &send_raw(
                    &server,
                    &ctx,
                    &Method::PUT,
                    &path,
                    Some(&user),
                    raw.to_owned(),
                )
                .await,
                StatusCode::NOT_FOUND,
                "not_found",
                &Value::Null,
                &json!({}),
                id,
            );
        }
        assert_eq!(totals(&ctx).await, before, "a refused write writes nothing");
    })
    .await;
}

#[tokio::test]
async fn an_edit_with_revert_of_is_a_revert_to_a_revision_the_page_has() {
    // ADR 0011 §4, "Revert": the same save, with another reason. What the
    // form sends is the editor's: the admin keeps the stored „Közzétéve”
    // when it loads a revision (ADR 0073), and the server stores what it
    // is sent.
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let id = id_of(&create(&server, &ctx, &user, &body("Menza", None)).await);
        // Another page's revisions do not count.
        let other = id_of(&create(&server, &ctx, &user, &body("Csengetés", None)).await);
        let path = format!("{LIST}/{id}");
        for (path, page) in [
            (format!("{LIST}/{other}"), body("Csengő", Some("csengetes"))),
            (path.clone(), body("Ebédlő", Some("ebedlo"))),
        ] {
            let response = send(&server, &ctx, &Method::PUT, &path, &user, &page).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{path}");
        }
        let revert = |revert_of: Value| {
            let mut page = body("Menza", Some("menza"));
            page["revert_of"] = revert_of;
            page
        };
        let response = send(&server, &ctx, &Method::PUT, &path, &user, &revert(json!(1))).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.json::<Value>()["slug"], json!("menza"));
        let (revisions, entries) = history(&ctx, id).await;
        let reasons: Vec<_> = revisions.iter().map(revisions::Model::reason).collect();
        assert_eq!(
            reasons,
            [Ok(Reason::Create), Ok(Reason::Update), Ok(Reason::Revert)]
        );
        let entry = entries.last().expect("an entry");
        assert_eq!(entry.action(), Ok(Action::Revert));
        assert_eq!(
            entry.details,
            Some(json!({ CHANGED_FIELDS_KEY: ["slug", "title"], REVERT_OF_KEY: 1 }))
        );

        let before = totals(&ctx).await;
        let unknown = ("invalid_revert_of", json!("revert_of"));
        let invalid = ("invalid_body", Value::Null);
        for (method, path, revert_of, (code, field)) in [
            (Method::PUT, path.as_str(), json!(4), &unknown),
            (Method::PUT, path.as_str(), json!(0), &unknown),
            (Method::PUT, path.as_str(), json!("1"), &invalid),
            // A new page has nothing to go back to.
            (Method::POST, LIST, json!(1), &invalid),
        ] {
            let page = revert(revert_of);
            assert_envelope(
                &send(&server, &ctx, &method, path, &user, &page).await,
                StatusCode::UNPROCESSABLE_ENTITY,
                code,
                field,
                &json!({}),
                &format!("{method} {page}"),
            );
        }
        assert_eq!(
            totals(&ctx).await,
            before,
            "a refused revert writes nothing"
        );
    })
    .await;
}

#[tokio::test]
async fn a_pages_history_is_read_with_edit_pages_only() {
    // ADR 0007 §4, ADR 0011 §8: neither the picker's `edit menu` nor the
    // global log's `view logs`.
    with_server(|server, ctx| async move {
        let user = editor(&ctx).await;
        let mut page = body("Menza", None);
        page["internal_note"] = json!("Régi név");
        page["published"] = json!(true);
        let live = id_of(&create(&server, &ctx, &user, &page).await);
        let trashed = id_of(&create(&server, &ctx, &user, &body("Lomtár", None)).await);
        write(
            &ctx,
            &format!("UPDATE pages SET deleted_at = CURRENT_TIMESTAMP WHERE id = {trashed}"),
        )
        .await;
        let menu = granted(&ctx, "menu@example.test", &[Permission::EditMenu]).await;
        let logs = granted(&ctx, "naplo@example.test", &[Permission::ViewLogs]).await;
        assert_history_routes(&server, &ctx, LIST, &user, &[&menu, &logs], live, trashed).await;

        // What a revert loads into the form (recipe 14 step 4).
        let path = format!("{LIST}/{live}/revisions/1");
        let revision = send_raw(
            &server,
            &ctx,
            &Method::GET,
            &path,
            Some(&user),
            String::new(),
        )
        .await;
        assert_eq!(
            revision.json::<Value>()["fields"],
            json!([
                {"name": "title", "value": "Menza", "purged_ids": []},
                {"name": "slug", "value": "menza", "purged_ids": []},
                {"name": "internal_note", "value": "Régi név", "purged_ids": []},
                {"name": "seo_description", "value": null, "purged_ids": []},
                {"name": "published", "value": true, "purged_ids": []},
                // The display copy of the create's empty body (editor.md §12.4).
                {"name": "content", "value": "", "purged_ids": []},
            ])
        );
    })
    .await;
}
