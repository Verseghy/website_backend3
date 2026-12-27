//! The admin route table: every `/api/admin` route, each declared with the
//! [`Requirement`] an account must meet to call it (ADR 0007 §4, §5, "Deny
//! by default").
//!
//! [`table`] is the one list of admin routes, and [`routes`] builds the
//! admin API's router from it and from nothing else; `App::routes` adds that
//! router once. Each entry is an [`AdminRoute`]: its method, its path below
//! `/api/admin`, its requirement (a permission, any or all of several, the
//! `admin` role, any active user, or public), the session scopes it accepts,
//! and how large its body may be. A requirement has no default, so a route
//! cannot be added without saying who may call it. Two tests hold the rest:
//!
//! - `tests/requests/admin_routes.rs` compares what `App::routes` mounts
//!   under `/api/admin` with the table. It fails on a route mounted there
//!   without being in the table (also one that Loco records no method for,
//!   such as `any(...)`), on a table route that is not mounted, on a route
//!   mounted or declared twice, on a `Public` route other than the sign-in
//!   steps, and on a route other than the own-account routes of ADR 0006 §4
//!   that accepts a `password_change` session.
//! - The other hooks that could add a route (`before_routes`,
//!   `after_routes`, `serve`, an initializer) never reach `App::routes`, so
//!   `tests/architecture/admin_mounts.rs` reads `src/` instead: outside this
//!   file and `domain::api_path`, no code builds a path under `/api/admin`,
//!   and only `App::routes` reaches [`routes`] or [`build`]. Its module
//!   documentation lists what a text check cannot see.
//!
//! The access map that `/auth/me` sends (ADR 0007 §7) is computed from a
//! second table, `domain::authz::RESOURCE_ACCESS`, one row per ra-core
//! resource. [`AdminRoute::serving`] marks the routes each row stands for,
//! and this module's tests hold the two tables together: every action of a
//! row has a route that serves it, a route serves only actions that a row
//! offers, and a row offers an action only to accounts that every route
//! serving it lets in. Without that, the sidebar could show an entry that
//! answers `403`, and the `/auth/me` refetch after the refusal would bring
//! the same map back.
//!
//! The table enforces each requirement itself, in a guard that runs before
//! the handler: the handler of every entry is wrapped so that its
//! requirement is checked whatever the handler takes. First, for every
//! requirement, `Public` included, the guard
//!
//! 0. refuses a write (`POST`, `PUT`, `PATCH`, `DELETE`) that carries the
//!    session cookie or the two-factor cookie but not the admin origin in
//!    its `Origin` header, with `403 origin_mismatch` and before it reads
//!    anything else (`super::origin`, ADR 0006 §3 as amended by ADR 0044);
//!    a Bearer request without a credential cookie is exempt.
//!
//! Then, for a requirement that needs a session, it
//!
//! 1. opens the session with the route's accepted scopes
//!    (`super::session::open_session`): no valid session, or a scope the
//!    route does not accept, answers `401 unauthorized`;
//! 2. checks the requirement against the roles and extra grants the session
//!    read for this request ([`Requirement::is_met_by`]): an account that
//!    does not meet it gets `403 forbidden`, with the Hungarian message in
//!    the admin (ADR 0021 §4);
//! 3. hands the opened session to the handler, whose
//!    [`super::session::AdminSession`] takes it from the request;
//! 4. adds the passive sliding refresh to the answer (ADR 0006 §1): a full
//!    `admin` session that the session cookie carries, with less than
//!    3,600 s of its token left, gets a renewed `__Host-admin_session`
//!    cookie, on the handler's answer or on the `403`, unless the handler
//!    set the session cookie itself (the logout's deletion, the explicit
//!    refresh). A Bearer token and a restricted session never get one. The
//!    maintainer kept the refresh on the `403` as built on 2026-11-15:
//!    "Keep as built: every guarded answer, the 403 included" (research:
//!    DECISIONS R35 (D156); ADR 0006 §1 quotes the question), so a
//!    handler's own record-level `403` carries it too.
//!
//! So the `Origin` check comes first, `401` is always decided before
//! `403 forbidden` (ADR 0007 §5's flowchart), and all of them before the
//! handler reads anything: a list that the account may not
//! see answers `403` and never an empty list, and a body that is not the
//! route's DTO, or is too large, is looked at only for an account that may
//! call the route. A `Public` route runs its handler without a session; a
//! handler there that takes `AdminSession` answers `500`.
//!
//! Every admin response carries `Cache-Control: no-store` (ADR 0023 §6):
//! successes, the guard's and the handlers' error envelopes, and the `405`
//! that axum answers for a method a path does not take. Admin responses
//! carry account data and session cookies, so no browser or proxy may keep
//! them. Unknown `/api/admin` paths get the same header from the router
//! fallback ([`crate::controllers::not_found`]).
//!
//! Request bodies: a route is a JSON route by default, whose body may be at
//! most [`JSON_BODY_LIMIT`] (4 MiB, ADR 0023 §5); [`AdminRoute::upload`]
//! marks an upload route, which keeps the 128 MiB of
//! `server.middlewares.limit_payload` (ADR 0015 §6) and reads its file
//! through [`super::media`].
//!
//! Loco and axum facts that shape [`build`]:
//!
//! - loco-rs 1.4.0's `Routes::layer` wraps only the handlers that the group
//!   already holds, so the JSON limit goes on the JSON group and the
//!   `no-store` layer on the merged group, after the last merge.
//! - `Routes::merge` drops the merged group's prefix, so the two groups have
//!   none and the merged group gets `/api/admin`.
//! - axum's `Json` extractor reads its limit from the request, which
//!   `DefaultBodyLimit` sets; the route-level layer sets it after Loco's
//!   global `limit_payload` layer did, so it wins.
//! - axum merges two method routers of one path, so a path may appear in
//!   the table once per method; a method twice on one path makes axum panic
//!   when the router is built ("Overlapping method route").
//! - The guard wraps the handler as an axum `Handler`, not as a layer: a
//!   handler receives the router's state (the `AppContext`) when it is
//!   called, while a layer would need it when the router is built, which
//!   `App::routes` does not give.
//!
//! Recipe 10 of `.claude/skills/backend3/SKILL.md` says how to add a
//! route.

use std::{fmt, future::Future, pin::Pin};

use axum::{
    extract::{DefaultBodyLimit, Request},
    handler::Handler,
    http::{HeaderValue, Method, header::CACHE_CONTROL},
    response::Response,
    routing::{MethodFilter, MethodRouter, on},
};
use loco_rs::{app::AppContext, controller::Routes};
use tower_http::set_header::SetResponseHeaderLayer;

use super::{
    JSON_BODY_LIMIT, account, activity, auth, authors, authz, banners, canteen_days, canteen_weeks,
    colleagues, credentials, dashboard, diaktoll, dishes, editor_images, error_response, events,
    history, labels, media_library, media_trash, menu_items, notices, origin, pages, post_links,
    posts,
    session::{
        AcceptedScopes, AdminOrPasswordChange, AdminScope, accepted_scopes, open_session,
        passive_refresh_cookie, session_refusal_response, with_passive_refresh,
    },
    sign_in_lock, site_settings, totp_reset, totp_step, trash, two_factor, users,
};
use crate::{
    controllers::error::loco_error_response,
    domain::{
        api_path::ADMIN_API_PREFIX,
        authz::{AccessAction, Requirement},
        session::SessionScope,
    },
    dtos::admin::error::ErrorCode,
    models,
};

