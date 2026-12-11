//! The admin accounts, „Felhasználók”, of the admin API (parity RBAC-02,
//! NEW-10): the list, `GET /api/admin/users`, one account,
//! `GET /api/admin/users/{id}`, the user editor's two writes,
//! `POST /api/admin/users` (create) and `PUT /api/admin/users/{id}` (edit),
//! the account's state: `POST /api/admin/users/{id}/deactivate` and
//! `.../activate`, and `POST /api/admin/users/bulk-deactivate` for the list's
//! selected rows; and its trash: `DELETE /api/admin/users/{id}`,
//! `POST /api/admin/users/{id}/restore` and the permanent delete, which
//! anonymises the account, `POST /api/admin/users/{id}/purge`, which the bulk
//! delete and restore of the list (`super::trash`, ADR 0056) and the global
//! trash take through [`UserTrash`].
//!
//! The list follows the shared admin list contract (recipe 11 of the project
//! skill) with the accounts' allow-list, [`crate::domain::users::LIST`],
//! which says what each filter means. It shows live accounts (ADR 0011 §3):
//! a deactivated account is live and is listed with `active: false`, one in
//! the trash is listed only by the trash filter (`trashed=true`, ADR 0011
//! §8), and an anonymised one is gone from every route. The record route also
//! answers an account in the trash, with its `deleted_at`, because other
//! records keep naming it and their links must say what became of it
//! (ADR 0006 §7, "marked as inactive"). It is the one record route that does
//! (recipe 11 step 4).
//!
//! The create saves the name and the e-mail address, and the edit also the
//! roles and the extra grants. Both follow the shared write contract (recipe
//! 12 of the project skill). A new account is pending: it has no password, so
//! nobody can sign in to it before a credential is issued (ADR 0006 §7), and
//! no role. Three things are the accounts' own:
//!
//! - One's own address changes only in „Fiókom”, with the current password
//!   (ADR 0006 §7), so an edit that changes the signed-in account's own is
//!   `403 user.own_email` ([`changes_own_email`]). It is a rule of a field, not
//!   of the record: the editor may change their own name, so `edit` stays
//!   offered. No other guard holds for the two fields (ADR 0007 §6 has none).
//! - The roles and the extra grants change only as the guards of ADR 0007 §6
//!   let them ([`check_grant_change`], [`users::Model::is_last_admin`]), each
//!   a `403` with its own code: `user.own_grants`, `user.admin_role`,
//!   `user.grant_not_held` and `user.last_admin`. A save that sends both
//!   lists back as they are meets no guard. The actor's own roles and grants
//!   are the ones that the route guard read for this request.
//! - These rules and the check of the address read the stored values, so an
//!   edit checks its fields after it has read and locked the account, and an
//!   account that is missing or in the trash is `404` before any field is
//!   refused.
//!
//! A deactivation ends the account's sessions at once (ADR 0006 §2). Whose
//! state may change is up to the guards of ADR 0007 §6
//! ([`check_state_change`], [`users::Model::is_last_admin`]), each a `403`:
//! `user.own_state`, `user.admin_account` and `user.last_admin`. The bulk
//! deactivation works as the bulk delete does (ADR 0056): it takes the accounts
//! one after the other, each in a transaction of its own and by the code of the
//! single one, so a refused account keeps the others' results, and the entries
//! share the request id.
//!
//! A delete is the trash of every entity (recipe 13 of the project skill)
//! with what an account adds (ADR 0006 §7): it also deactivates the account
//! and ends its sessions, and a restore makes it as active as it was before
//! (`users::ActiveModel::move_to_trash`, `restore`). The delete meets the
//! same guards as the deactivation, with the same codes, and the restore
//! those of the activation: only an admin brings an admin back. An account's
//! permanent delete is its anonymisation (ADR 0011 §6,
//! `users::ActiveModel::anonymise`): the row stays as „Törölt felhasználó
//! #<id>”, without the person's data, and is in no trash and no list after it,
//! so no restore reaches it; it answers `204`, as every purge does.
//!
//! Who may call them: an account with `edit users` ([`READ`], [`WRITE`],
//! [`HISTORY`]; ADR 0007 §4), and no other permission stands in for it (§5);
//! the permanent delete asks for the `admin` role instead ([`PURGE`],
//! ADR 0007 §2).
//! An account's history (`super::history`) is the edit page's, so it answers
//! `404` for an account in the trash, as every history does.
//!
//! The roles and extra grants of a page are read after the page itself, in
//! two more statements. A role change that commits in between shows the new
//! roles beside the old row, which the next load of the list corrects;
//! nothing is authorised from this answer.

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
use sea_orm::{DatabaseTransaction, sea_query::SelectStatement};

