//! The issues of the student paper Diáktoll, „Diáktoll-számok”, in the admin
//! API (parity NEW-04; ADR 0019 §5): the list,
//! `GET /api/admin/diaktoll-issues`, one issue,
//! `GET /api/admin/diaktoll-issues/{id}`, the two writes,
//! `POST /api/admin/diaktoll-issues` (create) and
//! `PUT /api/admin/diaktoll-issues/{id}` (edit), and the trash: the delete,
//! `DELETE /api/admin/diaktoll-issues/{id}`, the restore and the permanent
//! delete, `POST .../{id}/restore` and `.../{id}/purge`, and the bulk delete
//! and restore of the list, `POST /api/admin/diaktoll-issues/delete` and
//! `.../restore` (`super::trash`, ADR 0056). An issue's history is served by
//! the generic handlers of `super::history` under `.../{id}/revisions` and
//! `.../{id}/activity` (recipe 14 of the project skill), and the issues join
//! the global trash ([`DiaktollTrash`], ADR 0011 §8). Under the table's name
//! `diaktoll_issues` in the access map, and the hyphenated
//! `/diaktoll-issues` in the routes.
//!
//! The reads follow the shared admin list contract (recipe 11): the query is
//! checked against [`crate::domain::diaktoll::LIST`], and a refused one is a
//! `422` envelope that names the parameter. By default the issues come by
//! date, the latest first, then by id descending; `q` searches the titles,
//! and `trashed=true` lists the trash instead.
//!
//! The writes follow the shared write contract (recipe 12), in this order:
//!
//! 1. the body is a [`DiaktollIssueRequest`], or `422 invalid_body` (parity
//!    SHR-10, `crate::dtos::admin::write`); an edit's body also states the
//!    version that the form read and may have `revert_of` ([`UpdateRequest`],
//!    ADR 0064, ADR 0011 §4);
//! 2. the fields pass [`DiaktollInput::check`], or the first refused field is
//!    a `422` on that field ([`field_error_envelope`]): the title, the date,
//!    the PDF's path (`field_invalid_library_pdf`,
//!    `field_outside_library_folder`) and the cover's
//!    (`field_invalid_library_image`);
//! 3. an edit of an issue that is missing or in the trash is
//!    `404 not_found`, and one based on a version that changed meanwhile
//!    `409 record_changed`;
//! 4. the PDF's file is read from the media library and judged
//!    (`diaktoll_issues::check_pdf_file`): `422 field_missing_library_file`
//!    or `field_not_pdf` on `pdf`. A create always reads it, before its
//!    transaction; an edit only when it picks another PDF than the stored
//!    one, on the locked row (`crate::domain::diaktoll` says why);
//! 5. the model writes the row, its revision and its activity entry, labelled
//!    with the title, in one transaction (ADR 0011 §5, §7), with the
//!    signed-in account as the actor; a `revert_of` that names no revision
//!    of the issue is `422 invalid_revert_of`;
//! 6. the answer is the saved issue, as the record route sends it: `201` for
//!    a create, `200` for an edit.
//!
//! Who may call them: an account with `edit diaktoll`
//! („Diáktoll-számok szerkesztése”), every route but the permanent delete,
//! which asks for the `admin` role ([`READ`], [`WRITE`], [`HISTORY`],
//! [`PURGE`]; ADR 0007 §2, §4). ADR 0019 §5 adds that editing the issues
//! also needs `manage media`, because their files come from the media
//! library: the files are picked in the library, whose routes ask for
//! `manage media`, and the issue form offers its pickers only to an account
//! with both. The issue routes themselves check the paths they are sent, and
//! read nothing of the library but the picked PDF's first bytes.
//!
//! The record routes read their id as text and answer `404 not_found` for
//! one that cannot name an issue (the public API's id rule,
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
use loco_rs::{controller::middleware::request_id::LocoRequestId, prelude::*};
use sea_orm::{DatabaseConnection, sea_query::SelectStatement};

