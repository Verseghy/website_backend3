//! The menu items of the „Információk menü”, „menüpontok”, in the admin API
//! (parity MENU-01, MENU-02, MENU-03; ADR 0018 §3): the list,
//! `GET /api/admin/menu-items`, the whole tree,
//! `GET /api/admin/menu-items/tree`, one item,
//! `GET /api/admin/menu-items/{id}`, and the two writes of an item,
//! `POST /api/admin/menu-items` (create) and
//! `PUT /api/admin/menu-items/{id}` (edit), its move,
//! `POST /api/admin/menu-items/{id}/move`, and its trash (ADR 0011 §3, §6):
//! `DELETE /api/admin/menu-items/{id}`, `POST .../{id}/restore` and
//! `POST .../{id}/purge`, with the bulk delete and its undo,
//! `POST /api/admin/menu-items/delete` and `.../restore`
//! (`super::trash::delete_ids`, ADR 0056), and the global trash
//! ([`MenuItemTrash`]). An item's history, its
//! revisions and activity entries, is served by the generic handlers of
//! `super::history` under `/api/admin/menu-items/{id}/revisions` and
//! `.../activity` ([`HISTORY`], recipe 14 of the project skill), for the
//! „Előzmények” panel of the edit page (ADR 0011 §8).
//!
//! The reads follow the shared admin list contract (recipe 11 of the project
//! skill): the query is checked against [`crate::domain::menu::LIST`], and a
//! refused one is a `422` envelope that names the parameter. By default the
//! newest item comes first; `q` searches the names, the links, the linked
//! pages' titles and the menücsoportok's names, `parent_id` lists the items
//! of one menücsoport and `top_level` the items without a parent. An item in
//! the trash is listed only with `trashed=true`, and never read by the
//! record route.
//!
//! The tree route answers every live item at once, for the tree of the
//! „Információk menü” screen (ADR 0018 §3.4): one query, the top level first,
//! then each parent's items in their `position` order, as `{data, total}`
//! with the list's item. It is a whole list (recipe 11, "Fixed lists"): it
//! takes no query parameter, and one that is sent is a `422 unknown_filter`
//! that names it.
//!
//! The writes follow the shared write contract (recipe 12), in this order:
//!
//! 1. the body is a [`MenuItemCreateRequest`] or, for an edit, a
//!    [`MenuItemEditRequest`], which has no `parent_id`, or
//!    `422 invalid_body` (parity SHR-10, `crate::dtos::admin::write`); an
//!    edit's also states the version that the form read and may have
//!    `revert_of`, the revision that the form was loaded from
//!    ([`UpdateRequest`], ADR 0064, ADR 0011 §4);
//! 2. its fields pass [`MenuItemInput::check`], trimmed (SHR-09), within
//!    every column limit and with the one target that the kind asks for, or
//!    the first refused field is a `422` on that field
//!    ([`menu_item_input_envelope`]);
//! 3. the model checks the records that the save names, the page of a
//!    `page_link` (`422 field_unavailable_record` on `page_id` for one that
//!    is missing or in the trash; a hidden one is allowed and flagged as
//!    `page_hidden`) and the parent of a create
//!    ([`menu_parent_envelope`]), and writes the row, its revision and its
//!    activity entry in one transaction (ADR 0011 §7), with the signed-in
//!    account as the actor; a create appends the item last among its
//!    siblings, an edit never moves it (ADR 0018 §3.3); an edit of an item
//!    that is missing or in the trash is `404 not_found`, one based on a
//!    version that changed meanwhile `409 record_changed`, and a
//!    `revert_of` that names no revision of the item `422 invalid_revert_of`;
//! 4. the answer is the saved item, as the record route sends it: `201` for
//!    a create, `200` for an edit.
//!
//! The move ([`move_item`], ADR 0018 §3.3) reads a [`MenuItemMoveRequest`],
//! `{parentId, index}`, or `422 invalid_body`; an item that is missing or in
//! the trash is `404 not_found`. A `parentId` other than the item's own
//! parent takes the item there with the items under it, unless the menu
//! refuses the parent (ADR 0018 §3.2), each a `422` on `parentId`: a parent
//! that is missing or in the trash `field_unavailable_record`, the item or
//! one of the items under it `menu.cycle`, and a parent under which they
//! would be deeper than the menu's two levels `menu.max_depth`. The model
//! renumbers the lists that the move touches under its locks (ADR 0080 §1
//! among siblings, ADR 0090 §1 to another parent) and writes the `reorder`
//! entry in one transaction, without a revision (ADR 0080 §2, ADR 0090 §2;
//! a move to another parent names the old and the new parent in it), and
//! the answer is the whole tree as the tree route sends it, read in that
//! transaction: the tree screen replaces what it showed with it (ADR 0018
//! §3.4, "Server is authoritative").
//!
//! The trash (parity MENU-01; ADR 0011 §3, §6, ADR 0018 §3.3) follows the
//! shared convention (recipe 13 of the project skill): a delete and a
//! restore answer the item, `200`, and a purge `204`; an item on the other
//! side of the trash is `404 not_found`. A delete is refused while live
//! items are under the item (`409 menu.has_children`) and closes the gap
//! that it leaves in its list; a restore brings the item back last among the
//! live items of the parent that it kept, and is refused while that parent
//! is in the trash (`409 menu.restore_parent_trashed`), while that parent
//! has moved under another item (`409 menu.restore_max_depth`), or while
//! the page that it links is in the trash (`409 menu.restore_page_trashed`);
//! a purge is refused while any item, one in the trash included, is under
//! it (`409 menu.has_any_children`). Each step runs in a transaction of its
//! own under the menu's table lock (`models::menu_items`, "The trash").
//!
//! Who may call them: an account with `edit menu`, every route ([`READ`],
//! [`WRITE`], [`HISTORY`]; ADR 0018 §3.3: "Every menu operation requires
//! `edit menu`"), but the purge, which asks for the `admin` role
//! ([`PURGE`], ADR 0011 §6). The admin route table checks that before any
//! handler runs, so a refused account's body is never read. The form's page
//! picker reads the pages list, which `edit menu` may read for that reason
//! (`super::pages::READ`).
//!
//! The record routes read their id as text and answer `404 not_found` for
//! one that cannot name an item (the public API's id rule,
//! `crate::domain::v1_params::id`), never axum's plain-text `400`; an edit
//! reads its id before its body.

