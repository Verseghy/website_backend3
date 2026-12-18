//! `POST /api/admin/users` and `PUT /api/admin/users/{id}`, and the history of
//! an account (parity RBAC-02, SHR-10, SHR-13; ADR 0006 §7, ADR 0007 §4-§6,
//! ADR 0011 §2-§8, ADR 0021 §4).
//!
//! Who may write: `edit users`, and nobody else: the account with every other
//! permission gets `403` (ADR 0007 §5), and nobody without a session gets past
//! `401`, before the body is read. What a write answers: the saved account
//! (`201` for a create, `200` for an edit), with its revision, whose snapshot
//! has the allow-listed keys and no secret, and its one activity entry without
//! a label, in one transaction. The edits here send the roles and the extra
//! grants back as they are; a change of them is `super::admin_users_grants`.
//! A new account is pending, so it cannot sign in. Every refusal
//! (`invalid_body`, a field, `409 user.email_taken`, `404`,
//! `invalid_revert_of`) writes nothing.
//!
//! **One's own address** is `403 user.own_email` here, whatever the new one
//! looks like and whatever else the account may do, because it changes in
//! „Fiókom” with the current password (`super::account`), also when that
//! change commits while the editor's save waits. One's own name is saved, and
//! so is another account's address, an admin's too.
//!
//! Every request carries the admin origin in `Origin` (ADR 0044). Every
//! account is invented.

use axum::http::{Method, StatusCode};
use axum_test::TestServer;
use backend3::{
    controllers::admin::JSON_BODY_LIMIT,
    domain::{
        activity::{Action, Actor, CHANGED_FIELDS_KEY},
        authz::{Permission, Role},
        revision::{REVERT_OF_KEY, Reason},
    },
    models::{
        activity_log, revisions,
        users::{Entity, Model as User},
    },
};
use loco_rs::app::AppContext;
use sea_orm::{
    ActiveValue, ColumnTrait, ConnectionTrait, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, TransactionTrait,
};
use serde_json::{Value, json};

use super::admin_authors_write::{assert_envelope, granted, request_id, send, send_raw, write};
use crate::support::{
    admin_probe::account_with,
    concurrent::{commit_once_one_waits, with_second_pool},
    history::assert_history_routes,
    stale_save::{NO_RECORD_VERSION, unversioned},
    with_server,
};

/// The list route, where a create posts.
const LIST: &str = "/api/admin/users";

/// The address of [`user_editor`].
const OWN: &str = "Felhasznalok@example.test";

/// An account with `edit users` as its only grant.
async fn user_editor(ctx: &AppContext) -> User {
    granted(ctx, OWN, &[Permission::EditUsers]).await
}

/// The body `fields` as `method` takes it: an edit also sends the lists of an
/// account that holds nothing.
fn body_of(method: &Method, fields: &Value) -> Value {
    let mut body = fields.clone();
    if method == Method::PUT {
        body["roles"] = json!([]);
        body["extra_permissions"] = json!([]);
    }
    body
}

/// Creates an account through the API as `user` and returns its id.
async fn create(server: &TestServer, ctx: &AppContext, user: &User, email: &str) -> i64 {
    let body = json!({"name": "Próba Anna", "email": email});
    let response = send(server, ctx, &Method::POST, LIST, user, &body).await;
    assert_eq!(response.status_code(), StatusCode::CREATED, "{body}");
    response.json::<Value>()["id"].as_i64().expect("an id")
}

/// The number of accounts, revisions and activity entries.
pub async fn totals(ctx: &AppContext) -> [u64; 3] {
    let db = &ctx.db;
    [
        Entity::find().count(db).await.expect("accounts"),
        revisions::Entity::find()
            .count(db)
            .await
            .expect("revisions"),
        activity_log::Entity::find().count(db).await.expect("log"),
    ]
}

/// The stored account `id`.
pub async fn stored(ctx: &AppContext, id: i64) -> User {
    let user = Entity::find_by_id(id).one(&ctx.db).await;
    user.expect("read the account").expect("the account exists")
}

