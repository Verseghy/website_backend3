//! The school calendar's events, „események”, of the admin API (parity
//! EVT-01 to EVT-04): the list, `GET /api/admin/events`, one event,
//! `GET /api/admin/events/{id}`, its create and edit,
//! `POST /api/admin/events` and `PUT /api/admin/events/{id}`, and the trash
//! (parity NEW-05, SHR-12): `DELETE /api/admin/events/{id}`,
//! `POST .../{id}/restore` and `POST .../{id}/purge`.
//!
//! Both reads follow the shared admin list contract (recipe 11 of the
//! project skill), as the labels and the authors do: the query is checked
//! against [`crate::domain::events::LIST`], and a refused one is a `422`
//! envelope that names the parameter. By default the events come by start,
//! the latest first (EVT-01), then by id descending (SHR-03), 25 to a page
//! (SHR-02), and `q` searches their titles and descriptions (EVT-01,
//! SHR-04). An event in the trash is neither listed nor read: the record
//! route answers `404 not_found` for it, as for an id that never existed.
//! The one way to see it is `trashed=true`, the list's „Lomtár” filter
//! (ADR 0011 §8): the events in the trash instead of the live ones, with the
//! same sorts and search, each with when and by whom it was deleted
//! ([`events::Model::list_trashed_page`]).
//!
//! An event's start and end go out as the Europe/Budapest wall times that
//! the school's clocks showed, `YYYY-MM-DD HH:MM:SS`, built from the stored
//! instants by `EventWallTime::from_instant` (ADR 0010, ADR 0005 §3); this
//! module neither formats nor converts a time itself. A stored instant that
//! has no wall time of that form is a defect in the stored data, answered as
//! a server error (recipe 1 step 6).
//!
//! The writes follow the shared write contract (recipe 12 of the project
//! skill), as the labels' do: a body that is not the DTO is refused first,
//! then the first field that cannot be stored, in the form's order
//! (`crate::domain::events::EventInput::check`), all before the database is
//! asked; the row, its revision and its activity entry are written in one
//! transaction (ADR 0011 §7), and an update states the version that it is
//! based on (ADR 0064). The start and the end come in as the wall times
//! that the editor typed, and the domain converts each to its instant
//! through `crate::domain::budapest` (ADR 0010 point 6): a time that the
//! spring change skips is `422 field_invalid_time` on its field, and an end
//! before the start `422 event.ends_before_start` on the end.
//!
//! The trash follows the shared trash convention (recipe 13 of the project
//! skill; `crate::models::trash`), as the labels' does, with no refusal of
//! its own: no other row refers to an event, no unique index covers its
//! columns, and it owns no file (ADR 0011 §3, §6; `crate::models::events`).
//! None of its routes reads a body. Each acts on an event in one state, and
//! answers `404 not_found` for an event in the other one, as for a missing
//! event:
//!
//! - the delete moves a live event to the trash and answers `200` with it;
//! - the restore brings a trashed event back and answers `200` with it;
//! - the purge, „Végleges törlés”, deletes a trashed event and its
//!   revisions and answers `204`: there is no event left to send (EVT-04).
//!
//! The list's bulk delete and its undo, `POST /api/admin/events/delete` and
//! `POST /api/admin/events/restore` (ADR 0056), and the global trash take
//! events through the same functions ([`EventTrash`], `super::trash`).
//!
//! Who may call them: every route but the purge ([`READ`], [`WRITE`],
//! [`HISTORY`]) an account with `edit events`, the secretary's permission
//! (ADR 0007 §3, §4), the delete and the restore included; the purge
//! ([`PURGE`]) the `admin` role only (ADR 0007 §2, ADR 0011 §6). The admin
//! route table checks that before any handler runs. No picker reads the
//! event list, so its trash asks for nothing more than the list does.
//!
//! The record routes read their id as text and answer `404 not_found` for
//! one that cannot name an event (the public API's id rule,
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
        events::{EventInput, LIST},
        list_query, v1_params,
    },
    dtos::{
        admin::{
            error::{ErrorCode, ErrorEnvelope},
            events::{EventRequest, EventResponse, event_input_envelope},
            list::{ListResponse, list_query_error_envelope},
            write::UpdateRequest,
        },
        shared::{EventWallTime, WireTimeError},
    },
    models::{events, global_trash::trashed_rows, stale_save},
};