use axum::{
    Extension, Json,
    extract::{
        RawQuery,
        rejection::{JsonRejection, PathRejection},
    },
    http::StatusCode,
};
use chrono::Utc;
use loco_rs::{controller::middleware::request_id::LocoRequestId, prelude::*};
use sea_orm::sea_query::SelectStatement;

use super::{
    envelope_response, error_response,
    history::deletion_response,
    json_rejection_response, refusal_envelope, request_id_of,
    session::AdminSession,
    trash::{StepCaller, StepOutcome, TrashedType},
};
use crate::{
    controllers::error::HandlerResult,
    domain::{
        activity::Actor,
        authz::{Permission, Requirement},
        list_query,
        menu::{self, LIST, MenuItemInput},
        v1_params,
    },
    dtos::admin::{
        error::{ErrorCode, ErrorEnvelope},
        list::{ListResponse, list_query_error_envelope},
        menu_items::{
            MenuItemCreateRequest, MenuItemEditRequest, MenuItemKind, MenuItemMoveRequest,
            MenuItemResponse, has_children_envelope, menu_item_input_envelope, menu_move_envelope,
            menu_parent_envelope, restore_refused_envelope,
        },
        write::UpdateRequest,
    },
    models::{
        global_trash::trashed_rows,
        menu_items::{
            self, MenuItemRow, children_in_the_way, refused_move, refused_parent, refused_restore,
        },
        stale_save,
    },
};