use super::{
    client_context::ClientContext,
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
        authz::{
            AccountGrants, GrantChange, GrantGuard, GrantList, GrantRefusal, Permission,
            Requirement, StateGuard, check_grant_change, check_state_change,
        },
        list_query,
        users::{LIST, UserInput, changes_own_email},
        v1_params,
    },
    dtos::admin::{
        account::email_taken_envelope,
        error::{ErrorCode, ErrorEnvelope},
        list::{ListResponse, list_query_error_envelope},
        trash::{TrashIdsRequest, TrashStepResponse, TrashStepResult},
        users::{
            UserEditRequest, UserRequest, UserResponse, grant_refusal_envelope, own_email_envelope,
            state_refusal_envelope,
        },
        write::{UpdateRequest, VersionRequest, field_error_envelope},
    },
    models::{
        activity_log::RequestContext,
        global_trash::trashed_rows,
        stale_save::{self, BasedOn},
        users,
    },
};

/// What both reads ask of the account: `edit users` (ADR 0007 §4).
pub const READ: Requirement = Requirement::Permission(Permission::EditUsers);

/// What the writes ask of the account: `edit users`, which only the `admin`
/// role and an extra grant give (ADR 0007 §2, §5).
pub const WRITE: Requirement = Requirement::Permission(Permission::EditUsers);

/// What an account's history asks of the account: `edit users`, as the list
/// does (ADR 0007 §4, „Előzmények”). Its routes are the generic ones of
/// `super::history`.
pub const HISTORY: Requirement = Requirement::Permission(Permission::EditUsers);

/// What the permanent delete of an account, its anonymisation, asks of the
/// account: the `admin` role, which no permission stands in for, `edit users`
/// included (ADR 0007 §2, ADR 0011 §6).
pub const PURGE: Requirement = Requirement::AdminRole;

/// The e-mail address of an account that is not anonymised.
///
/// - `user`: the stored row, live or in the trash.
///
/// # Errors
///
/// An internal error (`500`) for a row without an address. Only an anonymised
/// row has none (the CHECK `users_email_present`), and no route here reads
/// those.
fn stored_email(user: &users::Model) -> Result<&str> {
    user.email.as_deref().ok_or_else(|| {
        Error::Message(format!(
            "the account {} has no e-mail address, so it is anonymised and must not be shown; \
             read accounts with users::Model::find_live or find_not_anonymised_by_id",
            user.id
        ))
    })
}

/// The wire form of an account: the allow-listed columns only (ADR 0005), so
/// never a secret.
///
/// - `user`: the stored row, live or in the trash.
/// - `grants`: its roles and extra grants.
///
/// # Errors
///
/// As [`stored_email`].
pub(super) fn user_response(user: users::Model, grants: AccountGrants) -> Result<UserResponse> {
    let email = stored_email(&user)?.to_owned();
    Ok(UserResponse {
        id: user.id,
        name: user.name,
        email,
        roles: grants.roles.into_iter().map(Into::into).collect(),
        extra_permissions: grants.extra.into_iter().map(Into::into).collect(),
        active: user.active,
        totp_enabled: user.totp_enabled_at.is_some(),
        last_login_at: user.last_login_at.map(|at| at.with_timezone(&Utc)),
        deleted_at: user.deleted_at.map(|at| at.with_timezone(&Utc)),
        version: user.updated_at.with_timezone(&Utc),
        deleted: None,
    })
}

/// `GET /api/admin/users`: one page of the live accounts and their total, or
/// of the accounts in the trash with `trashed=true`, each with when and by
/// whom it was deleted.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `raw`: the query string, still encoded: `page`, `perPage`, `sort`,
///   `order` and the filters of `crate::domain::users::LIST`, the trash
///   filter `trashed` among them.
///
/// A query that the list contract refuses answers its `422` envelope before
/// the database is asked anything. The trash asks for what a restore asks
/// (ADR 0011 §8), `edit users`, which the route has checked: [`READ`] and
/// [`WRITE`] are one requirement.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, or holds a role or a
/// permission that the code does not define.
#[debug_handler]
pub async fn list(State(ctx): State<AppContext>, RawQuery(raw): RawQuery) -> HandlerResult {
    let query = match list_query::parse(&LIST, raw.as_deref()) {
        Ok(query) => query,
        Err(error) => return Ok(envelope_response(list_query_error_envelope(&error))),
    };
    let (rows, total): (Vec<_>, _) = if query.in_trash() {
        let page = users::Model::list_trashed_page(&ctx.db, &query).await?;
        let rows = page.rows.into_iter();
        let trashed = rows.map(|(user, deletion)| (user, Some(deletion_response(deletion))));
        (trashed.collect(), page.total)
    } else {
        let page = users::Model::list_live_page(&ctx.db, &query).await?;
        let live = page.rows.into_iter().map(|user| (user, None));
        (live.collect(), page.total)
    };
    let (accounts, deletions): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
    let mut grants = users::Model::grants_of(&ctx.db, &accounts).await?;
    let data = accounts
        .into_iter()
        .zip(deletions)
        .map(|(user, deleted)| {
            let grants = grants.remove(&user.id).unwrap_or_default();
            Ok(UserResponse {
                deleted,
                ..user_response(user, grants)?
            })
        })
        .collect::<Result<_>>()?;
    Ok(format::json(ListResponse { data, total })?)
}

