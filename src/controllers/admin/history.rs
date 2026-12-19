//! A record's history, „Előzmények”, of the admin API (parity NEW-06, NEW-07;
//! ADR 0011 §4, §5, §8): what the history panel of every edit page reads. The
//! three handlers are generic over the entity, so a resource adds its history
//! with three lines of the route table (recipe 14 of the project skill):
//!
//! - [`revisions`], `GET /api/admin/<resource>/{id}/revisions`: the record's
//!   revisions, newest first, a page at a time;
//! - [`revision`], `GET /api/admin/<resource>/{id}/revisions/{no}`: the plain
//!   fields that the record had at one of them, upcast to their current
//!   shape;
//! - [`activity`], `GET /api/admin/<resource>/{id}/activity`: the record's
//!   activity entries, newest first, a page at a time.
//!
//! The two lists follow the shared admin list contract (recipe 11) and take
//! no filter. Each answers `404 not_found` for an id or a number that can
//! name nothing, for a record that does not show its history, and for a
//! revision that the record does not have. Which records show it is the
//! entity's [`HistoryOwner`] rule:
//!
//! - an entity with a trash (`models::trash::Trashable`): a record that is
//!   outside the trash. A missing or trashed one answers `404`, a trashed
//!   account too, although its record route still shows it: only the edit
//!   page has the panel, and an account in the trash has none.
//! - the site settings, one record without a trash: record 1, always, an
//!   empty history before its first save included, as its record route
//!   answers the empty record then; every other id answers `404`.
//!
//! Who may call them: the accounts that the resource's `list` is offered to
//! (ADR 0007 §4, „Előzmények”), so never a picker's permission (research:
//! DECISIONS R35 (D153)).
//!
//! **Rich text.** Stored HTML may not leave the server, least of all that of
//! an `import_original` revision, which no sanitiser has seen: the panel
//! shows only the server's sanitised display copy (ADR 0011 §4;
//! `docs/design/editor.md` §12.3). Nothing makes that copy yet, so
//! [`revision`] leaves out the fields that the snapshot type names as rich
//! text ([`rules::ordered_fields`]).
//!
//! The handlers have no `#[debug_handler]`, which takes no generic function.

use axum::extract::{RawQuery, rejection::PathRejection};
use loco_rs::prelude::*;

use super::{envelope_response, error_response};
use crate::{
    controllers::error::HandlerResult,
    domain::{history as rules, list_query, revision::RevisionSnapshot, v1_params},
    dtos::admin::{
        error::ErrorCode,
        history::{
            ActivityEntryResponse, RevisionFieldResponse, RevisionFieldsResponse, RevisionResponse,
        },
        list::{ListResponse, list_query_error_envelope},
        trash::DeletionResponse,
    },
    models::{
        history::{self, HistoryEntry, HistoryOwner, HistoryRevision},
        trash::Deletion,
    },
};

/// The wire form of a trashed record's deletion, for the lists that offer the
/// trash filter (ADR 0011 §8).
///
/// - `deletion`: when the record was deleted, and by whom.
pub(super) fn deletion_response(deletion: Deletion) -> DeletionResponse {
    DeletionResponse {
        at: deletion.at.to_utc(),
        by: deletion.by.into(),
    }
}

/// The wire form of a listed revision.
///
/// - `revision`: the revision as read.
fn revision_response(revision: HistoryRevision) -> RevisionResponse {
    RevisionResponse {
        revision_no: revision.revision_no,
        created_at: revision.created_at.to_utc(),
        reason: revision.reason.into(),
        actor: revision.actor.into(),
    }
}

/// The wire form of a listed activity entry.
///
/// - `entry`: the entry as read.
pub(super) fn entry_response(entry: HistoryEntry) -> ActivityEntryResponse {
    ActivityEntryResponse {
        id: entry.id,
        occurred_at: entry.occurred_at.to_utc(),
        action: entry.action.into(),
        actor: entry.actor.into(),
        changed_fields: entry.changed_fields,
        revision_no: entry.revision_no,
        parent_change: entry.parent_change.map(Into::into),
    }
}