/// What the menu item reads ask of the account: `edit menu` (ADR 0007 §4,
/// ADR 0018 §3.3).
pub const READ: Requirement = Requirement::Permission(Permission::EditMenu);

/// What the menu item writes ask of the account: `edit menu` (ADR 0007 §4,
/// ADR 0018 §3.3).
pub const WRITE: Requirement = Requirement::Permission(Permission::EditMenu);

/// What a menu item's history asks of the account: `edit menu`, the
/// requirement of the list that the access map offers (ADR 0007 §4,
/// „Előzmények”). Its routes are the generic ones of `super::history`.
pub const HISTORY: Requirement = Requirement::Permission(Permission::EditMenu);

/// What the permanent delete of a menu item asks of the account: the `admin`
/// role, which no permission stands in for (ADR 0007 §2, ADR 0011 §6).
pub const PURGE: Requirement = Requirement::AdminRole;

/// The wire form of a menu item: the allow-listed columns only (ADR 0005),
/// with what the list shows of its page and its parent.
///
/// - `row`: the stored row.
///
/// # Errors
///
/// An internal error for a stored kind that is none of the three, which the
/// table's CHECK (`menu_items_kind_known`) keeps out of the column.
fn response(row: MenuItemRow) -> Result<MenuItemResponse> {
    let kind = menu::MenuItemKind::from_stored(&row.kind).ok_or_else(|| {
        Error::string(&format!(
            "menu item {} has the kind {:?}, which the menu_items_kind_known CHECK refuses",
            row.id, row.kind
        ))
    })?;
    let updated_at = row.updated_at.with_timezone(&Utc);
    Ok(MenuItemResponse {
        id: row.id,
        name: row.name,
        kind: MenuItemKind::from(kind),
        page_id: row.page_id,
        page_title: row.page_title,
        page_hidden: row.page_hidden,
        link: row.link,
        parent_id: row.parent_id,
        parent_name: row.parent_name,
        position: row.position,
        version: updated_at,
        updated_at,
        deleted: None,
    })
}

/// The id of the menu item that a record route names, or `None` when the
/// path cannot name one (the public API's id rule).
///
/// - `id`: the path's id, as text, or why axum could not read it.
fn menu_item_id(id: std::result::Result<Path<String>, PathRejection>) -> Option<i64> {
    id.ok().and_then(|Path(id)| v1_params::id(&id).ok())
}

/// `GET /api/admin/menu-items`: one page of the live menu items and their
/// total, or, with `trashed=true`, of the items in the trash, each with
/// `deleted`, when and by whom it was deleted (ADR 0011 §8).
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `raw`: the query string, still encoded: `page`, `perPage`, `sort`,
///   `order`, the `id`, `parent_id`, `top_level` and `trashed` filters and
///   the search `q` (`crate::domain::menu::LIST`).
///
/// A query that the list contract refuses answers its `422` envelope before
/// the database is asked anything. The trash asks nothing more than the
/// list: [`READ`], `edit menu`, is also what a restore asks.
///
/// # Errors
///
/// An internal error (`500`) when the database fails.
#[debug_handler]
pub async fn list(State(ctx): State<AppContext>, RawQuery(raw): RawQuery) -> HandlerResult {
    let query = match list_query::parse(&LIST, raw.as_deref()) {
        Ok(query) => query,
        Err(error) => return Ok(envelope_response(list_query_error_envelope(&error))),
    };
    if query.in_trash() {
        let page = menu_items::Model::list_trashed_page(&ctx.db, &query).await?;
        let trashed = |(row, deletion)| -> Result<MenuItemResponse> {
            Ok(MenuItemResponse {
                deleted: Some(deletion_response(deletion)),
                ..response(row)?
            })
        };
        return Ok(format::json(ListResponse {
            data: page
                .rows
                .into_iter()
                .map(trashed)
                .collect::<Result<Vec<_>>>()?,
            total: page.total,
        })?);
    }
    let page = menu_items::Model::list_live_page(&ctx.db, &query).await?;
    Ok(format::json(ListResponse {
        data: page
            .rows
            .into_iter()
            .map(response)
            .collect::<Result<Vec<_>>>()?,
        total: page.total,
    })?)
}