/// Every route of the admin API, in the order they are listed for review.
///
/// A new admin route is one more entry here, with its requirement from
/// ADR 0007 §4; the module documentation says what the guard does with it.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "a table, not logic: one entry per route, all in one place for review"
)]
pub fn table() -> Vec<AdminRoute> {
    vec![
        // The sign-in issues the session, so it cannot ask for one
        // (ADR 0006 §4).
        AdminRoute::post("/auth/login", Requirement::Public, auth::login),
        // Its TOTP step opens the session, so it cannot ask for one either:
        // it reads the password step's `mfa` cookie itself, which the
        // guard's `Origin` check covers like the session cookie (ADR 0006
        // §4, ADR 0044).
        AdminRoute::post("/auth/totp", Requirement::Public, totp_step::totp),
        // A script's sign-in: it issues the Bearer token, so it cannot ask
        // for one either (ADR 0006 §3).
        AdminRoute::post("/auth/token", Requirement::Public, auth::token),
        // The use of a one-time reset link: whoever needs it cannot sign in
        // (ADR 0006 §5).
        AdminRoute::post(
            "/auth/reset-password",
            Requirement::Public,
            credentials::reset_password,
        ),
        // The account's own data: any signed-in account, also one that must
        // first set a new password (ADR 0006 §4, ADR 0007 §7).
        AdminRoute::get("/auth/me", Requirement::AnyActiveUser, auth::me)
            .accepting::<AdminOrPasswordChange>(),
        // POST only (ADR 0006 §2): axum answers every other method with 405.
        AdminRoute::post("/auth/logout", Requirement::AnyActiveUser, auth::logout)
            .accepting::<AdminOrPasswordChange>(),
        // The explicit sliding refresh (ADR 0006 §1): a full session only,
        // so a `password_change` session cannot extend itself (§4).
        AdminRoute::post("/auth/refresh", Requirement::AnyActiveUser, auth::refresh),
        // The own password change (ADR 0006 §6), also the forced one (§4).
        AdminRoute::post(
            "/auth/change-password",
            Requirement::AnyActiveUser,
            auth::change_password,
        )
        .accepting::<AdminOrPasswordChange>(),
        // The own account, „Fiókom” (AUTH-07): the account writes only itself,
        // so it needs no permission (ADR 0006 §7, ADR 0007 §4).
        AdminRoute::put("/account", Requirement::AnyActiveUser, account::update),
        // Its two-factor sign-in (ADR 0006 §6, NEW-09), which the account
        // turns on and off for itself only, so it needs no permission
        // either. A full session only: a `password_change` one sets its
        // password first (§4).
        AdminRoute::post(
            "/account/totp/start",
            Requirement::AnyActiveUser,
            two_factor::start,
        ),
        AdminRoute::post(
            "/account/totp/confirm",
            Requirement::AnyActiveUser,
            two_factor::confirm,
        ),
        AdminRoute::post(
            "/account/totp/disable",
            Requirement::AnyActiveUser,
            two_factor::disable,
        ),
        // A new set of its recovery codes (ADR 0006 §6), with the password
        // and a current code, for the account itself only, as above.
        AdminRoute::post(
            "/account/totp/recovery-codes",
            Requirement::AnyActiveUser,
            two_factor::regenerate,
        ),
        // The dashboard (NEW-12, NAV-02), where every account lands, so it asks
        // for a session only. The handler puts a section into the answer only
        // for an account that holds its permissions (ADR 0019 §6, ADR 0007
        // §4), and an account that holds none gets an empty answer.
        AdminRoute::get("/dashboard", dashboard::READ, dashboard::show),
        // Labels (LBL-01): the list and the record, which `edit labels`
        // reads and `edit posts` reads for the post form's label picker
        // (ADR 0007 §4). The access map offers the screens to `edit labels`
        // only (`domain::authz::RESOURCE_ACCESS`).
        AdminRoute::get("/labels", labels::READ, labels::list)
            .serving("labels", &[AccessAction::List]),
        AdminRoute::get("/labels/{id}", labels::READ, labels::show)
            .serving("labels", &[AccessAction::Show]),
        // The label writes (LBL-02; the write contract, SHR-10, SHR-13):
        // `edit labels` only (ADR 0007 §4), so the picker's `edit posts`
        // reads labels but never writes one.
        AdminRoute::post("/labels", labels::WRITE, labels::create)
            .serving("labels", &[AccessAction::Create]),
        AdminRoute::put("/labels/{id}", labels::WRITE, labels::update)
            .serving("labels", &[AccessAction::Edit]),
        // The label trash (NEW-05, SHR-12; recipe 13 of the project skill):
        // into the trash and back with `edit labels`, and the permanent
        // delete with the `admin` role only (ADR 0007 §2, §4).
        AdminRoute::delete("/labels/{id}", labels::WRITE, labels::delete)
            .serving("labels", &[AccessAction::Delete]),
        // How many live posts carry the label, which the delete's question
        // warns with (LBL-04, ADR 0011 §3): what the delete asks.
        AdminRoute::get("/labels/{id}/usage", labels::WRITE, labels::usage)
            .serving("labels", &[AccessAction::Delete]),
        // The same for the selected rows of the list (ADR 0056): how many
        // live posts carry at least one of them. axum's router matches the
        // fixed `usage` before the `{id}` of the label's record.
        AdminRoute::get("/labels/usage", labels::WRITE, labels::usage_of_many)
            .serving("labels", &[AccessAction::Delete]),
        AdminRoute::post("/labels/{id}/restore", labels::WRITE, labels::restore)
            .serving("labels", &[AccessAction::Restore]),
        AdminRoute::post("/labels/{id}/purge", labels::PURGE, labels::purge)
            .serving("labels", &[AccessAction::Purge]),
        // The delete and the restore again, for the selected rows of the list
        // (ADR 0056).
        AdminRoute::post(
            "/labels/delete",
            labels::WRITE,
            trash::delete_ids::<labels::LabelTrash>,
        )
        .serving("labels", &[AccessAction::Delete]),
        AdminRoute::post(
            "/labels/restore",
            labels::WRITE,
            trash::restore_ids::<labels::LabelTrash>,
        )
        .serving("labels", &[AccessAction::Restore]),
        // A label's history (NEW-06, NEW-07; recipe 14 of the project skill):
        // `edit labels` only, as the access map offers the label list
        // (ADR 0007 §4). The post form's picker reads no history.
        AdminRoute::get(
            "/labels/{id}/revisions",
            labels::HISTORY,
            history::revisions::<models::labels::Entity>,
        )
        .serving("labels", &[AccessAction::History]),
        AdminRoute::get(
            "/labels/{id}/revisions/{no}",
            labels::HISTORY,
            history::revision::<models::labels::Entity>,
        )
        .serving("labels", &[AccessAction::History]),
        AdminRoute::get(
            "/labels/{id}/activity",
            labels::HISTORY,
            history::activity::<models::labels::Entity>,
        )
        .serving("labels", &[AccessAction::History]),
        // Authors (AUT-01): the list and the record, which `edit authors`
        // reads and `edit posts` reads for the post form's author picker
        // (ADR 0007 §4), with an access row for `edit authors` only, as for
        // the labels.
        AdminRoute::get("/authors", authors::READ, authors::list)
            .serving("authors", &[AccessAction::List]),
        AdminRoute::get("/authors/{id}", authors::READ, authors::show)
            .serving("authors", &[AccessAction::Show]),
        // The author writes (AUT-02) and an author's history: `edit authors`
        // only (ADR 0007 §4), never the picker's `edit posts`.
        AdminRoute::post("/authors", authors::WRITE, authors::create)
            .serving("authors", &[AccessAction::Create]),
        AdminRoute::put("/authors/{id}", authors::WRITE, authors::update)
            .serving("authors", &[AccessAction::Edit]),
        // A new image for an author (AUT-03).
        AdminRoute::post("/authors/{id}/image", authors::WRITE, authors::upload_image)
            .upload()
            .serving("authors", &[AccessAction::Edit]),
        // The author trash (AUT-04, NEW-05), as the labels' is.
        AdminRoute::delete("/authors/{id}", authors::WRITE, authors::delete)
            .serving("authors", &[AccessAction::Delete]),
        AdminRoute::post("/authors/{id}/restore", authors::WRITE, authors::restore)
            .serving("authors", &[AccessAction::Restore]),
        AdminRoute::post("/authors/{id}/purge", authors::PURGE, authors::purge)
            .serving("authors", &[AccessAction::Purge]),
        AdminRoute::post(
            "/authors/delete",
            authors::WRITE,
            trash::delete_ids::<authors::AuthorTrash>,
        )
        .serving("authors", &[AccessAction::Delete]),
        AdminRoute::post(
            "/authors/restore",
            authors::WRITE,
            trash::restore_ids::<authors::AuthorTrash>,
        )
        .serving("authors", &[AccessAction::Restore]),
        AdminRoute::get(
            "/authors/{id}/revisions",
            authors::HISTORY,
            history::revisions::<models::authors::Entity>,
        )
        .serving("authors", &[AccessAction::History]),
        AdminRoute::get(
            "/authors/{id}/revisions/{no}",
            authors::HISTORY,
            history::revision::<models::authors::Entity>,
        )
        .serving("authors", &[AccessAction::History]),
        AdminRoute::get(
            "/authors/{id}/activity",
            authors::HISTORY,
            history::activity::<models::authors::Entity>,
        )
        .serving("authors", &[AccessAction::History]),
        // Posts (POS-L01 to POS-L03): the list and the record, for `edit
        // posts` (ADR 0007 §4).
        AdminRoute::get("/posts", posts::READ, posts::list).serving("posts", &[AccessAction::List]),
        AdminRoute::get("/posts/{id}", posts::READ, posts::show)
            .serving("posts", &[AccessAction::Show]),
        // The post's body, which the post form's content tab loads: the
        // stored bytes, or the sanitiser's copy of a body that backend3 did
        // not write (editor.md §8.2).
        AdminRoute::get("/posts/{id}/content", posts::READ, posts::show_content)
            .serving("posts", &[AccessAction::Edit]),
        // Today's date, which the post form fills in (ADR 0018 §1.3).
        AdminRoute::get("/posts/defaults", posts::WRITE, posts::defaults)
            .serving("posts", &[AccessAction::Create, AccessAction::Edit]),
        // The post writes (POS-F01) and a post's history: `edit posts` too.
        // Publishing and featuring are part of a save, so the handlers ask
        // for `publish posts` by what the save changes (POS-H04, ADR 0018
        // §1.2).
        // The create brings the post's index image with it (POS-H13).
        AdminRoute::post("/posts", posts::WRITE, posts::create)
            .upload()
            .serving("posts", &[AccessAction::Create, AccessAction::Publish]),
        AdminRoute::put("/posts/{id}", posts::WRITE, posts::update)
            .serving("posts", &[AccessAction::Edit, AccessAction::Publish]),
        // A new index image for a post (POS-F02), under the writer lock too.
        AdminRoute::post(
            "/posts/{id}/index_image",
            posts::WRITE,
            posts::upload_index_image,
        )
        .upload()
        .serving("posts", &[AccessAction::Edit]),
        // The same for the end of its gallery.
        AdminRoute::post(
            "/posts/{id}/images",
            posts::WRITE,
            posts::upload_gallery_image,
        )
        .upload()
        .serving("posts", &[AccessAction::Edit]),
        // An image that the editor uploads into the post's body (editor.md
        // §10.1), under the writer lock. It goes into the media library, so
        // it needs `manage media` too, and serves no action: the access map
        // offers a post's edit to `edit posts` alone.
        AdminRoute::post(
            "/posts/{id}/editor-images",
            editor_images::POST_IMAGES,
            editor_images::upload_for_post,
        )
        .upload(),
        // The post's address outside the admin, and a draft's new preview
        // token, which ends its old link (POS-H06, POS-H07; ADR 0018 §1.5):
        // the post form's „Közzététel” tab, `edit posts`, writers included.
        AdminRoute::get("/posts/{id}/link", post_links::READ, post_links::show)
            .serving("posts", &[AccessAction::Edit]),
        AdminRoute::post(
            "/posts/{id}/preview-token",
            post_links::WRITE,
            post_links::regenerate_preview_token,
        )
        .serving("posts", &[AccessAction::Edit]),
        // The trash (POS-H01, POS-H10; recipe 13): `edit posts`, and the
        // writer lock of each record in the handlers (ADR 0018 §1.2); the
        // purge for the `admin` role (ADR 0007 §2).
        AdminRoute::delete("/posts/{id}", posts::WRITE, posts::delete)
            .serving("posts", &[AccessAction::Delete]),
        AdminRoute::post("/posts/{id}/restore", posts::WRITE, posts::restore)
            .serving("posts", &[AccessAction::Restore]),
        AdminRoute::post("/posts/{id}/purge", posts::PURGE, posts::purge)
            .serving("posts", &[AccessAction::Purge]),
        AdminRoute::post(
            "/posts/delete",
            posts::WRITE,
            trash::delete_ids::<posts::PostTrash>,
        )
        .serving("posts", &[AccessAction::Delete]),
        AdminRoute::post(
            "/posts/restore",
            posts::WRITE,
            trash::restore_ids::<posts::PostTrash>,
        )
        .serving("posts", &[AccessAction::Restore]),
        AdminRoute::get(
            "/posts/{id}/revisions",
            posts::HISTORY,
            history::revisions::<models::posts::Entity>,
        )
        .serving("posts", &[AccessAction::History]),
        AdminRoute::get(
            "/posts/{id}/revisions/{no}",
            posts::HISTORY,
            history::revision::<models::posts::Entity>,
        )
        .serving("posts", &[AccessAction::History]),
        // The legacy bytes of an `import_original` revision, which no sanitiser
        // has seen, as a file and never as HTML (editor.md §12.3). Only a
        // resource with a rich-text body has the route.
        AdminRoute::get(
            "/posts/{id}/revisions/{no}/raw",
            posts::HISTORY,
            history::raw::<models::posts::Entity>,
        )
        .serving("posts", &[AccessAction::History]),
        AdminRoute::get(
            "/posts/{id}/activity",
            posts::HISTORY,
            history::activity::<models::posts::Entity>,
        )
        .serving("posts", &[AccessAction::History]),
        // Pages (PAGE-01, PAGE-02): the list and the record, which `edit pages`
        // reads, and so does `edit menu` for the menu form's page picker
        // (ADR 0007 §4); the create, the edit, the copy (Clone is a create,
        // ADR 0007 §4, ADR 0018 §2.4), the menu items of a page, the trash
        // and the history, `edit pages` only (ADR 0018 §2.5), and the purge,
        // the `admin` role only.
        AdminRoute::get("/pages", pages::READ, pages::list).serving("pages", &[AccessAction::List]),
        AdminRoute::get("/pages/{id}", pages::READ, pages::show)
            .serving("pages", &[AccessAction::Show]),
        // The page's body, which the page form's editor loads, as the post
        // form's does: the stored bytes, or the sanitiser's copy of a body
        // that backend3 did not write (editor.md §8.2). `edit pages` only:
        // the menu form's page picker never reads a body.
        AdminRoute::get("/pages/{id}/content", pages::WRITE, pages::show_content)
            .serving("pages", &[AccessAction::Edit]),
        AdminRoute::post("/pages", pages::WRITE, pages::create)
            .serving("pages", &[AccessAction::Create]),
        AdminRoute::put("/pages/{id}", pages::WRITE, pages::update)
            .serving("pages", &[AccessAction::Edit]),
        // An image for the page's body, as for a post's.
        AdminRoute::post(
            "/pages/{id}/editor-images",
            editor_images::PAGE_IMAGES,
            editor_images::upload_for_page,
        )
        .upload(),
        AdminRoute::post("/pages/{id}/clone", pages::WRITE, pages::clone_page)
            .serving("pages", &[AccessAction::Create]),
        // The menu items that link the page, which the page form's warning
        // names before the editor hides it (ADR 0018 §2.5): what hiding the
        // page asks, an edit.
        AdminRoute::get("/pages/{id}/menu-items", pages::WRITE, pages::menu_items)
            .serving("pages", &[AccessAction::Edit]),
        // The page trash (PAGE-01, NEW-05), as the authors' is: a delete that
        // a live menu item refuses, and a purge that any menu item refuses,
        // with the `admin` role only (ADR 0011 §6, ADR 0018 §2.5).
        AdminRoute::delete("/pages/{id}", pages::WRITE, pages::delete)
            .serving("pages", &[AccessAction::Delete]),
        AdminRoute::post("/pages/{id}/restore", pages::WRITE, pages::restore)
            .serving("pages", &[AccessAction::Restore]),
        AdminRoute::post("/pages/{id}/purge", pages::PURGE, pages::purge)
            .serving("pages", &[AccessAction::Purge]),
        AdminRoute::post(
            "/pages/delete",
            pages::WRITE,
            trash::delete_ids::<pages::PageTrash>,
        )
        .serving("pages", &[AccessAction::Delete]),
        AdminRoute::post(
            "/pages/restore",
            pages::WRITE,
            trash::restore_ids::<pages::PageTrash>,
        )
        .serving("pages", &[AccessAction::Restore]),
        AdminRoute::get(
            "/pages/{id}/revisions",
            pages::HISTORY,
            history::revisions::<models::pages::Entity>,
        )
        .serving("pages", &[AccessAction::History]),
        AdminRoute::get(
            "/pages/{id}/revisions/{no}",
            pages::HISTORY,
            history::revision::<models::pages::Entity>,
        )
        .serving("pages", &[AccessAction::History]),
        // The legacy bytes of an `import_original` revision, as a post's.
        AdminRoute::get(
            "/pages/{id}/revisions/{no}/raw",
            pages::HISTORY,
            history::raw::<models::pages::Entity>,
        )
        .serving("pages", &[AccessAction::History]),
        AdminRoute::get(
            "/pages/{id}/activity",
            pages::HISTORY,
            history::activity::<models::pages::Entity>,
        )
        .serving("pages", &[AccessAction::History]),
        // The menu items of the „Információk menü” (MENU-01, MENU-02): every
        // route `edit menu` (ADR 0007 §4, ADR 0018 §3.3), the history
        // included (ADR 0011 §8), but the purge, which asks for the `admin`
        // role. The resource is
        // named after its table, as the access map's rows are, while the
        // routes keep the hyphen.
        AdminRoute::get("/menu-items", menu_items::READ, menu_items::list)
            .serving("menu_items", &[AccessAction::List]),
        // The whole tree, which the „Információk menü” screen shows in place
        // of the list (MENU-03, ADR 0018 §3.4).
        AdminRoute::get("/menu-items/tree", menu_items::READ, menu_items::tree)
            .serving("menu_items", &[AccessAction::List]),
        AdminRoute::get("/menu-items/{id}", menu_items::READ, menu_items::show)
            .serving("menu_items", &[AccessAction::Show]),
        AdminRoute::post("/menu-items", menu_items::WRITE, menu_items::create)
            .serving("menu_items", &[AccessAction::Create]),
        AdminRoute::put("/menu-items/{id}", menu_items::WRITE, menu_items::update)
            .serving("menu_items", &[AccessAction::Edit]),
        // The move among the siblings (MENU-03, ADR 0018 §3.3), which the tree
        // screen offers to an account that may edit an item.
        AdminRoute::post(
            "/menu-items/{id}/move",
            menu_items::WRITE,
            menu_items::move_item,
        )
        .serving("menu_items", &[AccessAction::Edit]),
        // The menu item trash (MENU-01, NEW-05), as the pages' is: into the
        // trash and back with `edit menu`, and the permanent delete with the
        // `admin` role (ADR 0007 §2, ADR 0011 §6).
        AdminRoute::delete("/menu-items/{id}", menu_items::WRITE, menu_items::delete)
            .serving("menu_items", &[AccessAction::Delete]),
        AdminRoute::post(
            "/menu-items/{id}/restore",
            menu_items::WRITE,
            menu_items::restore,
        )
        .serving("menu_items", &[AccessAction::Restore]),
        AdminRoute::post(
            "/menu-items/{id}/purge",
            menu_items::PURGE,
            menu_items::purge,
        )
        .serving("menu_items", &[AccessAction::Purge]),
        AdminRoute::post(
            "/menu-items/delete",
            menu_items::WRITE,
            trash::delete_ids::<menu_items::MenuItemTrash>,
        )
        .serving("menu_items", &[AccessAction::Delete]),
        AdminRoute::post(
            "/menu-items/restore",
            menu_items::WRITE,
            trash::restore_ids::<menu_items::MenuItemTrash>,
        )
        .serving("menu_items", &[AccessAction::Restore]),
        AdminRoute::get(
            "/menu-items/{id}/revisions",
            menu_items::HISTORY,
            history::revisions::<models::menu_items::Entity>,
        )
        .serving("menu_items", &[AccessAction::History]),
        AdminRoute::get(
            "/menu-items/{id}/revisions/{no}",
            menu_items::HISTORY,
            history::revision::<models::menu_items::Entity>,
        )
        .serving("menu_items", &[AccessAction::History]),
        AdminRoute::get(
            "/menu-items/{id}/activity",
            menu_items::HISTORY,
            history::activity::<models::menu_items::Entity>,
        )
        .serving("menu_items", &[AccessAction::History]),
        // The colleagues (COL-01 to COL-06): the list, the record, the
        // create, the edit, the image upload, the trash and the history, `edit
        // colleagues` (ADR 0007 §4), but the permanent delete, the `admin`
        // role's (ADR 0007 §2, ADR 0011 §6).
        AdminRoute::get("/colleagues", colleagues::READ, colleagues::list)
            .serving("colleagues", &[AccessAction::List]),
        AdminRoute::post("/colleagues", colleagues::WRITE, colleagues::create)
            .serving("colleagues", &[AccessAction::Create]),
        AdminRoute::get("/colleagues/{id}", colleagues::READ, colleagues::show)
            .serving("colleagues", &[AccessAction::Show]),
        AdminRoute::put("/colleagues/{id}", colleagues::WRITE, colleagues::update)
            .serving("colleagues", &[AccessAction::Edit]),
        // A new image for a colleague (COL-03), as an author's.
        AdminRoute::post(
            "/colleagues/{id}/image",
            colleagues::WRITE,
            colleagues::upload_image,
        )
        .upload()
        .serving("colleagues", &[AccessAction::Edit]),
        // The colleague trash (COL-01, COL-05, NEW-05), as the events' is:
        // into the trash and back with `edit colleagues`, and the permanent
        // delete, which also removes the image files, with the `admin` role.
        AdminRoute::delete("/colleagues/{id}", colleagues::WRITE, colleagues::delete)
            .serving("colleagues", &[AccessAction::Delete]),
        AdminRoute::post(
            "/colleagues/{id}/restore",
            colleagues::WRITE,
            colleagues::restore,
        )
        .serving("colleagues", &[AccessAction::Restore]),
        AdminRoute::post(
            "/colleagues/{id}/purge",
            colleagues::PURGE,
            colleagues::purge,
        )
        .serving("colleagues", &[AccessAction::Purge]),
        AdminRoute::post(
            "/colleagues/delete",
            colleagues::WRITE,
            trash::delete_ids::<colleagues::ColleagueTrash>,
        )
        .serving("colleagues", &[AccessAction::Delete]),
        AdminRoute::post(
            "/colleagues/restore",
            colleagues::WRITE,
            trash::restore_ids::<colleagues::ColleagueTrash>,
        )
        .serving("colleagues", &[AccessAction::Restore]),
        AdminRoute::get(
            "/colleagues/{id}/revisions",
            colleagues::HISTORY,
            history::revisions::<models::colleagues::Entity>,
        )
        .serving("colleagues", &[AccessAction::History]),
        AdminRoute::get(
            "/colleagues/{id}/revisions/{no}",
            colleagues::HISTORY,
            history::revision::<models::colleagues::Entity>,
        )
        .serving("colleagues", &[AccessAction::History]),
        AdminRoute::get(
            "/colleagues/{id}/activity",
            colleagues::HISTORY,
            history::activity::<models::colleagues::Entity>,
        )
        .serving("colleagues", &[AccessAction::History]),
        // The events (EVT-01 to EVT-03): the list, the record, the create and
        // the edit and the history, `edit events` (ADR 0007 §4).
        AdminRoute::get("/events", events::READ, events::list)
            .serving("events", &[AccessAction::List]),
        AdminRoute::get("/events/{id}", events::READ, events::show)
            .serving("events", &[AccessAction::Show]),
        AdminRoute::post("/events", events::WRITE, events::create)
            .serving("events", &[AccessAction::Create]),
        AdminRoute::put("/events/{id}", events::WRITE, events::update)
            .serving("events", &[AccessAction::Edit]),
        // The event trash (EVT-01, EVT-04, NEW-05), as the labels' is: into
        // the trash and back with `edit events`, and the permanent delete
        // with the `admin` role (ADR 0007 §2, ADR 0011 §6).
        AdminRoute::delete("/events/{id}", events::WRITE, events::delete)
            .serving("events", &[AccessAction::Delete]),
        AdminRoute::post("/events/{id}/restore", events::WRITE, events::restore)
            .serving("events", &[AccessAction::Restore]),
        AdminRoute::post("/events/{id}/purge", events::PURGE, events::purge)
            .serving("events", &[AccessAction::Purge]),
        AdminRoute::post(
            "/events/delete",
            events::WRITE,
            trash::delete_ids::<events::EventTrash>,
        )
        .serving("events", &[AccessAction::Delete]),
        AdminRoute::post(
            "/events/restore",
            events::WRITE,
            trash::restore_ids::<events::EventTrash>,
        )
        .serving("events", &[AccessAction::Restore]),
        AdminRoute::get(
            "/events/{id}/revisions",
            events::HISTORY,
            history::revisions::<models::events::Entity>,
        )
        .serving("events", &[AccessAction::History]),
        AdminRoute::get(
            "/events/{id}/revisions/{no}",
            events::HISTORY,
            history::revision::<models::events::Entity>,
        )
        .serving("events", &[AccessAction::History]),
        AdminRoute::get(
            "/events/{id}/activity",
            events::HISTORY,
            history::activity::<models::events::Entity>,
        )
        .serving("events", &[AccessAction::History]),
        // The home page's notices (NEW-01): the list, the record, the create
        // and the edit, the trash and the history, `edit notices` (ADR 0007
        // §4), as the events' are, and the permanent delete with the `admin`
        // role (ADR 0007 §2, ADR 0011 §6).
        AdminRoute::get("/notices", notices::READ, notices::list)
            .serving("notices", &[AccessAction::List]),
        AdminRoute::get("/notices/{id}", notices::READ, notices::show)
            .serving("notices", &[AccessAction::Show]),
        AdminRoute::post("/notices", notices::WRITE, notices::create)
            .serving("notices", &[AccessAction::Create]),
        AdminRoute::put("/notices/{id}", notices::WRITE, notices::update)
            .serving("notices", &[AccessAction::Edit]),
        AdminRoute::delete("/notices/{id}", notices::WRITE, notices::delete)
            .serving("notices", &[AccessAction::Delete]),
        AdminRoute::post("/notices/{id}/restore", notices::WRITE, notices::restore)
            .serving("notices", &[AccessAction::Restore]),
        AdminRoute::post("/notices/{id}/purge", notices::PURGE, notices::purge)
            .serving("notices", &[AccessAction::Purge]),
        AdminRoute::post(
            "/notices/delete",
            notices::WRITE,
            trash::delete_ids::<notices::NoticeTrash>,
        )
        .serving("notices", &[AccessAction::Delete]),
        AdminRoute::post(
            "/notices/restore",
            notices::WRITE,
            trash::restore_ids::<notices::NoticeTrash>,
        )
        .serving("notices", &[AccessAction::Restore]),
        AdminRoute::get(
            "/notices/{id}/revisions",
            notices::HISTORY,
            history::revisions::<models::notices::Entity>,
        )
        .serving("notices", &[AccessAction::History]),
        AdminRoute::get(
            "/notices/{id}/revisions/{no}",
            notices::HISTORY,
            history::revision::<models::notices::Entity>,
        )
        .serving("notices", &[AccessAction::History]),
        AdminRoute::get(
            "/notices/{id}/activity",
            notices::HISTORY,
            history::activity::<models::notices::Entity>,
        )
        .serving("notices", &[AccessAction::History]),
        // The canteen's dishes (DSH-01, DSH-02): every route `edit canteens`
        // (ADR 0007 §4), the history included (ADR 0011 §8).
        AdminRoute::get("/dishes", dishes::READ, dishes::list)
            .serving("dishes", &[AccessAction::List]),
        AdminRoute::get("/dishes/{id}", dishes::READ, dishes::show)
            .serving("dishes", &[AccessAction::Show]),
        AdminRoute::post("/dishes", dishes::WRITE, dishes::create)
            .serving("dishes", &[AccessAction::Create]),
        AdminRoute::put("/dishes/{id}", dishes::WRITE, dishes::update)
            .serving("dishes", &[AccessAction::Edit]),
        // The dish picker of a canteen day's slots (CAN-03, DSH-03; ADR 0018
        // §4.3): its type-ahead, which the day's create and edit call, and
        // its inline create, „Új étel”, which also creates a dish. axum's
        // router matches the fixed `picker` before the `{id}` of the record.
        AdminRoute::get("/dishes/picker", dishes::READ, dishes::picker)
            .serving("canteen_days", &[AccessAction::Create, AccessAction::Edit]),
        AdminRoute::post("/dishes/picker", dishes::WRITE, dishes::create_in_picker)
            .serving("dishes", &[AccessAction::Create])
            .serving("canteen_days", &[AccessAction::Create, AccessAction::Edit]),
        // The dish trash (DSH-01, DSH-04, NEW-05), as the events' is: into
        // the trash and back with `edit canteens` (ADR 0018 §4.8), and the
        // permanent delete with the `admin` role (ADR 0007 §2, ADR 0011 §6).
        AdminRoute::delete("/dishes/{id}", dishes::WRITE, dishes::delete)
            .serving("dishes", &[AccessAction::Delete]),
        AdminRoute::post("/dishes/{id}/restore", dishes::WRITE, dishes::restore)
            .serving("dishes", &[AccessAction::Restore]),
        AdminRoute::post("/dishes/{id}/purge", dishes::PURGE, dishes::purge)
            .serving("dishes", &[AccessAction::Purge]),
        AdminRoute::post(
            "/dishes/delete",
            dishes::WRITE,
            trash::delete_ids::<dishes::DishTrash>,
        )
        .serving("dishes", &[AccessAction::Delete]),
        AdminRoute::post(
            "/dishes/restore",
            dishes::WRITE,
            trash::restore_ids::<dishes::DishTrash>,
        )
        .serving("dishes", &[AccessAction::Restore]),
        AdminRoute::get(
            "/dishes/{id}/revisions",
            dishes::HISTORY,
            history::revisions::<models::dishes::Entity>,
        )
        .serving("dishes", &[AccessAction::History]),
        AdminRoute::get(
            "/dishes/{id}/revisions/{no}",
            dishes::HISTORY,
            history::revision::<models::dishes::Entity>,
        )
        .serving("dishes", &[AccessAction::History]),
        AdminRoute::get(
            "/dishes/{id}/activity",
            dishes::HISTORY,
            history::activity::<models::dishes::Entity>,
        )
        .serving("dishes", &[AccessAction::History]),
        // The partner banners (NEW-02; ADR 0019 §5, ADR 0082): every route
        // `edit banners` (ADR 0007 §4), the move and the history included,
        // and the permanent delete the `admin` role only (ADR 0007 §2). The
        // form's image picker reads the media library's own routes, which ask
        // for `manage media`: that is the `manage media` that ADR 0007 §8 and
        // ADR 0019 §5 name for editing banners, and no route here asks it.
        AdminRoute::get("/banners", banners::READ, banners::list)
            .serving("banners", &[AccessAction::List]),
        AdminRoute::get("/banners/{id}", banners::READ, banners::show)
            .serving("banners", &[AccessAction::Show]),
        AdminRoute::post("/banners", banners::WRITE, banners::create)
            .serving("banners", &[AccessAction::Create]),
        AdminRoute::put("/banners/{id}", banners::WRITE, banners::update)
            .serving("banners", &[AccessAction::Edit]),
        // „Fel” and „Le” change no field of the banner, but the access map
        // offers them with the edit, as it offers a menu item's move.
        AdminRoute::post("/banners/{id}/move", banners::WRITE, banners::move_banner)
            .serving("banners", &[AccessAction::Edit]),
        AdminRoute::delete("/banners/{id}", banners::WRITE, banners::delete)
            .serving("banners", &[AccessAction::Delete]),
        AdminRoute::post("/banners/{id}/restore", banners::WRITE, banners::restore)
            .serving("banners", &[AccessAction::Restore]),
        AdminRoute::post("/banners/{id}/purge", banners::PURGE, banners::purge)
            .serving("banners", &[AccessAction::Purge]),
        // The delete and the restore again, for the selected rows of the list
        // (ADR 0056).
        AdminRoute::post(
            "/banners/delete",
            banners::WRITE,
            trash::delete_ids::<banners::BannerTrash>,
        )
        .serving("banners", &[AccessAction::Delete]),
        AdminRoute::post(
            "/banners/restore",
            banners::WRITE,
            trash::restore_ids::<banners::BannerTrash>,
        )
        .serving("banners", &[AccessAction::Restore]),
        AdminRoute::get(
            "/banners/{id}/revisions",
            banners::HISTORY,
            history::revisions::<models::banners::Entity>,
        )
        .serving("banners", &[AccessAction::History]),
        AdminRoute::get(
            "/banners/{id}/revisions/{no}",
            banners::HISTORY,
            history::revision::<models::banners::Entity>,
        )
        .serving("banners", &[AccessAction::History]),
        AdminRoute::get(
            "/banners/{id}/activity",
            banners::HISTORY,
            history::activity::<models::banners::Entity>,
        )
        .serving("banners", &[AccessAction::History]),
        // The canteen's week view, „Heti étlap” (ADR 0018 §4.2, §4.4): one
        // ISO week of days, the week that the page opens on and the save of
        // a week, all `edit canteens` (ADR 0018 §4.8), under the screen's
        // own resource `canteen_weeks`, which has no table, and the
        // hyphenated `/canteen-weeks` here. The defaults' one segment is no
        // week, which has two. The save also checks each day that it writes
        // against the `canteen_days` row (ADR 0007 §4).
        AdminRoute::get(
            "/canteen-weeks/defaults",
            canteen_weeks::READ,
            canteen_weeks::defaults,
        )
        .serving("canteen_weeks", &[AccessAction::List]),
        AdminRoute::get(
            "/canteen-weeks/{iso_year}/{iso_week}",
            canteen_weeks::READ,
            canteen_weeks::show,
        )
        .serving("canteen_weeks", &[AccessAction::List]),
        AdminRoute::put(
            "/canteen-weeks/{iso_year}/{iso_week}",
            canteen_weeks::WRITE,
            canteen_weeks::update,
        )
        .serving("canteen_weeks", &[AccessAction::Edit]),
        // The canteen days (CAN-01, CAN-02): the list, the record, the
        // single-day form's create and edit and the history, every route
        // `edit canteens` (ADR 0007 §4, ADR 0018 §4.8), under the table's
        // name `canteen_days` in the access map and the hyphenated
        // `/canteen-days` here. The week editor adds its routes with its
        // slice.
        AdminRoute::get("/canteen-days", canteen_days::READ, canteen_days::list)
            .serving("canteen_days", &[AccessAction::List]),
        AdminRoute::get("/canteen-days/{id}", canteen_days::READ, canteen_days::show)
            .serving("canteen_days", &[AccessAction::Show]),
        AdminRoute::post("/canteen-days", canteen_days::WRITE, canteen_days::create)
            .serving("canteen_days", &[AccessAction::Create]),
        AdminRoute::put(
            "/canteen-days/{id}",
            canteen_days::WRITE,
            canteen_days::update,
        )
        .serving("canteen_days", &[AccessAction::Edit]),
        // The canteen day trash (CAN-01, CAN-04, NEW-05), as the dishes'
        // is: into the trash and back with `edit canteens` (ADR 0018 §4.8),
        // and the permanent delete with the `admin` role (ADR 0007 §2, ADR
        // 0011 §6).
        AdminRoute::delete(
            "/canteen-days/{id}",
            canteen_days::WRITE,
            canteen_days::delete,
        )
        .serving("canteen_days", &[AccessAction::Delete]),
        AdminRoute::post(
            "/canteen-days/{id}/restore",
            canteen_days::WRITE,
            canteen_days::restore,
        )
        .serving("canteen_days", &[AccessAction::Restore]),
        AdminRoute::post(
            "/canteen-days/{id}/purge",
            canteen_days::PURGE,
            canteen_days::purge,
        )
        .serving("canteen_days", &[AccessAction::Purge]),
        AdminRoute::post(
            "/canteen-days/delete",
            canteen_days::WRITE,
            trash::delete_ids::<canteen_days::CanteenDayTrash>,
        )
        .serving("canteen_days", &[AccessAction::Delete]),
        AdminRoute::post(
            "/canteen-days/restore",
            canteen_days::WRITE,
            trash::restore_ids::<canteen_days::CanteenDayTrash>,
        )
        .serving("canteen_days", &[AccessAction::Restore]),
        AdminRoute::get(
            "/canteen-days/{id}/revisions",
            canteen_days::HISTORY,
            history::revisions::<models::canteen_days::Entity>,
        )
        .serving("canteen_days", &[AccessAction::History]),
        AdminRoute::get(
            "/canteen-days/{id}/revisions/{no}",
            canteen_days::HISTORY,
            history::revision::<models::canteen_days::Entity>,
        )
        .serving("canteen_days", &[AccessAction::History]),
        AdminRoute::get(
            "/canteen-days/{id}/activity",
            canteen_days::HISTORY,
            history::activity::<models::canteen_days::Entity>,
        )
        .serving("canteen_days", &[AccessAction::History]),
        // The site settings (NEW-03): the one record and its save, every
        // route `edit site settings` (ADR 0007 §4), the history included
        // (ADR 0011 §8). No create and no delete: the record cannot be
        // deleted, and the first save writes it.
        AdminRoute::get("/site-settings", site_settings::READ, site_settings::show)
            .serving("site_settings", &[AccessAction::List]),
        AdminRoute::put(
            "/site-settings",
            site_settings::WRITE,
            site_settings::update,
        )
        .serving("site_settings", &[AccessAction::Edit]),
        AdminRoute::get(
            "/site-settings/{id}/revisions",
            site_settings::HISTORY,
            history::revisions::<models::site_settings::Entity>,
        )
        .serving("site_settings", &[AccessAction::History]),
        AdminRoute::get(
            "/site-settings/{id}/revisions/{no}",
            site_settings::HISTORY,
            history::revision::<models::site_settings::Entity>,
        )
        .serving("site_settings", &[AccessAction::History]),
        AdminRoute::get(
            "/site-settings/{id}/activity",
            site_settings::HISTORY,
            history::activity::<models::site_settings::Entity>,
        )
        .serving("site_settings", &[AccessAction::History]),
        // The Diáktoll issues (NEW-04, ADR 0019 §5): every route `edit
        // diaktoll` but the permanent delete, which asks for the `admin` role
        // (ADR 0007 §2, §4), under the table's name `diaktoll_issues` in the
        // access map and the hyphenated `/diaktoll-issues` here. Their files
        // are picked in the media library, whose own routes ask for `manage
        // media` (`diaktoll` says why these do not).
        AdminRoute::get("/diaktoll-issues", diaktoll::READ, diaktoll::list)
            .serving("diaktoll_issues", &[AccessAction::List]),
        AdminRoute::get("/diaktoll-issues/{id}", diaktoll::READ, diaktoll::show)
            .serving("diaktoll_issues", &[AccessAction::Show]),
        AdminRoute::post("/diaktoll-issues", diaktoll::WRITE, diaktoll::create)
            .serving("diaktoll_issues", &[AccessAction::Create]),
        AdminRoute::put("/diaktoll-issues/{id}", diaktoll::WRITE, diaktoll::update)
            .serving("diaktoll_issues", &[AccessAction::Edit]),
        AdminRoute::delete("/diaktoll-issues/{id}", diaktoll::WRITE, diaktoll::delete)
            .serving("diaktoll_issues", &[AccessAction::Delete]),
        AdminRoute::post(
            "/diaktoll-issues/{id}/restore",
            diaktoll::WRITE,
            diaktoll::restore,
        )
        .serving("diaktoll_issues", &[AccessAction::Restore]),
        AdminRoute::post(
            "/diaktoll-issues/{id}/purge",
            diaktoll::PURGE,
            diaktoll::purge,
        )
        .serving("diaktoll_issues", &[AccessAction::Purge]),
        AdminRoute::post(
            "/diaktoll-issues/delete",
            diaktoll::WRITE,
            trash::delete_ids::<diaktoll::DiaktollTrash>,
        )
        .serving("diaktoll_issues", &[AccessAction::Delete]),
        AdminRoute::post(
            "/diaktoll-issues/restore",
            diaktoll::WRITE,
            trash::restore_ids::<diaktoll::DiaktollTrash>,
        )
        .serving("diaktoll_issues", &[AccessAction::Restore]),
        AdminRoute::get(
            "/diaktoll-issues/{id}/revisions",
            diaktoll::HISTORY,
            history::revisions::<models::diaktoll_issues::Entity>,
        )
        .serving("diaktoll_issues", &[AccessAction::History]),
        AdminRoute::get(
            "/diaktoll-issues/{id}/revisions/{no}",
            diaktoll::HISTORY,
            history::revision::<models::diaktoll_issues::Entity>,
        )
        .serving("diaktoll_issues", &[AccessAction::History]),
        AdminRoute::get(
            "/diaktoll-issues/{id}/activity",
            diaktoll::HISTORY,
            history::activity::<models::diaktoll_issues::Entity>,
        )
        .serving("diaktoll_issues", &[AccessAction::History]),
        // The read-only roles and permissions lists (RBAC-03, RBAC-04):
        // `edit users` (ADR 0007 §4).
        AdminRoute::get("/roles", authz::READ, authz::roles)
            .serving("roles", &[AccessAction::List]),
        AdminRoute::get("/permissions", authz::READ, authz::permissions)
            .serving("permissions", &[AccessAction::List]),
        // The accounts (RBAC-02, NEW-10): the list, the record, the editor's
        // writes and the history, all for `edit users` (ADR 0007 §4).
        AdminRoute::get("/users", users::READ, users::list).serving("users", &[AccessAction::List]),
        AdminRoute::get("/users/{id}", users::READ, users::show)
            .serving("users", &[AccessAction::Show]),
        AdminRoute::post("/users", users::WRITE, users::create)
            .serving("users", &[AccessAction::Create]),
        AdminRoute::put("/users/{id}", users::WRITE, users::update)
            .serving("users", &[AccessAction::Edit]),
        // The issue of a credential (ADR 0006 §5), an action of the account's
        // page that comes with `edit`; the guards of ADR 0007 §6 and ADR 0062
        // are the handlers'.
        AdminRoute::post(
            "/users/{id}/reset-link",
            users::WRITE,
            credentials::issue_reset_link,
        )
        .serving("users", &[AccessAction::Edit]),
        AdminRoute::post(
            "/users/{id}/temporary-password",
            users::WRITE,
            credentials::issue_temporary_password,
        )
        .serving("users", &[AccessAction::Edit]),
        // The reset of another account's two-factor sign-in (ADR 0006 §6), an
        // action of the account's page that comes with `edit` too; its guards
        // (`domain::authz::check_two_factor_reset`) are the handler's.
        AdminRoute::post("/users/{id}/totp-reset", users::WRITE, totp_reset::reset)
            .serving("users", &[AccessAction::Edit]),
        // The account's state comes with `edit`; whose may change is the
        // handlers' check (ADR 0007 §6).
        AdminRoute::post("/users/{id}/deactivate", users::WRITE, users::deactivate)
            .serving("users", &[AccessAction::Edit]),
        AdminRoute::post("/users/{id}/activate", users::WRITE, users::activate)
            .serving("users", &[AccessAction::Edit]),
        // The sign-in lock of an account (ADR 0006 §5, ADR 0023 §3): its page
        // reads it with `show`, and clearing it comes with `edit`; whose may be
        // cleared is the handler's check (ADR 0007 §6).
        AdminRoute::get(
            "/users/{id}/sign-in-lock",
            sign_in_lock::READ,
            sign_in_lock::show,
        )
        .serving("users", &[AccessAction::Show]),
        AdminRoute::post(
            "/users/{id}/unlock",
            sign_in_lock::WRITE,
            sign_in_lock::unlock,
        )
        .serving("users", &[AccessAction::Edit]),
        AdminRoute::post(
            "/users/bulk-deactivate",
            users::WRITE,
            users::bulk_deactivate,
        )
        .serving("users", &[AccessAction::Edit]),
        // The account trash (RBAC-02, NEW-05), as the labels' is, whose
        // permanent delete, for the `admin` role (ADR 0007 §2), anonymises
        // the account instead of deleting it (ADR 0011 §6). Whose may go is
        // the handlers' check (ADR 0007 §6).
        AdminRoute::delete("/users/{id}", users::WRITE, users::delete)
            .serving("users", &[AccessAction::Delete]),
        AdminRoute::post("/users/{id}/restore", users::WRITE, users::restore)
            .serving("users", &[AccessAction::Restore]),
        AdminRoute::post("/users/{id}/purge", users::PURGE, users::purge)
            .serving("users", &[AccessAction::Purge]),
        AdminRoute::post(
            "/users/delete",
            users::WRITE,
            trash::delete_ids::<users::UserTrash>,
        )
        .serving("users", &[AccessAction::Delete]),
        AdminRoute::post(
            "/users/restore",
            users::WRITE,
            trash::restore_ids::<users::UserTrash>,
        )
        .serving("users", &[AccessAction::Restore]),
        AdminRoute::get(
            "/users/{id}/revisions",
            users::HISTORY,
            history::revisions::<models::users::Entity>,
        )
        .serving("users", &[AccessAction::History]),
        AdminRoute::get(
            "/users/{id}/revisions/{no}",
            users::HISTORY,
            history::revision::<models::users::Entity>,
        )
        .serving("users", &[AccessAction::History]),
        AdminRoute::get(
            "/users/{id}/activity",
            users::HISTORY,
            history::activity::<models::users::Entity>,
        )
        .serving("users", &[AccessAction::History]),
        // The global trash (NEW-05; ADR 0011 §6): `view logs` sees it and
        // restores from it, where each record also asks for its resource's
        // own permission (`trash::TrashedType::restore_requires`); the
        // permanent delete asks for the `admin` role.
        AdminRoute::get("/trash", trash::VIEW, trash::list).serving("trash", &[AccessAction::List]),
        AdminRoute::post("/trash/restore", trash::VIEW, trash::restore)
            .serving("trash", &[AccessAction::Restore]),
        AdminRoute::post("/trash/purge", trash::PURGE, trash::purge)
            .serving("trash", &[AccessAction::Purge]),
        // The activity log of all records (NEW-07), for `view logs`
        // (ADR 0007 §4). The second route serves the list's actor filter.
        AdminRoute::get("/activity", activity::VIEW, activity::list)
            .serving("activity", &[AccessAction::List]),
        AdminRoute::get("/activity/actors", activity::VIEW, activity::actors)
            .serving("activity", &[AccessAction::List]),
        // The media library (FILE-01): every operation asks for `manage
        // media` (ADR 0015 §5).
        AdminRoute::get("/media", media_library::MANAGE, media_library::list)
            .serving("media", &[AccessAction::List]),
        AdminRoute::post(
            "/media/folders",
            media_library::MANAGE,
            media_library::create_folder,
        )
        .serving("media", &[AccessAction::Create]),
        AdminRoute::post("/media/files", media_library::MANAGE, media_library::upload)
            .upload()
            .serving("media", &[AccessAction::Create]),
        // The records that name an entry, which the rename, the move and the
        // delete show first (so it serves the delete too, as a
        // question's read of the trash does: `trash::tests::QUESTION_READS`),
        // the same for the entries that one delete takes, a read whose paths
        // need a body, and the two changes themselves.
        AdminRoute::get(
            "/media/references",
            media_library::MANAGE,
            media_library::references,
        )
        .serving("media", &[AccessAction::Edit, AccessAction::Delete]),
        AdminRoute::post(
            "/media/references",
            media_library::MANAGE,
            media_library::references_of_several,
        )
        .serving("media", &[AccessAction::Delete]),
        AdminRoute::post(
            "/media/rename",
            media_library::MANAGE,
            media_library::rename,
        )
        .serving("media", &[AccessAction::Edit]),
        AdminRoute::post(
            "/media/move",
            media_library::MANAGE,
            media_library::move_entry,
        )
        .serving("media", &[AccessAction::Edit]),
        // The media trash (ADR 0111): the delete of a row's entry or of the
        // ticked ones, by their paths (ADR 0110), the „Lomtár” view, and the
        // restore and the permanent delete of an item by its trash id, the
        // restore also for several, the delete's „Visszavonás”. The global
        // trash lists, restores and purges the items too.
        AdminRoute::post("/media/delete", media_library::MANAGE, media_trash::delete)
            .serving("media", &[AccessAction::Delete]),
        AdminRoute::get("/media/trash", media_library::MANAGE, media_trash::list)
            .serving("media", &[AccessAction::List]),
        AdminRoute::post(
            "/media/{id}/restore",
            media_library::MANAGE,
            media_trash::restore,
        )
        .serving("media", &[AccessAction::Restore]),
        AdminRoute::post(
            "/media/restore",
            media_library::MANAGE,
            trash::restore_ids::<media_trash::MediaTrash>,
        )
        .serving("media", &[AccessAction::Restore]),
        AdminRoute::post("/media/{id}/purge", media_trash::PURGE, media_trash::purge)
            .serving("media", &[AccessAction::Purge]),
    ]
}

