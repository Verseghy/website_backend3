//! The labels, „címkék”, of the admin API (parity LBL-01, LBL-02): the
//! list, `GET /api/admin/labels`, one label, `GET /api/admin/labels/{id}`,
//! the two writes, `POST /api/admin/labels` (create) and
//! `PUT /api/admin/labels/{id}` (edit), and the trash (parity NEW-05,
//! SHR-12): `DELETE /api/admin/labels/{id}`, `POST .../{id}/restore` and
//! `POST .../{id}/purge`.
//!
//! The list is the first admin list, and follows the shared admin list
//! contract (recipe 11 of the project skill): the query is read and checked
//! by `crate::domain::list_query` against the labels' allow-list
//! ([`crate::domain::labels::LIST`]), the live labels are read by
//! [`labels::Model::list_live_page`], and the answer is a
//! `ListResponse<LabelResponse>`. A query the contract refuses is a `422`
//! envelope that names the parameter (`crate::dtos::admin::list`). By
//! default the labels come by name in the Hungarian alphabet (`COLLATE
//! hu_icu`, ADR 0020 §4), then by id descending (SHR-03), 25 to a page
//! (SHR-02), and `q` searches their names, whatever the case and accents
//! (SHR-04, ADR 0020 §3). A label in the trash is neither listed nor read:
//! the record route answers `404 not_found` for it, as for an id that never
//! existed. The one way to see it is `trashed=true`, the list's „Lomtár”
//! filter (ADR 0011 §8): the labels in the trash instead of the live ones,
//! each with when and by whom it was deleted
//! ([`labels::Model::list_trashed_page`]).
//!
//! The writes are the first writes, and follow the shared write contract
//! (recipe 12 of the project skill), in this order:
//!
//! 1. the body is a [`LabelRequest`]: a JSON object with exactly `name` and
//!    `color`, or `422 invalid_body` (parity SHR-10,
//!    `crate::dtos::admin::write`); an edit's may also have `revert_of`, the
//!    revision that the form was loaded from ([`UpdateRequest`]);
//! 2. its fields pass [`LabelInput::check`], trimmed (SHR-09) and within
//!    every column limit, or the first refused field is a `422` on that
//!    field (SHR-13, `field_error_envelope`);
//! 3. the model writes the row, its revision and its activity entry in one
//!    transaction (ADR 0011 §7), with the signed-in account as the actor;
//!    a name that a live label already has, compared without regard to
//!    case, is `409 label.name_taken` on `name`, and an edit of a label that
//!    is missing or in the trash `404 not_found`. A `revert_of` that names
//!    no revision of the label is `422 invalid_revert_of`;
//! 4. the answer is the saved label, as the record route sends it: `201` for
//!    a create, `200` for an edit.
//!
//! An edit reads its id before its body: an id that cannot name a label is
//! `404` whatever the body.
//!
//! The trash is the first one, and follows the shared trash convention
//! (recipe 13 of the project skill; `crate::models::trash`). None of its
//! routes reads a body. Each acts on a label in one state, and answers
//! `404 not_found` for a label in the other one, as for a missing label:
//!
//! - the delete moves a live label to the trash and answers `200` with it;
//! - the restore brings a trashed label back and answers `200` with it, or
//!   `409 label.restore_name_taken`, which names the live label that has
//!   taken the name;
//! - the purge, „Végleges törlés”, deletes a trashed label and its revisions
//!   and answers `204`: there is no label left to send.
//!
//! The list's bulk delete and its undo, `POST /api/admin/labels/delete` and
//! `POST /api/admin/labels/restore` (ADR 0056), and the global trash take
//! labels through the same functions ([`LabelTrash`], `super::trash`).
//!
//! Labels are tags, so a label that live posts carry may go to the trash, and
//! its links to them stay until the purge (parity LBL-04, ADR 0011 §3, §6;
//! `crate::models::labels`). The question of the delete warns first, „Ezt a
//! címkét N élő bejegyzés használja.”: the admin reads the number from
//! `GET /api/admin/labels/{id}/usage` ([`usage`]) when it asks. The question
//! of a delete of several selected labels warns with the live posts that
//! carry at least one of them, each counted once, „A kijelölt címkéket N élő
//! bejegyzés használja.”, from `GET /api/admin/labels/usage?id=…&id=…`
//! ([`usage_of_many`]). Each is a read of its own, not a member of
//! `LabelResponse`, because the list and the post form's picker answer that
//! shape too and need no count.
//!
//! Who may call them: the reads ([`READ`]) an account with `edit labels`, or
//! with `edit posts`, whose post form picks labels from this list (ADR 0007
//! §4), which offers live labels only, so the list of the trash asks for
//! [`WRITE`] (ADR 0011 §8) and answers the others `403`; the writes, the
//! delete, the number of its question and the restore ([`WRITE`]) and the
//! history
//! ([`HISTORY`], served by `super::history`) `edit labels` only; the purge
//! ([`PURGE`]) the `admin` role only. The admin route table checks that
//! before any handler runs, so a refused account's body is never read. The
//! access map offers every other label action to `edit labels` alone
//! (`crate::domain::authz::RESOURCE_ACCESS`): `edit posts` reads labels only
//! through the picker.
//!
//! The record routes read their id as text and answer `404 not_found` for
//! one that cannot name a label (not ASCII digits, 0, or above 2^53 − 1, the
//! public API's id rule, `crate::domain::v1_params::id`): axum's own `Path`
//! refusal would be a plain-text `400`, which the admin cannot read.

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
        labels::{LIST, LabelInput, usage_ids},
        list_query, v1_params,
    },
    dtos::admin::{
        error::{ErrorCode, ErrorEnvelope},
        labels::{
            LabelRequest, LabelResponse, LabelUsageResponse, name_taken_envelope,
            restore_name_taken_envelope,
        },
        list::{ListResponse, list_query_error_envelope},
        write::{UpdateRequest, field_error_envelope},
    },
    models::{global_trash::trashed_rows, labels, stale_save},
};