/// `GET /api/admin/menu-items/tree`: every live menu item, for the tree of
/// the „Információk menü” screen (ADR 0018 §3.4), the top level first, then
/// each parent's items, each in its `position` order
/// ([`menu_items::Model::live_tree`]), as `{data, total}`.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `raw`: the query string, which must be empty: the tree is answered
///   whole, so it has nothing to page, sort, filter or search.
///
/// Any query parameter answers `422 unknown_filter` on it before the
/// database is asked anything, as a fixed list's does (recipe 11, "Fixed
/// lists"), so a client that expects a filtered tree learns that it got
/// none. The path's static segment takes precedence over `{id}`, so `tree`
/// never reads as an item's id.
///
/// # Errors
///
/// An internal error (`500`) when the database fails.
#[debug_handler]
pub async fn tree(State(ctx): State<AppContext>, RawQuery(raw): RawQuery) -> HandlerResult {
    if let Err(error) = list_query::refuse_parameters(raw.as_deref()) {
        return Ok(envelope_response(list_query_error_envelope(&error)));
    }
    let rows = menu_items::Model::live_tree(&ctx.db).await?;
    Ok(format::json(ListResponse::whole(
        rows.into_iter().map(response).collect::<Result<Vec<_>>>()?,
    ))?)
}

/// `GET /api/admin/menu-items/{id}`: one live menu item.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no live item, or that cannot name one, answers
/// `404 not_found`.
///
/// # Errors
///
/// An internal error (`500`) when the database fails.
#[debug_handler]
pub async fn show(
    State(ctx): State<AppContext>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = menu_item_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    match menu_items::Model::find_live_row_by_id(&ctx.db, id).await {
        Ok(row) => Ok(format::json(response(row)?)?),
        Err(ModelError::EntityNotFound) => Ok(error_response(ErrorCode::NotFound)),
        Err(error) => Err(error.into()),
    }
}

/// The checked properties of a menu item save, from the request's members.
///
/// - `name`: the name as sent.
/// - `kind`: the kind as sent.
/// - `page_id`: the page as sent.
/// - `link`: the link as sent.
///
/// # Errors
///
/// The envelope of the first field that breaks a rule, which the handler
/// answers with [`envelope_response`].
fn checked(
    name: &str,
    kind: MenuItemKind,
    page_id: Option<i64>,
    link: Option<&str>,
) -> std::result::Result<MenuItemInput, ErrorEnvelope> {
    MenuItemInput::check(name, kind.into(), page_id, link)
        .map_err(|error| menu_item_input_envelope(&error))
}

/// The `422` envelope of a save that the model refused for what the request
/// asked: a parent that the item cannot have, or a refusal that every
/// resource shares ([`refusal_envelope`]), such as a page that is missing or
/// in the trash.
///
/// - `error`: the error of the model's write method.
///
/// `None` for every other error.
fn save_refusal_envelope(error: &ModelError) -> Option<ErrorEnvelope> {
    refused_parent(error)
        .map(menu_parent_envelope)
        .or_else(|| refusal_envelope(error))
}