/// What the event reads ask of the account: `edit events` (ADR 0007 §4).
pub const READ: Requirement = Requirement::Permission(Permission::EditEvents);

/// What the event writes ask of the account: `edit events` (ADR 0007 §4,
/// "create, update, delete, restore"). It is [`READ`]: no picker reads the
/// event list, so its trash filter asks for nothing more than the list does
/// (ADR 0011 §8), as the accounts' does.
pub const WRITE: Requirement = Requirement::Permission(Permission::EditEvents);

/// What an event's history asks of the account: `edit events`, which the
/// access map offers the event list to (ADR 0007 §4, „Előzmények”).
pub const HISTORY: Requirement = Requirement::Permission(Permission::EditEvents);

/// What the permanent delete of an event asks of the account: the `admin`
/// role, which no permission stands in for (ADR 0007 §2, ADR 0011 §6).
pub const PURGE: Requirement = Requirement::AdminRole;

/// The wire form of an event: the allow-listed columns only (ADR 0005), with
/// the start and the end as Budapest wall times, and its version, the
/// stored `updated_at` (ADR 0064).
///
/// - `event`: the stored row.
///
/// # Errors
///
/// An internal error that names the event's id and the [`WireTimeError`],
/// for a stored start or end that has no wall time of the wire's form (one
/// outside the years 0001 to 9999, or with a fraction of a second, which no
/// write path stores): a defect in the stored data, reported and never
/// rounded.
fn event_response(event: events::Model) -> Result<EventResponse> {
    let id = event.id;
    let wall = |instant: DateTimeWithTimeZone, column: &str| {
        EventWallTime::from_instant(instant.to_utc()).map_err(|error: WireTimeError| {
            Error::string(&format!(
                "event {id}: the stored {column} has no wall time to send: {error}"
            ))
        })
    };
    Ok(EventResponse {
        starts_at: wall(event.starts_at, "starts_at")?,
        ends_at: wall(event.ends_at, "ends_at")?,
        id,
        title: event.title,
        description: event.description,
        color: event.color,
        version: event.updated_at.to_utc(),
        deleted: None,
    })
}

/// The id of the event that the path names, or `None` when it cannot name
/// one: the public API's id rule (`crate::domain::v1_params::id`), so an
/// unusable id answers `404 not_found`, never axum's plain-text `400`.
///
/// - `id`: the path's id, as text, or why axum could not read it. A value
///   that is not UTF-8 after percent-decoding cannot be an id either.
fn event_id(id: std::result::Result<Path<String>, PathRejection>) -> Option<i64> {
    id.ok().and_then(|Path(id)| v1_params::id(&id).ok())
}

/// `GET /api/admin/events`: one page of the live events, or of those in the
/// trash, and their total.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `raw`: the query string, still encoded: `page`, `perPage`, `sort`,
///   `order`, the `id` filter, the search `q` and the trash filter `trashed`
///   (`crate::domain::events::LIST`).
///
/// A query that the list contract refuses answers its `422` envelope before
/// the database is asked anything. The trash needs no check of its own: the
/// route asks for [`READ`], which is [`WRITE`] (ADR 0011 §8).
///
/// # Errors
///
/// An internal error (`500`) when the database fails, or for a stored start
/// or end that has no wall time of the wire's form.
#[debug_handler]
pub async fn list(State(ctx): State<AppContext>, RawQuery(raw): RawQuery) -> HandlerResult {
    let query = match list_query::parse(&LIST, raw.as_deref()) {
        Ok(query) => query,
        Err(error) => return Ok(envelope_response(list_query_error_envelope(&error))),
    };
    if query.in_trash() {
        let page = events::Model::list_trashed_page(&ctx.db, &query).await?;
        let data = page
            .rows
            .into_iter()
            .map(|(event, deletion)| {
                Ok(EventResponse {
                    deleted: Some(deletion_response(deletion)),
                    ..event_response(event)?
                })
            })
            .collect::<Result<Vec<_>>>()?;
        return Ok(format::json(ListResponse {
            data,
            total: page.total,
        })?);
    }
    let page = events::Model::list_live_page(&ctx.db, &query).await?;
    let data = page
        .rows
        .into_iter()
        .map(event_response)
        .collect::<Result<Vec<_>>>()?;
    Ok(format::json(ListResponse {
        data,
        total: page.total,
    })?)
}

