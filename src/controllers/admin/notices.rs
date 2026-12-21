//! The home page's notices, „értesítések”, of the admin API (parity NEW-01;
//! ADR 0019 §5): the list, `GET /api/admin/notices`, one notice,
//! `GET /api/admin/notices/{id}`, its create and edit,
//! `POST /api/admin/notices` and `PUT /api/admin/notices/{id}`, and the trash
//! (parity NEW-05, SHR-12): `DELETE /api/admin/notices/{id}`,
//! `POST .../{id}/restore` and `POST .../{id}/purge`.
//!
//! Both reads follow the shared admin list contract (recipe 11 of the
//! project skill), as the events do: the query is checked against
//! [`crate::domain::notices::LIST`], and a refused one is a `422` envelope
//! that names the parameter. By default the notices come newest first, by id
//! descending, 25 to a page (SHR-02), and `q` searches their messages and
//! links (SHR-04). A notice in the trash is neither listed nor read: the
//! record route answers `404 not_found` for it, as for an id that never
//! existed. The one way to see it is `trashed=true`, the list's „Lomtár”
//! filter (ADR 0011 §8): the notices in the trash instead of the live ones,
//! with the same sorts and search, each with when and by whom it was deleted
//! ([`notices::Model::list_trashed_page`]).
//!
//! The end of a notice's visibility goes out and comes in as the
//! Europe/Budapest wall time of `crate::dtos::shared::EventWallTime`, as an
//! event's start and end (ADR 0010, as ADR 0097 §3 amends its "Wire formats";
//! research: DECISIONS R62 (D279)): the answer is built from the stored
//! instant by `EventWallTime::from_instant`, and a save converts the wall
//! time to its instant in `crate::domain::notices::NoticeInput::check`, which
//! refuses one that the spring change skips on its field
//! (`field_invalid_time`). This module converts nothing itself.
//!
//! The writes follow the shared write contract (recipe 12 of the project
//! skill), as the events' do: a body that is not the DTO is refused first,
//! then the first field that cannot be stored, in the form's order
//! (`crate::domain::notices::NoticeInput::check`), all before the database
//! is asked; the row, its revision and its activity entry are written in one
//! transaction (ADR 0011 §7), and an update states the version that it is
//! based on (ADR 0064). A link of neither shape is `422 field_invalid_link`
//! on the link.
//!
//! The trash follows the shared trash convention (recipe 13 of the project
//! skill; `crate::models::trash`), as the events' does, with no refusal of
//! its own: no other row refers to a notice, no unique index covers its
//! columns, and it owns no file (ADR 0011 §3, §6; `crate::models::notices`).
//! None of its routes reads a body. Each acts on a notice in one state, and
//! answers `404 not_found` for a notice in the other one, as for a missing
//! notice:
//!
//! - the delete moves a live notice to the trash and answers `200` with it;
//! - the restore brings a trashed notice back and answers `200` with it;
//! - the purge, „Végleges törlés”, deletes a trashed notice and its
//!   revisions and answers `204`: there is no notice left to send (ADR 0011
//!   §6).
//!
//! The list's bulk delete and its undo, `POST /api/admin/notices/delete` and
//! `POST /api/admin/notices/restore` (ADR 0056), and the global trash take
//! notices through the same functions ([`NoticeTrash`], `super::trash`).
//!
//! Who may call them: every route but the purge ([`READ`], [`WRITE`],
//! [`HISTORY`]) an account with `edit notices`, a permission of the `admin`
//! role alone in release 1 (ADR 0007 §3, §4), the delete and the restore
//! included; the purge ([`PURGE`]) the `admin` role only (ADR 0007 §2, ADR
//! 0011 §6). The admin route table checks that before any handler runs. No
//! picker reads the notice list, so its trash asks for nothing more than the
//! list does.
//!
//! The record routes read their id as text and answer `404 not_found` for
//! one that cannot name a notice (the public API's id rule,
//! `crate::domain::v1_params::id`), never axum's plain-text `400`.

use axum::{
    Extension, Json,
    extract::{
        RawQuery,
        rejection::{JsonRejection, PathRejection},
    },
    http::StatusCode,
};
use loco_rs::{controller::middleware::request_id::LocoRequestId, prelude::*};
use sea_orm::{DatabaseConnection, DatabaseTransaction, sea_query::SelectStatement};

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
        notices::{LIST, NoticeInput, NoticePriority},
        v1_params,
    },
    dtos::admin::{
        error::{ErrorCode, ErrorEnvelope},
        list::{ListResponse, list_query_error_envelope},
        notices::{NoticeRequest, NoticeResponse},
        write::{UpdateRequest, field_error_envelope},
    },
    dtos::shared::{EventWallTime, WireTimeError},
    models::{global_trash::trashed_rows, notices, stale_save},
};

