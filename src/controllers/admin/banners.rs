//! The partner banners of the home page, „partnerbannerek”, in the admin API
//! (parity NEW-02; ADR 0019 §5, ADR 0082): the list,
//! `GET /api/admin/banners`, one banner, `GET /api/admin/banners/{id}`, the
//! two writes, `POST /api/admin/banners` (create) and
//! `PUT /api/admin/banners/{id}` (edit), the move up or down the list,
//! `POST /api/admin/banners/{id}/move`, and the trash (ADR 0011 §6):
//! `DELETE /api/admin/banners/{id}`, `POST .../{id}/restore` and
//! `POST .../{id}/purge`. The bulk delete and its undo,
//! `POST /api/admin/banners/delete` and `POST /api/admin/banners/restore`
//! (ADR 0056), and the global trash take banners through the same functions
//! ([`BannerTrash`], `super::trash`). A banner's history, its revisions and
//! activity entries, is served by the generic handlers of `super::history`
//! under `/api/admin/banners/{id}/revisions` and `.../activity` ([`HISTORY`],
//! recipe 14 of the project skill), for the „Előzmények” panel of the edit
//! page (ADR 0011 §8).
//!
//! The reads follow the shared admin list contract (recipe 11 of the project
//! skill): the query is checked against [`crate::domain::banners::LIST`],
//! and a refused one is a `422` envelope that names the parameter. By
//! default the banners come in the order of the home page, by position, then
//! by id descending; `q` searches the alternative text, the link and the
//! image's path. A banner in the trash is neither listed nor read, but
//! through `trashed=true`, the list's „Lomtár” filter (ADR 0011 §8).
//!
//! The writes follow the shared write contract (recipe 12), in this order:
//!
//! 1. the body is a [`BannerRequest`], or `422 invalid_body` (parity SHR-10,
//!    `crate::dtos::admin::write`); an edit's body also states the version
//!    that the form read and may have `revert_of`, the revision that the
//!    form was loaded from ([`UpdateRequest`], ADR 0064, ADR 0011 §4);
//! 2. the fields pass [`BannerInput::check`], or the first refused field, in
//!    the order of the form, is a `422` on that field
//!    ([`field_error_envelope`]): `field_invalid_library_image` for an image
//!    that is no image path of the media library, `field_invalid_link` for a
//!    link that is neither a path of the site nor an `http(s)` address, and
//!    `field_out_of_range` for a height outside 1 to 1000 (SHR-13);
//! 3. the model writes the row, its revision and its activity entry,
//!    labelled with the alternative text, in one transaction (ADR 0011 §5,
//!    §7), with the signed-in account as the actor; a create puts the banner
//!    last; an edit of a banner that is missing or in the trash is
//!    `404 not_found`, one based on a version that changed meanwhile
//!    `409 record_changed`, and a `revert_of` that names no revision of the
//!    banner `422 invalid_revert_of`;
//! 4. the answer is the saved banner, as the record route sends it: `201`
//!    for a create, `200` for an edit.
//!
//! The save does not look the image up in the media library: the library
//! may rename or delete a file later whatever the save saw
//! (`crate::domain::banners`), and the admin's picker offers only the
//! library's images.
//!
//! **The move** reads a [`BannerMoveRequest`] and states no version: it
//! changes no field of a banner, moves no version and is none of the writes
//! that state one (ADR 0082, as ADR 0080 §2 and ADR 0064 §2 read for the
//! menu). The delete closes the deleted banner's gap and the restore puts
//! the banner last (`crate::models::banners` says how both stay safe beside
//! the moves).
//!
//! Who may call them: an account with `edit banners`
//! („Partnerbannerek szerkesztése”), every route but the purge ([`READ`],
//! [`WRITE`], [`HISTORY`]; ADR 0007 §4), the purge ([`PURGE`]) the `admin`
//! role only. The form's image picker reads the media library, which asks
//! for `manage media` of its own (ADR 0007 §4): the admin offers the picker
//! only to an account with both. The admin route table checks every
//! requirement before any handler runs, so a refused account's body is
//! never read.
//!
//! The record routes read their id as text and answer `404 not_found` for
//! one that cannot name a banner (the public API's id rule,
//! `crate::domain::v1_params::id`), never axum's plain-text `400`; an edit
//! and a move read their id before their body.