/// `GET /api/admin/events/{id}`: one live event.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no live event, or that cannot name one (the public API's
/// id rule, `crate::domain::v1_params::id`), answers `404 not_found`, never
/// axum's plain-text `400`.
///
/// # Errors
///
/// As for [`list`].
#[debug_handler]
pub async fn show(
    State(ctx): State<AppContext>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = event_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    match events::Model::find_live_by_id(&ctx.db, id).await {
        Ok(event) => Ok(format::json(event_response(event)?)?),
        Err(ModelError::EntityNotFound) => Ok(error_response(ErrorCode::NotFound)),
        Err(error) => Err(error.into()),
    }
}

/// The checked fields of an event save, or the `422` answer of the first
/// field that cannot be stored (recipe 12's second refusal).
///
/// - `request`: the body, read as sent.
///
/// The refusal is boxed: an answer is too large to return by value in a
/// `Result` (clippy's `result_large_err`).
fn checked_input(request: &EventRequest) -> std::result::Result<EventInput, Box<Response>> {
    EventInput::check(
        &request.title,
        request.description.as_deref(),
        &request.color,
        request.starts_at.wall(),
        request.ends_at.wall(),
    )
    .map_err(|error| Box::new(envelope_response(event_input_envelope(&error))))
}

/// `POST /api/admin/events`: creates an event, with its revision 1 and its
/// `create` entry, and answers `201` with the saved event.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `session`: the checked admin session; its account is the actor, the
///   event's `created_by` and `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record.
/// - `body`: the JSON body, or why axum could not read it.
///
/// A body that is not an [`EventRequest`] answers its `422` (or `413`)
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
    body: std::result::Result<Json<EventRequest>, JsonRejection>,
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
    let event = events::Model::create(&txn, actor, &input, request_id_of(request_id)).await?;
    txn.commit().await?;
    Ok(format::render()
        .status(StatusCode::CREATED)
        .json(event_response(event)?)?)
}

