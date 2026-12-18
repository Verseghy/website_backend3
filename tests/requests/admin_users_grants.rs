//! The roles and the extra grants in `PUT /api/admin/users/{id}` (parity
//! RBAC-01, RBAC-02; ADR 0007 §5, §6; ADR 0011 §4, §5).
//!
//! A save replaces both lists in the account's transaction, writes them into
//! its revision, and adds a `roles_changed` and a `grants_changed` entry for
//! what changed. They apply on the account's next request, in the session it
//! has. Each guard of ADR 0007 §6 is a `403` with its own code at its list, and
//! a refused save writes nothing: nobody changes their own roles or grants;
//! only an admin gives or takes the admin role; what one gives, one holds; and
//! of two admins who take the role from each other at the same moment, one
//! keeps it.
//!
//! The rest of the route is `super::admin_users_write`, with the refusal of
//! everybody without `edit users`. Every account is invented.

use axum::http::{
    Method, StatusCode,
    header::{COOKIE, ORIGIN},
};
use axum_test::TestServer;
use backend3::{
    domain::{
        activity::{Action, CHANGED_FIELDS_KEY},
        authz::{AccountGrants, Permission, Role},
    },
    models::{activity_log, roles, users::Model as User},
};
use loco_rs::app::AppContext;
use sea_orm::{EntityTrait, QuerySelect, TransactionTrait, sea_query::LockType};
use serde_json::{Value, json};

use super::{
    admin_authors_write::{assert_envelope, granted, request_id, send},
    admin_media_upload::session_cookie,
    admin_users_write::{history, stored, totals},
};
use crate::support::{
    ADMIN_ORIGIN,
    admin_probe::account_with,
    concurrent::{until_waiting, with_second_pool},
    stale_save::versioned_body,
    with_server,
};

/// The path of the account `user`.
fn path_of(user: &User) -> String {
    format!("/api/admin/users/{}", user.id)
}

/// The body that saves `user` with its stored name and address, and these
/// lists.
fn lists(user: &User, roles: &[&str], extra_permissions: &[&str]) -> Value {
    json!({
        "name": user.name,
        "email": user.email,
        "roles": roles,
        "extra_permissions": extra_permissions,
    })
}

/// What `user` holds now.
async fn held(ctx: &AppContext, user: &User) -> AccountGrants {
    user.grants(&ctx.db).await.expect("the grants")
}

/// The status of the users list for `user`, whose session is as old as `user`
/// was read.
async fn list_status(server: &TestServer, ctx: &AppContext, user: &User) -> StatusCode {
    server
        .get("/api/admin/users")
        .add_header(COOKIE, session_cookie(ctx, user))
        .await
        .status_code()
}