/// `GET /api/admin/users/{id}`: one account, live or in the trash.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no account, names an anonymised one, or cannot name one
/// answers `404 not_found`.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, or holds a role or a
/// permission that the code does not define.
#[debug_handler]
pub async fn show(
    State(ctx): State<AppContext>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    // Read as text, so that a value that is no id is the admin's 404
    // envelope instead of axum's plain-text 400.
    let Some(id) = id.ok().and_then(|Path(id)| v1_params::id(&id).ok()) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let user = match users::Model::find_not_anonymised_by_id(&ctx.db, id).await {
        Ok(user) => user,
        Err(ModelError::EntityNotFound) => return Ok(error_response(ErrorCode::NotFound)),
        Err(error) => return Err(error.into()),
    };
    let grants = user.grants(&ctx.db).await?;
    Ok(format::json(user_response(user, grants)?)?)
}

/// `POST /api/admin/users`: creates a pending account, with its revision 1
/// and its `create` entry, and answers `201 Created` with it.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `session`: the checked admin session; its account is the actor, the new
///   account's `created_by` and `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record.
/// - `body`: the JSON body, or why axum could not read it.
///
/// The refusals, in order: `422 invalid_body` (or `413 body_too_large`), a
/// `422` on the first refused field, and `409 user.email_taken`. A refused
/// save writes nothing.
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
    body: std::result::Result<Json<UserRequest>, JsonRejection>,
) -> HandlerResult {
    let request = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let input = match UserInput::check(&request.name, &request.email) {
        Ok(input) => input,
        Err(error) => return Ok(envelope_response(field_error_envelope(&error))),
    };
    let actor = Actor::User(session.user.id);
    let txn = ctx.db.begin().await?;
    match users::Model::create(&txn, actor, &input, request_id_of(request_id)).await {
        Ok(user) => {
            txn.commit().await?;
            // A new account holds no role and no grant.
            let response = user_response(user, AccountGrants::default())?;
            Ok(format::render()
                .status(StatusCode::CREATED)
                .json(response)?)
        }
        Err(ModelError::EntityAlreadyExists) => {
            // The index's refusal aborted `txn`; nothing was written.
            txn.rollback().await?;
            Ok(envelope_response(email_taken_envelope(input.email())))
        }
        Err(error) => Err(error.into()),
    }
}

/// `PUT /api/admin/users/{id}`: saves the name, the e-mail address, the roles
/// and the extra grants of a live account, with its next revision and an
/// `update` entry that lists the changed fields, and answers `200` with the
/// saved account. Changed roles also write a `roles_changed` entry, and
/// changed grants a `grants_changed` one. With `revert_of` in the body, the
/// revision and the `update` entry are a `revert` (ADR 0011 §4), under the same
/// guards; whether the account is active is no field of this route.
/// The body states the version of the account that the form read (`version`,
/// and `overwrite` to save over a newer one on purpose; ADR 0064).
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `session`: the checked admin session; its account is the actor, the
///   saved account's `updated_by`, and its roles and grants are what the
///   guards let it give.
/// - `client`: Loco's request id, which the revision and the entries record,
///   and the client address, which the two account entries record.
/// - `id`: the path's id, as text, or why axum could not read it.
/// - `body`: the JSON body, or why axum could not read it.
///
/// The refusals, in order: `404 not_found` for an id that cannot name an
/// account, `422 invalid_body` (or `413 body_too_large`), `404 not_found` for
/// an account that is missing, in the trash or anonymised, `409
/// record_changed` when the account was saved again after the version that the
/// body states, `403 user.own_email`, the `403` of the first guard on the roles and the grants
/// (`user.own_grants`, `user.admin_role`, `user.grant_not_held`,
/// `user.last_admin`), a `422` on the first refused field, `409
/// user.email_taken` and `422 invalid_revert_of`. A refused save writes
/// nothing.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// revision or activity entry, which rolls the whole save back.
#[debug_handler]
pub async fn update(
    State(ctx): State<AppContext>,
    session: AdminSession,
    ClientContext(client): ClientContext,
    id: std::result::Result<Path<String>, PathRejection>,
    body: std::result::Result<Json<UpdateRequest<UserEditRequest>>, JsonRejection>,
) -> HandlerResult {
    let Some(id) = id.ok().and_then(|Path(id)| v1_params::id(&id).ok()) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let request = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let txn = ctx.db.begin().await?;
    match save_edit(&txn, &session, id, request, client).await? {
        Ok(saved) => {
            txn.commit().await?;
            Ok(format::json(saved)?)
        }
        Err(refusal) => {
            txn.rollback().await?;
            Ok(envelope_response(refusal))
        }
    }
}