/// The admin API's routes, for `App::routes`: [`build`] over [`table`].
#[must_use]
pub fn routes() -> Routes {
    build(table())
}

/// Builds the admin API's Loco route group from `table`, and from nothing
/// else: each route behind its requirement's guard, the JSON routes under
/// the 4 MiB body limit, and every route under the `no-store` layer.
///
/// - `table`: the routes; [`table`] in the application, a probe table in
///   the tests of the guard.
///
/// # Panics
///
/// axum panics, when the router is built, if `table` lists one method of
/// one path twice.
#[must_use]
pub fn build(table: Vec<AdminRoute>) -> Routes {
    let mut json = Routes::new();
    let mut uploads = Routes::new();
    for route in table {
        let group = match route.body {
            RequestBody::Json => &mut json,
            RequestBody::Upload => &mut uploads,
        };
        let path = route.path;
        *group = std::mem::take(group).add(path, route.into_method_router());
    }
    Routes::new()
        .prefix(ADMIN_API_PREFIX)
        .merge(json.layer(DefaultBodyLimit::max(JSON_BODY_LIMIT)))
        .merge(uploads)
        // Last, so that it wraps every route above. `overriding`: no handler
        // may make an admin response cacheable.
        .layer(SetResponseHeaderLayer::overriding(
            CACHE_CONTROL,
            HeaderValue::from_static("no-store"),
        ))
}