#[tokio::test]
async fn a_save_replaces_both_lists_and_writes_an_entry_for_each_that_changed() {
    with_server(|server, ctx| async move {
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let user = account_with(
            &ctx,
            "anna@example.test",
            &[Role::Writer, Role::Secretary],
            &[Permission::ViewLogs],
            |_| {},
        )
        .await;
        assert_eq!(list_status(&server, &ctx, &user).await, 403);

        // In any order and with a repeat: they are sets.
        let body = lists(
            &user,
            &["supervisor", "secretary", "supervisor"],
            &["edit menu", "edit users"],
        );
        let path = path_of(&user);
        let response = server
            .put(&path)
            .add_header(COOKIE, session_cookie(&ctx, &admin))
            .add_header(ORIGIN, ADMIN_ORIGIN)
            .add_header("x-forwarded-for", "203.0.113.9")
            .json(&versioned_body(&ctx.db, &Method::PUT, &path, &body).await)
            .await;
        assert_eq!(response.status_code(), StatusCode::OK);
        let saved = response.json::<Value>();
        assert_eq!(saved["roles"], json!(["secretary", "supervisor"]));
        assert_eq!(
            saved["extra_permissions"],
            json!(["edit users", "edit menu"])
        );
        assert_eq!(
            held(&ctx, &user).await,
            AccountGrants {
                roles: [Role::Secretary, Role::Supervisor].into(),
                extra: [Permission::EditUsers, Permission::EditMenu].into(),
            }
        );
        // ADR 0007 §5, "Fresh data": in the session the account has, which
        // ADR 0006 §2 does not end.
        assert_eq!(list_status(&server, &ctx, &user).await, 200);

        let (revisions, entries) = history(&ctx, user.id).await;
        assert_eq!(
            revisions[0].snapshot["roles"],
            json!(["secretary", "supervisor"])
        );
        assert_eq!(
            revisions[0].snapshot["extra_permissions"],
            json!(["edit menu", "edit users"])
        );
        let actions: Vec<_> = entries.iter().map(activity_log::Model::action).collect();
        assert_eq!(
            actions,
            [
                Ok(Action::Update),
                Ok(Action::RolesChanged),
                Ok(Action::GrantsChanged)
            ]
        );
        for entry in &entries {
            assert_eq!(entry.actor_id, Some(admin.id));
            assert_eq!(entry.revision_id, Some(revisions[0].id));
            assert_eq!(entry.request_id, Some(request_id(&response)));
            assert_eq!(entry.label, None);
        }
        // The client address is the account entries' only (ADR 0011 §5), and
        // what changed is in the revision.
        let client = "203.0.113.9".parse().ok();
        assert_eq!(entries[0].client_address(), None);
        for entry in &entries[1..] {
            assert_eq!(entry.client_address(), client);
            assert_eq!(entry.details, None);
        }

        // One list alone, and neither.
        for (extra, action) in [
            (&["edit users"][..], Some(Action::GrantsChanged)),
            (&["edit users"], None),
        ] {
            let body = lists(&user, &["secretary", "supervisor"], extra);
            let response = send(&server, &ctx, &Method::PUT, &path_of(&user), &admin, &body).await;
            assert_eq!(response.status_code(), StatusCode::OK);
            let (_, entries) = history(&ctx, user.id).await;
            let last = &entries[entries.len() - 1];
            if let Some(action) = action {
                assert_eq!(last.action(), Ok(action));
                let update = &entries[entries.len() - 2];
                assert_eq!(
                    update.details,
                    Some(json!({ CHANGED_FIELDS_KEY: ["extra_permissions"] }))
                );
            } else {
                assert_eq!(last.action(), Ok(Action::Update));
                assert_eq!(last.details, Some(json!({ CHANGED_FIELDS_KEY: [] })));
            }
        }
    })
    .await;
}