use axum::{
    Extension, Json,
    extract::{
        RawQuery,
        rejection::{JsonRejection, PathRejection},
    },
    http::StatusCode,
};
use loco_rs::{controller::middleware::request_id::LocoRequestId, prelude::*};
use sea_orm::{DatabaseConnection, sea_query::SelectStatement};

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
        banners::{BannerInput, LIST},
        library_refs::file_src,
        list_query, v1_params,
    },
    dtos::admin::{
        banners::{BannerMoveRequest, BannerRequest, BannerResponse},
        error::{ErrorCode, ErrorEnvelope},
        list::{ListResponse, list_query_error_envelope},
        write::{UpdateRequest, field_error_envelope},
    },
    models::{banners, global_trash::trashed_rows, stale_save},
};

/// What the banner reads ask of the account: `edit banners` (ADR 0007 §4).
pub const READ: Requirement = Requirement::Permission(Permission::EditBanners);

/// What the banner writes, the move, the delete and the restore ask of the
/// account: `edit banners` (ADR 0007 §4), and not `manage media`. ADR 0007
/// §4 gives the banners `edit banners` for every operation; the `manage
/// media` that ADR 0007 §8 and ADR 0019 §5 add for editing them is what the
/// form's image picker asks, through the media library's routes. So in the
/// admin an account without it may still change a banner's other fields and
/// keep its image, but is offered no image to choose, and so no way to add a
/// banner, which needs one. The maintainer confirmed this reading on
/// 2026-12-18 (research: DECISIONS R59 (D271)).
pub const WRITE: Requirement = Requirement::Permission(Permission::EditBanners);

/// What a banner's history asks of the account: `edit banners`, the
/// requirement of the list that the access map offers (ADR 0007 §4,
/// „Előzmények”). Its routes are the generic ones of `super::history`.
pub const HISTORY: Requirement = Requirement::Permission(Permission::EditBanners);

/// What the permanent delete of a banner asks of the account: the `admin`
/// role, which no permission stands in for (ADR 0007 §2, ADR 0011 §6).
pub const PURGE: Requirement = Requirement::AdminRole;

/// The wire form of a banner: the allow-listed columns only (ADR 0005),
/// with the address of its image.
///
/// - `banner`: the stored row.
fn response(banner: banners::Model) -> BannerResponse {
    BannerResponse {
        id: banner.id,
        image_src: file_src(&banner.image),
        image: banner.image,
        alt: banner.alt,
        link: banner.link,
        height: banner.height,
        visible: banner.visible,
        position: banner.position,
        version: banner.updated_at.to_utc(),
        deleted: None,
    }
}

/// The id of the banner that a record route names, or `None` when the path
/// cannot name one (the public API's id rule).
///
/// - `id`: the path's id, as text, or why axum could not read it.
fn banner_id(id: std::result::Result<Path<String>, PathRejection>) -> Option<i64> {
    id.ok().and_then(|Path(id)| v1_params::id(&id).ok())
}

/// The checked fields of a banner save, or the field envelope of the first
/// refused one.
///
/// - `request`: the body as read.
fn checked(request: &BannerRequest) -> std::result::Result<BannerInput, ErrorEnvelope> {
    BannerInput::check(
        &request.image,
        &request.alt,
        &request.link,
        request.height,
        request.visible,
    )
    .map_err(|error| field_error_envelope(&error))
}