/// The revisions of account `id` and its activity entries, oldest first.
pub async fn history(
    ctx: &AppContext,
    id: i64,
) -> (Vec<revisions::Model>, Vec<activity_log::Model>) {
    let entries = activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("users"))
        .filter(activity_log::Column::EntityId.eq(id))
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the entries");
    let revisions = revisions::Model::for_record(&ctx.db, "users", id)
        .await
        .expect("read the revisions");
    (revisions, entries)
}

#[tokio::test]
async fn every_account_without_edit_users_is_refused_before_the_body_is_read() {
    // ADR 0007 §5: no set of other permissions reaches the user editor, not
    // for one's own record either.
    with_server(|server, ctx| async move {
        let id = create(&server, &ctx, &user_editor(&ctx).await, "a@example.test").await;
        let everything_else: Vec<Permission> = Permission::ALL
            .into_iter()
            .filter(|permission| *permission != Permission::EditUsers)
            .collect();
        let others = [Role::Writer, Role::Supervisor, Role::Secretary];
        let refused = [
            account_with(&ctx, "fo@example.test", &others, &everything_else, |_| {}).await,
            granted(&ctx, "senki@example.test", &[]).await,
        ];
        let before = totals(&ctx).await;
        let sessions = refused
            .iter()
            .map(|user| (Some(user), StatusCode::FORBIDDEN, "forbidden"))
            .chain([(None, StatusCode::UNAUTHORIZED, "unauthorized")]);
        for (user, status, code) in sessions {
            for (method, path) in [
                (Method::POST, LIST.to_owned()),
                (Method::PUT, format!("{LIST}/{id}")),
                (Method::PUT, format!("{LIST}/{}", refused[0].id)),
            ] {
                for body in [
                    r#"{"name":"Tilos","email":"t@example.test"}"#,
                    // A change of the roles or the grants (§5's own case).
                    r#"{"name":"a","email":"b","roles":["admin"],"extra_permissions":[]}"#,
                    r#"{"name":"a","email":"b","roles":[],"extra_permissions":["view logs"]}"#,
                    "not JSON",
                ] {
                    assert_envelope(
                        &send_raw(&server, &ctx, &method, &path, user, body.to_owned()).await,
                        status,
                        code,
                        &Value::Null,
                        &json!({}),
                        &format!("{:?} {method} {path}", user.map(|user| &user.email)),
                    );
                }
            }
        }
        assert_eq!(totals(&ctx).await, before, "a refused write writes nothing");
    })
    .await;
}

#[tokio::test]
async fn a_create_answers_201_with_a_pending_account_and_writes_its_safety_net() {
    with_server(|server, ctx| async move {
        let editor = user_editor(&ctx).await;
        let body = json!({"name": " \u{feff}Próba Anna\n", "email": " Anna@example.test "});
        let response = send(&server, &ctx, &Method::POST, LIST, &editor, &body).await;
        assert_eq!(response.status_code(), StatusCode::CREATED);
        assert_eq!(response.header("cache-control"), "no-store");
        let saved = response.json::<Value>();
        let id = saved["id"].as_i64().expect("an id");
        assert_eq!(
            unversioned(saved.clone()),
            json!({
                "id": id,
                "name": "Próba Anna",
                "email": "Anna@example.test",
                "roles": [],
                "extra_permissions": [],
                "active": true,
                "totp_enabled": false,
                "last_login_at": null,
                "deleted_at": null,
            })
        );

        let user = stored(&ctx, id).await;
        assert_eq!(user.password_hash, None, "pending (ADR 0006 §7)");
        assert_eq!(
            (user.created_by, user.updated_by),
            (Some(editor.id), Some(editor.id))
        );
        let (revisions, entries) = history(&ctx, id).await;
        let ([revision], [entry]) = (&revisions[..], &entries[..]) else {
            panic!("{revisions:?} {entries:?}");
        };
        assert_eq!((revision.revision_no, revision.schema_version), (1, 2));
        assert_eq!(revision.reason(), Ok(Reason::Create));
        assert_eq!(revision.created_by, Some(editor.id));
        assert_eq!(
            revision.snapshot,
            json!({
                "name": "Próba Anna",
                "email": "Anna@example.test",
                "active": true,
                "roles": [],
                "extra_permissions": [],
            })
        );
        assert_eq!(entry.action(), Ok(Action::Create));
        assert_eq!(entry.actor(), Ok(Actor::User(editor.id)));
        assert_eq!(entry.revision_id, Some(revision.id));
        // Nothing personal in the log (ADR 0011 §5).
        assert_eq!((&entry.label, entry.client_address()), (&None, None));
        assert_eq!(entry.request_id, Some(request_id(&response)));
        assert_eq!(revision.request_id, Some(request_id(&response)));

        // Nobody can sign in to it yet, without a password either.
        for password in ["", "invented-password"] {
            let body = json!({"email": "anna@example.test", "password": password});
            let signed_in = server.post("/api/admin/auth/login").json(&body).await;
            assert_eq!(signed_in.status_code(), StatusCode::UNAUTHORIZED);
        }
    })
    .await;
}

