//! The reset of another account's two-factor sign-in by an account manager,
//! „Kétlépcsős azonosítás alaphelyzetbe állítása” on the account's page (ADR
//! 0006 §6, "Lost device and lost codes"; parity NEW-09):
//! `POST /api/admin/users/{id}/totp-reset`.
//!
//! The person who lost both the authenticator and the recovery codes cannot
//! turn two-factor off on the own account page, which asks for a code. An
//! `edit users` holder resets it for them: the secret and the recovery codes
//! are cleared, every session of the account ends (ADR 0006 §2) and a
//! `totp_reset` entry names the manager as its actor
//! ([`users::Model::reset_two_factor`]). The person then signs in with the
//! password alone and can turn two-factor on again.
//!
//! Whose two-factor sign-in a manager may reset is
//! [`check_two_factor_reset`](crate::domain::authz::check_two_factor_reset):
//! an admin's only with the `admin` role (ADR 0006 §5, ADR 0007 §6), and, as
//! readings that wait for the maintainer's answer, never one's own and only
//! for an account none of whose permissions the manager lacks (ADR 0062 §2's
//! comparison). The reset is an action of the account's page that comes with
//! `edit` in the access table, as the reset link and the state are, so its
//! route asks for `edit users` (`super::users::WRITE`).

use axum::extract::rejection::PathRejection;
use loco_rs::prelude::*;

use super::{
    client_context::ClientContext, envelope_response, error_response, session::AdminSession,
    users::user_response,
};
use crate::{
    controllers::error::HandlerResult,
    domain::{activity::Actor, authz::check_two_factor_reset, v1_params},
    dtos::admin::{error::ErrorCode, users::two_factor_reset_refusal_envelope},
    models::users::{self, ResetOutcome},
};

/// `POST /api/admin/users/{id}/totp-reset`: resets the two-factor sign-in of
/// another live account, and answers `200` with the account as stored
/// afterwards, two-factor off. The request has no body, and states no version:
/// an account event changes no field of the editor's record (ADR 0064).
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session; its account is the manager who
///   resets it, the entry's actor.
/// - `client`: the request id and the client address, for the entry.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// Every session of the account ends; its password, its roles and whether it
/// is active stay. A deactivated account's two-factor sign-in can be reset
/// too, which does not activate it.
///
/// The refusals, in this order, which write nothing: `404 not_found` for an
/// id that names no live account, `403 user.own_totp_reset` for the manager's
/// own account, `403 user.admin_account` for an account with the `admin` role
/// when the manager does not have it, `403 user.more_rights` for an account
/// with a permission, from a role or an extra grant, that the manager does
/// not hold, and `409 totp.not_enabled` when the account's two-factor
/// sign-in is off, for example because another tab reset it or its person
/// turned it off meanwhile.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, or holds a role or a
/// permission that the code does not define.
#[debug_handler]
pub async fn reset(
    State(ctx): State<AppContext>,
    session: AdminSession,
    ClientContext(client): ClientContext,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = id.ok().and_then(|Path(id)| v1_params::id(&id).ok()) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let txn = ctx.db.begin().await?;
    // Locked before the grants are read: an edit of the account's roles and
    // extra grants takes the same lock, so the guard below judges the
    // permissions that the reset meets, and a concurrent turn-off or reset
    // waits for this one. The manager's grants are those that the request's
    // session check read, as for a credential (ADR 0062 §2).
    let user = match users::Model::lock_live_by_id(&txn, id).await {
        Ok(user) => user,
        Err(ModelError::EntityNotFound) => {
            txn.rollback().await?;
            return Ok(error_response(ErrorCode::NotFound));
        }
        Err(error) => return Err(error.into()),
    };
    let target = user.grants(&txn).await?;
    if let Err(guard) = check_two_factor_reset(&session.grants, session.user.id == user.id, &target)
    {
        txn.rollback().await?;
        return Ok(envelope_response(two_factor_reset_refusal_envelope(guard)));
    }
    match user
        .reset_two_factor(&txn, Actor::User(session.user.id), client)
        .await?
    {
        ResetOutcome::Reset(user) => {
            txn.commit().await?;
            Ok(format::json(user_response(*user, target)?)?)
        }
        ResetOutcome::NotOn => {
            txn.rollback().await?;
            Ok(error_response(ErrorCode::TotpNotEnabled))
        }
    }
}