#[tokio::test]
async fn each_guard_is_a_403_of_its_own_at_its_list_and_writes_nothing() {
    with_server(|server, ctx| async move {
        let admin = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        // Everything but the role, and little more than the editor itself.
        let everything = granted(&ctx, "minden@example.test", &Permission::ALL).await;
        let editor = account_with(
            &ctx,
            "iro@example.test",
            &[Role::Writer],
            &[Permission::EditUsers],
            |_| {},
        )
        .await;
        let user = account_with(
            &ctx,
            "anna@example.test",
            &[Role::Secretary],
            &[Permission::ViewLogs],
            |_| {},
        )
        .await;
        let all = Permission::ALL.map(Permission::name);
        let (own, admin_role, not_held) =
            ("user.own_grants", "user.admin_role", "user.grant_not_held");
        let (roles, extra) = ("roles", "extra_permissions");
        let before = totals(&ctx).await;
        for (actor, target, new_roles, new_extra, code, field) in [
            // Nobody changes their own, the admin role included, and a role
            // that they hold already.
            (&admin, &admin, &[][..], &[][..], own, roles),
            (&admin, &admin, &["writer", "admin"], &[], own, roles),
            (&admin, &admin, &["admin"], &["view logs"], own, extra),
            (&everything, &everything, &["admin"], &all, own, roles),
            (&everything, &everything, &[], &all[1..], own, extra),
            (&editor, &editor, &[], &["edit users"], own, roles),
            // Only an admin gives or takes the admin role, or changes the
            // roles of an admin.
            (&everything, &user, &["admin"], &[], admin_role, roles),
            (&everything, &admin, &[], &[], admin_role, roles),
            (
                &everything,
                &admin,
                &["writer", "admin"],
                &[],
                admin_role,
                roles,
            ),
            // What one gives, one holds.
            (&editor, &user, &["supervisor"], &[], not_held, roles),
            (
                &editor,
                &user,
                &["secretary"],
                &["edit menu"],
                not_held,
                extra,
            ),
            (&editor, &admin, &["admin"], &["view logs"], not_held, extra),
        ] {
            // Before the field checks: the name cannot be saved either.
            for name in [target.name.as_str(), ""] {
                let mut body = lists(target, new_roles, new_extra);
                body["name"] = json!(name);
                assert_envelope(
                    &send(&server, &ctx, &Method::PUT, &path_of(target), actor, &body).await,
                    StatusCode::FORBIDDEN,
                    code,
                    &json!(field),
                    &json!({}),
                    &format!("{:?}: {body}", actor.email),
                );
            }
        }
        assert_eq!(totals(&ctx).await, before, "a refused save writes nothing");
        for (account, expected) in [
            (&admin, (&[Role::Admin][..], &[][..])),
            (&everything, (&[], &Permission::ALL[..])),
            (&editor, (&[Role::Writer], &[Permission::EditUsers])),
            (&user, (&[Role::Secretary], &[Permission::ViewLogs])),
        ] {
            let grants = held(&ctx, account).await;
            assert!(grants.roles.iter().eq(expected.0), "{grants:?}");
            assert!(grants.extra.iter().eq(expected.1), "{grants:?}");
            assert_eq!(stored(&ctx, account.id).await, *account);
        }

        // Taking away asks for no more than `edit users`, and what one holds
        // may be given; both in one save.
        let body = lists(&user, &["writer"], &["edit users"]);
        let response = send(&server, &ctx, &Method::PUT, &path_of(&user), &editor, &body).await;
        assert_eq!(response.status_code(), StatusCode::OK);
        // An admin gives the role, and takes it while another admin is left.
        for new_roles in [&["admin"][..], &[]] {
            let body = lists(&user, new_roles, &[]);
            let response = send(&server, &ctx, &Method::PUT, &path_of(&user), &admin, &body).await;
            assert_eq!(response.status_code(), StatusCode::OK, "{new_roles:?}");
        }
    })
    .await;
}

#[tokio::test]
async fn of_two_admins_who_take_the_role_from_each_other_one_keeps_it() {
    // Both requests pass every other guard, and wait for the lock of the last
    // admin's, which a third transaction holds until they do.
    with_server(|server, ctx| async move {
        let one = account_with(&ctx, "egy@example.test", &[Role::Admin], &[], |_| {}).await;
        let two = account_with(&ctx, "ketto@example.test", &[Role::Admin], &[], |_| {}).await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| {
            let (server, ctx, one, two) = (&server, &ctx, &one, &two);
            async move {
                let lock = pool.begin().await.expect("begin");
                roles::Entity::find_by_id(Role::Admin.id())
                    .lock(LockType::NoKeyUpdate)
                    .one(&lock)
                    .await
                    .expect("lock the role");
                let take = |actor, target| async move {
                    let body = lists(target, &[], &[]);
                    send(server, ctx, &Method::PUT, &path_of(target), actor, &body).await
                };
                let release = async {
                    until_waiting(&pool, 2).await;
                    lock.commit().await.expect("release the role");
                };
                let (first, second, ()) = tokio::join!(take(one, two), take(two, one), release);
                let (saved, refused) = if first.status_code() == StatusCode::OK {
                    (first, second)
                } else {
                    (second, first)
                };
                assert_eq!(saved.status_code(), StatusCode::OK);
                assert_envelope(
                    &refused,
                    StatusCode::FORBIDDEN,
                    "user.last_admin",
                    &json!("roles"),
                    &json!({}),
                    "the second",
                );
                let admins = [held(ctx, one).await, held(ctx, two).await];
                let left = admins.iter().filter(|grants| grants.is_admin()).count();
                assert_eq!(left, 1, "{admins:?}");
            }
        })
        .await;
    })
    .await;
}