/// Saves an edit on `txn`: what [`update`] does in its transaction.
///
/// - `txn`: the save's transaction; the caller commits it on a saved account,
///   and rolls it back on a refusal.
/// - `session`: the checked admin session of the actor.
/// - `id`: the account to save.
/// - `request`: the body of the update.
/// - `client`: the request id and the client address.
///
/// Returns the saved account, or the envelope of the refusal, in [`update`]'s
/// order.
///
/// # Errors
///
/// As [`update`].
async fn save_edit(
    txn: &DatabaseTransaction,
    session: &AdminSession,
    id: i64,
    request: UpdateRequest<UserEditRequest>,
    client: RequestContext,
) -> Result<std::result::Result<UserResponse, ErrorEnvelope>> {
    let UpdateRequest {
        fields,
        revert_of,
        based_on,
    } = request;
    let actor_id = session.user.id;
    let user = match locked_unchanged(txn, id, based_on).await? {
        Ok(user) => user,
        Err(refusal) => return Ok(Err(refusal)),
    };
    let stored = stored_email(&user)?;
    // Before the field checks, so that the editor is sent to „Fiókom” instead
    // of being asked to correct an address that cannot be saved here.
    if changes_own_email(actor_id, user.id, stored, &fields.email) {
        return Ok(Err(own_email_envelope()));
    }
    let grants = fields.grants();
    if let Some(refusal) = refused_grant_change(txn, session, &user, &grants).await? {
        return Ok(Err(grant_refusal_envelope(refusal)));
    }
    let input = match UserInput::check_edit(stored, &fields.name, &fields.email) {
        Ok(input) => input,
        Err(error) => return Ok(Err(field_error_envelope(&error))),
    };
    let saved = user
        .into_active_model()
        .edit(
            txn,
            Actor::User(actor_id),
            &input,
            &grants,
            revert_of,
            client,
        )
        .await;
    match saved {
        Ok(user) => Ok(Ok(user_response(user, grants)?)),
        Err(ModelError::EntityAlreadyExists) => Ok(Err(email_taken_envelope(input.email()))),
        Err(error) => match refusal_envelope(&error) {
            Some(envelope) => Ok(Err(envelope)),
            None => Err(error.into()),
        },
    }
}

/// The live account `id`, its row locked until `txn` ends, once the version
/// that a save is based on is still its own (ADR 0064).
///
/// - `txn`: the save's transaction.
/// - `id`: the account.
/// - `based_on`: the version that the save is based on, from the request.
///
/// Returns the account, or the envelope of `404 not_found` for one that is
/// missing, in the trash or anonymised, or of `409 record_changed`.
///
/// # Errors
///
/// An internal error (`500`) when the database fails.
async fn locked_unchanged(
    txn: &DatabaseTransaction,
    id: i64,
    based_on: BasedOn,
) -> Result<std::result::Result<users::Model, ErrorEnvelope>> {
    let checked = users::Model::lock_live_by_id(txn, id)
        .await
        .and_then(|user| stale_save::check_stored(user.updated_at, based_on).map(|()| user));
    match checked {
        Ok(user) => Ok(Ok(user)),
        Err(ModelError::EntityNotFound) => Ok(Err(ErrorEnvelope::new(ErrorCode::NotFound))),
        Err(error) => {
            refusal_envelope(&error).map_or_else(|| Err(error.into()), |envelope| Ok(Err(envelope)))
        }
    }
}

/// The guard of ADR 0007 §6 that refuses a save's change of the roles and the
/// extra grants, if one does.
///
/// - `txn`: the save's transaction, which holds `user` locked.
/// - `session`: the checked admin session of the actor.
/// - `user`: the account to save.
/// - `new`: what it is to hold.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, or holds a role or a
/// permission that the code does not define.
async fn refused_grant_change(
    txn: &DatabaseTransaction,
    session: &AdminSession,
    user: &users::Model,
    new: &AccountGrants,
) -> Result<Option<GrantRefusal>> {
    let stored = user.grants(txn).await?;
    let change = GrantChange {
        actor: &session.grants,
        own_account: session.user.id == user.id,
        stored: &stored,
        new,
    };
    if let Err(refusal) = check_grant_change(change) {
        return Ok(Some(refusal));
    }
    // The actor is an active admin here, and not this account. So only a
    // change that took the role from the actor since the request began can
    // leave this account as the last one.
    if change.removes_admin_role() && user.is_last_admin(txn).await? {
        return Ok(Some(GrantRefusal {
            guard: GrantGuard::LastAdmin,
            list: GrantList::Roles,
        }));
    }
    Ok(None)
}