/// `POST /api/admin/menu-items`: creates a menu item, last among the live
/// items of its parent, with its revision 1 and its `create` entry, and
/// answers `201 Created` with the saved item.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session; its account is the actor, the
///   item's `created_by` and `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record (a content entry holds no client address, ADR 0011 §5).
/// - `body`: the JSON body, or why axum could not read it.
///
/// The refusals, in the module documentation's order: `422 invalid_body`
/// (or `413 body_too_large`), a `422` on the first refused field, a `422`
/// on `page_id` for a page that is missing or in the trash, and a `422` on
/// `parent_id` for a parent that is missing, in the trash
/// (`field_unavailable_record`) or not at the top level (`menu.max_depth`).
/// A refused save writes nothing.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// revision or activity entry, which rolls the whole save back.
#[debug_handler]
pub async fn create(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    body: std::result::Result<Json<MenuItemCreateRequest>, JsonRejection>,
) -> HandlerResult {
    // The write contract's first two refusals, before any query: a body
    // that is not the DTO, then the first field that cannot be stored.
    let request = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let input = match checked(
        &request.name,
        request.kind,
        request.page_id,
        request.link.as_deref(),
    ) {
        Ok(input) => input,
        Err(refusal) => return Ok(envelope_response(refusal)),
    };
    let actor = Actor::User(session.user.id);
    // A failed write drops `txn`, which rolls the row, the revision and the
    // entry back together (ADR 0011 §7). `READ COMMITTED`, whatever the
    // server's default: the page's `FOR SHARE` may wait for a step of the
    // page's trash (`menu_items::begin_write`).
    let txn = menu_items::begin_write(&ctx.db).await?;
    let saved = async {
        let item = menu_items::Model::create(
            &txn,
            actor,
            &input,
            request.parent_id,
            request_id_of(request_id),
        )
        .await?;
        // Read in the save's transaction, so the answer is the saved row.
        menu_items::Model::find_live_row_by_id(&txn, item.id).await
    }
    .await;
    match saved {
        Ok(row) => {
            txn.commit().await?;
            Ok(format::render()
                .status(StatusCode::CREATED)
                .json(response(row)?)?)
        }
        Err(error) => match save_refusal_envelope(&error) {
            Some(refusal) => {
                txn.rollback().await?;
                Ok(envelope_response(refusal))
            }
            None => Err(error.into()),
        },
    }
}

/// `PUT /api/admin/menu-items/{id}`: saves the name and the target of a live
/// menu item, with its next revision and an `update` entry that lists the
/// changed fields, and answers `200` with the saved item. With `revert_of`
/// in the body, the revision and the entry are a `revert` (ADR 0011 §4). The
/// body states the version of the item that the form read (`version`, and
/// `overwrite` to save over a newer one on purpose; ADR 0064). The item
/// stays where it is in the menu (ADR 0018 §3.3).
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session; its account is the actor, the
///   item's `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record.
/// - `id`: the path's id, as text, or why axum could not read it.
/// - `body`: the JSON body, or why axum could not read it.
///
/// The refusals, in order: `404 not_found` for an id that cannot name an
/// item, `422 invalid_body` (or `413 body_too_large`), a body with
/// `parent_id` among them, a `422` on the first refused field, `404
/// not_found` for an item that is missing or in the trash, `409
/// record_changed` when the item was saved again after the version that the
/// body states, a `422` on `page_id` for a page that is missing or in the
/// trash, and `422 invalid_revert_of` for a revision that the item does not
/// have. A refused save writes nothing.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// revision or activity entry, which rolls the whole save back.
#[debug_handler]
pub async fn update(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
    body: std::result::Result<Json<UpdateRequest<MenuItemEditRequest>>, JsonRejection>,
) -> HandlerResult {
    let Some(id) = menu_item_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    // The write contract's first two refusals, before any query: a body
    // that is not the DTO, then the first field that cannot be stored.
    let UpdateRequest {
        fields: request,
        revert_of,
        based_on,
    } = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let input = match checked(
        &request.name,
        request.kind,
        request.page_id,
        request.link.as_deref(),
    ) {
        Ok(input) => input,
        Err(refusal) => return Ok(envelope_response(refusal)),
    };
    let actor = Actor::User(session.user.id);
    // `READ COMMITTED`, as a create (`menu_items::begin_write`).
    let txn = menu_items::begin_write(&ctx.db).await?;
    // The row stays locked from the version check to the commit, so no other
    // save comes in between (ADR 0064). The edit's `UPDATE` matches only a
    // live row, so an item trashed between the read and the write is a `404`
    // too.
    let saved = async {
        stale_save::lock_and_check::<menu_items::Entity>(&txn, id, based_on).await?;
        let item = menu_items::Model::find_live_by_id(&txn, id)
            .await?
            .into_active_model()
            .edit(&txn, actor, &input, revert_of, request_id_of(request_id))
            .await?;
        menu_items::Model::find_live_row_by_id(&txn, item.id).await
    }
    .await;
    let error = match saved {
        Ok(row) => {
            txn.commit().await?;
            return Ok(format::json(response(row)?)?);
        }
        Err(error) => error,
    };
    let refusal = if matches!(error, ModelError::EntityNotFound) {
        Some(ErrorEnvelope::new(ErrorCode::NotFound))
    } else {
        save_refusal_envelope(&error)
    };
    match refusal {
        Some(refusal) => {
            txn.rollback().await?;
            Ok(envelope_response(refusal))
        }
        None => Err(error.into()),
    }
}

