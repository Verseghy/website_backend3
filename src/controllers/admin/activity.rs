//! The activity log of all records, „Tevékenységnapló” (parity NEW-07;
//! ADR 0011 §5, §8): `GET /api/admin/activity`, newest first and a page at a
//! time, and `GET /api/admin/activity/actors`, the accounts that its filter
//! offers. One record's entries are `super::history`'s.
//!
//! Both ask for `view logs` ([`VIEW`]). The actors have a route of their own
//! because the list of the accounts asks for `edit users` and shows their
//! e-mail addresses, and whoever reads the log needs neither.
//!
//! The log shows the entries about every type of record, whatever else the
//! account may see. People have no label in it (ADR 0011 §5).
//!
//! It also shows the client address of the sign-in and account entries that
//! store one, so that an administrator can tell an attack from a forgotten
//! password (ADR 0050; research: DECISIONS R46 (D200)). A record's own
//! history, which asks for less than `view logs`, never sends it.

use axum::extract::RawQuery;
use loco_rs::prelude::*;

use super::{envelope_response, history::entry_response};
use crate::{
    controllers::error::HandlerResult,
    domain::{
        authz::{Permission, Requirement},
        history::LOG,
        list_query,
    },
    dtos::admin::{
        history::{LogActorResponse, LogEntryResponse},
        list::{ListResponse, list_query_error_envelope},
    },
    models::history::{self, LogActor, LogEntry},
};

/// What both routes ask of the account: `view logs` (ADR 0007 §4).
pub const VIEW: Requirement = Requirement::Permission(Permission::ViewLogs);

/// The wire form of an entry of the log.
///
/// - `entry`: the entry as read.
fn log_entry_response(entry: LogEntry) -> LogEntryResponse {
    LogEntryResponse {
        entry: entry_response(entry.entry),
        entity_type: entry.entity_type,
        entity_id: entry.entity_id,
        label: entry.label,
        record_state: entry.record_state.map(Into::into),
        old_path: entry.old_path,
        new_path: entry.new_path,
        client_address: entry.client_address,
    }
}

/// The wire form of an actor of the log.
///
/// - `actor`: the account as read.
fn log_actor_response(actor: LogActor) -> LogActorResponse {
    LogActorResponse {
        id: actor.id,
        name: actor.name,
        active: actor.active,
    }
}

/// `GET /api/admin/activity`: one page of the activity log and the total of
/// its entries.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `query`: the raw query string, read by the list contract ([`LOG`]). A
///   refused one is a `422` that names the parameter.
///
/// # Errors
///
/// An internal error (`500`) when the database fails.
#[debug_handler]
pub async fn list(State(ctx): State<AppContext>, RawQuery(query): RawQuery) -> HandlerResult {
    let query = match list_query::parse(&LOG, query.as_deref()) {
        Ok(query) => query,
        Err(error) => return Ok(envelope_response(list_query_error_envelope(&error))),
    };
    let page = history::log_page(&ctx.db, &query).await?;
    Ok(format::json(ListResponse {
        total: page.total,
        data: page.rows.into_iter().map(log_entry_response).collect(),
    })?)
}

/// `GET /api/admin/activity/actors`: every account that the log names as an
/// actor, by name, also those no longer in use. The list is answered whole: a
/// school has few accounts.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `query`: the raw query string, which must be empty: any parameter is the
///   `422` of an unknown filter.
///
/// # Errors
///
/// An internal error (`500`) when the database fails.
#[debug_handler]
pub async fn actors(State(ctx): State<AppContext>, RawQuery(query): RawQuery) -> HandlerResult {
    if let Err(error) = list_query::refuse_parameters(query.as_deref()) {
        return Ok(envelope_response(list_query_error_envelope(&error)));
    }
    let actors = history::log_actors(&ctx.db).await?;
    Ok(format::json(ListResponse::whole(
        actors.into_iter().map(log_actor_response).collect(),
    ))?)
}