/// `POST /api/admin/users/{id}/deactivate`: deactivates a live account, which
/// ends its sessions, with its next revision, its `update` entry and a
/// `user_deactivated` entry beside it (research: DECISIONS R49 (D210)), and
/// answers `200` with the account.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `session`: the checked admin session; its account is the actor, and its
///   roles are what the guards read.
/// - `client`: Loco's request id, which the revision and both entries record,
///   and the client address, which the `user_deactivated` entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
/// - `body`: the JSON body, a [`VersionRequest`]: the version of the account
///   that the editor saw (ADR 0064), or why axum could not read it.
///
/// An account that is already deactivated answers the same, and nothing is
/// written, when the version is its own: the version is compared on every
/// step, one that would change nothing included, so that a screen which
/// shows an older version reads the account again (ADR 0064 §4). The
/// refusals, in order: `404 not_found` for an id that cannot name an account,
/// `422 invalid_body` (or `413 body_too_large`), `404 not_found` for an
/// account that is missing, in the trash or anonymised, `409 record_changed`
/// when the account was saved again after the version, and the `403` of the
/// first guard (`user.own_state`, `user.admin_account`, `user.last_admin`).
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// revision or activity entry, which rolls the change back.
#[debug_handler]
pub async fn deactivate(
    State(ctx): State<AppContext>,
    session: AdminSession,
    ClientContext(client): ClientContext,
    id: std::result::Result<Path<String>, PathRejection>,
    body: std::result::Result<Json<VersionRequest>, JsonRejection>,
) -> HandlerResult {
    answer_state_change(&ctx, &session, id, body, false, client).await
}

/// `POST /api/admin/users/{id}/activate`: lets a deactivated account sign in
/// again, with its next revision, its `update` entry and a `user_activated`
/// entry beside it, and answers `200` with the account. The sessions that the
/// deactivation ended stay ended.
///
/// - `ctx`, `session`, `client`, `id`, `body`: as for [`deactivate`].
///
/// An account that is already active answers the same, and nothing is written,
/// when the version is its own. The refusals are those of [`deactivate`], but
/// for `user.last_admin`.
///
/// # Errors
///
/// As [`deactivate`].
#[debug_handler]
pub async fn activate(
    State(ctx): State<AppContext>,
    session: AdminSession,
    ClientContext(client): ClientContext,
    id: std::result::Result<Path<String>, PathRejection>,
    body: std::result::Result<Json<VersionRequest>, JsonRejection>,
) -> HandlerResult {
    answer_state_change(&ctx, &session, id, body, true, client).await
}