use super::{
    envelope_response, error_response,
    history::deletion_response,
    json_rejection_response, media_library, refusal_envelope, request_id_of,
    session::AdminSession,
    trash::{StepCaller, StepOutcome, TrashedType},
};
use crate::{
    controllers::error::HandlerResult,
    domain::{
        activity::Actor,
        authz::{Permission, Requirement},
        diaktoll::{DiaktollInput, LIST},
        input::FieldError,
        library_refs::file_src,
        list_query, v1_params,
    },
    dtos::{
        admin::{
            diaktoll::{DiaktollIssueRequest, DiaktollIssueResponse},
            error::{ErrorCode, ErrorEnvelope},
            list::{ListResponse, list_query_error_envelope},
            write::{UpdateRequest, field_error_envelope},
        },
        shared::CalendarDate,
    },
    models::{diaktoll_issues, global_trash::trashed_rows, stale_save},
};

/// What the issue reads ask of the account: `edit diaktoll` (ADR 0007 §4).
pub const READ: Requirement = Requirement::Permission(Permission::EditDiaktoll);

/// What the issue writes ask of the account: `edit diaktoll` (ADR 0007 §4,
/// "create, update, delete, restore").
pub const WRITE: Requirement = Requirement::Permission(Permission::EditDiaktoll);

/// What an issue's history asks of the account: `edit diaktoll`, which the
/// access map offers the list to (ADR 0007 §4, „Előzmények”). Its routes are
/// the generic ones of `super::history`.
pub const HISTORY: Requirement = Requirement::Permission(Permission::EditDiaktoll);

/// What the permanent delete of an issue asks of the account: the `admin`
/// role, which no permission stands in for (ADR 0007 §2, ADR 0011 §6).
pub const PURGE: Requirement = Requirement::AdminRole;

/// The wire form of an issue: the allow-listed columns only (ADR 0005), and
/// the address of each file.
///
/// - `issue`: the stored row.
///
/// # Errors
///
/// An internal error that names the issue's id, for a stored date without a
/// calendar day to send: a defect in the stored data, reported and never
/// guessed at. No save stores one. The table's CHECK
/// (`diaktoll_issues_date_budapest_midnight`) keeps out an instant that is no
/// Budapest midnight by PostgreSQL's tz data, and nothing else, so SQL by
/// hand could write two kinds that end here:
///
/// - a summer day after 2099, whose midnight PostgreSQL's tz data puts an
///   hour before chrono-tz's
///   (`crate::domain::budapest::CHRONO_TZ_LAST_CHANGE_YEAR`, ADR 0041 §2);
/// - a day of a year outside 0001 to 9999.
///
/// It lets `infinity`, `-infinity` and the years beyond chrono's range by
/// too, but no instant of chrono's holds them, so the query fails before a
/// row reaches this function.
fn response(issue: diaktoll_issues::Model) -> Result<DiaktollIssueResponse> {
    let id = issue.id;
    let date = CalendarDate::from_midnight(issue.date.to_utc()).map_err(|error| {
        Error::string(&format!(
            "Diáktoll issue {id}: the stored date has no calendar day to send: {error}"
        ))
    })?;
    Ok(DiaktollIssueResponse {
        id: issue.id,
        title: issue.title,
        date,
        pdf_src: file_src(&issue.pdf),
        pdf: issue.pdf,
        cover_image_src: issue.cover_image.as_deref().and_then(file_src),
        cover_image: issue.cover_image,
        published: issue.published,
        version: issue.updated_at.to_utc(),
        deleted: None,
    })
}

/// The id of the issue that a record route names, or `None` when the path
/// cannot name one (the public API's id rule).
///
/// - `id`: the path's id, as text, or why axum could not read it.
fn issue_id(id: std::result::Result<Path<String>, PathRejection>) -> Option<i64> {
    id.ok().and_then(|Path(id)| v1_params::id(&id).ok())
}

/// The checked fields of a save's body, or its first refused field, which
/// the handler answers with the `422` envelope (steps 1 and 2 of the module
/// documentation's order).
///
/// - `request`: the body, as read.
fn checked(request: &DiaktollIssueRequest) -> std::result::Result<DiaktollInput, FieldError> {
    DiaktollInput::check(
        &request.title,
        request.date.map(CalendarDate::date),
        &request.pdf,
        request.cover_image.as_deref(),
        request.published,
    )
}