/// What the notice reads ask of the account: `edit notices` (ADR 0007 §4).
pub const READ: Requirement = Requirement::Permission(Permission::EditNotices);

/// What the notice writes ask of the account: `edit notices` (ADR 0007 §4,
/// "create, update, delete, restore"). It is [`READ`]: no picker reads the
/// notice list, so its trash filter asks for nothing more than the list does
/// (ADR 0011 §8), as the events' does.
pub const WRITE: Requirement = Requirement::Permission(Permission::EditNotices);

/// What a notice's history asks of the account: `edit notices`, which the
/// access map offers the notice list to (ADR 0007 §4, „Előzmények”).
pub const HISTORY: Requirement = Requirement::Permission(Permission::EditNotices);

/// What the permanent delete of a notice asks of the account: the `admin`
/// role, which no permission stands in for (ADR 0007 §2, ADR 0011 §6).
pub const PURGE: Requirement = Requirement::AdminRole;

/// The wire form of a notice: the allow-listed columns only (ADR 0005), with
/// the end of its visibility as the Budapest wall time of the stored instant,
/// and its version, the stored `updated_at` (ADR 0064).
///
/// - `notice`: the stored row.
///
/// # Errors
///
/// An internal error that names the notice's id, for a stored priority that
/// is none of the three, which the table's CHECK (`notices_priority_known`)
/// keeps out, and, with the [`WireTimeError`], for a stored end that has no
/// wall time of the wire's form (one outside the years 0001 to 9999, or with
/// a fraction of a second, which no write path stores): a defect in the
/// stored data, reported and never guessed or rounded.
fn notice_response(notice: notices::Model) -> Result<NoticeResponse> {
    let id = notice.id;
    let Some(priority) = NoticePriority::from_stored(&notice.priority) else {
        return Err(Error::string(&format!(
            "notice {id}: the stored priority is none of low, medium and high"
        )));
    };
    let visible_until = notice
        .visible_until
        .map(|instant| EventWallTime::from_instant(instant.to_utc()))
        .transpose()
        .map_err(|error: WireTimeError| {
            Error::string(&format!(
                "notice {id}: the stored visible_until has no wall time to send: {error}"
            ))
        })?;
    Ok(NoticeResponse {
        id,
        message: notice.message,
        link: notice.link,
        priority: priority.into(),
        visible_until,
        version: notice.updated_at.to_utc(),
        deleted: None,
    })
}

/// The id of the notice that the path names, or `None` when it cannot name
/// one: the public API's id rule (`crate::domain::v1_params::id`), so an
/// unusable id answers `404 not_found`, never axum's plain-text `400`.
///
/// - `id`: the path's id, as text, or why axum could not read it. A value
///   that is not UTF-8 after percent-decoding cannot be an id either.
fn notice_id(id: std::result::Result<Path<String>, PathRejection>) -> Option<i64> {
    id.ok().and_then(|Path(id)| v1_params::id(&id).ok())
}

/// `GET /api/admin/notices`: one page of the live notices, or of those in
/// the trash, and their total.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `raw`: the query string, still encoded: `page`, `perPage`, `sort`,
///   `order`, the `id` filter, the search `q` and the trash filter `trashed`
///   (`crate::domain::notices::LIST`).
///
/// A query that the list contract refuses answers its `422` envelope before
/// the database is asked anything. The trash needs no check of its own: the
/// route asks for [`READ`], which is [`WRITE`] (ADR 0011 §8).
///
/// # Errors
///
/// An internal error (`500`) when the database fails, or for a stored
/// priority that is none of the three.
#[debug_handler]
pub async fn list(State(ctx): State<AppContext>, RawQuery(raw): RawQuery) -> HandlerResult {
    let query = match list_query::parse(&LIST, raw.as_deref()) {
        Ok(query) => query,
        Err(error) => return Ok(envelope_response(list_query_error_envelope(&error))),
    };
    if query.in_trash() {
        let page = notices::Model::list_trashed_page(&ctx.db, &query).await?;
        let data = page
            .rows
            .into_iter()
            .map(|(notice, deletion)| {
                Ok(NoticeResponse {
                    deleted: Some(deletion_response(deletion)),
                    ..notice_response(notice)?
                })
            })
            .collect::<Result<Vec<_>>>()?;
        return Ok(format::json(ListResponse {
            data,
            total: page.total,
        })?);
    }
    let page = notices::Model::list_live_page(&ctx.db, &query).await?;
    let data = page
        .rows
        .into_iter()
        .map(notice_response)
        .collect::<Result<Vec<_>>>()?;
    Ok(format::json(ListResponse {
        data,
        total: page.total,
    })?)
}