/// `GET /api/admin/banners`: one page of the live banners, or of those in
/// the trash, and their total.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `raw`: the query string, still encoded: `page`, `perPage`, `sort`,
///   `order`, the `id` filter, the search `q` and the trash filter
///   `trashed` (`crate::domain::banners::LIST`).
///
/// A query that the list contract refuses answers its `422` envelope before
/// the database is asked anything. The list and the trash ask for the same
/// permission, so the trash needs no check of its own.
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
        let page = banners::Model::list_trashed_page(&ctx.db, &query).await?;
        let trashed = |(banner, deletion)| BannerResponse {
            deleted: Some(deletion_response(deletion)),
            ..response(banner)
        };
        return Ok(format::json(ListResponse {
            data: page.rows.into_iter().map(trashed).collect(),
            total: page.total,
        })?);
    }
    let page = banners::Model::list_live_page(&ctx.db, &query).await?;
    Ok(format::json(ListResponse {
        data: page.rows.into_iter().map(response).collect(),
        total: page.total,
    })?)
}

/// `GET /api/admin/banners/{id}`: one live banner.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no live banner, or that cannot name one, answers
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
    let Some(id) = banner_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    match banners::Model::find_live_by_id(&ctx.db, id).await {
        Ok(banner) => Ok(format::json(response(banner))?),
        Err(ModelError::EntityNotFound) => Ok(error_response(ErrorCode::NotFound)),
        Err(error) => Err(error.into()),
    }
}

/// `POST /api/admin/banners`: creates a banner, last in the list, with its
/// revision 1 and its `create` entry, and answers `201 Created` with the
/// saved banner.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session; its account is the actor, the
///   banner's `created_by` and `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record (a content entry holds no client address, ADR 0011 §5).
/// - `body`: the JSON body, or why axum could not read it.
///
/// The refusals, in the module documentation's order: `422 invalid_body`
/// (or `413 body_too_large`), then a `422` on the first refused field. A
/// refused save writes nothing.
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
    body: std::result::Result<Json<BannerRequest>, JsonRejection>,
) -> HandlerResult {
    // The write contract's first two refusals, before any query: a body
    // that is not the DTO, then the first field that cannot be stored.
    let request = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let input = match checked(&request) {
        Ok(input) => input,
        Err(refusal) => return Ok(envelope_response(refusal)),
    };
    let actor = Actor::User(session.user.id);
    // A failed write drops `txn`, which rolls the row, the revision and the
    // entry back together (ADR 0011 §7).
    let txn = ctx.db.begin().await?;
    match banners::Model::create(&txn, actor, &input, request_id_of(request_id)).await {
        Ok(banner) => {
            txn.commit().await?;
            Ok(format::render()
                .status(StatusCode::CREATED)
                .json(response(banner))?)
        }
        Err(error) => match refusal_envelope(&error) {
            Some(refusal) => {
                txn.rollback().await?;
                Ok(envelope_response(refusal))
            }
            None => Err(error.into()),
        },
    }
}