#[tokio::test]
async fn an_edit_answers_200_and_its_revision_holds_no_secret() {
    with_server(|server, ctx| async move {
        let editor = user_editor(&ctx).await;
        let user = account_with(
            &ctx,
            "regi@example.test",
            &[Role::Writer],
            &[Permission::ViewLogs],
            |_| {},
        )
        .await;
        // Every secret column filled with a value that can be looked for.
        write(
            &ctx,
            &format!(
                "UPDATE users SET password_hash = 'invented-hash', \
                 totp_secret_encrypted = 'invented-secret'::bytea, \
                 totp_enabled_at = '2026-01-02T03:04:05Z', totp_last_step = 987654321, \
                 token_version = 123454321 WHERE id = {}",
                user.id
            ),
        )
        .await;
        let before = stored(&ctx, user.id).await;
        let path = format!("{LIST}/{}", user.id);
        // The roles go back as they are, although the editor holds neither
        // them nor the grant (ADR 0007 §6 guards a change only).
        let lists = json!({"roles": ["writer"], "extra_permissions": ["view logs"]});
        let mut body = lists.clone();
        body["name"] = json!(" Próba Béla ");
        body["email"] = json!("Uj@example.test");
        let response = send(&server, &ctx, &Method::PUT, &path, &editor, &body).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.header("cache-control"), "no-store");
        assert_eq!(
            unversioned(response.json::<Value>()),
            json!({
                "id": user.id,
                "name": "Próba Béla",
                "email": "Uj@example.test",
                "roles": ["writer"],
                "extra_permissions": ["view logs"],
                "active": true,
                // Two-factor sign-in is on; the record says only that.
                "totp_enabled": true,
                "last_login_at": null,
                "deleted_at": null,
            })
        );

        // Nothing else changes, `token_version` included: ADR 0006 §2 ends no
        // session for either field.
        let after = stored(&ctx, user.id).await;
        assert_eq!(
            after,
            User {
                name: "Próba Béla".to_owned(),
                email: Some("Uj@example.test".to_owned()),
                updated_at: after.updated_at,
                updated_by: Some(editor.id),
                ..before
            }
        );
        let (revisions, entries) = history(&ctx, user.id).await;
        let ([revision], [entry]) = (&revisions[..], &entries[..]) else {
            panic!("{revisions:?} {entries:?}");
        };
        assert_eq!(revision.reason(), Ok(Reason::Update));
        assert_eq!(revision.created_at, after.updated_at);
        // The allow-list of ADR 0011 §4: these keys and no other.
        assert_eq!(
            revision.snapshot,
            json!({
                "name": "Próba Béla",
                "email": "Uj@example.test",
                "active": true,
                "roles": ["writer"],
                "extra_permissions": ["view logs"],
            })
        );
        assert_eq!(entry.action(), Ok(Action::Update));
        assert_eq!(entry.actor(), Ok(Actor::User(editor.id)));
        assert_eq!((&entry.label, entry.client_address()), (&None, None));
        assert_eq!(entry.request_id, Some(request_id(&response)));

        // The next entry names what changed, never a value.
        body["email"] = json!("uj@example.test");
        let response = send(&server, &ctx, &Method::PUT, &path, &editor, &body).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let (_, entries) = history(&ctx, user.id).await;
        assert_eq!(
            entries[1].details,
            Some(json!({ CHANGED_FIELDS_KEY: ["email"] }))
        );
    })
    .await;
}

