//! A record's history, „Előzmények”, of the admin API (parity NEW-06, NEW-07;
//! ADR 0011 §4, §5, §8): what the history panel of every edit page reads. The
//! handlers are generic over the entity, so a resource adds its history with
//! three lines of the route table, or four when it has a rich-text body
//! (recipe 14 of the project skill):
//!
//! - [`revisions`], `GET /api/admin/<resource>/{id}/revisions`: the record's
//!   revisions, newest first, a page at a time;
//! - [`revision`], `GET /api/admin/<resource>/{id}/revisions/{no}`: the
//!   fields that the record had at one of them, upcast to their current
//!   shape, with the display copy of its rich text;
//! - [`raw`], `GET /api/admin/<resource>/{id}/revisions/{no}/raw`, for posts
//!   and pages: the legacy body of an `import_original` revision, as a file;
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
//! **Rich text.** Stored HTML may not reach a page, least of all that of
//! an `import_original` revision, which no sanitiser has seen: the panel
//! shows only the server's sanitised display copy (ADR 0011 §4;
//! `docs/design/editor.md` §12.3, §12.4). So [`revision`] sends, for each
//! field that the snapshot type names as rich text ([`rules::ordered_fields`]),
//! the copy that the read path makes (`models::content_serve`):
//! `S(content)`, or `S(normalise(raw))` for an `import_original` revision,
//! made under the sanitiser's permits and cached as a row's copy is. A
//! copy that gets no turn in time answers `503 server_busy`, and a body that
//! the sanitiser refuses goes out empty (D97), with the refusal's reason
//! beside it, as the editor's read sends it (D325), so that the panel marks
//! the version and asks before a revert loads it ("Mark it and warn before
//! a revert", research: DECISIONS R70 (D327)).
//!
//! **The raw download.** What the old site stored is worth having when the
//! display copy lost something, so [`raw`] sends the bytes of an
//! `import_original` revision, and of no other, as a text file that a browser
//! saves and never shows (editor.md §12.3, "Raw bytes"). Its headers say so
//! three times: `text/plain`, `attachment` and `nosniff`.
//!
//! The handlers have no `#[debug_handler]`, which takes no generic function.

use axum::{
    extract::{RawQuery, rejection::PathRejection},
    http::{
        HeaderValue,
        header::{CONTENT_DISPOSITION, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS},
    },
};
use loco_rs::prelude::*;
use serde_json::Value;

use super::{content_serving, envelope_response, error_response, server_busy_response};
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
        content_serve::RevisionBody,
        history::{self, HistoryEntry, HistoryOwner, HistoryRevision, RevisionField},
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

/// What a revision's path names: the record's id and the revision's number.
type RevisionPath = std::result::Result<Path<(String, String)>, PathRejection>;

/// The id and the number of a revision's path; `None` when either can name
/// nothing.
///
/// - `path`: both as text, or why axum could not read them.
fn named_revision(path: RevisionPath) -> Option<(i64, i32)> {
    let Path((id, no)) = path.ok()?;
    Some((v1_params::id(&id).ok()?, rules::revision_no(&no)?))
}