/// `GET /api/admin/notices/{id}`: one live notice.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no live notice, or that cannot name one (the public
/// API's id rule, `crate::domain::v1_params::id`), answers `404 not_found`,
/// never axum's plain-text `400`.
///
/// # Errors
///
/// As for [`list`].
#[debug_handler]
pub async fn show(
    State(ctx): State<AppContext>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = notice_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    match notices::Model::find_live_by_id(&ctx.db, id).await {
        Ok(notice) => Ok(format::json(notice_response(notice)?)?),
        Err(ModelError::EntityNotFound) => Ok(error_response(ErrorCode::NotFound)),
        Err(error) => Err(error.into()),
    }
}

/// The checked fields of a notice save, or the `422` answer of the first
/// field that cannot be stored (recipe 12's second refusal).
///
/// - `request`: the body, read as sent.
///
/// The refusal is boxed: an answer is too large to return by value in a
/// `Result` (clippy's `result_large_err`).
fn checked_input(request: &NoticeRequest) -> std::result::Result<NoticeInput, Box<Response>> {
    NoticeInput::check(
        &request.message,
        request.link.as_deref(),
        request.priority.map(Into::into),
        request.visible_until.map(EventWallTime::wall),
    )
    .map_err(|error| Box::new(envelope_response(field_error_envelope(&error))))
}

/// `POST /api/admin/notices`: creates a notice, with its revision 1 and its
/// `create` entry, and answers `201` with the saved notice.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `session`: the checked admin session; its account is the actor, the
///   notice's `created_by` and `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record.
/// - `body`: the JSON body, or why axum could not read it.
///
/// A body that is not a [`NoticeRequest`] answers its `422` (or `413`)
/// envelope, and a field that cannot be stored its `422` on the field, both
/// before the database is asked anything.
///
/// # Errors
///
/// An internal error (`500`) when the database fails; nothing is written
/// then.
#[debug_handler]
pub async fn create(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    body: std::result::Result<Json<NoticeRequest>, JsonRejection>,
) -> HandlerResult {
    // The write contract's first two refusals, before any query: a body
    // that is not the DTO, then the first field that cannot be stored.
    let request = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let input = match checked_input(&request) {
        Ok(input) => input,
        Err(refusal) => return Ok(*refusal),
    };
    let actor = Actor::User(session.user.id);
    // A failed write drops `txn`, which rolls the row, the revision and the
    // entry back together (ADR 0011 §7).
    let txn = ctx.db.begin().await?;
    let notice = notices::Model::create(&txn, actor, &input, request_id_of(request_id)).await?;
    txn.commit().await?;
    Ok(format::render()
        .status(StatusCode::CREATED)
        .json(notice_response(notice)?)?)
}