/// `PUT /api/admin/banners/{id}`: saves the five fields of a live banner,
/// with its next revision and an `update` entry that lists the changed
/// fields, and answers `200` with the saved banner, which keeps its place.
/// With `revert_of` in the body, the revision and the entry are a `revert`
/// (ADR 0011 §4). The body states the version of the banner that the form
/// read (`version`, and `overwrite` to save over a newer one on purpose;
/// ADR 0064).
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session; its account is the actor, the
///   banner's `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record.
/// - `id`: the path's id, as text, or why axum could not read it.
/// - `body`: the JSON body, or why axum could not read it.
///
/// The refusals, in order: `404 not_found` for an id that cannot name a
/// banner, `422 invalid_body` (or `413 body_too_large`), a `422` on the
/// first refused field, `404 not_found` for a banner that is missing or in
/// the trash, `409 record_changed` when the banner was saved again after
/// the version that the body states, and `422 invalid_revert_of` for a
/// revision that the banner does not have. A refused save writes nothing.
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
    body: std::result::Result<Json<UpdateRequest<BannerRequest>>, JsonRejection>,
) -> HandlerResult {
    let Some(id) = banner_id(id) else {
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
    let input = match checked(&request) {
        Ok(input) => input,
        Err(refusal) => return Ok(envelope_response(refusal)),
    };
    let actor = Actor::User(session.user.id);
    let txn = ctx.db.begin().await?;
    // The row stays locked from the version check to the commit, so no other
    // save comes in between (ADR 0064). The edit's `UPDATE` matches only a
    // live row, so a banner trashed between the read and the write is a
    // `404` too.
    let saved = async {
        stale_save::lock_and_check::<banners::Entity>(&txn, id, based_on).await?;
        banners::Model::find_live_by_id(&txn, id)
            .await?
            .into_active_model()
            .edit(&txn, actor, &input, revert_of, request_id_of(request_id))
            .await
    }
    .await;
    match saved {
        Ok(banner) => {
            txn.commit().await?;
            Ok(format::json(response(banner))?)
        }
        Err(ModelError::EntityNotFound) => {
            txn.rollback().await?;
            Ok(error_response(ErrorCode::NotFound))
        }
        Err(error) => match refusal_envelope(&error) {
            Some(refusal) => {
                txn.rollback().await?;
                Ok(envelope_response(refusal))
            }
            None => Err(error.into()),
        },
    }
}

/// `POST /api/admin/banners/{id}/move`, „Fel” and „Le”: moves a live banner
/// to the index of the body, clamped to the list, renumbers the list
/// `0..n-1`, writes the `reorder` entry, and answers `200` with the moved
/// banner (ADR 0082).
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session; its account is the actor.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
/// - `body`: the JSON body, or why axum could not read it.
///
/// The refusals, in order: `404 not_found` for an id that cannot name a
/// banner, `422 invalid_body` (or `413 body_too_large`), and `404 not_found`
/// for a banner that is missing or in the trash. A refused move writes
/// nothing, and so does a move to the banner's own place. The body states
/// no version (the module documentation says why).
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// activity entry, which rolls the whole move back.
#[debug_handler]
pub async fn move_banner(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
    body: std::result::Result<Json<BannerMoveRequest>, JsonRejection>,
) -> HandlerResult {
    let Some(id) = banner_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let request = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let actor = Actor::User(session.user.id);
    // A failed move drops `txn`, which rolls the positions and the entry
    // back together.
    let txn = banners::begin_reorder(&ctx.db).await?;
    let moved = banners::ActiveModel {
        id: ActiveValue::Set(id),
        ..Default::default()
    }
    .move_to(&txn, actor, request.index, request_id_of(request_id))
    .await;
    match moved {
        Ok(banner) => {
            txn.commit().await?;
            Ok(format::json(response(banner))?)
        }
        Err(ModelError::EntityNotFound) => {
            txn.rollback().await?;
            Ok(error_response(ErrorCode::NotFound))
        }
        Err(error) => Err(error.into()),
    }
}

/// `DELETE /api/admin/banners/{id}`: moves a live banner to the trash, with
/// a `delete` entry and no revision, closes its gap in the list, and answers
/// `200` with the banner.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session; its account is the actor, the
///   banner's `deleted_by`.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no live banner, or that cannot name one, answers
/// `404 not_found`.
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
    let Some(id) = banner_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match delete_banner(&ctx.db, actor, request_id_of(request_id), id).await? {
        Ok(banner) => Ok(format::json(response(banner))?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// `POST /api/admin/banners/{id}/restore`: brings a banner back from the
/// trash, last in the list, with a `restore` entry and no revision, and
/// answers `200` with the banner.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session; its account is the actor, the
///   banner's `updated_by`.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no banner in the trash, or that cannot name one,
/// answers `404 not_found`.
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
    let Some(id) = banner_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match restore_banner(&ctx.db, actor, request_id_of(request_id), id).await? {
        Ok(banner) => Ok(format::json(response(banner))?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// `POST /api/admin/banners/{id}/purge`, „Végleges törlés”: deletes a
/// banner in the trash for good, with its revisions, writes a `purge` entry
/// that keeps its alternative text, and answers `204 No Content` (ADR 0011
/// §6). Its image stays in the media library.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session, of an account with the `admin`
///   role ([`PURGE`]); its account is the actor.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no banner in the trash, a live banner's included, or
/// that cannot name one, answers `404 not_found`: a banner is always moved
/// to the trash first.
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
    let Some(id) = banner_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match purge_banner(&ctx.db, actor, request_id_of(request_id), id).await? {
        Ok(()) => Ok(format::render().status(StatusCode::NO_CONTENT).empty()?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// Moves one banner to the trash in a transaction of its own, for
/// [`delete`] and for the bulk delete ([`BannerTrash`]): the deleted banner,
/// or the refusal that [`delete`] documents.
///
/// - `db`: the pool.
/// - `actor`: who deletes it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the banner's id, unchecked.
///
/// The transaction is a reorder's ([`banners::begin_reorder`]), because the
/// delete renumbers the others.
///
/// # Errors
///
/// An internal error when the database fails.
async fn delete_banner(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<banners::Model>> {
    let txn = banners::begin_reorder(db).await?;
    let deleted = banners::ActiveModel {
        id: ActiveValue::Set(id),
        ..Default::default()
    }
    .move_to_trash(&txn, actor, request_id)
    .await;
    match deleted {
        Ok(banner) => {
            txn.commit().await?;
            Ok(Ok(banner))
        }
        Err(ModelError::EntityNotFound) => {
            txn.rollback().await?;
            Ok(Err(ErrorEnvelope::new(ErrorCode::NotFound)))
        }
        Err(error) => Err(error.into()),
    }
}

/// Restores one banner in a transaction of its own, for [`restore`], the
/// bulk restore and the global trash ([`BannerTrash`]): the restored banner,
/// or the refusal that [`restore`] documents.
///
/// - `db`: the pool.
/// - `actor`: who restores it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the banner's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn restore_banner(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<banners::Model>> {
    let txn = db.begin().await?;
    let restored = banners::ActiveModel {
        id: ActiveValue::Set(id),
        ..Default::default()
    }
    .restore(&txn, actor, request_id)
    .await;
    match restored {
        Ok(banner) => {
            txn.commit().await?;
            Ok(Ok(banner))
        }
        Err(ModelError::EntityNotFound) => {
            txn.rollback().await?;
            Ok(Err(ErrorEnvelope::new(ErrorCode::NotFound)))
        }
        Err(error) => Err(error.into()),
    }
}

/// Deletes one banner for good in a transaction of its own, for [`purge`]
/// and for the global trash ([`BannerTrash`]), or says why not, as
/// [`purge`] documents.
///
/// - `db`: the pool.
/// - `actor`: who deletes it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the banner's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn purge_banner(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<()>> {
    // The purge marks this transaction as a permanent delete, so it is the
    // outermost one (`activity_log::with_permanent_delete_flag`).
    let txn = db.begin().await?;
    let purged = banners::ActiveModel {
        id: ActiveValue::Set(id),
        ..Default::default()
    }
    .purge(&txn, actor, request_id)
    .await;
    match purged {
        Ok(_) => {
            txn.commit().await?;
            Ok(Ok(()))
        }
        Err(ModelError::EntityNotFound) => {
            txn.rollback().await?;
            Ok(Err(ErrorEnvelope::new(ErrorCode::NotFound)))
        }
        Err(error) => Err(error.into()),
    }
}

/// The partner banners as a type with a trash (`super::trash::REGISTRY`).
#[derive(Debug, Clone, Copy, Default)]
pub struct BannerTrash;

#[async_trait::async_trait]
impl TrashedType for BannerTrash {
    fn resource(&self) -> &'static str {
        "banners"
    }

    fn restore_requires(&self) -> Requirement {
        WRITE
    }

    fn rows(&self) -> ModelResult<SelectStatement> {
        trashed_rows::<banners::Entity>(self.resource())
    }

    async fn move_to_trash(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        let deleted = delete_banner(&caller.ctx.db, caller.actor(), request_id, id).await?;
        Ok(deleted.map(|_| ()))
    }

    async fn restore(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        let restored = restore_banner(&caller.ctx.db, caller.actor(), request_id, id).await?;
        Ok(restored.map(|_| ()))
    }

    async fn purge(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        purge_banner(&caller.ctx.db, caller.actor(), request_id, id).await
    }
}