/// What the label reads ask of the account: `edit labels`, or `edit posts`
/// for the post form's label picker (ADR 0007 §4).
pub const READ: Requirement =
    Requirement::AnyPermission(&[Permission::EditLabels, Permission::EditPosts]);

/// What the label writes ask of the account: `edit labels` (ADR 0007 §4,
/// "create, update, delete, restore"), and so do the numbers of live posts
/// that the delete's question shows ([`usage`], [`usage_of_many`]).
pub const WRITE: Requirement = Requirement::Permission(Permission::EditLabels);

/// What a label's history asks of the account: `edit labels`, which the
/// access map offers the label list to (ADR 0007 §4, „Előzmények”). Its
/// routes are the generic ones of `super::history`.
pub const HISTORY: Requirement = Requirement::Permission(Permission::EditLabels);

/// What the permanent delete of a label asks of the account: the `admin`
/// role, which no permission stands in for (ADR 0007 §2, ADR 0011 §6).
pub const PURGE: Requirement = Requirement::AdminRole;

/// The wire form of a label: the allow-listed columns only (ADR 0005).
///
/// - `label`: the stored row.
fn label_response(label: labels::Model) -> LabelResponse {
    LabelResponse {
        id: label.id,
        name: label.name,
        color: label.color,
        version: label.updated_at.to_utc(),
        deleted: None,
    }
}

/// The label id of a record route's path, or `None` when it cannot name a
/// label.
///
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// A path value that is not UTF-8 after percent-decoding cannot be an id
/// either, so axum's refusal answers like any other id that names no label.
fn label_id(id: std::result::Result<Path<String>, PathRejection>) -> Option<i64> {
    id.ok().and_then(|Path(id)| v1_params::id(&id).ok())
}

/// `GET /api/admin/labels`: one page of the live labels, or of those in the
/// trash, and their total.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `session`: the checked admin session; its grants decide whether it may
///   see the trash.
/// - `raw`: the query string, still encoded: `page`, `perPage`, `sort`,
///   `order`, the `id` filter, the search `q` and the trash filter `trashed`
///   (the module documentation and `crate::domain::labels::LIST`).
///
/// A query that the list contract refuses answers its `422` envelope before
/// the database is asked anything, and so does `403 forbidden` for the trash
/// when the account does not meet [`WRITE`]: the route lets `edit posts` in
/// for the label picker, which never shows the trash (ADR 0011 §8).
///
/// # Errors
///
/// An internal error (`500`) when the database fails.
#[debug_handler]
pub async fn list(
    State(ctx): State<AppContext>,
    session: AdminSession,
    RawQuery(raw): RawQuery,
) -> HandlerResult {
    let query = match list_query::parse(&LIST, raw.as_deref()) {
        Ok(query) => query,
        Err(error) => return Ok(envelope_response(list_query_error_envelope(&error))),
    };
    if query.in_trash() {
        if !WRITE.is_met_by(&session.grants) {
            return Ok(error_response(ErrorCode::Forbidden));
        }
        let page = labels::Model::list_trashed_page(&ctx.db, &query).await?;
        let trashed = |(label, deletion)| LabelResponse {
            deleted: Some(deletion_response(deletion)),
            ..label_response(label)
        };
        return Ok(format::json(ListResponse {
            data: page.rows.into_iter().map(trashed).collect(),
            total: page.total,
        })?);
    }
    let page = labels::Model::list_live_page(&ctx.db, &query).await?;
    Ok(format::json(ListResponse {
        data: page.rows.into_iter().map(label_response).collect(),
        total: page.total,
    })?)
}