/// How large a route's request body may be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RequestBody {
    /// At most [`JSON_BODY_LIMIT`] (4 MiB, ADR 0023 §5): every route that
    /// reads a JSON body or none.
    Json,
    /// At most `server.middlewares.limit_payload` (128 MiB, ADR 0015 §6): a
    /// route that receives a file.
    Upload,
}

/// What builds a route's method router once the guard is known.
type Mount = Box<dyn FnOnce(Guard) -> MethodRouter<AppContext>>;

/// One route of the admin route table.
///
/// Built with [`AdminRoute::get`], [`AdminRoute::post`], [`AdminRoute::put`],
/// [`AdminRoute::patch`] or [`AdminRoute::delete`], each of which takes the
/// path, the requirement and the handler, and then, where the route needs
/// it, [`AdminRoute::accepting`] and [`AdminRoute::upload`].
pub struct AdminRoute {
    /// The method the route answers (and `HEAD` with `GET`, as axum does).
    method: Method,
    /// The path below `/api/admin`, such as `/auth/login`; a parameter is
    /// written `{id}`, as axum 0.8 writes it.
    path: &'static str,
    /// What the account must meet.
    requirement: Requirement,
    /// The session scopes the guard accepts.
    scopes: &'static [SessionScope],
    /// How large the request body may be.
    body: RequestBody,
    /// The actions of the access table that the route serves, by resource
    /// ([`AdminRoute::serving`]); empty for a route that no row describes.
    serves: Vec<ServedAccess>,
    /// Builds the guarded method router.
    mount: Mount,
}

/// What an admin route serves of one row of the access table
/// (`domain::authz::RESOURCE_ACCESS`, ADR 0007 §4, §7): the ra-core
/// resource and the actions of it that the admin takes through the route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServedAccess {
    /// The ra-core resource name, as the access table's row names it.
    pub resource: &'static str,
    /// The actions of that row the route serves.
    pub actions: &'static [AccessAction],
}