/// `POST /api/admin/menu-items/{id}/move`: moves a live menu item, with the
/// items under it, to the index of the body among the live items of the
/// body's parent (ADR 0018 §3.3, parity MENU-03), clamped to the list,
/// renumbers each list that the move touches `0..n-1`, writes the `reorder`
/// entry, and answers `200` with the whole tree as the tree route sends it,
/// read in the move's transaction, so the answer shows the move.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session; its account is the actor.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
/// - `body`: the JSON body, or why axum could not read it.
///
/// The refusals, in order: `404 not_found` for an id that cannot name an
/// item, `422 invalid_body` (or `413 body_too_large`), `404 not_found` for an
/// item that is missing or in the trash, and a `422` on `parentId` for a
/// parent that the menu refuses: `field_unavailable_record`, `menu.cycle`
/// or `menu.max_depth`. A refused move writes nothing. The body states no
/// version: a move changes no property of an item, moves no version and is
/// none of the writes that state one (ADR 0080 §2, ADR 0064 §2).
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// activity entry, which rolls the whole move back.
#[debug_handler]
pub async fn move_item(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
    body: std::result::Result<Json<MenuItemMoveRequest>, JsonRejection>,
) -> HandlerResult {
    let Some(id) = menu_item_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let request = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let actor = Actor::User(session.user.id);
    // A failed move drops `txn`, which rolls the positions and the entry
    // back together.
    let txn = menu_items::begin_move(&ctx.db).await?;
    let moved = async {
        menu_items::ActiveModel {
            id: ActiveValue::Set(id),
            ..Default::default()
        }
        .move_to(
            &txn,
            actor,
            request.parent_id,
            request.index,
            request_id_of(request_id),
        )
        .await?;
        menu_items::Model::live_tree(&txn).await
    }
    .await;
    let error = match moved {
        Ok(rows) => {
            // The answer is built before the commit: a row that cannot be
            // sent rolls the move back instead of answering `500` after it.
            let tree = rows.into_iter().map(response).collect::<Result<Vec<_>>>()?;
            txn.commit().await?;
            return Ok(format::json(ListResponse::whole(tree))?);
        }
        Err(error) => error,
    };
    let refusal = if matches!(error, ModelError::EntityNotFound) {
        Some(ErrorEnvelope::new(ErrorCode::NotFound))
    } else {
        refused_move(&error).map(menu_move_envelope)
    };
    match refusal {
        Some(refusal) => {
            txn.rollback().await?;
            Ok(envelope_response(refusal))
        }
        None => Err(error.into()),
    }
}