/// `GET /api/admin/labels/{id}`: one live label.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no live label, or that cannot name one, answers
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
    let Some(id) = label_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    match labels::Model::find_live_by_id(&ctx.db, id).await {
        Ok(label) => Ok(format::json(label_response(label))?),
        Err(ModelError::EntityNotFound) => Ok(error_response(ErrorCode::NotFound)),
        Err(error) => Err(error.into()),
    }
}

/// `GET /api/admin/labels/{id}/usage`: how many live posts, drafts included,
/// carry a live label, for the warning of its delete's question (parity
/// LBL-04, ADR 0011 §3).
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no live label, or that cannot name one, answers
/// `404 not_found`, as the record route does: only a live label is deleted.
/// It writes nothing. The route asks for [`WRITE`], what the delete asks,
/// because only the delete's question shows the number.
///
/// # Errors
///
/// An internal error (`500`) when the database fails.
#[debug_handler]
pub async fn usage(
    State(ctx): State<AppContext>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = label_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    match labels::Model::live_post_count(&ctx.db, id).await {
        Ok(live_posts) => Ok(format::json(LabelUsageResponse { live_posts })?),
        Err(ModelError::EntityNotFound) => Ok(error_response(ErrorCode::NotFound)),
        Err(error) => Err(error.into()),
    }
}

/// `GET /api/admin/labels/usage?id=…&id=…`: how many live posts, drafts
/// included, carry at least one of the live labels named, each post counted
/// once, for the warning of the question of a delete of several selected
/// labels (parity LBL-04, ADR 0011 §3, ADR 0056 §3).
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `raw`: the query string, still encoded: the labels' ids, `id`
///   repeated once per label, 1 to 100 of them (`usage_ids`).
///
/// A query that `usage_ids` refuses answers the list contract's `422`
/// envelope, naming the parameter at fault, before the database is asked
/// anything. An id of a label in the trash, or of none, adds nothing: the
/// bulk delete answers for each label itself (ADR 0056 §2). It writes
/// nothing. The route asks for [`WRITE`], what the delete asks.
///
/// # Errors
///
/// An internal error (`500`) when the database fails.
#[debug_handler]
pub async fn usage_of_many(
    State(ctx): State<AppContext>,
    RawQuery(raw): RawQuery,
) -> HandlerResult {
    let ids = match usage_ids(raw.as_deref()) {
        Ok(ids) => ids,
        Err(error) => return Ok(envelope_response(list_query_error_envelope(&error))),
    };
    let live_posts = labels::Model::live_post_count_of_any(&ctx.db, &ids).await?;
    Ok(format::json(LabelUsageResponse { live_posts })?)
}

/// `POST /api/admin/labels`: creates a label, with its revision 1 and its
/// `create` entry, and answers `201 Created` with the saved label.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `session`: the checked admin session; its account is the actor, the
///   label's `created_by` and `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record (a content entry holds no client address, ADR 0011 §5).
/// - `body`: the JSON body, or why axum could not read it.
///
/// The refusals, in the module documentation's order: `422 invalid_body`
/// (or `413 body_too_large`), a `422` on the first refused field, and
/// `409 label.name_taken`. A refused save writes nothing.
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
    body: std::result::Result<Json<LabelRequest>, JsonRejection>,
) -> HandlerResult {
    // The write contract's first two refusals, before any query: a body
    // that is not the DTO, then the first field that cannot be stored.
    let request = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let input = match LabelInput::check(&request.name, &request.color) {
        Ok(input) => input,
        Err(error) => return Ok(envelope_response(field_error_envelope(&error))),
    };
    let actor = Actor::User(session.user.id);
    // A failed write drops `txn`, which rolls the row, the revision and the
    // entry back together (ADR 0011 §7).
    let txn = ctx.db.begin().await?;
    match labels::Model::create(&txn, actor, &input, request_id_of(request_id)).await {
        Ok(label) => {
            txn.commit().await?;
            Ok(format::render()
                .status(StatusCode::CREATED)
                .json(label_response(label))?)
        }
        Err(ModelError::EntityAlreadyExists) => {
            // The index's refusal aborted `txn`; nothing was written.
            txn.rollback().await?;
            Ok(envelope_response(name_taken_envelope(input.name())))
        }
        Err(error) => Err(error.into()),
    }
}