#[tokio::test]
async fn ones_own_address_is_refused_and_ones_own_name_is_saved() {
    with_server(|server, ctx| async move {
        let editor = user_editor(&ctx).await;
        // The `admin` role is no exception (ADR 0006 §7).
        let admin = account_with(&ctx, "Admin@example.test", &[Role::Admin], &[], |_| {}).await;
        for (user, own, other_case, roles, extra) in [
            (
                &editor,
                OWN,
                "felhasznalok@example.test",
                json!([]),
                json!(["edit users"]),
            ),
            (
                &admin,
                "Admin@example.test",
                "admin@example.test",
                json!(["admin"]),
                json!([]),
            ),
        ] {
            let path = format!("{LIST}/{}", user.id);
            let before = totals(&ctx).await;
            // Refused before the fields are checked, and before the address
            // turns out to be taken.
            for (name, email) in [
                ("Új Név", "uj@example.test"),
                ("Új Név", other_case),
                ("", "nem cím"),
                ("Új Név", ""),
                (
                    "Új Név",
                    if user.id == editor.id {
                        "Admin@example.test"
                    } else {
                        OWN
                    },
                ),
            ] {
                // Before the guards on the lists, too.
                let body = body_of(&Method::PUT, &json!({"name": name, "email": email}));
                assert_envelope(
                    &send(&server, &ctx, &Method::PUT, &path, user, &body).await,
                    StatusCode::FORBIDDEN,
                    "user.own_email",
                    &json!("email"),
                    &json!({}),
                    &format!("{own} {body}"),
                );
            }
            assert_eq!(stored(&ctx, user.id).await, *user);
            assert_eq!(totals(&ctx).await, before, "a refused save writes nothing");

            let body = json!({
                "name": "Új Név",
                "email": format!(" {own} "),
                "roles": roles,
                "extra_permissions": extra,
            });
            let response = send(&server, &ctx, &Method::PUT, &path, user, &body).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{own}");
            let saved = response.json::<Value>();
            assert_eq!(
                (&saved["name"], &saved["email"]),
                (&json!("Új Név"), &json!(own))
            );
        }

        // ADR 0007 §6 has no guard for another account's fields: `edit users`
        // alone changes an admin's address.
        let path = format!("{LIST}/{}", admin.id);
        let body = json!({
            "name": "Új Név",
            "email": "fo@example.test",
            "roles": ["admin"],
            "extra_permissions": [],
        });
        let response = send(&server, &ctx, &Method::PUT, &path, &editor, &body).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let saved = stored(&ctx, admin.id).await;
        assert_eq!(saved.email.as_deref(), Some("fo@example.test"));
    })
    .await;
}

