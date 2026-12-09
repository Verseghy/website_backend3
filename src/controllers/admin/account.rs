//! The own account, „Fiókom”: `PUT /api/admin/account` changes the signed-in
//! account's name and e-mail address (ADR 0006 §7, parity AUTH-07). Any
//! active account may, and it reaches only itself: the account is the
//! session's, never one that the request names. `GET /api/admin/auth/me`
//! reads what the page shows.
//!
//! A new e-mail address, in case only too, needs the current password. The
//! address is what the person signs in with, so a session that somebody else
//! got hold of must not move the account to another one. The password goes
//! through the sign-in throttle exactly as in the own password change
//! (`super::auth`, ADR 0023 §3): on the counter of the address that the
//! account still has and on the client address, with the same entries for a
//! wrong one (research: DECISIONS R43 (D192)), the same hashing permits and
//! the same places for its database steps
//! ([`crate::models::sign_in_connections`]). A step that has started runs to
//! its end after a disconnect (ADR 0060): the failure is still counted, or
//! the new address stored. A save that keeps the address takes no place, and
//! a disconnect stops it.
//!
//! A save is a content update (ADR 0011 §4): it writes a `users` revision and
//! an `update` entry, which names the changed fields and holds no name,
//! address or client address. It ends no session (ADR 0006 §2).

use axum::{Json, extract::rejection::JsonRejection};
use loco_rs::prelude::*;
use sea_orm::DatabaseTransaction;

use super::{
    auth::{Attempt, signed_in_email},
    client_context::ClientContext,
    envelope_response, json_rejection_response, password_hashing, server_busy_response,
    session::AdminSession,
};
use crate::{
    controllers::error::HandlerResult,
    domain::{
        authz::{AccountGrants, RESOURCE_ACCESS},
        users::OwnAccountInput,
    },
    dtos::admin::{
        account::{AccountRequest, email_taken_envelope},
        auth::{MeResponse, wrong_current_password_envelope},
        error::{ErrorCode, ErrorEnvelope},
        write::field_error_envelope,
    },
    models::users,
};

/// `PUT /api/admin/account`: saves the signed-in account's name and e-mail
/// address, and answers `200` with the account as `GET /api/admin/auth/me`
/// would.
///
/// - `ctx`: the application context; the handler takes the database and, for
///   a new address, the app clock, the sign-in rules and the hashing permits
///   from it.
/// - `session`: the checked admin session; a full `admin` one only. Without
///   one the route table's guard has already answered `401 unauthorized`.
/// - `client`: the request id and the client address, for the throttle, the
///   revision and the activity entries.
/// - `body`: the JSON body, or why it could not be read.
///
/// The refusals, in this order; none of them changes the account:
///
/// - `422 invalid_body` or `413 body_too_large` for a body that is not an
///   [`AccountRequest`];
/// - `422` on the first field that breaks a rule ([`OwnAccountInput::check`]),
///   `field_required` on `current_password` for a new address without one
///   included;
/// - for a new address, what the own password change answers to a password:
///   `429 too_many_attempts`, `503 server_busy`, and
///   `401 invalid_credentials` on `current_password` for a wrong one, once it
///   is counted;
/// - `409 user.email_taken` on `email`, and only after a right password, so
///   that a session alone does not tell which addresses have an account. The
///   throttle counter stays as it was then;
/// - `401 unauthorized` when the session ended meanwhile.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, a refused revision or
/// activity entry or a failure that cannot be counted included, when the
/// hashing fails, or when the context lacks one of the parts above.
#[debug_handler]
pub async fn update(
    State(ctx): State<AppContext>,
    session: AdminSession,
    ClientContext(client): ClientContext,
    body: Result<Json<AccountRequest>, JsonRejection>,
) -> HandlerResult {
    let request = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let user = &session.user;
    let stored_email = signed_in_email(user)?;
    let password = request.current_password;
    let checked = OwnAccountInput::check(
        stored_email,
        &request.name,
        &request.email,
        password.as_deref(),
    );
    let input = match checked {
        Ok(input) => input,
        Err(error) => return Ok(envelope_response(field_error_envelope(&error))),
    };
    let request_id = client.request_id.clone();
    let saved = if input.new_email().is_none() {
        save(ctx.db.begin().await?, user, &input, request_id).await?
    } else {
        let hashing = password_hashing(&ctx)?;
        let attempt = Attempt::new(&ctx, stored_email, client)?;
        // The session check has read the account: there is nothing to look up.
        let check = {
            let attempt = attempt.clone();
            async move { attempt.check(|| async { Ok(()) }).await }
        };
        if let Err(refusal) = attempt.step(check).await? {
            return Ok(refusal);
        }
        // `check` has refused a new address without a password.
        let password = password.unwrap_or_default();
        match user.confirm_password(&hashing, password).await? {
            Ok(true) => {}
            Ok(false) => {
                let record = attempt.clone().record_failure(Some(user.id));
                return Ok(match attempt.step(record).await? {
                    Ok(()) => envelope_response(wrong_current_password_envelope()),
                    Err(refusal) => refusal,
                });
            }
            Err(busy) => return Ok(server_busy_response(busy.retry_after_secs)),
        }
        let change = {
            let (attempt, user) = (attempt.clone(), user.clone());
            async move {
                Ok(match attempt.begin_accepted().await? {
                    Ok(txn) => Ok(save(txn, &user, &input, request_id).await?),
                    Err(locked) => Err(locked),
                })
            }
        };
        // Boxed, as the sign-in's record is.
        match attempt.step(Box::pin(change)).await? {
            Ok(saved) => saved,
            Err(refusal) => return Ok(refusal),
        }
    };
    let (user, grants) = match saved {
        Ok(saved) => saved,
        Err(refusal) => return Ok(envelope_response(refusal)),
    };
    let totp_enabled = user.totp_enabled_at.is_some();
    let me = MeResponse::new(
        user.pid,
        user.name,
        user.email,
        session.scope,
        &grants,
        RESOURCE_ACCESS,
        totp_enabled,
    )
    .map_err(Error::wrap)?;
    Ok(format::json(me)?)
}

/// Saves the account on `txn` and ends it: commits the save, or rolls back
/// and returns the refusal, `401 unauthorized` or `409 user.email_taken`.
///
/// - `txn`: the save's transaction.
/// - `user`: the session's account, as the guard read it.
/// - `input`: the checked fields.
/// - `request_id`: Loco's request id, for the revision and the entry.
///
/// # Errors
///
/// [`ModelError`] when the database fails; nothing is written then.
async fn save(
    txn: DatabaseTransaction,
    user: &users::Model,
    input: &OwnAccountInput,
    request_id: Option<String>,
) -> ModelResult<Result<(users::Model, AccountGrants), ErrorEnvelope>> {
    let refusal = match user.edit_own_account(&txn, input, request_id).await {
        Ok(Some(saved)) => {
            txn.commit().await?;
            return Ok(Ok(saved));
        }
        Ok(None) => ErrorEnvelope::new(ErrorCode::Unauthorized),
        Err(ModelError::EntityAlreadyExists) => {
            email_taken_envelope(input.new_email().unwrap_or_default())
        }
        Err(error) => return Err(error),
    };
    txn.rollback().await?;
    Ok(Err(refusal))
}