/// `GET /api/admin/<resource>/{id}/revisions`: one page of a live record's
/// revisions, without their fields, and their total.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `id`: the path's id, as text, or why axum could not read it.
/// - `raw`: the query string, still encoded: `page`, `perPage`, `sort` and
///   `order` ([`rules::REVISIONS`]).
///
/// The refusals, in order: `404 not_found` for an id that cannot name a
/// record, the `422` of a query that the list contract refuses, and
/// `404 not_found` for a record that does not show its history
/// ([`HistoryOwner::shows_history`]): one that is missing or in the trash.
///
/// # Errors
///
/// An internal error (`500`) when the database fails.
pub async fn revisions<E: HistoryOwner>(
    State(ctx): State<AppContext>,
    id: std::result::Result<Path<String>, PathRejection>,
    RawQuery(raw): RawQuery,
) -> HandlerResult {
    let Some(id) = id.ok().and_then(|Path(id)| v1_params::id(&id).ok()) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let query = match list_query::parse(&rules::REVISIONS, raw.as_deref()) {
        Ok(query) => query,
        Err(error) => return Ok(envelope_response(list_query_error_envelope(&error))),
    };
    if !E::shows_history(&ctx.db, id).await? {
        return Ok(error_response(ErrorCode::NotFound));
    }
    let page = history::revisions_page(&ctx.db, E::Snapshot::ENTITY_TYPE, id, &query).await?;
    Ok(format::json(ListResponse {
        data: page.rows.into_iter().map(revision_response).collect(),
        total: page.total,
    })?)
}

/// `GET /api/admin/<resource>/{id}/revisions/{no}`: the fields that a live
/// record had at one of its revisions, without its rich text.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `path`: the path's id and revision number, as text, or why axum could
///   not read them.
///
/// Answers `404 not_found` for an id or a number that can name nothing, for a
/// record that does not show its history (missing or in the trash), and for
/// a revision that the record does not have.
///
/// # Errors
///
/// An internal error (`500`) when the database fails or the stored snapshot
/// cannot be upcast.
pub async fn revision<E: HistoryOwner>(
    State(ctx): State<AppContext>,
    path: std::result::Result<Path<(String, String)>, PathRejection>,
) -> HandlerResult {
    let named = path
        .ok()
        .and_then(|Path((id, no))| Some((v1_params::id(&id).ok()?, rules::revision_no(&no)?)));
    let Some((id, revision_no)) = named else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    if !E::shows_history(&ctx.db, id).await? {
        return Ok(error_response(ErrorCode::NotFound));
    }
    match history::snapshot_fields::<E::Snapshot>(&ctx.db, id, revision_no).await {
        Ok(fields) => Ok(format::json(RevisionFieldsResponse {
            revision_no,
            fields: fields
                .into_iter()
                .map(|field| RevisionFieldResponse {
                    name: field.name.to_owned(),
                    value: field.value,
                    purged_ids: field.purged_ids,
                })
                .collect(),
        })?),
        Err(ModelError::EntityNotFound) => Ok(error_response(ErrorCode::NotFound)),
        Err(error) => Err(error.into()),
    }
}

/// `GET /api/admin/<resource>/{id}/activity`: one page of the activity
/// entries about a live record and their total.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `id`: the path's id, as text, or why axum could not read it.
/// - `raw`: the query string, still encoded: `page`, `perPage`, `sort` and
///   `order` ([`rules::ACTIVITY`]).
///
/// The refusals are those of [`revisions`].
///
/// # Errors
///
/// An internal error (`500`) when the database fails.
pub async fn activity<E: HistoryOwner>(
    State(ctx): State<AppContext>,
    id: std::result::Result<Path<String>, PathRejection>,
    RawQuery(raw): RawQuery,
) -> HandlerResult {
    let Some(id) = id.ok().and_then(|Path(id)| v1_params::id(&id).ok()) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let query = match list_query::parse(&rules::ACTIVITY, raw.as_deref()) {
        Ok(query) => query,
        Err(error) => return Ok(envelope_response(list_query_error_envelope(&error))),
    };
    if !E::shows_history(&ctx.db, id).await? {
        return Ok(error_response(ErrorCode::NotFound));
    }
    let page = history::activity_page(&ctx.db, E::Snapshot::ENTITY_TYPE, id, &query).await?;
    Ok(format::json(ListResponse {
        data: page.rows.into_iter().map(entry_response).collect(),
        total: page.total,
    })?)
}