#[tokio::test]
async fn an_own_address_that_changes_meanwhile_is_not_put_back_without_the_password() {
    // The save waits for the change that „Fiókom” is committing, and is then
    // checked against the new address, which its own body does not have.
    with_server(|server, ctx| async move {
        let editor = user_editor(&ctx).await;
        with_second_pool(ctx.config.database.uri.as_str(), 1, |pool| {
            let (server, ctx, editor) = (&server, &ctx, &editor);
            async move {
                let account = pool.begin().await.expect("begin the own account's save");
                let sql = format!(
                    "UPDATE users SET email = 'uj@example.test' WHERE id = {}",
                    editor.id
                );
                account.execute_unprepared(&sql).await.expect(&sql);
                let path = format!("{LIST}/{}", editor.id);
                let body = body_of(&Method::PUT, &json!({"name": "Új Név", "email": OWN}));
                let (response, ()) = tokio::join!(
                    send(server, ctx, &Method::PUT, &path, editor, &body),
                    commit_once_one_waits(&ctx.db, account)
                );
                assert_envelope(
                    &response,
                    StatusCode::FORBIDDEN,
                    "user.own_email",
                    &json!("email"),
                    &json!({}),
                    "after the change",
                );
                let user = stored(ctx, editor.id).await;
                assert_eq!(user.email.as_deref(), Some("uj@example.test"));
                assert_eq!(user.name, editor.name);
            }
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn every_field_rule_is_a_422_on_its_field_and_writes_nothing() {
    with_server(|server, ctx| async move {
        let editor = user_editor(&ctx).await;
        let id = create(&server, &ctx, &editor, "anna@example.test").await;
        let before = totals(&ctx).await;
        let long_name = "ő".repeat(192);
        let long_email = format!("{}@{}.test", "a".repeat(186), "b".repeat(63));
        for (name, email, code, field, params) in [
            (" \t", "x", "field_required", "name", json!({})),
            (
                &long_name,
                "x",
                "field_too_long",
                "name",
                json!({"max": 191}),
            ),
            ("An\0na", "x", "field_invalid_character", "name", json!({})),
            ("Anna", " ", "field_required", "email", json!({})),
            ("Anna", "anna", "field_invalid_email", "email", json!({})),
            (
                "Anna",
                "a\0@example.test",
                "field_invalid_character",
                "email",
                json!({}),
            ),
            (
                "Anna",
                &long_email,
                "field_too_long",
                "email",
                json!({"max": 254}),
            ),
        ] {
            let fields = json!({"name": name, "email": email});
            for (method, path) in [
                (Method::POST, LIST.to_owned()),
                (Method::PUT, format!("{LIST}/{id}")),
            ] {
                let body = body_of(&method, &fields);
                assert_envelope(
                    &send(&server, &ctx, &method, &path, &editor, &body).await,
                    StatusCode::UNPROCESSABLE_ENTITY,
                    code,
                    &json!(field),
                    &params,
                    &format!("{method} {code} {field}"),
                );
            }
        }
        assert_eq!(totals(&ctx).await, before, "a refused write writes nothing");

        // An imported address that today's rule refuses does not block a
        // change of the name.
        write(
            &ctx,
            &format!("UPDATE users SET email = 'régi cím' WHERE id = {id}"),
        )
        .await;
        let path = format!("{LIST}/{id}");
        let fields = json!({"name": "Új Név", "email": "régi cím"});
        let body = body_of(&Method::PUT, &fields);
        let response = send(&server, &ctx, &Method::PUT, &path, &editor, &body).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        assert_eq!(response.json::<Value>()["email"], json!("régi cím"));
    })
    .await;
}

#[tokio::test]
async fn a_body_that_is_not_the_user_request_is_refused_whole() {
    // SHR-10: the state and the credentials are not written here, and the
    // roles and the grants only by an edit, which must send both.
    with_server(|server, ctx| async move {
        let editor = user_editor(&ctx).await;
        let id = create(&server, &ctx, &editor, "anna@example.test").await;
        let before = (totals(&ctx).await, stored(&ctx, id).await);
        let invalid = (StatusCode::UNPROCESSABLE_ENTITY, "invalid_body");
        let head = r#"{"name":"Anna""#;
        // Above the admin API's 4 MiB JSON limit (ADR 0023 §5).
        let oversized = format!("{head}{}}}", " ".repeat(JSON_BODY_LIMIT - head.len()));
        let (create, edit) = (
            (Method::POST, LIST.to_owned()),
            (Method::PUT, format!("{LIST}/{id}")),
        );
        let mut cases = vec![];
        for (body, refusal) in [
            (json!({"name": "Anna"}).to_string(), invalid),
            (json!(["Anna", "x@example.test"]).to_string(), invalid),
            (r#"{"name":"#.to_owned(), invalid),
            (oversized, (StatusCode::PAYLOAD_TOO_LARGE, "body_too_large")),
        ] {
            cases.push((&create, body.clone(), refusal));
            cases.push((&edit, body, refusal));
        }
        let fields = json!({"name": "Anna", "email": "x@example.test"});
        // A create takes neither list, and an edit needs both, with names that
        // exist.
        for (member, value) in [
            ("roles", json!(["writer"])),
            ("extra_permissions", json!(["edit users"])),
        ] {
            let mut one_list = fields.clone();
            one_list[member] = value;
            cases.push((&create, one_list.to_string(), invalid));
            cases.push((&edit, one_list.to_string(), invalid));
            for unknown in [json!(["edit newsletter"]), json!([1]), Value::Null] {
                let mut body = body_of(&Method::PUT, &fields);
                body[member] = unknown;
                cases.push((&edit, body.to_string(), invalid));
            }
        }
        for (member, value) in [
            ("email", Value::Null),
            ("id", json!(id)),
            ("grants", json!([])),
            ("active", json!(false)),
            ("password", json!("invented-password")),
            ("password_hash", json!("invented-hash")),
            ("token_version", json!(0)),
        ] {
            for route in [&create, &edit] {
                let mut body = body_of(&route.0, &fields);
                body[member] = value.clone();
                cases.push((route, body.to_string(), invalid));
            }
        }
        for ((method, path), body, (status, code)) in cases {
            let start: String = body.chars().take(90).collect();
            assert_envelope(
                &send_raw(&server, &ctx, method, path, Some(&editor), body).await,
                status,
                code,
                &Value::Null,
                &json!({}),
                &format!("{method} {start}"),
            );
        }
        let after = (totals(&ctx).await, stored(&ctx, id).await);
        assert_eq!(after, before, "a refused body writes nothing");
    })
    .await;
}

#[tokio::test]
async fn a_taken_address_is_a_409_on_the_field_also_when_its_account_is_in_the_trash() {
    with_server(|server, ctx| async move {
        let editor = user_editor(&ctx).await;
        create(&server, &ctx, &editor, "anna@example.test").await;
        account_with(&ctx, "lomtar@example.test", &[], &[], |row| {
            row.deleted_at =
                ActiveValue::Set(Some("2026-11-15T08:00:00Z".parse().expect("RFC 3339")));
        })
        .await;
        let id = create(&server, &ctx, &editor, "bela@example.test").await;
        let before = (totals(&ctx).await, stored(&ctx, id).await);
        for taken in ["Anna@Example.test", "LOMTAR@example.test", OWN] {
            let fields = json!({"name": "Próba Béla", "email": format!(" {taken} ")});
            for (method, path) in [
                (Method::POST, LIST.to_owned()),
                (Method::PUT, format!("{LIST}/{id}")),
            ] {
                let body = body_of(&method, &fields);
                assert_envelope(
                    &send(&server, &ctx, &method, &path, &editor, &body).await,
                    StatusCode::CONFLICT,
                    "user.email_taken",
                    &json!("email"),
                    &json!({ "email": taken }),
                    &format!("{method} {taken}"),
                );
            }
        }
        let after = (totals(&ctx).await, stored(&ctx, id).await);
        assert_eq!(after, before, "a refused save writes nothing");
    })
    .await;
}

#[tokio::test]
async fn an_edit_of_an_account_that_is_missing_trashed_or_unnamable_is_404() {
    with_server(|server, ctx| async move {
        let editor = user_editor(&ctx).await;
        let trashed = create(&server, &ctx, &editor, "lomtar@example.test").await;
        let anonymised = create(&server, &ctx, &editor, "torolt@example.test").await;
        for sql in [
            format!(
                "UPDATE users SET deleted_at = CURRENT_TIMESTAMP WHERE id IN ({trashed}, \
                 {anonymised})"
            ),
            format!(
                "UPDATE users SET anonymised_at = CURRENT_TIMESTAMP, email = NULL, \
                 active = false WHERE id = {anonymised}"
            ),
        ] {
            write(&ctx, &sql).await;
        }
        let before = totals(&ctx).await;
        // With a version: the body is read before the record (ADR 0064).
        let body = |name: &str, email: &str| {
            let fields = json!({"name": name, "email": email, "version": NO_RECORD_VERSION});
            body_of(&Method::PUT, &fields).to_string()
        };
        let valid = body("Új Név", "uj@example.test");
        let (valid, empty) = (valid.as_str(), body("", ""));
        for (id, body) in [
            (trashed.to_string().as_str(), valid),
            (anonymised.to_string().as_str(), valid),
            ("999999", valid),
            // The account is looked up before its fields are checked.
            ("999999", empty.as_str()),
            ("0", valid),
            ("abc", valid),
            ("%FF", valid),
            // An id that names no account answers before the body is read.
            ("abc", "not JSON"),
        ] {
            let path = format!("{LIST}/{id}");
            let body = body.to_owned();
            assert_envelope(
                &send_raw(&server, &ctx, &Method::PUT, &path, Some(&editor), body).await,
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
async fn a_revert_brings_back_every_field_of_the_editor_and_never_the_state() {
    with_server(|server, ctx| async move {
        let editor = user_editor(&ctx).await;
        let id = create(&server, &ctx, &editor, "anna@example.test").await;
        let path = format!("{LIST}/{id}");
        // Deactivated since revision 1: a revert does not take it back.
        write(
            &ctx,
            &format!("UPDATE users SET active = false WHERE id = {id}"),
        )
        .await;
        let edit = json!({
            "name": "Próba Béla",
            "email": "bela@example.test",
            "roles": [],
            "extra_permissions": ["edit users"],
        });
        let saved = send(&server, &ctx, &Method::PUT, &path, &editor, &edit).await;
        assert_eq!(saved.status_code(), StatusCode::OK);

        let fields = json!({"name": "Próba Anna", "email": "anna@example.test"});
        let revert = |method: &Method, revert_of: Value| {
            let mut body = body_of(method, &fields);
            body["revert_of"] = revert_of;
            body
        };
        let body = revert(&Method::PUT, json!(1));
        let saved = send(&server, &ctx, &Method::PUT, &path, &editor, &body).await;
        assert_eq!(saved.status_code(), StatusCode::OK);
        let saved = saved.json::<Value>();
        assert_eq!(saved["email"], json!("anna@example.test"));
        assert_eq!(saved["active"], json!(false));
        assert_eq!(saved["extra_permissions"], json!([]));
        let (revisions, entries) = history(&ctx, id).await;
        assert_eq!(revisions[2].reason(), Ok(Reason::Revert));
        // After the create, and the update with its `grants_changed`.
        assert_eq!(entries[3].action(), Ok(Action::Revert));
        assert_eq!(
            entries[3].details,
            Some(json!({
                CHANGED_FIELDS_KEY: ["email", "extra_permissions", "name"],
                REVERT_OF_KEY: 1,
            }))
        );
        assert_eq!(entries[4].action(), Ok(Action::GrantsChanged));
        assert_eq!(entries[4].revision_id, Some(revisions[2].id));

        let before = totals(&ctx).await;
        for (method, path, revert_of, code, field) in [
            (
                Method::PUT,
                path.as_str(),
                json!(4),
                "invalid_revert_of",
                json!("revert_of"),
            ),
            (Method::PUT, &path, json!("1"), "invalid_body", Value::Null),
            (Method::POST, LIST, json!(1), "invalid_body", Value::Null),
        ] {
            let body = revert(&method, revert_of);
            assert_envelope(
                &send(&server, &ctx, &method, path, &editor, &body).await,
                StatusCode::UNPROCESSABLE_ENTITY,
                code,
                &field,
                &json!({}),
                &format!("{method} {body}"),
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
async fn an_accounts_history_is_read_with_edit_users_only_and_holds_no_secret() {
    // ADR 0007 §4, ADR 0011 §8: not with the global log's `view logs`.
    with_server(|server, ctx| async move {
        let editor = user_editor(&ctx).await;
        let live = create(&server, &ctx, &editor, "anna@example.test").await;
        let trashed = create(&server, &ctx, &editor, "lomtar@example.test").await;
        write(
            &ctx,
            &format!("UPDATE users SET deleted_at = CURRENT_TIMESTAMP WHERE id = {trashed}"),
        )
        .await;
        let logs = granted(&ctx, "naplo@example.test", &[Permission::ViewLogs]).await;
        let nobody = granted(&ctx, "senki@example.test", &[]).await;
        let others = [&logs, &nobody];
        assert_history_routes(&server, &ctx, LIST, &editor, &others, live, trashed).await;

        let path = format!("{LIST}/{live}/revisions/1");
        let empty = String::new();
        let revision = send_raw(&server, &ctx, &Method::GET, &path, Some(&editor), empty).await;
        assert_eq!(
            revision.json::<Value>()["fields"],
            json!([
                {"name": "name", "value": "Próba Anna", "purged_ids": []},
                {"name": "email", "value": "anna@example.test", "purged_ids": []},
                {"name": "active", "value": true, "purged_ids": []},
                {"name": "roles", "value": [], "purged_ids": []},
                {"name": "extra_permissions", "value": [], "purged_ids": []},
            ])
        );
    })
    .await;
}