/// `PUT /api/admin/labels/{id}`: saves the name and the colour of a live
/// label, with its next revision and an `update` entry that lists the
/// changed fields, and answers `200` with the saved label. With `revert_of`
/// in the body, the revision and the entry are a `revert` (ADR 0011 §4).
/// The body states the version of the label that the form read (`version`,
/// and `overwrite` to save over a newer one on purpose; ADR 0064).
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `session`: the checked admin session; its account is the actor, the
///   label's `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record.
/// - `id`: the path's id, as text, or why axum could not read it.
/// - `body`: the JSON body, or why axum could not read it.
///
/// The refusals, in order: `404 not_found` for an id that cannot name a
/// label, `422 invalid_body` (or `413 body_too_large`), a `422` on the first
/// refused field, `404 not_found` for a label that is missing or in the
/// trash, `409 record_changed` when the label was saved again after the
/// version that the body states, `409 label.name_taken` for a name that
/// another live label has, and `422 invalid_revert_of` for a revision that
/// the label does not have.
/// A refused save writes nothing. A label may change the case of its
/// own name.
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
    body: std::result::Result<Json<UpdateRequest<LabelRequest>>, JsonRejection>,
) -> HandlerResult {
    let Some(id) = label_id(id) else {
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
    let input = match LabelInput::check(&request.name, &request.color) {
        Ok(input) => input,
        Err(error) => return Ok(envelope_response(field_error_envelope(&error))),
    };
    let actor = Actor::User(session.user.id);
    let txn = ctx.db.begin().await?;
    // The row stays locked from the version check to the commit, so no other
    // save comes in between (ADR 0064). The edit's `UPDATE` matches only a
    // live row, so a label trashed between the read and the write is a `404`
    // too.
    let saved = async {
        stale_save::lock_and_check::<labels::Entity>(&txn, id, based_on).await?;
        labels::Model::find_live_by_id(&txn, id)
            .await?
            .into_active_model()
            .edit(&txn, actor, &input, revert_of, request_id_of(request_id))
            .await
    }
    .await;
    match saved {
        Ok(label) => {
            txn.commit().await?;
            Ok(format::json(label_response(label))?)
        }
        Err(ModelError::EntityNotFound) => {
            txn.rollback().await?;
            Ok(error_response(ErrorCode::NotFound))
        }
        Err(ModelError::EntityAlreadyExists) => {
            // The index's refusal aborted `txn`; nothing was written.
            txn.rollback().await?;
            Ok(envelope_response(name_taken_envelope(input.name())))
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

/// `DELETE /api/admin/labels/{id}`: moves a live label to the trash, with a
/// `delete` entry and no revision, and answers `200` with the label.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `session`: the checked admin session; its account is the actor, the
///   label's `deleted_by`.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no live label, or that cannot name one, answers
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
    let Some(id) = label_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match delete_label(&ctx.db, actor, request_id_of(request_id), id).await? {
        Ok(label) => Ok(format::json(label_response(label))?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// `POST /api/admin/labels/{id}/restore`: brings a label back from the
/// trash, with a `restore` entry and no revision, and answers `200` with the
/// label.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `session`: the checked admin session; its account is the actor, the
///   label's `updated_by`.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// The refusals: `404 not_found` for an id that names no label in the trash,
/// or that cannot name one, and `409 label.restore_name_taken` while a live
/// label has the name, whatever its case. A refused restore writes nothing.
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
    let Some(id) = label_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match restore_label(&ctx.db, actor, request_id_of(request_id), id).await? {
        Ok(label) => Ok(format::json(label_response(label))?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// `POST /api/admin/labels/{id}/purge`, „Végleges törlés”: deletes a label
/// in the trash for good, with its revisions, writes a `purge` entry that
/// keeps its name, and answers `204 No Content` (ADR 0011 §6).
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `session`: the checked admin session, of an account with the `admin`
///   role ([`PURGE`]); its account is the actor.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no label in the trash, a live label's included, or that
/// cannot name one, answers `404 not_found`: a label is always moved to the
/// trash first.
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
    let Some(id) = label_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match purge_label(&ctx.db, actor, request_id_of(request_id), id).await? {
        Ok(()) => Ok(format::render().status(StatusCode::NO_CONTENT).empty()?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// Moves one label to the trash in a transaction of its own, for [`delete`]
/// and for the bulk delete ([`LabelTrash`]): the deleted label, or the refusal
/// that [`delete`] documents.
///
/// - `db`: the pool.
/// - `actor`: who deletes it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the label's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn delete_label(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<labels::Model>> {
    let txn = db.begin().await?;
    let deleted = match labels::Model::find_live_by_id(&txn, id).await {
        Ok(label) => {
            label
                .into_active_model()
                .move_to_trash(&txn, actor, request_id)
                .await
        }
        Err(error) => Err(error),
    };
    match deleted {
        Ok(label) => {
            txn.commit().await?;
            Ok(Ok(label))
        }
        Err(ModelError::EntityNotFound) => {
            txn.rollback().await?;
            Ok(Err(ErrorEnvelope::new(ErrorCode::NotFound)))
        }
        Err(error) => Err(error.into()),
    }
}

/// Restores one label in a transaction of its own, for [`restore`], the bulk
/// restore and the global trash ([`LabelTrash`]): the restored label, or the
/// refusal that [`restore`] documents.
///
/// - `db`: the pool.
/// - `actor`: who restores it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the label's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn restore_label(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<labels::Model>> {
    let txn = db.begin().await?;
    let trashed = match labels::Model::find_trashed_by_id(&txn, id).await {
        Ok(label) => label,
        Err(ModelError::EntityNotFound) => {
            txn.rollback().await?;
            return Ok(Err(ErrorEnvelope::new(ErrorCode::NotFound)));
        }
        Err(error) => return Err(error.into()),
    };
    let name = trashed.name.clone();
    match trashed
        .into_active_model()
        .restore(&txn, actor, request_id)
        .await
    {
        Ok(label) => {
            txn.commit().await?;
            Ok(Ok(label))
        }
        Err(ModelError::EntityNotFound) => {
            txn.rollback().await?;
            Ok(Err(ErrorEnvelope::new(ErrorCode::NotFound)))
        }
        Err(ModelError::EntityAlreadyExists) => {
            // The index's refusal aborted `txn`, so the live label is read
            // after the rollback. It may have been renamed or deleted since;
            // the trashed label's own name then stands for it, the same but
            // for case.
            txn.rollback().await?;
            let holder = labels::Model::find_live_by_name(db, &name).await?;
            let live_name = holder.map_or(name, |label| label.name);
            Ok(Err(restore_name_taken_envelope(&live_name)))
        }
        Err(error) => Err(error.into()),
    }
}

/// Deletes one label for good in a transaction of its own, for [`purge`] and
/// for the global trash ([`LabelTrash`]), or says why not, as [`purge`]
/// documents.
///
/// - `db`: the pool.
/// - `actor`: who deletes it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the label's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn purge_label(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<()>> {
    // The purge marks this transaction as a permanent delete, so it is the
    // outermost one (`activity_log::with_permanent_delete_flag`).
    let txn = db.begin().await?;
    let purged = match labels::Model::find_trashed_by_id(&txn, id).await {
        Ok(label) => {
            label
                .into_active_model()
                .purge(&txn, actor, request_id)
                .await
        }
        Err(error) => Err(error),
    };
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

/// The labels as a type with a trash (`super::trash::REGISTRY`).
#[derive(Debug, Clone, Copy, Default)]
pub struct LabelTrash;

#[async_trait::async_trait]
impl TrashedType for LabelTrash {
    fn resource(&self) -> &'static str {
        "labels"
    }

    fn restore_requires(&self) -> Requirement {
        WRITE
    }

    fn rows(&self) -> ModelResult<SelectStatement> {
        trashed_rows::<labels::Entity>(self.resource())
    }

    async fn move_to_trash(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        let deleted = delete_label(&caller.ctx.db, caller.actor(), request_id, id).await?;
        Ok(deleted.map(|_| ()))
    }

    async fn restore(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        let restored = restore_label(&caller.ctx.db, caller.actor(), request_id, id).await?;
        Ok(restored.map(|_| ()))
    }

    async fn purge(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        purge_label(&caller.ctx.db, caller.actor(), request_id, id).await
    }
}