impl AdminRoute {
    /// A `GET` route (axum also answers `HEAD` with it).
    ///
    /// - `path`: the path below `/api/admin`, starting with `/`.
    /// - `requirement`: what the calling account must meet (ADR 0007 §4).
    /// - `handler`: the handler; its own extractors run after the guard.
    #[must_use]
    pub fn get<H, T>(path: &'static str, requirement: Requirement, handler: H) -> Self
    where
        H: Handler<T, AppContext>,
        T: 'static,
    {
        Self::new(Method::GET, MethodFilter::GET, path, requirement, handler)
    }

    /// A `POST` route.
    ///
    /// - `path`: the path below `/api/admin`, starting with `/`.
    /// - `requirement`: what the calling account must meet (ADR 0007 §4).
    /// - `handler`: the handler; its own extractors run after the guard.
    #[must_use]
    pub fn post<H, T>(path: &'static str, requirement: Requirement, handler: H) -> Self
    where
        H: Handler<T, AppContext>,
        T: 'static,
    {
        Self::new(Method::POST, MethodFilter::POST, path, requirement, handler)
    }

    /// A `PUT` route.
    ///
    /// - `path`: the path below `/api/admin`, starting with `/`.
    /// - `requirement`: what the calling account must meet (ADR 0007 §4).
    /// - `handler`: the handler; its own extractors run after the guard.
    #[must_use]
    pub fn put<H, T>(path: &'static str, requirement: Requirement, handler: H) -> Self
    where
        H: Handler<T, AppContext>,
        T: 'static,
    {
        Self::new(Method::PUT, MethodFilter::PUT, path, requirement, handler)
    }

    /// A `PATCH` route.
    ///
    /// - `path`: the path below `/api/admin`, starting with `/`.
    /// - `requirement`: what the calling account must meet (ADR 0007 §4).
    /// - `handler`: the handler; its own extractors run after the guard.
    #[must_use]
    pub fn patch<H, T>(path: &'static str, requirement: Requirement, handler: H) -> Self
    where
        H: Handler<T, AppContext>,
        T: 'static,
    {
        Self::new(
            Method::PATCH,
            MethodFilter::PATCH,
            path,
            requirement,
            handler,
        )
    }

    /// A `DELETE` route.
    ///
    /// - `path`: the path below `/api/admin`, starting with `/`.
    /// - `requirement`: what the calling account must meet (ADR 0007 §4).
    /// - `handler`: the handler; its own extractors run after the guard.
    #[must_use]
    pub fn delete<H, T>(path: &'static str, requirement: Requirement, handler: H) -> Self
    where
        H: Handler<T, AppContext>,
        T: 'static,
    {
        Self::new(
            Method::DELETE,
            MethodFilter::DELETE,
            path,
            requirement,
            handler,
        )
    }

    /// The route with `handler` behind the guard, accepting a full `admin`
    /// session and a JSON body until the builder methods say otherwise.
    fn new<H, T>(
        method: Method,
        filter: MethodFilter,
        path: &'static str,
        requirement: Requirement,
        handler: H,
    ) -> Self
    where
        H: Handler<T, AppContext>,
        T: 'static,
    {
        Self {
            method,
            path,
            requirement,
            scopes: accepted_scopes::<AdminScope>(),
            body: RequestBody::Json,
            serves: Vec::new(),
            mount: Box::new(move |guard| on(filter, Guarded { handler, guard })),
        }
    }

    /// The route, accepting the session scopes of the marker `A` instead of
    /// a full `admin` session only.
    ///
    /// - `A`: [`AdminOrPasswordChange`] for the three own-account routes
    ///   that ADR 0006 §4 opens to a `password_change` session; no other
    ///   route may take it, and the route table's test lists them. The
    ///   handler's `AdminSession` names the same marker.
    #[must_use]
    pub fn accepting<A: AcceptedScopes>(mut self) -> Self {
        self.scopes = accepted_scopes::<A>();
        self
    }

    /// The route as an upload route, whose body may be as large as
    /// `server.middlewares.limit_payload` allows (128 MiB, ADR 0015 §6)
    /// instead of [`JSON_BODY_LIMIT`].
    #[must_use]
    pub fn upload(mut self) -> Self {
        self.body = RequestBody::Upload;
        self
    }

    /// The route, marked as the one the admin calls to take `actions` on
    /// the ra-core resource `resource` (ADR 0007 §7).
    ///
    /// - `resource`: the ra-core resource name, as its row of the access
    ///   table (`domain::authz::RESOURCE_ACCESS`) names it.
    /// - `actions`: the actions of that row the route serves, such as
    ///   `&[AccessAction::List]` for the list route.
    ///
    /// The mark changes nothing in what the guard checks. It ties the
    /// access map that `/auth/me` sends to the routes it stands for: this
    /// module's tests fail when an action of a row has no route that
    /// serves it, when a route serves an action that no row offers, and
    /// when a row offers an action to an account that a route serving it
    /// refuses, so the sidebar never shows an entry that answers `403`.
    /// Call it once per resource the route serves.
    #[must_use]
    pub fn serving(mut self, resource: &'static str, actions: &'static [AccessAction]) -> Self {
        self.serves.push(ServedAccess { resource, actions });
        self
    }

    /// The route's method.
    #[must_use]
    pub fn method(&self) -> &Method {
        &self.method
    }

    /// The route's whole path, `/api/admin` included, as Loco's route table
    /// (`AppRoutes::collect()`) writes it.
    #[must_use]
    pub fn path(&self) -> String {
        format!("{ADMIN_API_PREFIX}{}", self.path)
    }

    /// What an account must meet to call the route.
    #[must_use]
    pub fn requirement(&self) -> Requirement {
        self.requirement
    }

    /// The session scopes the route accepts; never `mfa`.
    #[must_use]
    pub fn scopes(&self) -> &'static [SessionScope] {
        self.scopes
    }

    /// How large the route's request body may be.
    #[must_use]
    pub fn body(&self) -> RequestBody {
        self.body
    }

    /// The actions of the access table the route serves, by resource, in
    /// the order [`AdminRoute::serving`] added them.
    #[must_use]
    pub fn serves(&self) -> &[ServedAccess] {
        &self.serves
    }

    /// The route's method router, its handler behind the guard of its
    /// requirement and scopes.
    fn into_method_router(self) -> MethodRouter<AppContext> {
        (self.mount)(Guard {
            requirement: self.requirement,
            scopes: self.scopes,
        })
    }
}

impl fmt::Debug for AdminRoute {
    /// Writes the route's declaration; the handler has no `Debug`.
    ///
    /// - `formatter`: where to write.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AdminRoute")
            .field("method", &self.method)
            .field("path", &self.path())
            .field("requirement", &self.requirement)
            .field("scopes", &self.scopes)
            .field("body", &self.body)
            .field("serves", &self.serves)
            .finish_non_exhaustive()
    }
}

/// What the guard of one route checks.
#[derive(Debug, Clone, Copy)]
struct Guard {
    /// The route's requirement.
    requirement: Requirement,
    /// The session scopes the route accepts.
    scopes: &'static [SessionScope],
}

/// What the guard decided about a request.
enum Admission {
    /// Call the handler with this request, which carries the opened session
    /// when the requirement needs one, and add the passive refresh's
    /// `Set-Cookie` value, if any, to its answer.
    Admitted(Request, Option<HeaderValue>),
    /// Send this answer instead of calling the handler.
    Refused(Response),
}

impl Guard {
    /// Lets `request` through to the handler, or answers it.
    ///
    /// - `request`: the request, untouched unless a session is opened, which
    ///   goes into its extensions for the handler's `AdminSession`.
    /// - `ctx`: the router's state.
    ///
    /// The answer of a refused request is `403 origin_mismatch` for a
    /// cookie-authenticated write without the admin origin
    /// ([`origin::refusal`], for every requirement), the session's
    /// `401 unauthorized` or `500` ([`open_session`],
    /// [`session_refusal_response`]), or `403 forbidden` for an account that
    /// does not meet the requirement, in that order.
    ///
    /// Once the session holds, the guard also decides its passive refresh
    /// (ADR 0006 §1, [`passive_refresh_cookie`]): a full `admin` session in
    /// the session cookie with less than 3,600 s left gets a renewed cookie
    /// on its answer, the handler's or the `403 forbidden`, unless the
    /// handler sets the session cookie itself ([`with_passive_refresh`]). A
    /// failure to build it (no app clock, no `auth.jwt`) answers Loco's
    /// `500`. The `403 origin_mismatch` comes before the session is opened,
    /// so it never carries a renewed cookie.
    async fn admit(self, request: Request, ctx: &AppContext) -> Admission {
        let (mut parts, body) = request.into_parts();
        // First, for every requirement, `Public` included: a write with a
        // credential cookie but without the admin origin is answered before
        // anything is read, so its session is never even opened.
        if let Some(answer) = origin::refusal(&parts, ctx) {
            return Admission::Refused(answer);
        }
        if !self.requirement.needs_session() {
            return Admission::Admitted(Request::from_parts(parts, body), None);
        }
        let session = match open_session(&mut parts, ctx, self.scopes).await {
            Ok(session) => session,
            Err(error) => return Admission::Refused(session_refusal_response(error)),
        };
        let refresh = match passive_refresh_cookie(&session, ctx) {
            Ok(refresh) => refresh,
            Err(error) => return Admission::Refused(loco_error_response(error)),
        };
        if !self.requirement.is_met_by(&session.grants) {
            // DEBUG, like the 401: the admin hides what an account may not
            // use, so a 403 comes from a stale tab or a script, and the
            // access log records its status anyway.
            tracing::debug!(
                user_id = session.user.id,
                requirement = %self.requirement,
                method = %parts.method,
                path = parts.uri.path(),
                "admin request refused: the account does not meet the route's requirement"
            );
            return Admission::Refused(with_passive_refresh(
                error_response(ErrorCode::Forbidden),
                refresh,
            ));
        }
        session.hand_over(&mut parts);
        Admission::Admitted(Request::from_parts(parts, body), refresh)
    }
}

/// A handler behind its route's guard: an axum [`Handler`] that runs the
/// guard and then, if it lets the request through, the handler.
#[derive(Clone)]
struct Guarded<H> {
    /// The route's handler.
    handler: H,
    /// The route's guard.
    guard: Guard,
}

impl<H, T> Handler<T, AppContext> for Guarded<H>
where
    H: Handler<T, AppContext>,
    T: 'static,
{
    type Future = Pin<Box<dyn Future<Output = Response> + Send>>;

    /// Runs the guard, then the handler with the same state, and adds the
    /// passive refresh's cookie to the handler's answer.
    ///
    /// - `request`: the request.
    /// - `state`: the router's state, which the guard reads the database and
    ///   the JWT configuration from.
    fn call(self, request: Request, state: AppContext) -> Self::Future {
        Box::pin(async move {
            match self.guard.admit(request, &state).await {
                Admission::Admitted(request, refresh) => {
                    with_passive_refresh(self.handler.call(request, state).await, refresh)
                }
                Admission::Refused(answer) => answer,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_declares_the_auth_routes_with_their_requirements() {
        let declared: Vec<(Method, String, Requirement, &[SessionScope], RequestBody)> = table()
            .iter()
            .map(|route| {
                (
                    route.method().clone(),
                    route.path(),
                    route.requirement(),
                    route.scopes(),
                    route.body(),
                )
            })
            .collect();
        let own_account: &[SessionScope] = &[SessionScope::Admin, SessionScope::PasswordChange];
        let full = &[SessionScope::Admin][..];
        let own_post = |path: &str, scopes| {
            let requirement = Requirement::AnyActiveUser;
            let path = path.to_owned();
            (Method::POST, path, requirement, scopes, RequestBody::Json)
        };
        let public_post = |path: &str| {
            let requirement = Requirement::Public;
            let path = path.to_owned();
            (Method::POST, path, requirement, full, RequestBody::Json)
        };
        // The routes of the auth slices; later slices add theirs beside them
        // (`tests/requests/admin_routes.rs` checks the whole table).
        for expected in [
            public_post("/api/admin/auth/login"),
            public_post("/api/admin/auth/reset-password"),
            (
                Method::GET,
                "/api/admin/auth/me".to_owned(),
                Requirement::AnyActiveUser,
                own_account,
                RequestBody::Json,
            ),
            own_post("/api/admin/auth/logout", own_account),
            own_post("/api/admin/auth/refresh", full),
            own_post("/api/admin/auth/change-password", own_account),
            own_post("/api/admin/account/totp/start", full),
            own_post("/api/admin/account/totp/confirm", full),
            own_post("/api/admin/account/totp/disable", full),
            own_post("/api/admin/account/totp/recovery-codes", full),
            // ADR 0007 §4: labels are read with `edit labels`, or with
            // `edit posts` for the post form's picker.
            (
                Method::GET,
                "/api/admin/labels".to_owned(),
                Requirement::AnyPermission(&[
                    crate::domain::authz::Permission::EditLabels,
                    crate::domain::authz::Permission::EditPosts,
                ]),
                &[SessionScope::Admin][..],
                RequestBody::Json,
            ),
            (
                Method::GET,
                "/api/admin/labels/{id}".to_owned(),
                Requirement::AnyPermission(&[
                    crate::domain::authz::Permission::EditLabels,
                    crate::domain::authz::Permission::EditPosts,
                ]),
                &[SessionScope::Admin][..],
                RequestBody::Json,
            ),
            // ADR 0007 §4: labels are written with `edit labels` only, as
            // JSON bodies under the 4 MiB limit.
            (
                Method::POST,
                "/api/admin/labels".to_owned(),
                Requirement::Permission(crate::domain::authz::Permission::EditLabels),
                &[SessionScope::Admin][..],
                RequestBody::Json,
            ),
            (
                Method::PUT,
                "/api/admin/labels/{id}".to_owned(),
                Requirement::Permission(crate::domain::authz::Permission::EditLabels),
                &[SessionScope::Admin][..],
                RequestBody::Json,
            ),
            // ADR 0007 §4: the roles and permissions lists ask for
            // `edit users`.
            (
                Method::GET,
                "/api/admin/roles".to_owned(),
                Requirement::Permission(crate::domain::authz::Permission::EditUsers),
                &[SessionScope::Admin][..],
                RequestBody::Json,
            ),
            (
                Method::GET,
                "/api/admin/permissions".to_owned(),
                Requirement::Permission(crate::domain::authz::Permission::EditUsers),
                &[SessionScope::Admin][..],
                RequestBody::Json,
            ),
        ] {
            assert!(declared.contains(&expected), "{expected:?} in {declared:?}");
        }
        // Every path is under the prefix, written as Loco writes it back.
        for (method, path, ..) in &declared {
            assert!(path.starts_with("/api/admin/"), "{method} {path}");
            assert!(
                !path.ends_with('/') && !path.contains("//"),
                "{method} {path}"
            );
        }
    }

    #[test]
    fn the_table_declares_the_label_trash_with_its_requirements() {
        use crate::domain::authz::Permission::EditLabels;
        // ADR 0007 §4: delete and restore need the resource's permission,
        // the permanent delete the `admin` role. The number of live posts
        // that the delete's question shows asks what the delete asks
        // (ADR 0011 §3).
        for (method, path, requirement) in [
            (
                Method::DELETE,
                "/api/admin/labels/{id}",
                Requirement::Permission(EditLabels),
            ),
            (
                Method::GET,
                "/api/admin/labels/{id}/usage",
                Requirement::Permission(EditLabels),
            ),
            (
                Method::GET,
                "/api/admin/labels/usage",
                Requirement::Permission(EditLabels),
            ),
            (
                Method::POST,
                "/api/admin/labels/{id}/restore",
                Requirement::Permission(EditLabels),
            ),
            (
                Method::POST,
                "/api/admin/labels/{id}/purge",
                Requirement::AdminRole,
            ),
        ] {
            let declared: Vec<_> = table()
                .iter()
                .filter(|route| *route.method() == method && route.path() == path)
                .map(|route| (route.requirement(), route.scopes()))
                .collect();
            let expected = (requirement, &[SessionScope::Admin][..]);
            assert_eq!(declared, [expected], "{method} {path}");
        }
    }

    #[test]
    fn the_table_declares_the_global_trash_with_its_requirements() {
        // ADR 0011 §6; a restore's per-record check is in `super::trash`.
        let declared: Vec<_> = table()
            .iter()
            .filter(|route| route.path().starts_with("/api/admin/trash"))
            .map(|route| {
                assert_eq!(route.scopes(), [SessionScope::Admin], "{}", route.path());
                (route.method().clone(), route.path(), route.requirement())
            })
            .collect();
        let view = Requirement::Permission(crate::domain::authz::Permission::ViewLogs);
        assert_eq!(
            declared,
            [
                (Method::GET, "/api/admin/trash".to_owned(), view),
                (Method::POST, "/api/admin/trash/restore".to_owned(), view),
                (
                    Method::POST,
                    "/api/admin/trash/purge".to_owned(),
                    Requirement::AdminRole
                ),
            ]
        );
    }

    #[test]
    fn the_table_declares_the_activity_log_with_view_logs() {
        // ADR 0007 §4: no role but `admin` holds it.
        let declared: Vec<_> = table()
            .iter()
            .filter(|route| route.path().starts_with("/api/admin/activity"))
            .map(|route| {
                assert_eq!(route.scopes(), [SessionScope::Admin], "{}", route.path());
                (route.method().clone(), route.path(), route.requirement())
            })
            .collect();
        let view = Requirement::Permission(crate::domain::authz::Permission::ViewLogs);
        assert_eq!(
            declared,
            [
                (Method::GET, "/api/admin/activity".to_owned(), view),
                (Method::GET, "/api/admin/activity/actors".to_owned(), view),
            ]
        );
    }

    #[test]
    fn authors_are_read_with_edit_authors_or_edit_posts_and_purged_by_admins() {
        // ADR 0007 §4: `edit posts` for the post form's author picker, which
        // neither writes an author nor reads its history. The permanent delete
        // asks for the `admin` role (ADR 0007 §2).
        use crate::domain::authz::Permission;
        let declared: Vec<_> = table()
            .iter()
            .filter(|route| route.path().starts_with("/api/admin/authors"))
            .map(|route| {
                assert_eq!(route.scopes(), [SessionScope::Admin], "{}", route.path());
                (route.method().clone(), route.path(), route.requirement())
            })
            .collect();
        let read = Requirement::AnyPermission(&[Permission::EditAuthors, Permission::EditPosts]);
        let edit = Requirement::Permission(Permission::EditAuthors);
        let expected = [
            (Method::GET, "", read),
            (Method::GET, "/{id}", read),
            (Method::POST, "", edit),
            (Method::PUT, "/{id}", edit),
            (Method::POST, "/{id}/image", edit),
            (Method::DELETE, "/{id}", edit),
            (Method::POST, "/{id}/restore", edit),
            (Method::POST, "/{id}/purge", Requirement::AdminRole),
            (Method::POST, "/delete", edit),
            (Method::POST, "/restore", edit),
            (Method::GET, "/{id}/revisions", edit),
            (Method::GET, "/{id}/revisions/{no}", edit),
            (Method::GET, "/{id}/activity", edit),
        ]
        .map(|(method, path, asks)| (method, format!("/api/admin/authors{path}"), asks));
        assert_eq!(declared, expected);
    }

    #[test]
    fn diaktoll_issues_are_edited_with_edit_diaktoll_and_purged_by_admins() {
        // ADR 0007 §2, §4: `edit diaktoll` for every route but the permanent
        // delete, which asks for the `admin` role; the access map names the
        // table, the routes the hyphenated path.
        use crate::domain::authz::Permission;
        let declared: Vec<_> = table()
            .iter()
            .filter(|route| route.path().starts_with("/api/admin/diaktoll"))
            .map(|route| {
                assert_eq!(route.scopes(), [SessionScope::Admin], "{}", route.path());
                assert!(
                    route
                        .serves()
                        .iter()
                        .all(|served| served.resource == "diaktoll_issues"),
                    "{}",
                    route.path()
                );
                (route.method().clone(), route.path(), route.requirement())
            })
            .collect();
        let edit = Requirement::Permission(Permission::EditDiaktoll);
        let expected = [
            (Method::GET, "", edit),
            (Method::GET, "/{id}", edit),
            (Method::POST, "", edit),
            (Method::PUT, "/{id}", edit),
            (Method::DELETE, "/{id}", edit),
            (Method::POST, "/{id}/restore", edit),
            (Method::POST, "/{id}/purge", Requirement::AdminRole),
            (Method::POST, "/delete", edit),
            (Method::POST, "/restore", edit),
            (Method::GET, "/{id}/revisions", edit),
            (Method::GET, "/{id}/revisions/{no}", edit),
            (Method::GET, "/{id}/activity", edit),
        ]
        .map(|(method, path, asks)| (method, format!("/api/admin/diaktoll-issues{path}"), asks));
        assert_eq!(declared, expected);
    }

    #[test]
    fn every_user_route_asks_for_edit_users_and_the_purge_for_admins() {
        // ADR 0007 §4, §5; the permanent delete, the anonymisation, asks for
        // the `admin` role (ADR 0007 §2, ADR 0011 §6).
        use crate::domain::authz::Permission;
        let declared: Vec<_> = table()
            .iter()
            .filter(|route| route.path().starts_with("/api/admin/users"))
            .map(|route| {
                assert_eq!(route.scopes(), [SessionScope::Admin], "{}", route.path());
                (route.method().clone(), route.path(), route.requirement())
            })
            .collect();
        let edit = Requirement::Permission(Permission::EditUsers);
        let expected = [
            (Method::GET, "", edit),
            (Method::GET, "/{id}", edit),
            (Method::POST, "", edit),
            (Method::PUT, "/{id}", edit),
            (Method::POST, "/{id}/reset-link", edit),
            (Method::POST, "/{id}/temporary-password", edit),
            (Method::POST, "/{id}/totp-reset", edit),
            (Method::POST, "/{id}/deactivate", edit),
            (Method::POST, "/{id}/activate", edit),
            (Method::GET, "/{id}/sign-in-lock", edit),
            (Method::POST, "/{id}/unlock", edit),
            (Method::POST, "/bulk-deactivate", edit),
            (Method::DELETE, "/{id}", edit),
            (Method::POST, "/{id}/restore", edit),
            (Method::POST, "/{id}/purge", Requirement::AdminRole),
            (Method::POST, "/delete", edit),
            (Method::POST, "/restore", edit),
            (Method::GET, "/{id}/revisions", edit),
            (Method::GET, "/{id}/revisions/{no}", edit),
            (Method::GET, "/{id}/activity", edit),
        ]
        .map(|(method, path, asks)| (method, format!("/api/admin/users{path}"), asks));
        assert_eq!(declared, expected);
    }

    #[test]
    fn post_routes_ask_for_edit_posts_and_the_purge_for_admins() {
        // ADR 0007 §4. Publishing asks for `publish posts` inside the save
        // and the trash steps (ADR 0018 §1.2), not at the route; the
        // permanent delete asks for the `admin` role (ADR 0007 §2).
        use crate::domain::authz::Permission;
        let declared: Vec<_> = table()
            .iter()
            .filter(|route| route.path().starts_with("/api/admin/posts"))
            .map(|route| {
                assert_eq!(route.scopes(), [SessionScope::Admin], "{}", route.path());
                (route.method().clone(), route.path(), route.requirement())
            })
            .collect();
        let edit = Requirement::Permission(Permission::EditPosts);
        let expected = [
            (Method::GET, "", edit),
            (Method::GET, "/{id}", edit),
            // The body that the editor loads (editor.md §8.2).
            (Method::GET, "/{id}/content", edit),
            (Method::GET, "/defaults", edit),
            (Method::POST, "", edit),
            (Method::PUT, "/{id}", edit),
            (Method::POST, "/{id}/index_image", edit),
            (Method::POST, "/{id}/images", edit),
            // Into the media library too (editor.md §10.1).
            (
                Method::POST,
                "/{id}/editor-images",
                Requirement::AllPermissions(&[Permission::EditPosts, Permission::ManageMedia]),
            ),
            (Method::GET, "/{id}/link", edit),
            (Method::POST, "/{id}/preview-token", edit),
            (Method::DELETE, "/{id}", edit),
            (Method::POST, "/{id}/restore", edit),
            (Method::POST, "/{id}/purge", Requirement::AdminRole),
            (Method::POST, "/delete", edit),
            (Method::POST, "/restore", edit),
            (Method::GET, "/{id}/revisions", edit),
            (Method::GET, "/{id}/revisions/{no}", edit),
            (Method::GET, "/{id}/revisions/{no}/raw", edit),
            (Method::GET, "/{id}/activity", edit),
        ]
        .map(|(method, path, asks)| (method, format!("/api/admin/posts{path}"), asks));
        assert_eq!(declared, expected);
    }

    #[test]
    fn pages_are_read_with_edit_pages_or_edit_menu_written_with_edit_pages_and_purged_by_admins() {
        // ADR 0007 §4: `edit menu` for the menu form's page picker, which
        // neither writes a page nor reads its body or its history; ADR 0018
        // §2.5: every
        // other page operation needs `edit pages`, but the permanent delete,
        // which asks for the `admin` role (ADR 0007 §2, ADR 0011 §6).
        use crate::domain::authz::Permission;
        let declared: Vec<_> = table()
            .iter()
            .filter(|route| route.path().starts_with("/api/admin/pages"))
            .map(|route| {
                assert_eq!(route.scopes(), [SessionScope::Admin], "{}", route.path());
                (route.method().clone(), route.path(), route.requirement())
            })
            .collect();
        let read = Requirement::AnyPermission(&[Permission::EditPages, Permission::EditMenu]);
        let edit = Requirement::Permission(Permission::EditPages);
        let expected = [
            (Method::GET, "", read),
            (Method::GET, "/{id}", read),
            // The body, which only the page form reads.
            (Method::GET, "/{id}/content", edit),
            (Method::POST, "", edit),
            (Method::PUT, "/{id}", edit),
            // An image for the body, into the media library too.
            (
                Method::POST,
                "/{id}/editor-images",
                Requirement::AllPermissions(&[Permission::EditPages, Permission::ManageMedia]),
            ),
            (Method::POST, "/{id}/clone", edit),
            (Method::GET, "/{id}/menu-items", edit),
            (Method::DELETE, "/{id}", edit),
            (Method::POST, "/{id}/restore", edit),
            (Method::POST, "/{id}/purge", Requirement::AdminRole),
            (Method::POST, "/delete", edit),
            (Method::POST, "/restore", edit),
            (Method::GET, "/{id}/revisions", edit),
            (Method::GET, "/{id}/revisions/{no}", edit),
            (Method::GET, "/{id}/revisions/{no}/raw", edit),
            (Method::GET, "/{id}/activity", edit),
        ]
        .map(|(method, path, asks)| (method, format!("/api/admin/pages{path}"), asks));
        assert_eq!(declared, expected);
    }

    #[test]
    fn colleague_routes_ask_for_edit_colleagues_and_the_purge_for_admins() {
        // ADR 0007 §4: the colleagues row asks `edit colleagues` for every
        // operation, the secretary's permission, but the permanent delete,
        // which is the `admin` role's (ADR 0007 §2, ADR 0011 §6); no picker
        // reads them.
        use crate::domain::authz::Permission;
        let declared: Vec<_> = table()
            .iter()
            .filter(|route| route.path().starts_with("/api/admin/colleagues"))
            .map(|route| {
                assert_eq!(route.scopes(), [SessionScope::Admin], "{}", route.path());
                (
                    route.method().clone(),
                    route.path(),
                    route.requirement(),
                    route.serves().to_vec(),
                )
            })
            .collect();
        let edit = Requirement::Permission(Permission::EditColleagues);
        let expected = [
            (Method::GET, "", edit, &[AccessAction::List]),
            (Method::POST, "", edit, &[AccessAction::Create]),
            (Method::GET, "/{id}", edit, &[AccessAction::Show]),
            (Method::PUT, "/{id}", edit, &[AccessAction::Edit]),
            (Method::POST, "/{id}/image", edit, &[AccessAction::Edit]),
            (Method::DELETE, "/{id}", edit, &[AccessAction::Delete]),
            (
                Method::POST,
                "/{id}/restore",
                edit,
                &[AccessAction::Restore],
            ),
            (
                Method::POST,
                "/{id}/purge",
                Requirement::AdminRole,
                &[AccessAction::Purge],
            ),
            (Method::POST, "/delete", edit, &[AccessAction::Delete]),
            (Method::POST, "/restore", edit, &[AccessAction::Restore]),
            (
                Method::GET,
                "/{id}/revisions",
                edit,
                &[AccessAction::History],
            ),
            (
                Method::GET,
                "/{id}/revisions/{no}",
                edit,
                &[AccessAction::History],
            ),
            (
                Method::GET,
                "/{id}/activity",
                edit,
                &[AccessAction::History],
            ),
        ]
        .map(|(method, path, asks, actions)| {
            let served = vec![ServedAccess {
                resource: "colleagues",
                actions,
            }];
            (method, format!("/api/admin/colleagues{path}"), asks, served)
        });
        assert_eq!(declared, expected);
    }

    #[test]
    fn event_routes_ask_for_edit_events_and_the_purge_for_admins() {
        // ADR 0007 §4: the events row asks `edit events` for every
        // operation, the secretary's permission, but the permanent delete,
        // which is the `admin` role's (ADR 0007 §2, ADR 0011 §6); no picker
        // reads them.
        use crate::domain::authz::Permission;
        let declared: Vec<_> = table()
            .iter()
            .filter(|route| route.path().starts_with("/api/admin/events"))
            .map(|route| {
                assert_eq!(route.scopes(), [SessionScope::Admin], "{}", route.path());
                (
                    route.method().clone(),
                    route.path(),
                    route.requirement(),
                    route.serves().to_vec(),
                )
            })
            .collect();
        let edit = Requirement::Permission(Permission::EditEvents);
        let expected = [
            (Method::GET, "", edit, &[AccessAction::List]),
            (Method::GET, "/{id}", edit, &[AccessAction::Show]),
            (Method::POST, "", edit, &[AccessAction::Create]),
            (Method::PUT, "/{id}", edit, &[AccessAction::Edit]),
            (Method::DELETE, "/{id}", edit, &[AccessAction::Delete]),
            (
                Method::POST,
                "/{id}/restore",
                edit,
                &[AccessAction::Restore],
            ),
            (
                Method::POST,
                "/{id}/purge",
                Requirement::AdminRole,
                &[AccessAction::Purge],
            ),
            (Method::POST, "/delete", edit, &[AccessAction::Delete]),
            (Method::POST, "/restore", edit, &[AccessAction::Restore]),
            (
                Method::GET,
                "/{id}/revisions",
                edit,
                &[AccessAction::History],
            ),
            (
                Method::GET,
                "/{id}/revisions/{no}",
                edit,
                &[AccessAction::History],
            ),
            (
                Method::GET,
                "/{id}/activity",
                edit,
                &[AccessAction::History],
            ),
        ]
        .map(|(method, path, asks, actions)| {
            let served = vec![ServedAccess {
                resource: "events",
                actions,
            }];
            (method, format!("/api/admin/events{path}"), asks, served)
        });
        assert_eq!(declared, expected);
    }

    #[test]
    fn notice_routes_ask_for_edit_notices_and_the_purge_for_admins() {
        // ADR 0007 §4: the notices row asks `edit notices` for every
        // operation, a permission of the `admin` role alone in release 1,
        // but the permanent delete, which is the `admin` role's itself (ADR
        // 0007 §2, ADR 0011 §6); no picker reads them.
        use crate::domain::authz::Permission;
        let declared: Vec<_> = table()
            .iter()
            .filter(|route| route.path().starts_with("/api/admin/notices"))
            .map(|route| {
                assert_eq!(route.scopes(), [SessionScope::Admin], "{}", route.path());
                (
                    route.method().clone(),
                    route.path(),
                    route.requirement(),
                    route.serves().to_vec(),
                )
            })
            .collect();
        let edit = Requirement::Permission(Permission::EditNotices);
        let expected = [
            (Method::GET, "", edit, &[AccessAction::List]),
            (Method::GET, "/{id}", edit, &[AccessAction::Show]),
            (Method::POST, "", edit, &[AccessAction::Create]),
            (Method::PUT, "/{id}", edit, &[AccessAction::Edit]),
            (Method::DELETE, "/{id}", edit, &[AccessAction::Delete]),
            (
                Method::POST,
                "/{id}/restore",
                edit,
                &[AccessAction::Restore],
            ),
            (
                Method::POST,
                "/{id}/purge",
                Requirement::AdminRole,
                &[AccessAction::Purge],
            ),
            (Method::POST, "/delete", edit, &[AccessAction::Delete]),
            (Method::POST, "/restore", edit, &[AccessAction::Restore]),
            (
                Method::GET,
                "/{id}/revisions",
                edit,
                &[AccessAction::History],
            ),
            (
                Method::GET,
                "/{id}/revisions/{no}",
                edit,
                &[AccessAction::History],
            ),
            (
                Method::GET,
                "/{id}/activity",
                edit,
                &[AccessAction::History],
            ),
        ]
        .map(|(method, path, asks, actions)| {
            let served = vec![ServedAccess {
                resource: "notices",
                actions,
            }];
            (method, format!("/api/admin/notices{path}"), asks, served)
        });
        assert_eq!(declared, expected);
    }

    #[test]
    fn canteen_days_are_read_and_written_with_edit_canteens_under_their_table_name() {
        // ADR 0007 §4, ADR 0018 §4.8: `edit canteens` covers the dishes and
        // the canteen days, every route of them, the single-day form's, the
        // trash's and the history included, but the permanent delete, which
        // the `admin` role alone may (ADR 0007 §2, ADR 0011 §6). The routes
        // keep the hyphen, the access map the table's name.
        use crate::domain::authz::Permission;
        let canteens = Requirement::Permission(Permission::EditCanteens);
        let declared: Vec<_> = table()
            .iter()
            .filter(|route| route.path().starts_with("/api/admin/canteen-days"))
            .map(|route| {
                assert_eq!(route.scopes(), [SessionScope::Admin], "{}", route.path());
                (
                    route.method().clone(),
                    route.path(),
                    route.requirement(),
                    route.serves().to_vec(),
                )
            })
            .collect();
        let served = |actions: &'static [AccessAction]| {
            vec![ServedAccess {
                resource: "canteen_days",
                actions,
            }]
        };
        assert_eq!(
            declared,
            [
                (
                    Method::GET,
                    "/api/admin/canteen-days".to_owned(),
                    canteens,
                    served(&[AccessAction::List]),
                ),
                (
                    Method::GET,
                    "/api/admin/canteen-days/{id}".to_owned(),
                    canteens,
                    served(&[AccessAction::Show]),
                ),
                (
                    Method::POST,
                    "/api/admin/canteen-days".to_owned(),
                    canteens,
                    served(&[AccessAction::Create]),
                ),
                (
                    Method::PUT,
                    "/api/admin/canteen-days/{id}".to_owned(),
                    canteens,
                    served(&[AccessAction::Edit]),
                ),
                (
                    Method::DELETE,
                    "/api/admin/canteen-days/{id}".to_owned(),
                    canteens,
                    served(&[AccessAction::Delete]),
                ),
                (
                    Method::POST,
                    "/api/admin/canteen-days/{id}/restore".to_owned(),
                    canteens,
                    served(&[AccessAction::Restore]),
                ),
                (
                    Method::POST,
                    "/api/admin/canteen-days/{id}/purge".to_owned(),
                    Requirement::AdminRole,
                    served(&[AccessAction::Purge]),
                ),
                (
                    Method::POST,
                    "/api/admin/canteen-days/delete".to_owned(),
                    canteens,
                    served(&[AccessAction::Delete]),
                ),
                (
                    Method::POST,
                    "/api/admin/canteen-days/restore".to_owned(),
                    canteens,
                    served(&[AccessAction::Restore]),
                ),
                (
                    Method::GET,
                    "/api/admin/canteen-days/{id}/revisions".to_owned(),
                    canteens,
                    served(&[AccessAction::History]),
                ),
                (
                    Method::GET,
                    "/api/admin/canteen-days/{id}/revisions/{no}".to_owned(),
                    canteens,
                    served(&[AccessAction::History]),
                ),
                (
                    Method::GET,
                    "/api/admin/canteen-days/{id}/activity".to_owned(),
                    canteens,
                    served(&[AccessAction::History]),
                ),
            ]
        );
    }

    #[test]
    fn the_canteen_week_view_and_its_save_are_edit_canteens_under_its_screen_name() {
        // ADR 0018 §4.8: `edit canteens` covers the week editor, its reads
        // and its save included. The routes keep the hyphen; the access map
        // names the screen, `canteen_weeks`, whose `list` opens it from the
        // sidebar and whose `edit` saves a week (§4.4).
        use crate::domain::authz::Permission;
        let canteens = Requirement::Permission(Permission::EditCanteens);
        let declared: Vec<_> = table()
            .iter()
            .filter(|route| route.path().starts_with("/api/admin/canteen-weeks"))
            .map(|route| {
                assert_eq!(route.scopes(), [SessionScope::Admin], "{}", route.path());
                (
                    route.method().clone(),
                    route.path(),
                    route.requirement(),
                    route.serves().to_vec(),
                )
            })
            .collect();
        let read = vec![ServedAccess {
            resource: "canteen_weeks",
            actions: &[AccessAction::List],
        }];
        let save = vec![ServedAccess {
            resource: "canteen_weeks",
            actions: &[AccessAction::Edit],
        }];
        assert_eq!(
            declared,
            [
                (
                    Method::GET,
                    "/api/admin/canteen-weeks/defaults".to_owned(),
                    canteens,
                    read.clone(),
                ),
                (
                    Method::GET,
                    "/api/admin/canteen-weeks/{iso_year}/{iso_week}".to_owned(),
                    canteens,
                    read,
                ),
                (
                    Method::PUT,
                    "/api/admin/canteen-weeks/{iso_year}/{iso_week}".to_owned(),
                    canteens,
                    save,
                ),
            ]
        );
    }

    #[test]
    fn menu_items_are_read_and_written_with_edit_menu_under_their_table_name() {
        // ADR 0018 §3.3: "Every menu operation requires `edit menu`", but the
        // permanent delete, which is the `admin` role's (ADR 0007 §2, ADR
        // 0011 §6). The routes keep the hyphen, the access map the table's
        // name.
        use crate::domain::authz::Permission;
        let menu = Requirement::Permission(Permission::EditMenu);
        // The row each route serves: `menu_items` with the one action.
        let serves = |actions: &'static [AccessAction]| {
            vec![ServedAccess {
                resource: "menu_items",
                actions,
            }]
        };
        let declared: Vec<_> = table()
            .iter()
            .filter(|route| route.path().starts_with("/api/admin/menu-items"))
            .map(|route| {
                assert_eq!(route.scopes(), [SessionScope::Admin], "{}", route.path());
                (
                    route.method().clone(),
                    route.path(),
                    route.requirement(),
                    route.serves().to_vec(),
                )
            })
            .collect();
        let expected = [
            (Method::GET, "", serves(&[AccessAction::List])),
            // The tree is the list read whole (ADR 0018 §3.4).
            (Method::GET, "/tree", serves(&[AccessAction::List])),
            (Method::GET, "/{id}", serves(&[AccessAction::Show])),
            (Method::POST, "", serves(&[AccessAction::Create])),
            (Method::PUT, "/{id}", serves(&[AccessAction::Edit])),
            // A move is an edit of the tree (ADR 0018 §3.3, §3.4).
            (Method::POST, "/{id}/move", serves(&[AccessAction::Edit])),
            (Method::DELETE, "/{id}", serves(&[AccessAction::Delete])),
            (
                Method::POST,
                "/{id}/restore",
                serves(&[AccessAction::Restore]),
            ),
            (Method::POST, "/{id}/purge", serves(&[AccessAction::Purge])),
            (Method::POST, "/delete", serves(&[AccessAction::Delete])),
            (Method::POST, "/restore", serves(&[AccessAction::Restore])),
            (
                Method::GET,
                "/{id}/revisions",
                serves(&[AccessAction::History]),
            ),
            (
                Method::GET,
                "/{id}/revisions/{no}",
                serves(&[AccessAction::History]),
            ),
            (
                Method::GET,
                "/{id}/activity",
                serves(&[AccessAction::History]),
            ),
        ]
        .map(|(method, below, served)| {
            let asks = if below == "/{id}/purge" {
                Requirement::AdminRole
            } else {
                menu
            };
            (
                method,
                format!("/api/admin/menu-items{below}"),
                asks,
                served,
            )
        });
        assert_eq!(declared, expected);
    }

    #[test]
    fn dishes_are_read_written_and_trashed_with_edit_canteens_and_purged_by_admins() {
        // ADR 0007 §4: `edit canteens` covers the dishes and the canteen
        // days, every route of them but the permanent delete, which asks for
        // the `admin` role (ADR 0007 §2, ADR 0011 §6).
        use crate::domain::authz::Permission;
        use AccessAction::{Create, Delete, Edit, History, List, Purge, Restore, Show};
        let canteens = Requirement::Permission(Permission::EditCanteens);
        let declared: Vec<_> = table()
            .iter()
            .filter(|route| route.path().starts_with("/api/admin/dishes"))
            .map(|route| {
                assert_eq!(route.scopes(), [SessionScope::Admin], "{}", route.path());
                (
                    route.method().clone(),
                    route.path(),
                    route.requirement(),
                    route.serves().to_vec(),
                )
            })
            .collect();
        let served = |actions: &'static [AccessAction]| {
            vec![ServedAccess {
                resource: "dishes",
                actions,
            }]
        };
        // The dish picker serves the canteen day form, a create and an edit
        // (ADR 0018 §4.3, §4.5); its inline create also creates a dish.
        let day_form = vec![ServedAccess {
            resource: "canteen_days",
            actions: &[Create, Edit],
        }];
        let expected = [
            (Method::GET, "", canteens, served(&[List])),
            (Method::GET, "/{id}", canteens, served(&[Show])),
            (Method::POST, "", canteens, served(&[Create])),
            (Method::PUT, "/{id}", canteens, served(&[Edit])),
            (Method::GET, "/picker", canteens, day_form.clone()),
            (
                Method::POST,
                "/picker",
                canteens,
                [served(&[Create]), day_form].concat(),
            ),
            (Method::DELETE, "/{id}", canteens, served(&[Delete])),
            (Method::POST, "/{id}/restore", canteens, served(&[Restore])),
            (
                Method::POST,
                "/{id}/purge",
                Requirement::AdminRole,
                served(&[Purge]),
            ),
            (Method::POST, "/delete", canteens, served(&[Delete])),
            (Method::POST, "/restore", canteens, served(&[Restore])),
            (Method::GET, "/{id}/revisions", canteens, served(&[History])),
            (
                Method::GET,
                "/{id}/revisions/{no}",
                canteens,
                served(&[History]),
            ),
            (Method::GET, "/{id}/activity", canteens, served(&[History])),
        ]
        .map(|(method, below, requirement, served)| {
            (
                method,
                format!("/api/admin/dishes{below}"),
                requirement,
                served,
            )
        });
        assert_eq!(declared, expected);
    }

    #[test]
    fn the_site_settings_are_read_and_saved_with_edit_site_settings_and_never_deleted() {
        // ADR 0007 §4: `edit site settings` covers every route of the one
        // record, which has no create and no delete (ADR 0011 §1).
        use crate::domain::authz::Permission;
        let settings = Requirement::Permission(Permission::EditSiteSettings);
        let declared: Vec<_> = table()
            .iter()
            .filter(|route| route.path().starts_with("/api/admin/site-settings"))
            .map(|route| {
                assert_eq!(route.scopes(), [SessionScope::Admin], "{}", route.path());
                (
                    route.method().clone(),
                    route.path(),
                    route.requirement(),
                    route.serves().to_vec(),
                )
            })
            .collect();
        let served = |actions: &'static [AccessAction]| {
            vec![ServedAccess {
                resource: "site_settings",
                actions,
            }]
        };
        assert_eq!(
            declared,
            [
                (
                    Method::GET,
                    "/api/admin/site-settings".to_owned(),
                    settings,
                    served(&[AccessAction::List]),
                ),
                (
                    Method::PUT,
                    "/api/admin/site-settings".to_owned(),
                    settings,
                    served(&[AccessAction::Edit]),
                ),
                (
                    Method::GET,
                    "/api/admin/site-settings/{id}/revisions".to_owned(),
                    settings,
                    served(&[AccessAction::History]),
                ),
                (
                    Method::GET,
                    "/api/admin/site-settings/{id}/revisions/{no}".to_owned(),
                    settings,
                    served(&[AccessAction::History]),
                ),
                (
                    Method::GET,
                    "/api/admin/site-settings/{id}/activity".to_owned(),
                    settings,
                    served(&[AccessAction::History]),
                ),
            ]
        );
    }

    #[test]
    fn banners_are_read_and_written_with_edit_banners_and_purged_by_admins() {
        // ADR 0007 §4: the partner banners ask `edit banners` for every
        // operation, the move and the history included, and not `manage
        // media`, which only the form's picker asks, through the media
        // library's own routes (ADR 0007 §8); the permanent delete asks for
        // the `admin` role (ADR 0007 §2, ADR 0011 §6).
        use crate::domain::authz::Permission;
        let edit = Requirement::Permission(Permission::EditBanners);
        let declared: Vec<_> = table()
            .iter()
            .filter(|route| route.path().starts_with("/api/admin/banners"))
            .map(|route| {
                assert_eq!(route.scopes(), [SessionScope::Admin], "{}", route.path());
                let [served] = route.serves() else {
                    panic!("{} serves one row", route.path());
                };
                assert_eq!(served.resource, "banners", "{}", route.path());
                (
                    route.method().clone(),
                    route.path(),
                    route.requirement(),
                    served.actions,
                )
            })
            .collect();
        let expected = [
            (Method::GET, "", edit, &[AccessAction::List][..]),
            (Method::GET, "/{id}", edit, &[AccessAction::Show][..]),
            (Method::POST, "", edit, &[AccessAction::Create][..]),
            (Method::PUT, "/{id}", edit, &[AccessAction::Edit][..]),
            // „Fel” and „Le” go with the edit in the access map, as a menu
            // item's move does (ADR 0082).
            (Method::POST, "/{id}/move", edit, &[AccessAction::Edit][..]),
            (Method::DELETE, "/{id}", edit, &[AccessAction::Delete][..]),
            (
                Method::POST,
                "/{id}/restore",
                edit,
                &[AccessAction::Restore][..],
            ),
            (
                Method::POST,
                "/{id}/purge",
                Requirement::AdminRole,
                &[AccessAction::Purge][..],
            ),
            // The selected rows of the list (ADR 0056).
            (Method::POST, "/delete", edit, &[AccessAction::Delete][..]),
            (Method::POST, "/restore", edit, &[AccessAction::Restore][..]),
            (
                Method::GET,
                "/{id}/revisions",
                edit,
                &[AccessAction::History][..],
            ),
            (
                Method::GET,
                "/{id}/revisions/{no}",
                edit,
                &[AccessAction::History][..],
            ),
            (
                Method::GET,
                "/{id}/activity",
                edit,
                &[AccessAction::History][..],
            ),
        ]
        .map(|(method, below, asks, actions)| {
            (method, format!("/api/admin/banners{below}"), asks, actions)
        });
        assert_eq!(declared, expected);
    }

    #[test]
    fn the_builder_methods_set_what_they_name() {
        async fn probe() {}
        for (route, method) in [
            (
                AdminRoute::get("/a", Requirement::AdminRole, probe),
                Method::GET,
            ),
            (
                AdminRoute::post("/a", Requirement::AdminRole, probe),
                Method::POST,
            ),
            (
                AdminRoute::put("/a", Requirement::AdminRole, probe),
                Method::PUT,
            ),
            (
                AdminRoute::patch("/a", Requirement::AdminRole, probe),
                Method::PATCH,
            ),
            (
                AdminRoute::delete("/a", Requirement::AdminRole, probe),
                Method::DELETE,
            ),
        ] {
            assert_eq!(route.method(), &method);
            assert_eq!(route.path(), "/api/admin/a");
            assert_eq!(route.requirement(), Requirement::AdminRole);
            // A full session and a JSON body unless the route says otherwise.
            assert_eq!(route.scopes(), &[SessionScope::Admin]);
            assert_eq!(route.body(), RequestBody::Json);
            let route = route.accepting::<AdminOrPasswordChange>().upload();
            assert_eq!(
                route.scopes(),
                &[SessionScope::Admin, SessionScope::PasswordChange]
            );
            assert_eq!(route.body(), RequestBody::Upload);
            let shown = format!("{route:?}");
            assert!(shown.contains(r#"path: "/api/admin/a""#), "{shown}");
            assert!(shown.contains("requirement: AdminRole"), "{shown}");
        }
    }

    #[test]
    fn build_mounts_every_route_of_the_table_under_the_prefix() {
        async fn probe() {}
        let routes = build(vec![
            AdminRoute::get("/x", Requirement::AnyActiveUser, probe),
            AdminRoute::post(
                "/x",
                Requirement::Permission(crate::domain::authz::Permission::EditLabels),
                probe,
            ),
            AdminRoute::post("/y/{id}", Requirement::Public, probe).upload(),
        ]);
        assert_eq!(routes.prefix.as_deref(), Some(ADMIN_API_PREFIX));
        let mounted: Vec<(String, Vec<Method>)> = routes
            .handlers
            .iter()
            .map(|handler| (handler.uri.clone(), handler.actions.clone()))
            .collect();
        // The JSON group first, then the uploads; each with the method that
        // Loco reads back from the method router.
        assert_eq!(
            mounted,
            [
                ("/x".to_owned(), vec![Method::GET]),
                ("/x".to_owned(), vec![Method::POST]),
                ("/y/{id}".to_owned(), vec![Method::POST]),
            ]
        );
    }

    // The access table against the route table (ADR 0007 §4, §7).

    use std::collections::BTreeSet;

    use crate::domain::authz::{
        AccountGrants, ActionRule, Permission, RESOURCE_ACCESS, ResourceAccess, Role,
    };

    /// The accounts the access check tries: every set of roles, each with
    /// no extra grant, with every single grant and with every pair of
    /// grants. That finds a stricter route for every rule of at most two
    /// permissions, which is every rule ADR 0007 §4 reads; the weakest
    /// account of each rule ([`weakest_account`]) covers longer ones.
    fn probe_accounts() -> Vec<AccountGrants> {
        let mut grant_sets: Vec<BTreeSet<Permission>> = vec![BTreeSet::new()];
        for (index, first) in Permission::ALL.iter().enumerate() {
            grant_sets.push(BTreeSet::from([*first]));
            for second in &Permission::ALL[index + 1..] {
                grant_sets.push(BTreeSet::from([*first, *second]));
            }
        }
        let mut accounts = Vec::new();
        for mask in 0..(1_u32 << Role::ALL.len()) {
            let roles: BTreeSet<Role> = Role::ALL
                .iter()
                .enumerate()
                .filter(|(bit, _)| mask & (1 << bit) != 0)
                .map(|(_, role)| *role)
                .collect();
            for extra in &grant_sets {
                accounts.push(AccountGrants {
                    roles: roles.clone(),
                    extra: extra.clone(),
                });
            }
        }
        accounts
    }

    /// The accounts that hold exactly what `rule` names: its permissions as
    /// extra grants, one permission of each "or" list
    /// ([`Requirement::AnyPermission`], one account per choice), every
    /// permission of an [`Requirement::AllPermissions`] list, and the
    /// `admin` role when the rule asks for it. An empty list, which no
    /// account meets, leaves no account.
    fn weakest_accounts(rule: &ActionRule) -> Vec<AccountGrants> {
        let mut accounts = vec![AccountGrants {
            roles: if rule.requires.contains(&Requirement::AdminRole) {
                BTreeSet::from([Role::Admin])
            } else {
                BTreeSet::new()
            },
            extra: BTreeSet::new(),
        }];
        for requirement in rule.requires {
            match requirement {
                Requirement::Permission(permission) => {
                    for account in &mut accounts {
                        account.extra.insert(*permission);
                    }
                }
                Requirement::AnyPermission(permissions) => {
                    accounts = accounts
                        .into_iter()
                        .flat_map(|account| {
                            permissions.iter().map(move |permission| {
                                let mut chosen = account.clone();
                                chosen.extra.insert(*permission);
                                chosen
                            })
                        })
                        .collect();
                }
                Requirement::AllPermissions([]) => accounts.clear(),
                Requirement::AllPermissions(permissions) => {
                    for account in &mut accounts {
                        account.extra.extend(*permissions);
                    }
                }
                Requirement::Public | Requirement::AnyActiveUser | Requirement::AdminRole => {}
            }
        }
        accounts
    }

    /// What is wrong between the access table `access` and the route table
    /// `routes`, one line per defect; empty when they agree.
    ///
    /// - `access`: the access rows; `RESOURCE_ACCESS`, or a probe table.
    /// - `routes`: the admin routes; [`table`], or probe routes.
    ///
    /// Only one direction of the requirements is checked: a row may offer
    /// an action to fewer accounts than its routes let in (a picker that
    /// another permission may read, ADR 0007 §4), never to more.
    fn access_route_problems(access: &[ResourceAccess], routes: &[AdminRoute]) -> Vec<String> {
        let accounts = probe_accounts();
        let mut problems = Vec::new();
        for route in routes {
            let at = format!("{} {}", route.method(), route.path());
            for served in route.serves() {
                let resource = served.resource;
                if served.actions.is_empty() {
                    problems.push(format!("{at}: serves no action of {resource:?}"));
                }
                for action in served.actions {
                    let Some(rule) = access
                        .iter()
                        .filter(|row| row.resource == resource)
                        .flat_map(|row| row.rules)
                        .find(|rule| rule.action == *action)
                    else {
                        problems.push(format!(
                            "{at}: serves {resource:?}/{action}, which no row of the access \
                             table offers"
                        ));
                        continue;
                    };
                    let requirement = route.requirement();
                    if let Some(account) = accounts
                        .iter()
                        .cloned()
                        .chain(weakest_accounts(rule))
                        .find(|account| rule.is_met_by(account) && !requirement.is_met_by(account))
                    {
                        problems.push(format!(
                            "{resource:?}/{action}: the access map offers it to {account:?}, but \
                             {at}, which serves it, asks for {requirement}"
                        ));
                    }
                }
            }
        }
        for row in access {
            for rule in row.rules {
                let served = routes.iter().any(|route| {
                    route.serves().iter().any(|served| {
                        served.resource == row.resource && served.actions.contains(&rule.action)
                    })
                });
                if !served {
                    problems.push(format!(
                        "{:?}/{}: no route of the admin route table serves it; mark the route \
                         the admin calls for it with .serving({:?}, &[...])",
                        row.resource, rule.action, row.resource
                    ));
                }
            }
        }
        problems
    }

    #[test]
    fn every_access_row_agrees_with_the_routes_it_stands_for() {
        assert_eq!(
            access_route_problems(RESOURCE_ACCESS, &table()),
            Vec::<String>::new()
        );
    }

    const EDIT_POSTS: Requirement = Requirement::Permission(Permission::EditPosts);
    const PUBLISH_POSTS: Requirement = Requirement::Permission(Permission::PublishPosts);
    const EDIT_LABELS: Requirement = Requirement::Permission(Permission::EditLabels);

    /// A probe access table: invented names that no resource slice owns.
    const PROBE_ACCESS: &[ResourceAccess] = &[
        ResourceAccess {
            resource: "probe-posts",
            rules: &[
                ActionRule::new(AccessAction::List, &[EDIT_POSTS]),
                ActionRule::new(AccessAction::Publish, &[EDIT_POSTS, PUBLISH_POSTS]),
                ActionRule::new(AccessAction::Purge, &[Requirement::AdminRole]),
            ],
        },
        ResourceAccess {
            resource: "probe-labels",
            rules: &[ActionRule::new(AccessAction::List, &[EDIT_LABELS])],
        },
    ];

    /// Probe routes that serve every action of [`PROBE_ACCESS`] with the
    /// requirements its rules ask for, the labels' list for `edit posts`
    /// too, as a stand-in for a requirement that also lets the picker in.
    fn agreeing_routes() -> Vec<AdminRoute> {
        async fn probe() {}
        vec![
            AdminRoute::get("/probe-posts", EDIT_POSTS, probe)
                .serving("probe-posts", &[AccessAction::List]),
            AdminRoute::post("/probe-posts/{id}/publish", PUBLISH_POSTS, probe)
                .serving("probe-posts", &[AccessAction::Publish]),
            AdminRoute::delete("/probe-posts/{id}/purge", Requirement::AdminRole, probe)
                .serving("probe-posts", &[AccessAction::Purge]),
            AdminRoute::get("/probe-labels", Requirement::AnyActiveUser, probe)
                .serving("probe-labels", &[AccessAction::List]),
            // A route that no row describes needs no mark.
            AdminRoute::get("/probe-other", Requirement::AdminRole, probe),
        ]
    }

    #[test]
    fn the_access_check_accepts_routes_that_let_in_at_least_the_row_s_accounts() {
        assert_eq!(
            access_route_problems(PROBE_ACCESS, &agreeing_routes()),
            Vec::<String>::new()
        );
        // Nothing to check on either side.
        assert_eq!(access_route_problems(&[], &[]), Vec::<String>::new());
    }

    #[test]
    fn the_access_check_names_every_disagreement() {
        async fn probe() {}
        let cases: [(Vec<AdminRoute>, &str); 5] = [
            // The purge route is gone: the map would offer an action that
            // no route serves.
            (
                agreeing_routes()
                    .into_iter()
                    .filter(|route| !route.path().ends_with("/purge"))
                    .collect(),
                r#""probe-posts"/purge: no route of the admin route table serves it"#,
            ),
            // A route claims an action the row does not offer.
            (
                vec![
                    AdminRoute::delete("/probe-posts/{id}", EDIT_POSTS, probe)
                        .serving("probe-posts", &[AccessAction::Delete]),
                ],
                r#"DELETE /api/admin/probe-posts/{id}: serves "probe-posts"/delete, which no row"#,
            ),
            // A route claims a resource without a row.
            (
                vec![
                    AdminRoute::get("/probe-none", EDIT_POSTS, probe)
                        .serving("probe-none", &[AccessAction::List]),
                ],
                r#"serves "probe-none"/list, which no row"#,
            ),
            // A mark without an action.
            (
                vec![
                    AdminRoute::get("/probe-posts", EDIT_POSTS, probe).serving("probe-posts", &[]),
                ],
                r#"GET /api/admin/probe-posts: serves no action of "probe-posts""#,
            ),
            // The list route asks for more than the row: a writer would see
            // the entry and get 403.
            (
                vec![
                    AdminRoute::get("/probe-posts", Requirement::AdminRole, probe)
                        .serving("probe-posts", &[AccessAction::List]),
                ],
                r#""probe-posts"/list: the access map offers it to"#,
            ),
        ];
        for (routes, expected) in cases {
            let problems = access_route_problems(PROBE_ACCESS, &routes);
            assert!(
                problems.iter().any(|problem| problem.contains(expected)),
                "{expected}: {problems:?}"
            );
        }
        // Publishing asks for two permissions; a route that wants a third
        // is found too (a supervisor holds both and not `edit users`).
        let stricter_publish = vec![
            AdminRoute::post(
                "/probe-posts/{id}/publish",
                Requirement::Permission(Permission::EditUsers),
                probe,
            )
            .serving("probe-posts", &[AccessAction::Publish]),
        ];
        assert!(
            access_route_problems(PROBE_ACCESS, &stricter_publish)
                .iter()
                .any(|problem| problem.contains(r#""probe-posts"/publish: the access map offers"#)),
        );
    }

    #[test]
    fn the_weakest_account_finds_a_stricter_route_behind_a_long_rule() {
        async fn probe() {}
        // Four permissions that only the admin role holds together, so no
        // account of the matrix but an admin meets the rule, and the admin
        // role meets every permission route as well. Only the account with
        // exactly the four as grants shows the route's `edit notices`.
        const LONG: &[ResourceAccess] = &[ResourceAccess {
            resource: "probe-long",
            rules: &[ActionRule::new(
                AccessAction::List,
                &[
                    Requirement::Permission(Permission::EditUsers),
                    Requirement::Permission(Permission::ViewLogs),
                    Requirement::Permission(Permission::EditPages),
                    Requirement::Permission(Permission::EditMenu),
                ],
            )],
        }];
        let routes = vec![
            AdminRoute::get(
                "/probe-long",
                Requirement::Permission(Permission::EditNotices),
                probe,
            )
            .serving("probe-long", &[AccessAction::List]),
        ];
        let rule = &LONG[0].rules[0];
        assert!(
            probe_accounts()
                .iter()
                .all(|account| !rule.is_met_by(account)
                    || routes[0].requirement().is_met_by(account)),
            "the matrix alone would miss it"
        );
        let problems = access_route_problems(LONG, &routes);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("asks for the permission \"edit notices\""));
    }

    #[test]
    fn serving_records_the_resource_and_actions_in_order() {
        async fn probe() {}
        let route = AdminRoute::get("/probe", EDIT_POSTS, probe);
        assert_eq!(route.serves(), &[] as &[ServedAccess]);
        let route = route
            .serving("probe-a", &[AccessAction::List, AccessAction::Show])
            .serving("probe-b", &[AccessAction::History]);
        assert_eq!(
            route.serves(),
            &[
                ServedAccess {
                    resource: "probe-a",
                    actions: &[AccessAction::List, AccessAction::Show],
                },
                ServedAccess {
                    resource: "probe-b",
                    actions: &[AccessAction::History],
                },
            ]
        );
        let shown = format!("{route:?}");
        assert!(shown.contains(r#"resource: "probe-a""#), "{shown}");
        // The mark leaves the guard's facts alone.
        assert_eq!(route.requirement(), EDIT_POSTS);
        assert_eq!(route.scopes(), &[SessionScope::Admin]);
    }

    #[test]
    fn the_probe_accounts_hold_every_role_set_with_up_to_two_grants() {
        let accounts = probe_accounts();
        // 16 role sets, each with no grant, 16 single grants and 120 pairs.
        assert_eq!(accounts.len(), 16 * (1 + 16 + 120));
        assert!(accounts.contains(&AccountGrants::default()));
        assert!(accounts.iter().any(|account| account.roles.len() == 4
            && account.extra == BTreeSet::from([Permission::EditPosts, Permission::EditDiaktoll])));
        let weakest = weakest_accounts(&ActionRule::new(
            AccessAction::Purge,
            &[
                Requirement::AdminRole,
                EDIT_POSTS,
                Requirement::AnyActiveUser,
            ],
        ));
        assert_eq!(weakest.len(), 1);
        assert_eq!(weakest[0].roles, BTreeSet::from([Role::Admin]));
        assert_eq!(weakest[0].extra, BTreeSet::from([Permission::EditPosts]));
        // An "or" gives one account per choice, each with the other
        // requirements too; an empty one gives none.
        let choices = weakest_accounts(&ActionRule::new(
            AccessAction::List,
            &[
                Requirement::AnyPermission(&[Permission::EditLabels, Permission::EditPosts]),
                Requirement::Permission(Permission::ManageMedia),
            ],
        ));
        assert_eq!(
            choices
                .iter()
                .map(|account| account.extra.clone())
                .collect::<Vec<_>>(),
            [
                BTreeSet::from([Permission::EditLabels, Permission::ManageMedia]),
                BTreeSet::from([Permission::EditPosts, Permission::ManageMedia]),
            ]
        );
        // A list of which all are needed gives one account with all of them.
        let both = weakest_accounts(&ActionRule::new(
            AccessAction::List,
            &[Requirement::AllPermissions(&[
                Permission::EditPosts,
                Permission::ManageMedia,
            ])],
        ));
        assert_eq!(both.len(), 1);
        assert_eq!(
            both[0].extra,
            BTreeSet::from([Permission::EditPosts, Permission::ManageMedia])
        );
        for nobody in [
            &[Requirement::AnyPermission(&[])],
            &[Requirement::AllPermissions(&[])],
        ] {
            assert_eq!(
                weakest_accounts(&ActionRule::new(AccessAction::List, nobody)),
                Vec::<AccountGrants>::new()
            );
        }
    }

    #[test]
    fn the_access_check_finds_a_picker_route_that_lets_in_fewer_than_its_row() {
        async fn probe() {}
        // The row offers the list to either permission; a route that asks
        // for one of them alone would answer the other one's sidebar entry
        // `403`.
        const EITHER: &[ResourceAccess] = &[ResourceAccess {
            resource: "probe-either",
            rules: &[ActionRule::new(
                AccessAction::List,
                &[Requirement::AnyPermission(&[
                    Permission::EditLabels,
                    Permission::EditPosts,
                ])],
            )],
        }];
        let narrower = vec![
            AdminRoute::get("/probe-either", EDIT_LABELS, probe)
                .serving("probe-either", &[AccessAction::List]),
        ];
        let problems = access_route_problems(EITHER, &narrower);
        assert!(
            problems
                .iter()
                .any(|problem| problem.contains(r#""probe-either"/list: the access map offers"#)),
            "{problems:?}"
        );
        // A route with the same "or", or a wider one, agrees.
        for requirement in [
            Requirement::AnyPermission(&[Permission::EditPosts, Permission::EditLabels]),
            Requirement::AnyActiveUser,
        ] {
            let routes = vec![
                AdminRoute::get("/probe-either", requirement, probe)
                    .serving("probe-either", &[AccessAction::List]),
            ];
            assert_eq!(
                access_route_problems(EITHER, &routes),
                Vec::<String>::new(),
                "{requirement}"
            );
        }
    }
}
