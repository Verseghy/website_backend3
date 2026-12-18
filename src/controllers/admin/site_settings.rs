//! The site settings, „Oldalbeállítások”, in the admin API (parity NEW-03;
//! ADR 0019 §5): the one record, `GET /api/admin/site-settings`, and its
//! save, `PUT /api/admin/site-settings`. Its history, its revisions and
//! activity entries, is served by the generic handlers of `super::history`
//! under `/api/admin/site-settings/1/revisions` and `.../activity`
//! ([`HISTORY`], recipe 14 of the project skill), for the „Előzmények” panel
//! of the screen (ADR 0011 §8).
//!
//! **One record.** The routes name no id: the table holds at most record 1
//! (`crate::domain::site_settings::RECORD_ID`). There is no create and no
//! delete route: the record cannot be deleted (ADR 0007 §4, ADR 0011 §1),
//! and the first save writes it. Until then, before the release-1 seed of
//! the cut-over (ADR 0019 §5), the read answers the empty record: every text
//! `null`, no phone, and the version of a record that was never saved
//! (`crate::domain::site_settings::NEVER_SAVED_VERSION`), which the first
//! save sends back like any other version.
//!
//! The save follows the shared write contract (recipe 12), in this order:
//!
//! 1. the body is a [`SiteSettingsRequest`] in an [`UpdateRequest`], or
//!    `422 invalid_body` (parity SHR-10, `crate::dtos::admin::write`): it
//!    states the version that the form read, may say `overwrite`, and may
//!    have `revert_of`, the revision that the form was loaded from (ADR 0064,
//!    ADR 0011 §4);
//! 2. the fields pass [`SiteSettingsInput::check`], or the first refused
//!    field is a `422` on that field ([`site_settings_input_envelope`]), a
//!    phone's by its path, such as `phones.0.number`;
//! 3. the model writes the row, its revision and its activity entry in one
//!    transaction (ADR 0011 §5, §7), with the signed-in account as the actor:
//!    a save based on a version that changed meanwhile is `409
//!    record_changed`, and a `revert_of` that names no revision of the record
//!    `422 invalid_revert_of`;
//! 4. the answer is the saved record, as the read sends it, `200`.
//!
//! Who may call them: an account with `edit site settings`
//! („Oldalbeállítások szerkesztése”), every route ([`READ`], [`WRITE`],
//! [`HISTORY`]; ADR 0007 §4), which only the `admin` role holds by default
//! (ADR 0019 §5). The admin route table checks that before any handler runs,
//! so a refused account's body is never read.

use axum::{Extension, Json, extract::rejection::JsonRejection};
use chrono::Utc;
use loco_rs::{controller::middleware::request_id::LocoRequestId, prelude::*};

use super::{
    envelope_response, json_rejection_response, refusal_envelope, request_id_of,
    session::AdminSession,
};
use crate::{
    controllers::error::HandlerResult,
    domain::{
        activity::Actor,
        authz::{Permission, Requirement},
        site_settings::{NEVER_SAVED_VERSION, RECORD_ID, SiteSettingsInput},
    },
    dtos::admin::{
        site_settings::{
            SitePhone, SiteSettingsRequest, SiteSettingsResponse, site_settings_input_envelope,
        },
        write::UpdateRequest,
    },
    models::site_settings,
};

/// What the read of the record asks of the account: `edit site settings`
/// (ADR 0007 §4).
pub const READ: Requirement = Requirement::Permission(Permission::EditSiteSettings);

/// What the save asks of the account: `edit site settings` (ADR 0007 §4).
pub const WRITE: Requirement = Requirement::Permission(Permission::EditSiteSettings);

/// What the record's history asks of the account: `edit site settings`, the
/// requirement of the screen that the access map offers (ADR 0007 §4,
/// „Előzmények”). Its routes are the generic ones of `super::history`.
pub const HISTORY: Requirement = Requirement::Permission(Permission::EditSiteSettings);

/// The wire form of the record: the allow-listed columns only (ADR 0005),
/// or the empty record before the first save.
///
/// - `record`: the stored row, or `None` while the table is empty.
///
/// # Errors
///
/// An internal error for stored phones that are no list of phones, which
/// the save never writes (`site_settings::UnreadablePhones`).
fn response(record: Option<site_settings::Model>) -> Result<SiteSettingsResponse> {
    let Some(record) = record else {
        return Ok(SiteSettingsResponse {
            id: RECORD_ID,
            address: None,
            phones: Vec::new(),
            contact_email: None,
            footer_email: None,
            om_identifier: None,
            version: NEVER_SAVED_VERSION,
        });
    };
    let phones = record.phones()?;
    Ok(SiteSettingsResponse {
        id: record.id,
        address: record.address,
        phones: phones.into_iter().map(SitePhone::from).collect(),
        contact_email: record.contact_email,
        footer_email: record.footer_email,
        om_identifier: record.om_identifier,
        version: record.updated_at.with_timezone(&Utc),
    })
}

/// `GET /api/admin/site-settings`: the settings record, or the empty record
/// before its first save.
///
/// - `ctx`: the application context; the handler takes the database from it.
///
/// # Errors
///
/// An internal error (`500`) when the database fails.
#[debug_handler]
pub async fn show(State(ctx): State<AppContext>) -> HandlerResult {
    let record = site_settings::Model::find_record(&ctx.db).await?;
    Ok(format::json(response(record)?)?)
}

/// `PUT /api/admin/site-settings`: saves the five fields of the settings
/// record, with its next revision and an `update` entry that lists the
/// changed fields, or, while the table is empty, writes the record with its
/// revision 1 and a `create` entry, and answers `200` with the saved record.
/// With `revert_of` in the body, the revision and the entry are a `revert`
/// (ADR 0011 §4). The body states the version of the record that the form
/// read (`version`, and `overwrite` to save over a newer one on purpose; ADR
/// 0064).
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session; its account is the actor, the
///   record's `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record.
/// - `body`: the JSON body, or why axum could not read it.
///
/// The refusals, in order: `422 invalid_body` (or `413 body_too_large`), a
/// `422` on the first refused field, `409 record_changed` when the record was
/// saved again after the version that the body states (the empty record's
/// included), and `422 invalid_revert_of` for a revision that the record does
/// not have. A refused save writes nothing.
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
    body: std::result::Result<Json<UpdateRequest<SiteSettingsRequest>>, JsonRejection>,
) -> HandlerResult {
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
    let phones: Vec<_> = request.phones.iter().map(SitePhone::draft).collect();
    let input = match SiteSettingsInput::check(
        request.address.as_deref(),
        &phones,
        request.contact_email.as_deref(),
        request.footer_email.as_deref(),
        request.om_identifier.as_deref(),
    ) {
        Ok(input) => input,
        Err(error) => return Ok(envelope_response(site_settings_input_envelope(&error))),
    };
    let actor = Actor::User(session.user.id);
    // `READ COMMITTED` whatever the database's default: a first save that
    // met another one must see its row to answer `409`, not fail (the
    // model's `begin_save`).
    let txn = site_settings::begin_save(&ctx.db).await?;
    // The model locks the row before it compares the version, and keeps the
    // lock to the commit, so no other save comes in between (ADR 0064).
    let saved = site_settings::Model::save(
        &txn,
        actor,
        &input,
        based_on,
        revert_of,
        request_id_of(request_id),
    )
    .await;
    match saved {
        Ok(record) => {
            txn.commit().await?;
            Ok(format::json(response(Some(record))?)?)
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