/// `POST /api/admin/users/bulk-deactivate`: deactivates several accounts, each
/// as [`deactivate`] does, and answers `200` with one result per account, in
/// the request's order.
///
/// - `ctx`, `session`, `client`: as for [`deactivate`]. Every entry records
///   the one request id.
/// - `body`: the ids, a [`TrashIdsRequest`]; anything else is
///   `422 invalid_body`.
///
/// # Errors
///
/// An internal error (`500`) when the database fails. The accounts before it
/// stay deactivated, and the same request can be sent again.
#[debug_handler]
pub async fn bulk_deactivate(
    State(ctx): State<AppContext>,
    session: AdminSession,
    ClientContext(client): ClientContext,
    body: std::result::Result<Json<TrashIdsRequest>, JsonRejection>,
) -> HandlerResult {
    let ids = match body {
        Ok(Json(request)) => request.ids,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let mut results = Vec::with_capacity(ids.len());
    for id in ids {
        // A bulk step states no version: the list shows no form (ADR 0064 §4).
        let step = StateStep {
            id,
            active: false,
            based_on: None,
        };
        let outcome = change_state(&ctx.db, &session, step, client.clone()).await?;
        results.push(TrashStepResult {
            resource: users::ENTITY_TYPE.to_owned(),
            id,
            refusal: outcome.err(),
        });
    }
    Ok(format::json(TrashStepResponse { results })?)
}

/// The answer of [`deactivate`] and [`activate`].
///
/// - `ctx`, `session`, `id`, `body`, `client`: the handler's.
/// - `active`: whether the account is to be active.
///
/// # Errors
///
/// As [`deactivate`].
async fn answer_state_change(
    ctx: &AppContext,
    session: &AdminSession,
    id: std::result::Result<Path<String>, PathRejection>,
    body: std::result::Result<Json<VersionRequest>, JsonRejection>,
    active: bool,
    client: RequestContext,
) -> HandlerResult {
    let Some(id) = id.ok().and_then(|Path(id)| v1_params::id(&id).ok()) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let based_on = match body {
        Ok(Json(request)) => request.based_on(),
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let step = StateStep {
        id,
        active,
        based_on: Some(based_on),
    };
    match change_state(&ctx.db, session, step, client).await? {
        Ok(user) => Ok(format::json(user)?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// One deactivation or activation of an account.
#[derive(Debug, Clone, Copy)]
struct StateStep {
    /// The account.
    id: i64,
    /// Whether it is to be active.
    active: bool,
    /// The version of the account that the step is based on, or `None` for a
    /// bulk step, which compares none.
    based_on: Option<BasedOn>,
}

/// Deactivates or activates one account in a transaction of its own.
///
/// - `db`: the database.
/// - `session`: the checked admin session of the actor.
/// - `step`: the account, whether it is to be active, and the version that
///   the step is based on.
/// - `client`: the request id and the client address.
///
/// Returns the account as stored, or the envelope of the refusal, in
/// [`deactivate`]'s order.
///
/// # Errors
///
/// As [`deactivate`].
async fn change_state(
    db: &DatabaseConnection,
    session: &AdminSession,
    step: StateStep,
    client: RequestContext,
) -> Result<StepOutcome<UserResponse>> {
    let StateStep {
        id,
        active,
        based_on,
    } = step;
    // A refusal drops the transaction, which wrote nothing.
    let txn = db.begin().await?;
    let user = match users::Model::lock_live_by_id(&txn, id).await {
        Ok(user) => user,
        Err(ModelError::EntityNotFound) => return Ok(Err(ErrorEnvelope::new(ErrorCode::NotFound))),
        Err(error) => return Err(error.into()),
    };
    // Compared also when the step would change nothing: a screen that shows
    // another version is stale, and its page notes the answer of every step
    // that it took as its own save (ADR 0064 §4, §5).
    if let Some(based_on) = based_on
        && let Err(error) = stale_save::check_stored(user.updated_at, based_on)
    {
        return refusal_envelope(&error)
            .map_or_else(|| Err(error.into()), |envelope| Ok(Err(envelope)));
    }
    let grants = user.grants(&txn).await?;
    let actor_id = session.user.id;
    if let Err(guard) = check_state_change(&session.grants, actor_id == id, &grants) {
        return Ok(Err(state_refusal_envelope(guard)));
    }
    // As for the roles, only a change since the request began can leave this
    // account as the last admin: the actor was one too.
    let loses_an_admin = !active && user.active && grants.is_admin();
    if loses_an_admin && user.is_last_admin(&txn).await? {
        return Ok(Err(state_refusal_envelope(StateGuard::LastAdmin)));
    }
    let user = user
        .set_active(&txn, Actor::User(actor_id), active, client)
        .await?;
    txn.commit().await?;
    Ok(Ok(user_response(user, grants)?))
}

/// `DELETE /api/admin/users/{id}`: moves a live account to the trash, which
/// also deactivates it and ends its sessions, with a `delete` entry and no
/// revision, and answers `200` with the account (ADR 0006 §2, §7; ADR 0011
/// §3).
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `session`: the checked admin session; its account is the actor, the
///   account's `deleted_by`, and its roles are what the guards read.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// The refusals, in order: `404 not_found` for an account that is missing, in
/// the trash or anonymised, or an id that cannot name one, and the `403` of
/// the first guard of ADR 0007 §6 (`user.own_state`, `user.admin_account`,
/// `user.last_admin`). A refused delete writes nothing.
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
    let Some(id) = id.ok().and_then(|Path(id)| v1_params::id(&id).ok()) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    match delete_user(&ctx.db, &session, request_id_of(request_id), id).await? {
        Ok(user) => Ok(format::json(user)?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// `POST /api/admin/users/{id}/restore`: brings an account back from the
/// trash, as active as it was before its delete, with a `restore` entry and
/// no revision, and answers `200` with the account (ADR 0006 §7). The
/// sessions that the delete ended stay ended.
///
/// - `ctx`, `session`, `request_id`, `id`: as for [`delete`]; the actor
///   becomes the account's `updated_by`.
///
/// The refusals, in order: `404 not_found` for an account that is missing,
/// live or anonymised, or an id that cannot name one, and the `403` of the
/// first guard (`user.own_state`, `user.admin_account`). A refused restore
/// writes nothing.
///
/// # Errors
///
/// As [`delete`].
#[debug_handler]
pub async fn restore(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = id.ok().and_then(|Path(id)| v1_params::id(&id).ok()) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    match restore_user(&ctx.db, &session, request_id_of(request_id), id).await? {
        Ok(user) => Ok(format::json(user)?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// `POST /api/admin/users/{id}/purge`, „Végleges törlés”: anonymises an
/// account in the trash for good, its permanent delete, with a `purge` entry
/// that names it by its id only, and answers `204 No Content` (ADR 0011 §6,
/// ADR 0006 §7). The row stays, as „Törölt felhasználó #<id>”, so every record
/// and entry that names the account still does; its address, credentials,
/// roles, extra grants and own revisions go, and its own sign-in and account
/// entries lose their client address (`users::ActiveModel::anonymise`).
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `session`: the checked admin session, of an account with the `admin`
///   role ([`PURGE`]); its account is the actor.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// The refusals, in order: `404 not_found` for an account that is missing,
/// live or already anonymised, or an id that cannot name one (an account is
/// always moved to the trash first), and `403 user.own_state` for one's own
/// account, which only a race reaches (`purge_user` says which). A refused
/// purge writes nothing.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// activity entry, which rolls the anonymisation back.
#[debug_handler]
pub async fn purge(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = id.ok().and_then(|Path(id)| v1_params::id(&id).ok()) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    match purge_user(&ctx.db, &session, request_id_of(request_id), id).await? {
        Ok(()) => Ok(format::render().status(StatusCode::NO_CONTENT).empty()?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// Moves one account to the trash in a transaction of its own, for [`delete`]
/// and for the bulk delete ([`UserTrash`]): the account as stored, or the
/// refusal, in [`delete`]'s order.
///
/// - `db`: the pool.
/// - `session`: the checked admin session of the actor.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the account's id, unchecked.
///
/// The guards read the account and its roles under its row lock, as
/// [`change_state`] does, so a save that gives it the admin role meanwhile
/// counts, and of two admins who delete each other at once, one stays.
///
/// # Errors
///
/// As [`delete`].
async fn delete_user(
    db: &DatabaseConnection,
    session: &AdminSession,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<UserResponse>> {
    // A refusal drops the transaction, which wrote nothing.
    let txn = db.begin().await?;
    let user = match users::Model::lock_live_by_id(&txn, id).await {
        Ok(user) => user,
        Err(ModelError::EntityNotFound) => return Ok(Err(ErrorEnvelope::new(ErrorCode::NotFound))),
        Err(error) => return Err(error.into()),
    };
    let grants = user.grants(&txn).await?;
    let actor_id = session.user.id;
    if let Err(guard) = check_state_change(&session.grants, actor_id == id, &grants) {
        return Ok(Err(state_refusal_envelope(guard)));
    }
    // A deactivated admin is no active admin to lose. As for a deactivation,
    // only a change since the request began can leave this account as the
    // last one: the actor was an admin too.
    let loses_an_admin = user.active && grants.is_admin();
    if loses_an_admin && user.is_last_admin(&txn).await? {
        return Ok(Err(state_refusal_envelope(StateGuard::LastAdmin)));
    }
    let user = user
        .into_active_model()
        .move_to_trash(&txn, Actor::User(actor_id), request_id)
        .await?;
    txn.commit().await?;
    Ok(Ok(user_response(user, grants)?))
}

/// Restores one account in a transaction of its own, for [`restore`], the
/// bulk restore and the global trash ([`UserTrash`]): the account as stored,
/// or the refusal, in [`restore`]'s order.
///
/// - `db`, `session`, `request_id`, `id`: as for [`delete_user`].
///
/// # Errors
///
/// As [`restore`].
async fn restore_user(
    db: &DatabaseConnection,
    session: &AdminSession,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<UserResponse>> {
    let txn = db.begin().await?;
    let user = match users::Model::lock_trashed_by_id(&txn, id).await {
        Ok(user) => user,
        Err(ModelError::EntityNotFound) => return Ok(Err(ErrorEnvelope::new(ErrorCode::NotFound))),
        Err(error) => return Err(error.into()),
    };
    let grants = user.grants(&txn).await?;
    let actor_id = session.user.id;
    if let Err(guard) = check_state_change(&session.grants, actor_id == id, &grants) {
        return Ok(Err(state_refusal_envelope(guard)));
    }
    let user = user
        .into_active_model()
        .restore(&txn, Actor::User(actor_id), request_id)
        .await?;
    txn.commit().await?;
    Ok(Ok(user_response(user, grants)?))
}

/// Anonymises one account in the trash in a transaction of its own, for
/// [`purge`] and the global trash's permanent delete ([`UserTrash`]):
/// nothing, or the refusal, in [`purge`]'s order.
///
/// - `db`, `session`, `request_id`, `id`: as for [`delete_user`].
///
/// The transaction is the outermost one, as the permanent-delete flag needs
/// (`users::ActiveModel::anonymise`). It locks the account first, so a
/// restore that runs at the same moment either comes before, and the
/// account is live and `404` here, or after, and finds it anonymised.
///
/// The guards are the restore's, `check_state_change` under the row lock,
/// so that every step of an account's trash asks the one rule that the
/// admin's `RECORD_RULES` and the case table mirror. Here they are a defence:
///
/// - no account of one's own (ADR 0007 §6, "No self-changes"). The session
///   check refuses an account in the trash, so this refuses only when
///   another admin moves the actor's own account to the trash after the
///   actor's request was let in: a request of the global trash that names
///   it, while it still purges the records before it
///   (`tests/requests/admin_users_anonymise.rs` takes that race), or this
///   route in the moment between the session check and the lock;
/// - an admin's account only with the `admin` role. Both callers' routes
///   ask for that role, which the same `session.grants` decided, so this
///   never refuses; `tests/domain/authz_cases.rs` holds the rule itself.
///
/// The last-admin rule needs no check: an account in the trash is no active
/// admin.
///
/// # Errors
///
/// As [`purge`].
async fn purge_user(
    db: &DatabaseConnection,
    session: &AdminSession,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<()>> {
    // A refusal drops the transaction, which wrote nothing.
    let txn = db.begin().await?;
    let user = match users::Model::lock_trashed_by_id(&txn, id).await {
        Ok(user) => user,
        Err(ModelError::EntityNotFound) => return Ok(Err(ErrorEnvelope::new(ErrorCode::NotFound))),
        Err(error) => return Err(error.into()),
    };
    let grants = user.grants(&txn).await?;
    let actor_id = session.user.id;
    // A defence only, as the documentation says: the own account in a race,
    // and never the admin account under the route's `admin` role.
    if let Err(guard) = check_state_change(&session.grants, actor_id == id, &grants) {
        return Ok(Err(state_refusal_envelope(guard)));
    }
    user.into_active_model()
        .anonymise(&txn, Actor::User(actor_id), request_id)
        .await?;
    txn.commit().await?;
    Ok(Ok(()))
}

/// The accounts as a type with a trash (`super::trash::REGISTRY`).
#[derive(Debug, Clone, Copy, Default)]
pub struct UserTrash;

#[async_trait::async_trait]
impl TrashedType for UserTrash {
    fn resource(&self) -> &'static str {
        users::ENTITY_TYPE
    }

    fn restore_requires(&self) -> Requirement {
        WRITE
    }

    fn rows(&self) -> ModelResult<SelectStatement> {
        trashed_rows::<users::Entity>(self.resource())
    }

    async fn move_to_trash(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        let deleted = delete_user(&caller.ctx.db, caller.session, request_id, id).await?;
        Ok(deleted.map(|_| ()))
    }

    async fn restore(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        let restored = restore_user(&caller.ctx.db, caller.session, request_id, id).await?;
        Ok(restored.map(|_| ()))
    }

    /// An account's permanent delete is its anonymisation (ADR 0011 §6), as
    /// its own route takes it.
    async fn purge(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        purge_user(&caller.ctx.db, caller.session, request_id, id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_accounts_trash_asks_for_edit_users_and_lists_accounts_without_a_label() {
        assert_eq!(UserTrash.resource(), "users");
        assert_eq!(
            UserTrash.restore_requires(),
            Requirement::Permission(Permission::EditUsers)
        );
        // READ is WRITE, so the list's trash filter needs no check of its own.
        assert_eq!(READ, WRITE);
        let rows = UserTrash.rows().expect("the accounts have a trash");
        let sql = rows.to_string(sea_orm::sea_query::PostgresQueryBuilder);
        assert!(
            sql.contains(r#""users"."anonymised_at" IS NULL"#),
            "an anonymised account is never in the trash: {sql}"
        );
        assert!(sql.contains("CAST(NULL AS text)"), "no label: {sql}");
    }

    #[test]
    fn the_permanent_delete_of_an_account_asks_for_the_admin_role_as_every_purge() {
        // ADR 0007 §2: no permission stands in for the role, not even
        // `edit users`, which every other step of the accounts asks.
        assert_eq!(PURGE, Requirement::AdminRole);
        assert_eq!(PURGE, super::super::trash::PURGE);
        assert_ne!(PURGE, WRITE);
    }
}