/// `PUT /api/admin/events/{id}`: saves the five fields of a live event, with
/// its next revision and an `update` entry that lists the changed fields, and
/// answers `200` with the saved event. With `revert_of` in the body, the
/// revision and the entry are a `revert` (ADR 0011 §4). The body states the
/// version of the event that the form read (`version`, and `overwrite` to
/// save over a newer one on purpose; ADR 0064).
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `session`: the checked admin session; its account is the actor, the
///   event's `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record.
/// - `id`: the path's id, as text, or why axum could not read it.
/// - `body`: the JSON body, or why axum could not read it.
///
/// An id that names no live event, or that cannot name one, answers
/// `404 not_found`; a body or a field that cannot be stored answers as for
/// [`create`]; a version other than the stored one answers
/// `409 record_changed`, and a `revert_of` that names no revision of the
/// event `422 invalid_revert_of`. Nothing is written then.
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
    body: std::result::Result<Json<UpdateRequest<EventRequest>>, JsonRejection>,
) -> HandlerResult {
    let Some(id) = event_id(id) else {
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
    // live row, so an event trashed between the read and the write is a
    // `404` too.
    let saved = async {
        stale_save::lock_and_check::<events::Entity>(&txn, id, based_on).await?;
        events::Model::find_live_by_id(&txn, id)
            .await?
            .into_active_model()
            .edit(&txn, actor, &input, revert_of, request_id_of(request_id))
            .await
    }
    .await;
    match saved {
        Ok(event) => {
            txn.commit().await?;
            Ok(format::json(event_response(event)?)?)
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

/// `DELETE /api/admin/events/{id}`: moves a live event to the trash, with a
/// `delete` entry and no revision, and answers `200` with the event.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `session`: the checked admin session; its account is the actor, the
///   event's `deleted_by`.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no live event, or that cannot name one, answers
/// `404 not_found`.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// activity entry, which rolls the delete back, or for a stored start or end
/// that has no wall time of the wire's form.
#[debug_handler]
pub async fn delete(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = event_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match delete_event(&ctx.db, actor, request_id_of(request_id), id).await? {
        Ok(event) => Ok(format::json(event_response(event)?)?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// `POST /api/admin/events/{id}/restore`: brings an event back from the
/// trash, with a `restore` entry and no revision, and answers `200` with the
/// event.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `session`: the checked admin session; its account is the actor, the
///   event's `updated_by`.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no event in the trash, a live event's included, or that
/// cannot name one, answers `404 not_found`.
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
    let Some(id) = event_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match restore_event(&ctx.db, actor, request_id_of(request_id), id).await? {
        Ok(event) => Ok(format::json(event_response(event)?)?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// `POST /api/admin/events/{id}/purge`, „Végleges törlés”: deletes an event
/// in the trash for good, with its revisions, writes a `purge` entry that
/// keeps its title, and answers `204 No Content` (ADR 0011 §6, parity
/// EVT-04).
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `session`: the checked admin session, of an account with the `admin`
///   role ([`PURGE`]); its account is the actor.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no event in the trash, a live event's included, or that
/// cannot name one, answers `404 not_found`: an event is always moved to the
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
    let Some(id) = event_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match purge_event(&ctx.db, actor, request_id_of(request_id), id).await? {
        Ok(()) => Ok(format::render().status(StatusCode::NO_CONTENT).empty()?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// Ends the transaction of one trash step and says what became of the
/// event: `txn` is committed when the step went through, and rolled back
/// when it did not.
///
/// - `txn`: the step's transaction.
/// - `done`: the step's outcome.
///
/// A missing event, or one in the other state, is the refusal
/// `404 not_found`, which every step of the trash answers for it; no other
/// refusal exists for an event.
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

/// Moves one event to the trash in a transaction of its own, for [`delete`]
/// and for the bulk delete ([`EventTrash`]): the deleted event, or the
/// refusal that [`delete`] documents.
///
/// - `db`: the pool.
/// - `actor`: who deletes it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the event's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn delete_event(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<events::Model>> {
    let txn = db.begin().await?;
    let deleted = match events::Model::find_live_by_id(&txn, id).await {
        Ok(event) => {
            event
                .into_active_model()
                .move_to_trash(&txn, actor, request_id)
                .await
        }
        Err(error) => Err(error),
    };
    end_step(txn, deleted).await
}

/// Restores one event in a transaction of its own, for [`restore`], the bulk
/// restore and the global trash ([`EventTrash`]): the restored event, or the
/// refusal that [`restore`] documents.
///
/// - `db`: the pool.
/// - `actor`: who restores it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the event's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn restore_event(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<events::Model>> {
    let txn = db.begin().await?;
    let restored = match events::Model::find_trashed_by_id(&txn, id).await {
        Ok(event) => {
            event
                .into_active_model()
                .restore(&txn, actor, request_id)
                .await
        }
        Err(error) => Err(error),
    };
    end_step(txn, restored).await
}

/// Deletes one event for good in a transaction of its own, for [`purge`] and
/// for the global trash ([`EventTrash`]), or says why not, as [`purge`]
/// documents.
///
/// - `db`: the pool.
/// - `actor`: who deletes it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the event's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn purge_event(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<()>> {
    // The purge marks this transaction as a permanent delete, so it is the
    // outermost one (`activity_log::with_permanent_delete_flag`).
    let txn = db.begin().await?;
    let purged = match events::Model::find_trashed_by_id(&txn, id).await {
        Ok(event) => {
            event
                .into_active_model()
                .purge(&txn, actor, request_id)
                .await
        }
        Err(error) => Err(error),
    };
    end_step(txn, purged.map(|_| ())).await
}

/// The events as a type with a trash (`super::trash::REGISTRY`).
#[derive(Debug, Clone, Copy, Default)]
pub struct EventTrash;

#[async_trait::async_trait]
impl TrashedType for EventTrash {
    fn resource(&self) -> &'static str {
        "events"
    }

    fn restore_requires(&self) -> Requirement {
        WRITE
    }

    fn rows(&self) -> ModelResult<SelectStatement> {
        trashed_rows::<events::Entity>(self.resource())
    }

    async fn move_to_trash(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        let deleted = delete_event(&caller.ctx.db, caller.actor(), request_id, id).await?;
        Ok(deleted.map(|_| ()))
    }

    async fn restore(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        let restored = restore_event(&caller.ctx.db, caller.actor(), request_id, id).await?;
        Ok(restored.map(|_| ()))
    }

    async fn purge(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        purge_event(&caller.ctx.db, caller.actor(), request_id, id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_of_the_trash_asks_for_what_its_steps_ask() {
        // ADR 0011 §8: the trash of a resource needs its write permission.
        // The list route asks for `READ` and checks nothing more in the
        // trash, which holds only while the two are one requirement: a
        // picker that widened `READ` would need the labels' `403` first.
        assert_eq!(READ, WRITE);
        assert_eq!(EventTrash.restore_requires(), WRITE);
    }
}