/// `GET /api/admin/<resource>/{id}/revisions/{no}`: the fields that a live
/// record had at one of its revisions, with the display copy of its rich
/// text in place of the stored HTML.
///
/// - `ctx`: the application context; the handler takes the database, and
///   for a snapshot with rich text the cache and the read path, from it.
/// - `path`: the path's id and revision number, as text, or why axum could
///   not read them.
///
/// Answers `404 not_found` for an id or a number that can name nothing, for a
/// record that does not show its history (missing or in the trash), and for
/// a revision that the record does not have. A rich-text field goes out as
/// its display copy (`models::content_serve::ContentServing::display_copy`):
/// `S(content)`, or `S(normalise(raw))` for an `import_original` revision,
/// `""` with the reason in `refusal` for a body that the sanitiser refuses,
/// and `null` for none; a copy that gets no turn at the sanitiser within
/// `settings.rich_text.wait_secs` answers `503 server_busy` with
/// `Retry-After`.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, the stored snapshot
/// cannot be upcast or holds a rich-text field that is not text, or the
/// sanitiser's run panicked.
pub async fn revision<E: HistoryOwner>(
    State(ctx): State<AppContext>,
    path: RevisionPath,
) -> HandlerResult {
    let Some((id, revision_no)) = named_revision(path) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    if !E::shows_history(&ctx.db, id).await? {
        return Ok(error_response(ErrorCode::NotFound));
    }
    let read = match history::snapshot_fields::<E::Snapshot>(&ctx.db, id, revision_no).await {
        Ok(read) => read,
        Err(ModelError::EntityNotFound) => return Ok(error_response(ErrorCode::NotFound)),
        Err(error) => return Err(error.into()),
    };
    // Only a snapshot with rich text needs the read path; the others never
    // ask for it.
    let mut serving = None;
    let mut fields = Vec::with_capacity(read.fields.len());
    for field in read.fields {
        let field = match field {
            RevisionField::Plain(field) => RevisionFieldResponse {
                name: field.name.to_owned(),
                value: field.value,
                purged_ids: field.purged_ids,
                refusal: None,
            },
            RevisionField::RichText(rich) => {
                let serving = match &serving {
                    Some(serving) => serving,
                    None => serving.insert(content_serving(&ctx)?),
                };
                let body = RevisionBody {
                    entity_type: E::Snapshot::ENTITY_TYPE,
                    record_id: id,
                    revision_no,
                    reason: read.reason,
                    field: rich.name,
                    content: rich.stored.as_deref(),
                };
                match serving.display_copy(&ctx.cache, body).await? {
                    Ok(copy) => RevisionFieldResponse {
                        name: rich.name.to_owned(),
                        value: copy.content.map_or(Value::Null, Value::String),
                        purged_ids: Vec::new(),
                        refusal: copy.refusal.map(Into::into),
                    },
                    Err(busy) => return Ok(server_busy_response(busy.retry_after_secs)),
                }
            }
        };
        fields.push(field);
    }
    Ok(format::json(RevisionFieldsResponse {
        revision_no,
        fields,
    })?)
}

/// `GET /api/admin/<resource>/{id}/revisions/{no}/raw`: the body that the old
/// site stored for a live record, byte for byte, as a text file to save
/// (editor.md §12.3, "Raw bytes").
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `path`: the path's id and revision number, as text, or why axum could
///   not read them.
///
/// The body is the snapshot's one rich-text field
/// ([`rules::original_body`]): a type with several has no such route. The
/// answer is `text/plain; charset=utf-8` with `Content-Disposition:
/// attachment` and `nosniff`, so that no browser shows it as a page, and the
/// route table's `no-store` keeps it out of every cache. `nosniff` is set
/// here although Loco's `secure_headers` sends it on every answer: the
/// download must not depend on that middleware's configuration.
///
/// Answers `404 not_found` for an id or a number that can name nothing, for a
/// record that does not show its history (missing or in the trash), for a
/// revision that the record does not have, and for every revision but an
/// `import_original` one with a body: the others went through the sanitiser,
/// and the panel shows them.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, or the stored snapshot
/// cannot be upcast or holds a body that is not text.
pub async fn raw<E: HistoryOwner>(
    State(ctx): State<AppContext>,
    path: RevisionPath,
) -> HandlerResult {
    let Some((id, revision_no)) = named_revision(path) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    if !E::shows_history(&ctx.db, id).await? {
        return Ok(error_response(ErrorCode::NotFound));
    }
    let body = match history::original_body::<E::Snapshot>(&ctx.db, id, revision_no).await {
        Ok(body) => body,
        Err(ModelError::EntityNotFound) => return Ok(error_response(ErrorCode::NotFound)),
        Err(error) => return Err(error.into()),
    };
    let name = rules::raw_file_name(E::Snapshot::ENTITY_TYPE, id, revision_no);
    let disposition =
        HeaderValue::try_from(format!("attachment; filename=\"{name}\"")).map_err(Error::wrap)?;
    let headers = [
        (
            CONTENT_TYPE,
            HeaderValue::from_static("text/plain; charset=utf-8"),
        ),
        (CONTENT_DISPOSITION, disposition),
        (X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
    ];
    Ok((headers, body).into_response())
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