/// `PUT /api/admin/notices/{id}`: saves the four fields of a live notice,
/// with its next revision and an `update` entry that lists the changed
/// fields, and answers `200` with the saved notice. With `revert_of` in the
/// body, the revision and the entry are a `revert` (ADR 0011 §4). The body
/// states the version of the notice that the form read (`version`, and
/// `overwrite` to save over a newer one on purpose; ADR 0064).
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `session`: the checked admin session; its account is the actor, the
///   notice's `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record.
/// - `id`: the path's id, as text, or why axum could not read it.
/// - `body`: the JSON body, or why axum could not read it.
///
/// An id that names no live notice, or that cannot name one, answers
/// `404 not_found`; a body or a field that cannot be stored answers as for
/// [`create`]; a version other than the stored one answers
/// `409 record_changed`, and a `revert_of` that names no revision of the
/// notice `422 invalid_revert_of`. Nothing is written then.
///
/// # Errors
///
/// An internal error (`500`) when the database fails; nothing is written
/// then.
#[debug_handler]
pub async fn update(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
    body: std::result::Result<Json<UpdateRequest<NoticeRequest>>, JsonRejection>,
) -> HandlerResult {
    let Some(id) = notice_id(id) else {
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
    let input = match checked_input(&request) {
        Ok(input) => input,
        Err(refusal) => return Ok(*refusal),
    };
    let actor = Actor::User(session.user.id);
    let txn = ctx.db.begin().await?;
    // The row stays locked from the version check to the commit, so no other
    // save comes in between (ADR 0064). The edit's `UPDATE` matches only a
    // live row, so a notice trashed between the read and the write is a
    // `404` too.
    let saved = async {
        stale_save::lock_and_check::<notices::Entity>(&txn, id, based_on).await?;
        notices::Model::find_live_by_id(&txn, id)
            .await?
            .into_active_model()
            .edit(&txn, actor, &input, revert_of, request_id_of(request_id))
            .await
    }
    .await;
    match saved {
        Ok(notice) => {
            txn.commit().await?;
            Ok(format::json(notice_response(notice)?)?)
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

/// `DELETE /api/admin/notices/{id}`: moves a live notice to the trash, with
/// a `delete` entry and no revision, and answers `200` with the notice.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `session`: the checked admin session; its account is the actor, the
///   notice's `deleted_by`.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no live notice, or that cannot name one, answers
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
    let Some(id) = notice_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match delete_notice(&ctx.db, actor, request_id_of(request_id), id).await? {
        Ok(notice) => Ok(format::json(notice_response(notice)?)?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// `POST /api/admin/notices/{id}/restore`: brings a notice back from the
/// trash, with a `restore` entry and no revision, and answers `200` with the
/// notice.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `session`: the checked admin session; its account is the actor, the
///   notice's `updated_by`.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no notice in the trash, a live notice's included, or
/// that cannot name one, answers `404 not_found`.
///
/// # Errors
///
/// As for [`delete`].
#[debug_handler]
pub async fn restore(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = notice_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match restore_notice(&ctx.db, actor, request_id_of(request_id), id).await? {
        Ok(notice) => Ok(format::json(notice_response(notice)?)?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// `POST /api/admin/notices/{id}/purge`, „Végleges törlés”: deletes a
/// notice in the trash for good, with its revisions, writes a `purge` entry
/// that keeps its message, and answers `204 No Content` (ADR 0011 §6).
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `session`: the checked admin session, of an account with the `admin`
///   role ([`PURGE`]); its account is the actor.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no notice in the trash, a live notice's included, or
/// that cannot name one, answers `404 not_found`: a notice is always moved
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
    let Some(id) = notice_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match purge_notice(&ctx.db, actor, request_id_of(request_id), id).await? {
        Ok(()) => Ok(format::render().status(StatusCode::NO_CONTENT).empty()?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// Ends the transaction of one trash step and says what became of the
/// notice: `txn` is committed when the step went through, and rolled back
/// when it did not.
///
/// - `txn`: the step's transaction.
/// - `done`: the step's outcome.
///
/// A missing notice, or one in the other state, is the refusal
/// `404 not_found`, which every step of the trash answers for it; no other
/// refusal exists for a notice.
///
/// # Errors
///
/// The step's own error, other than [`ModelError::EntityNotFound`], or the
/// commit's or the rollback's.
async fn end_step<T>(txn: DatabaseTransaction, done: ModelResult<T>) -> Result<StepOutcome<T>> {
    match done {
        Ok(value) => {
            txn.commit().await?;
            Ok(Ok(value))
        }
        Err(ModelError::EntityNotFound) => {
            txn.rollback().await?;
            Ok(Err(ErrorEnvelope::new(ErrorCode::NotFound)))
        }
        Err(error) => Err(error.into()),
    }
}

/// Moves one notice to the trash in a transaction of its own, for
/// [`delete`] and for the bulk delete ([`NoticeTrash`]): the deleted notice,
/// or the refusal that [`delete`] documents.
///
/// - `db`: the pool.
/// - `actor`: who deletes it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the notice's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn delete_notice(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<notices::Model>> {
    let txn = db.begin().await?;
    let deleted = match notices::Model::find_live_by_id(&txn, id).await {
        Ok(notice) => {
            notice
                .into_active_model()
                .move_to_trash(&txn, actor, request_id)
                .await
        }
        Err(error) => Err(error),
    };
    end_step(txn, deleted).await
}

/// Restores one notice in a transaction of its own, for [`restore`], the
/// bulk restore and the global trash ([`NoticeTrash`]): the restored notice,
/// or the refusal that [`restore`] documents.
///
/// - `db`: the pool.
/// - `actor`: who restores it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the notice's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn restore_notice(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<notices::Model>> {
    let txn = db.begin().await?;
    let restored = match notices::Model::find_trashed_by_id(&txn, id).await {
        Ok(notice) => {
            notice
                .into_active_model()
                .restore(&txn, actor, request_id)
                .await
        }
        Err(error) => Err(error),
    };
    end_step(txn, restored).await
}

/// Deletes one notice for good in a transaction of its own, for [`purge`]
/// and for the global trash ([`NoticeTrash`]), or says why not, as [`purge`]
/// documents.
///
/// - `db`: the pool.
/// - `actor`: who deletes it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the notice's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn purge_notice(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<()>> {
    // The purge marks this transaction as a permanent delete, so it is the
    // outermost one (`activity_log::with_permanent_delete_flag`).
    let txn = db.begin().await?;
    let purged = match notices::Model::find_trashed_by_id(&txn, id).await {
        Ok(notice) => {
            notice
                .into_active_model()
                .purge(&txn, actor, request_id)
                .await
        }
        Err(error) => Err(error),
    };
    end_step(txn, purged.map(|_| ())).await
}

/// The notices as a type with a trash (`super::trash::REGISTRY`).
#[derive(Debug, Clone, Copy, Default)]
pub struct NoticeTrash;

#[async_trait::async_trait]
impl TrashedType for NoticeTrash {
    fn resource(&self) -> &'static str {
        "notices"
    }

    fn restore_requires(&self) -> Requirement {
        WRITE
    }

    fn rows(&self) -> ModelResult<SelectStatement> {
        trashed_rows::<notices::Entity>(self.resource())
    }

    async fn move_to_trash(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        let deleted = delete_notice(&caller.ctx.db, caller.actor(), request_id, id).await?;
        Ok(deleted.map(|_| ()))
    }

    async fn restore(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        let restored = restore_notice(&caller.ctx.db, caller.actor(), request_id, id).await?;
        Ok(restored.map(|_| ()))
    }

    async fn purge(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        purge_notice(&caller.ctx.db, caller.actor(), request_id, id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_of_the_trash_asks_for_what_its_steps_ask() {
        // ADR 0011 §8: the trash of a resource needs its write permission.
        // The list route asks for `READ` and checks nothing more in the
        // trash, which holds only while the two are one requirement.
        assert_eq!(READ, WRITE);
        assert_eq!(NoticeTrash.restore_requires(), WRITE);
        assert_eq!(NoticeTrash.resource(), "notices");
    }

    /// A stored notice of the tests, with the priority and the end given.
    fn stored(priority: &str, visible_until: Option<&str>) -> notices::Model {
        notices::Model {
            created_at: "2026-12-18T08:00:00Z".parse().expect("RFC 3339"),
            updated_at: "2026-12-18T09:00:00.5Z".parse().expect("RFC 3339"),
            id: 3,
            message: "Zárva".to_owned(),
            link: None,
            priority: priority.to_owned(),
            visible_until: visible_until.map(|text| text.parse().expect("RFC 3339")),
            created_by: None,
            updated_by: None,
            deleted_at: None,
            deleted_by: None,
        }
    }

    #[test]
    fn a_stored_priority_outside_the_three_is_a_server_error_never_a_guess() {
        let response = notice_response(stored("medium", Some("2026-12-24T12:00:00+01:00")))
            .expect("a priority of the three");
        // The stored instant goes out as Budapest's wall time.
        assert_eq!(
            response.visible_until,
            Some("2026-12-24 12:00:00".parse().expect("a wall time"))
        );
        assert_eq!(
            response.version,
            "2026-12-18T09:00:00.5Z"
                .parse::<chrono::DateTime<chrono::Utc>>()
                .expect("RFC 3339")
        );
        assert_eq!(
            notice_response(stored("low", None))
                .expect("no end")
                .visible_until,
            None
        );
        let error = notice_response(stored("urgent", None)).expect_err("not one of the three");
        assert!(error.to_string().contains("notice 3"), "{error}");
    }

    #[test]
    fn a_stored_end_without_a_wall_time_of_the_wire_is_a_server_error_never_rounded() {
        // No write path stores either: a fraction of a second, and an
        // instant whose Budapest year is 10000.
        for end in ["2026-12-24T11:00:00.5Z", "9999-12-31T23:30:00Z"] {
            let error = notice_response(stored("high", Some(end))).expect_err(end);
            assert!(
                error
                    .to_string()
                    .contains("notice 3: the stored visible_until has no wall time to send"),
                "{end}: {error}"
            );
        }
    }
}