/// `GET /api/admin/diaktoll-issues`: one page of the live issues, or of
/// those in the trash, and their total.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session; its grants decide whether it may
///   see the trash.
/// - `raw`: the query string, still encoded: `page`, `perPage`, `sort`,
///   `order`, the `id` filter, the search `q` and the trash filter `trashed`
///   (`crate::domain::diaktoll::LIST`).
///
/// A query that the list contract refuses answers its `422` envelope before
/// the database is asked anything, and so does `403 forbidden` for the trash
/// when the account does not meet [`WRITE`] (ADR 0011 §8), which [`READ`]
/// asks too, so far.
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
        let page = diaktoll_issues::Model::list_trashed_page(&ctx.db, &query).await?;
        let trashed = |(issue, deletion)| {
            Ok(DiaktollIssueResponse {
                deleted: Some(deletion_response(deletion)),
                ..response(issue)?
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
    let page = diaktoll_issues::Model::list_live_page(&ctx.db, &query).await?;
    Ok(format::json(ListResponse {
        data: page
            .rows
            .into_iter()
            .map(response)
            .collect::<Result<Vec<_>>>()?,
        total: page.total,
    })?)
}

/// `GET /api/admin/diaktoll-issues/{id}`: one live issue.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no live issue, or that cannot name one, answers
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
    let Some(id) = issue_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    match diaktoll_issues::Model::find_live_by_id(&ctx.db, id).await {
        Ok(issue) => Ok(format::json(response(issue)?)?),
        Err(ModelError::EntityNotFound) => Ok(error_response(ErrorCode::NotFound)),
        Err(error) => Err(error.into()),
    }
}

/// `POST /api/admin/diaktoll-issues`: creates an issue with its revision 1
/// and its `create` entry, and answers `201 Created` with the saved issue.
///
/// - `ctx`: the application context; the handler takes the database and the
///   media library's settings from it.
/// - `session`: the checked admin session; its account is the actor, the
///   issue's `created_by` and `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record (a content entry holds no client address, ADR 0011 §5).
/// - `body`: the JSON body, or why axum could not read it.
///
/// The refusals, in the module documentation's order: `422 invalid_body`
/// (or `413 body_too_large`), a `422` on the first refused field, then a
/// `422` on `pdf` for a file that is missing or holds no PDF. A refused save
/// writes nothing.
///
/// # Errors
///
/// An internal error (`500`) when the media library cannot be read or the
/// database fails, including a refused revision or activity entry, which
/// rolls the whole save back.
#[debug_handler]
pub async fn create(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    body: std::result::Result<Json<DiaktollIssueRequest>, JsonRejection>,
) -> HandlerResult {
    let request = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let input = match checked(&request) {
        Ok(input) => input,
        Err(error) => return Ok(envelope_response(field_error_envelope(&error))),
    };
    // The file before the transaction: the volume is no part of it, and a
    // refused file needs no connection.
    let library = media_library::library(&ctx)?;
    if let Err(error) = diaktoll_issues::check_pdf_file(&library.media, &input).await {
        return match refusal_envelope(&error) {
            Some(refusal) => Ok(envelope_response(refusal)),
            None => Err(error.into()),
        };
    }
    let actor = Actor::User(session.user.id);
    // A failed write drops `txn`, which rolls the row, the revision and the
    // entry back together (ADR 0011 §7).
    let txn = ctx.db.begin().await?;
    match diaktoll_issues::Model::create(&txn, actor, &input, request_id_of(request_id)).await {
        Ok(issue) => {
            txn.commit().await?;
            Ok(format::render()
                .status(StatusCode::CREATED)
                .json(response(issue)?)?)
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

/// `PUT /api/admin/diaktoll-issues/{id}`: saves the five fields of a live
/// issue, with its next revision and an `update` entry that lists the
/// changed fields, and answers `200` with the saved issue. With `revert_of`
/// in the body, the revision and the entry are a `revert` (ADR 0011 §4). The
/// body states the version of the issue that the form read (`version`, and
/// `overwrite` to save over a newer one on purpose; ADR 0064).
///
/// - `ctx`: the application context; the handler takes the database and the
///   media library's settings from it.
/// - `session`: the checked admin session; its account is the actor, the
///   issue's `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record.
/// - `id`: the path's id, as text, or why axum could not read it.
/// - `body`: the JSON body, or why axum could not read it.
///
/// The refusals, in order: `404 not_found` for an id that cannot name an
/// issue, `422 invalid_body` (or `413 body_too_large`), a `422` on the first
/// refused field, `404 not_found` for an issue that is missing or in the
/// trash, `409 record_changed` when the issue was saved again after the
/// version that the body states, a `422` on `pdf` for a newly picked file
/// that is missing or holds no PDF, and `422 invalid_revert_of` for a
/// revision that the issue does not have. A refused save writes nothing.
///
/// # Errors
///
/// An internal error (`500`) when the media library cannot be read or the
/// database fails, including a refused revision or activity entry, which
/// rolls the whole save back.
#[debug_handler]
pub async fn update(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
    body: std::result::Result<Json<UpdateRequest<DiaktollIssueRequest>>, JsonRejection>,
) -> HandlerResult {
    let Some(id) = issue_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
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
        Err(error) => return Ok(envelope_response(field_error_envelope(&error))),
    };
    let library = media_library::library(&ctx)?;
    let actor = Actor::User(session.user.id);
    let txn = ctx.db.begin().await?;
    // The row stays locked from the version check to the commit, so no other
    // save comes in between (ADR 0064), and the PDF is compared with the one
    // that the locked row holds. The edit's `UPDATE` matches only a live
    // row, so an issue trashed between the read and the write is a `404` too.
    let saved = async {
        stale_save::lock_and_check::<diaktoll_issues::Entity>(&txn, id, based_on).await?;
        let stored = diaktoll_issues::Model::find_live_by_id(&txn, id).await?;
        if input.pdf_needs_check(Some(&stored.pdf)) {
            diaktoll_issues::check_pdf_file(&library.media, &input).await?;
        }
        stored
            .into_active_model()
            .edit(&txn, actor, &input, revert_of, request_id_of(request_id))
            .await
    }
    .await;
    match saved {
        Ok(issue) => {
            txn.commit().await?;
            Ok(format::json(response(issue)?)?)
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

/// `DELETE /api/admin/diaktoll-issues/{id}`: moves a live issue to the
/// trash, with a `delete` entry and no revision, and answers `200` with the
/// issue.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session; its account is the actor, the
///   issue's `deleted_by`.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no live issue, or that cannot name one, answers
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
    let Some(id) = issue_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match delete_issue(&ctx.db, actor, request_id_of(request_id), id).await? {
        Ok(issue) => Ok(format::json(response(issue)?)?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// `POST /api/admin/diaktoll-issues/{id}/restore`: brings an issue back from
/// the trash, with a `restore` entry and no revision, and answers `200` with
/// the issue.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session; its account is the actor, the
///   issue's `updated_by`.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no issue in the trash, or that cannot name one, answers
/// `404 not_found`. Nothing else refuses a restore: no other record that an
/// issue refers to can be in the trash.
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
    let Some(id) = issue_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match restore_issue(&ctx.db, actor, request_id_of(request_id), id).await? {
        Ok(issue) => Ok(format::json(response(issue)?)?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// `POST /api/admin/diaktoll-issues/{id}/purge`, „Végleges törlés”: deletes
/// an issue in the trash for good, with its revisions, writes a `purge` entry
/// that keeps its title, and answers `204 No Content` (ADR 0011 §6). The PDF
/// and the cover stay in the media library.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session, of an account with the `admin`
///   role ([`PURGE`]); its account is the actor.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no issue in the trash, a live issue's included, or that
/// cannot name one, answers `404 not_found`: an issue is always moved to the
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
    let Some(id) = issue_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match purge_issue(&ctx.db, actor, request_id_of(request_id), id).await? {
        Ok(()) => Ok(format::render().status(StatusCode::NO_CONTENT).empty()?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// Moves one issue to the trash in a transaction of its own, for [`delete`]
/// and for the bulk delete ([`DiaktollTrash`]): the deleted issue, or the
/// `404` that [`delete`] documents.
///
/// - `db`: the pool.
/// - `actor`: who deletes it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the issue's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn delete_issue(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<diaktoll_issues::Model>> {
    let txn = db.begin().await?;
    let deleted = match diaktoll_issues::Model::find_live_by_id(&txn, id).await {
        Ok(issue) => {
            issue
                .into_active_model()
                .move_to_trash(&txn, actor, request_id)
                .await
        }
        Err(error) => Err(error),
    };
    finish_step(txn, deleted).await
}

/// Restores one issue in a transaction of its own, for [`restore`], the bulk
/// restore and the global trash ([`DiaktollTrash`]): the restored issue, or
/// the `404` that [`restore`] documents.
///
/// - `db`: the pool.
/// - `actor`: who restores it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the issue's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn restore_issue(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<diaktoll_issues::Model>> {
    let txn = db.begin().await?;
    let restored = match diaktoll_issues::Model::find_trashed_by_id(&txn, id).await {
        Ok(issue) => {
            issue
                .into_active_model()
                .restore(&txn, actor, request_id)
                .await
        }
        Err(error) => Err(error),
    };
    finish_step(txn, restored).await
}

/// Deletes one issue for good in a transaction of its own, for [`purge`] and
/// for the global trash ([`DiaktollTrash`]), or answers the `404` that
/// [`purge`] documents.
///
/// - `db`: the pool.
/// - `actor`: who deletes it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the issue's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn purge_issue(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<()>> {
    // The purge marks this transaction as a permanent delete, so it is the
    // outermost one (`activity_log::with_permanent_delete_flag`).
    let txn = db.begin().await?;
    let purged = match diaktoll_issues::Model::find_trashed_by_id(&txn, id).await {
        Ok(issue) => {
            issue
                .into_active_model()
                .purge(&txn, actor, request_id)
                .await
        }
        Err(error) => Err(error),
    };
    finish_step(txn, purged.map(|_| ())).await
}

/// Commits a trash step that went through, or rolls it back: a missing
/// record (or one in the other state) is the step's `404`, any other error
/// the caller's `500`.
///
/// - `txn`: the step's transaction.
/// - `done`: what the step's model method returned.
///
/// # Errors
///
/// An internal error when the step or the commit fails.
async fn finish_step<T>(
    txn: sea_orm::DatabaseTransaction,
    done: ModelResult<T>,
) -> Result<StepOutcome<T>> {
    match done {
        Ok(record) => {
            txn.commit().await?;
            Ok(Ok(record))
        }
        Err(ModelError::EntityNotFound) => {
            txn.rollback().await?;
            Ok(Err(ErrorEnvelope::new(ErrorCode::NotFound)))
        }
        Err(error) => Err(error.into()),
    }
}

/// The Diáktoll issues as a type with a trash (`super::trash::REGISTRY`).
#[derive(Debug, Clone, Copy, Default)]
pub struct DiaktollTrash;

#[async_trait::async_trait]
impl TrashedType for DiaktollTrash {
    fn resource(&self) -> &'static str {
        "diaktoll_issues"
    }

    fn restore_requires(&self) -> Requirement {
        WRITE
    }

    fn rows(&self) -> ModelResult<SelectStatement> {
        trashed_rows::<diaktoll_issues::Entity>(self.resource())
    }

    async fn move_to_trash(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        let deleted = delete_issue(&caller.ctx.db, caller.actor(), request_id, id).await?;
        Ok(deleted.map(|_| ()))
    }

    async fn restore(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        let restored = restore_issue(&caller.ctx.db, caller.actor(), request_id, id).await?;
        Ok(restored.map(|_| ()))
    }

    async fn purge(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        purge_issue(&caller.ctx.db, caller.actor(), request_id, id).await
    }
}