/// `DELETE /api/admin/menu-items/{id}`: moves a live menu item to the trash,
/// with a `delete` entry and no revision, closes its gap in its list, and
/// answers `200` with the item as the list of the trash shows it, without
/// `deleted`.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session; its account is the actor, the
///   item's `deleted_by`.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// The refusals: `404 not_found` for an id that names no live item, or that
/// cannot name one, and `409 menu.has_children` while live items are under
/// it (ADR 0018 §3.3), which names them. A refused delete writes nothing.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// activity entry, which rolls the delete back.
#[debug_handler]
pub async fn delete(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = menu_item_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match delete_menu_item(&ctx.db, actor, request_id_of(request_id), id).await? {
        Ok(item) => Ok(format::json(response(item)?)?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// `POST /api/admin/menu-items/{id}/restore`: brings a menu item back from
/// the trash under the parent that it kept, last among the live items there,
/// with a `restore` entry and no revision, and answers `200` with the item.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session; its account is the actor, the
///   item's `updated_by`.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// The refusals (ADR 0011 §3): `404 not_found` for an id that names no item
/// in the trash, or that cannot name one; `409 menu.restore_parent_trashed`
/// while its parent is in the trash and `409 menu.restore_max_depth` while
/// its parent has moved under another item, each naming the parent; and
/// `409 menu.restore_page_trashed` while the page that it links is in the
/// trash, naming the page. A refused restore writes nothing.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// activity entry, which rolls the restore back.
#[debug_handler]
pub async fn restore(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = menu_item_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match restore_menu_item(&ctx.db, actor, request_id_of(request_id), id).await? {
        Ok(item) => Ok(format::json(response(item)?)?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// `POST /api/admin/menu-items/{id}/purge`, „Végleges törlés”: deletes a menu
/// item in the trash for good, with its revisions, writes a `purge` entry,
/// and answers `204 No Content` (ADR 0011 §6). A menu item owns no file, so
/// no job follows.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session, of an account with the `admin`
///   role ([`PURGE`]); its account is the actor.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// The refusals: `404 not_found` for an id that names no item in the trash,
/// a live item's included, or that cannot name one, and
/// `409 menu.has_any_children` while any item, live or in the trash, is
/// under it, which names them. A refused purge writes nothing.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// activity entry, which rolls the purge back.
#[debug_handler]
pub async fn purge(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = menu_item_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match purge_menu_item(&ctx.db, actor, request_id_of(request_id), id).await? {
        Ok(()) => Ok(format::render().status(StatusCode::NO_CONTENT).empty()?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// The envelope of a delete or a purge that the model refused: `404
/// not_found` for an item on the other side of the trash or missing, and a
/// `409` for items under it.
///
/// - `error`: the model's error.
/// - `has_children`: the step's code for items under the item.
///
/// # Errors
///
/// `error` itself, as an internal error, when it is no refusal.
fn step_refusal(error: ModelError, has_children: ErrorCode) -> Result<ErrorEnvelope> {
    if matches!(error, ModelError::EntityNotFound) {
        return Ok(ErrorEnvelope::new(ErrorCode::NotFound));
    }
    match children_in_the_way(&error) {
        Some(children) => Ok(has_children_envelope(has_children, &children.items)),
        None => Err(error.into()),
    }
}

/// The envelope of a restore that the model refused: `404 not_found` for an
/// item that is live or missing, and a `409` for a place that the menu cannot
/// take the item back to.
///
/// - `error`: the model's error.
///
/// # Errors
///
/// `error` itself, as an internal error, when it is no refusal, one for a
/// defect of the stored menu included.
fn restore_refusal(error: ModelError) -> Result<ErrorEnvelope> {
    if matches!(error, ModelError::EntityNotFound) {
        return Ok(ErrorEnvelope::new(ErrorCode::NotFound));
    }
    let refusal = refused_restore(&error)
        .and_then(|refused| restore_refused_envelope(refused.reason, &refused.name));
    match refusal {
        Some(refusal) => Ok(refusal),
        None => Err(error.into()),
    }
}

/// The active model of a step of the trash: the item's id, the only column
/// that the steps read.
///
/// - `id`: the item's id, unchecked.
fn step_target(id: i64) -> menu_items::ActiveModel {
    menu_items::ActiveModel {
        id: ActiveValue::Set(id),
        ..Default::default()
    }
}

/// Moves one menu item to the trash in a transaction of its own, for
/// [`delete`] and for the bulk delete ([`MenuItemTrash`]): the deleted item,
/// as the list of the trash shows it, or the refusal that [`delete`]
/// documents.
///
/// - `db`: the pool.
/// - `actor`: who deletes it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the item's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn delete_menu_item(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<MenuItemRow>> {
    // `READ COMMITTED` and the menu's table lock (`menu_items::begin_write`).
    let txn = menu_items::begin_write(db).await?;
    let deleted = async {
        let item = step_target(id)
            .move_to_trash(&txn, actor, request_id)
            .await?;
        menu_items::Model::find_trashed_row_by_id(&txn, item.id).await
    }
    .await;
    match deleted {
        Ok(item) => {
            txn.commit().await?;
            Ok(Ok(item))
        }
        Err(error) => {
            let refusal = step_refusal(error, ErrorCode::MenuHasChildren)?;
            txn.rollback().await?;
            Ok(Err(refusal))
        }
    }
}

/// Restores one menu item in a transaction of its own, for [`restore`], the
/// bulk restore and the global trash ([`MenuItemTrash`]): the restored item,
/// or the refusal that [`restore`] documents.
///
/// - `db`: the pool.
/// - `actor`: who restores it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the item's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn restore_menu_item(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<MenuItemRow>> {
    let txn = menu_items::begin_write(db).await?;
    let restored = async {
        let item = step_target(id).restore(&txn, actor, request_id).await?;
        menu_items::Model::find_live_row_by_id(&txn, item.id).await
    }
    .await;
    match restored {
        Ok(item) => {
            txn.commit().await?;
            Ok(Ok(item))
        }
        Err(error) => {
            let refusal = restore_refusal(error)?;
            txn.rollback().await?;
            Ok(Err(refusal))
        }
    }
}

/// Deletes one menu item for good in a transaction of its own, for
/// [`purge`] and for the global trash ([`MenuItemTrash`]), or says why not,
/// as [`purge`] documents.
///
/// - `db`: the pool.
/// - `actor`: who deletes it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the item's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn purge_menu_item(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<()>> {
    // The purge marks this transaction as a permanent delete, so it is the
    // outermost one (`activity_log::with_permanent_delete_flag`).
    let txn = menu_items::begin_write(db).await?;
    match step_target(id).purge(&txn, actor, request_id).await {
        Ok(_) => {
            txn.commit().await?;
            Ok(Ok(()))
        }
        Err(error) => {
            let refusal = step_refusal(error, ErrorCode::MenuHasAnyChildren)?;
            txn.rollback().await?;
            Ok(Err(refusal))
        }
    }
}

/// The menu items as a type with a trash (`super::trash::REGISTRY`).
#[derive(Debug, Clone, Copy, Default)]
pub struct MenuItemTrash;

#[async_trait::async_trait]
impl TrashedType for MenuItemTrash {
    fn resource(&self) -> &'static str {
        "menu_items"
    }

    fn restore_requires(&self) -> Requirement {
        WRITE
    }

    fn rows(&self) -> ModelResult<SelectStatement> {
        trashed_rows::<menu_items::Entity>(self.resource())
    }

    async fn move_to_trash(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        let deleted = delete_menu_item(&caller.ctx.db, caller.actor(), request_id, id).await?;
        Ok(deleted.map(|_| ()))
    }

    async fn restore(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        let restored = restore_menu_item(&caller.ctx.db, caller.actor(), request_id, id).await?;
        Ok(restored.map(|_| ()))
    }

    async fn purge(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        purge_menu_item(&caller.ctx.db, caller.actor(), request_id, id).await
    }
}
