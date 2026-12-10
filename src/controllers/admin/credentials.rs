//! The credentials that an `edit users` holder issues for another account
//! (ADR 0006 §5): the one-time reset link (parity AUTH-05, AUTH-09), which
//! `POST /api/admin/users/{id}/reset-link` issues and
//! `POST /api/admin/auth/reset-password` uses, and the temporary password
//! (parity AUTH-05), which `POST /api/admin/users/{id}/temporary-password`
//! issues and the sign-in takes until it expires.
//!
//! The server makes the credential and shows it once, in the answer. Who may
//! issue one for which account is
//! [`check_credential_issue`](crate::domain::authz::check_credential_issue):
//! never for one's own account, and only for an account none of whose
//! permissions the issuer lacks (ADR 0062). Both issues ask it in the same
//! way ([`lock_target`]).
//!
//! A temporary password is a password like any other once it is stored: the
//! sign-in checks it, under the sign-in throttle, and opens with it only the
//! forced password change (`password_change`, ADR 0006 §4), which refuses the
//! temporary password itself as the new one (ADR 0061 §1). From its expiry on
//! the sign-in refuses it like a wrong password; a `password_change` session
//! opened before that may still finish the change (ADR 0061 §2). The account
//! stores its issuer beside it (`users.temp_password_issued_by`), and every
//! sign-in with it asks the issue's rule again at its password step, with the
//! grants and the states that both accounts have then, as the use of a reset
//! link does: one whose issuer could not issue it now is refused and counted
//! like a wrong password (ADR 0070 §2; research: DECISIONS R53 (D231)).
//!
//! The person who got the link has no session, so its use is a public route,
//! behind the sign-in throttle (ADR 0023 §3). It counts on the token's hash
//! and on the client address, with the sign-ins' failures from there. A link
//! that cannot be used answers `422 reset.invalid_or_expired` with the same
//! body whatever the reason ([`users::Model::redeem_reset_link`] lists them),
//! and counts in the sign-in metrics. It writes no activity entry: it is no
//! failed sign-in of an account, and ADR 0050 §4 keeps other failures in the
//! throttle's storage and the metrics only, which the maintainer confirmed
//! for reset links ("No, as built", research: DECISIONS R50 (D220);
//! ADR 0066 §4).
//!
//! A used link and an issued temporary password also end a lock that failed
//! sign-ins put on their account's e-mail address, on the transaction that
//! stores the new password, so that the person signs in with it at once;
//! locks of client addresses stay (ADR 0066 §3, ADR 0070 §3; research:
//! DECISIONS R50 (D221), R53 (D232)).
//!
//! The use of a link reads and writes the database in the sign-ins' steps,
//! as the own password change does
//! ([`SignInConnections::step`](crate::models::sign_in_connections::SignInConnections::step),
//! ADR 0066 §1; research: DECISIONS R50 (D219)): the throttle check with the
//! lookup of the link, and then one step that records the outcome, the new
//! password or the counted refusal. They share the sign-ins' places in the
//! pool and answer `503 server_busy` when none is free in time (ADR 0057 §2).
//! A step that has started runs to its end after the client disconnects: the
//! password is set and the link used, or the refusal counted, without the
//! browser learning of it. A client that disconnects before a step starts
//! (while it waits for a place, or while its password is hashed) changes and
//! counts nothing.

use std::num::NonZeroU64;

use axum::{
    Json,
    extract::rejection::{JsonRejection, PathRejection},
    http::StatusCode,
};
use loco_rs::prelude::*;
use sea_orm::DatabaseTransaction;

use super::{
    auth::Attempt, client_context::ClientContext, envelope_response, error_response,
    json_rejection_response, password_hashing, server_busy_response, session::AdminSession,
};
use crate::{
    app::clock,
    controllers::error::HandlerResult,
    domain::{
        activity::Actor,
        authz::{CredentialGuard, check_credential_issue},
        credentials::{
            RESET_TOKEN_BYTES, ResetToken, TEMPORARY_PASSWORD_LENGTH, TemporaryPassword,
            expires_at, reset_token_sha256,
        },
        origin::AdminOrigin,
        password_rule::check_new_password,
        throttle::{Locked, ThrottleKey},
        v1_params,
    },
    dtos::admin::{
        auth::password_rule_envelope,
        credentials::{ResetLinkResponse, ResetPasswordRequest, TemporaryPasswordResponse},
        error::ErrorCode,
    },
    models::{activity_log::RequestContext, password_reset_tokens, users},
    settings::Settings,
};

/// What the issued credentials take from the settings. `App::after_context`
/// puts it into the shared store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CredentialSettings {
    /// `settings.admin_auth.origin`, the start of every reset link.
    pub origin: AdminOrigin,
    /// `settings.admin_auth.reset_link_ttl_secs`, how long a reset link stays
    /// open.
    pub reset_link_lifetime_secs: NonZeroU64,
    /// `settings.admin_auth.temp_password_ttl_secs`, how long a temporary
    /// password opens the forced password change.
    pub temporary_password_lifetime_secs: NonZeroU64,
}

impl CredentialSettings {
    /// The handle for `settings`.
    ///
    /// - `settings`: the validated settings of the process.
    #[must_use]
    pub fn new(settings: &Settings) -> Self {
        Self {
            origin: settings.admin_auth.origin.clone(),
            reset_link_lifetime_secs: settings.admin_auth.reset_link_ttl_secs,
            temporary_password_lifetime_secs: settings.admin_auth.temp_password_ttl_secs,
        }
    }
}

/// The credential handle of this app context.
///
/// - `ctx`: the request's app context.
///
/// # Errors
///
/// [`Error::Message`] when the context carries none: every context Loco
/// builds has one (`App::after_context`), one built by hand does not.
fn credential_settings(ctx: &AppContext) -> Result<CredentialSettings> {
    ctx.shared_store.get::<CredentialSettings>().ok_or_else(|| {
        Error::string(
            "the credential handle is missing from the shared store; App::after_context \
             registers it, so this context was not built by App::boot",
        )
    })
}

/// A new token, from the operating system's random source.
///
/// # Errors
///
/// [`Error::Message`] when the random source fails.
fn new_reset_token() -> Result<ResetToken> {
    let mut random = [0; RESET_TOKEN_BYTES];
    getrandom::fill(&mut random)
        .map_err(|error| Error::string(&format!("no random bytes for a reset link: {error}")))?;
    Ok(ResetToken::from_random(random))
}

/// A new temporary password, from the operating system's random source.
///
/// # Errors
///
/// [`Error::Message`] when the random source fails.
fn new_temporary_password() -> Result<TemporaryPassword> {
    let mut random = [0; TEMPORARY_PASSWORD_LENGTH];
    getrandom::fill(&mut random).map_err(|error| {
        Error::string(&format!(
            "no random bytes for a temporary password: {error}"
        ))
    })?;
    Ok(TemporaryPassword::from_random(random))
}

/// The error code of a refused issue.
///
/// - `guard`: the guard that refused it.
const fn guard_code(guard: CredentialGuard) -> ErrorCode {
    match guard {
        CredentialGuard::OwnAccount => ErrorCode::UserOwnCredential,
        CredentialGuard::AdminAccount => ErrorCode::UserAdminAccount,
        CredentialGuard::MoreRights => ErrorCode::UserMoreRights,
    }
}

/// Locks the account that a credential is issued for on `txn` and asks the
/// issue's guards about it: the account, or the answer that refuses the
/// issue.
///
/// - `txn`: the issue's transaction. The caller rolls it back on a refusal.
/// - `session`: the issuer's session, whose grants the guards compare.
/// - `id`: the account's id from the path.
///
/// The row is locked before its grants are read: an edit of the account's
/// roles and extra grants takes the same lock, so the guards judge the
/// permissions that the credential meets. The refusals are those of
/// [`issue_reset_link`]: `404 not_found` for an id that names no live
/// account, and the `403` of [`check_credential_issue`]'s guard.
///
/// # Errors
///
/// [`ModelError`] when a statement fails.
async fn lock_target(
    txn: &DatabaseTransaction,
    session: &AdminSession,
    id: i64,
) -> ModelResult<std::result::Result<users::Model, Response>> {
    let user = match users::Model::lock_live_by_id(txn, id).await {
        Ok(user) => user,
        Err(ModelError::EntityNotFound) => return Ok(Err(error_response(ErrorCode::NotFound))),
        Err(error) => return Err(error),
    };
    let target = user.grants(txn).await?;
    let own_account = session.user.id == user.id;
    Ok(
        check_credential_issue(&session.grants, own_account, &target)
            .map(|()| user)
            .map_err(|guard| error_response(guard_code(guard))),
    )
}

/// `POST /api/admin/users/{id}/reset-link`: issues a one-time link with which
/// the person sets a new password, and answers `200` with the link, which
/// nothing can show again. The request has no body.
///
/// - `ctx`: the application context; the handler takes the database, the clock
///   and the [`CredentialSettings`] from it.
/// - `session`: the checked admin session; its account is the issuer.
/// - `client`: the request id and the client address, for the entry.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// The account's earlier unused link stops working and its sessions end; its
/// password stays until the link is used (ADR 0006 §5). A deactivated account
/// can get a link, which does not activate it.
///
/// The refusals, which write nothing: `404 not_found` for an id that names no
/// live account, `403 user.own_credential` for the issuer's own account,
/// `403 user.admin_account` for an account with the `admin` role when the
/// issuer does not have it, and `403 user.more_rights` for an account with a
/// permission, from a role or an extra grant, that the issuer does not hold
/// (ADR 0062).
///
/// # Errors
///
/// An internal error (`500`) when the database or the random source fails.
#[debug_handler]
pub async fn issue_reset_link(
    State(ctx): State<AppContext>,
    session: AdminSession,
    ClientContext(client): ClientContext,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = id.ok().and_then(|Path(id)| v1_params::id(&id).ok()) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let settings = credential_settings(&ctx)?;
    let expires_at = expires_at(clock(&ctx)?.now(), settings.reset_link_lifetime_secs);
    let txn = ctx.db.begin().await?;
    let user = match lock_target(&txn, &session, id).await? {
        Ok(user) => user,
        Err(refusal) => {
            txn.rollback().await?;
            return Ok(refusal);
        }
    };
    let token = new_reset_token()?;
    user.into_active_model()
        .issue_reset_link(
            &txn,
            Actor::User(session.user.id),
            token.sha256(),
            expires_at,
            client,
        )
        .await?;
    txn.commit().await?;
    Ok(format::json(ResetLinkResponse {
        link: token.link(&settings.origin),
        expires_at,
    })?)
}

/// `POST /api/admin/users/{id}/temporary-password`: gives the account a new
/// temporary password, and answers `200` with the password, which nothing can
/// show again. The request has no body.
///
/// - `ctx`: the application context; the handler takes the database, the
///   clock, the hashing permits and the [`CredentialSettings`] from it.
/// - `session`: the checked admin session; its account is the issuer.
/// - `client`: the request id and the client address, for the entry.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// The account's old password stops working at once, its unused reset links
/// with it, and its sessions end
/// ([`users::ActiveModel::issue_temporary_password`]). The new password opens
/// only the forced password change, until `admin_auth.temp_password_ttl_secs`
/// after the issue (ADR 0006 §4, §5), and only while the session's account
/// could still issue it (ADR 0070 §2): the account stores it as the issuer.
/// The issue also ends the lock that failed sign-ins put on the account's
/// e-mail address, while the failures of client addresses stay (ADR 0070
/// §3). A deactivated account can get one, which does not activate it.
///
/// The refusals, which write nothing, are those of [`issue_reset_link`]:
/// `404 not_found`, `403 user.own_credential`, `403 user.admin_account` and
/// `403 user.more_rights` (ADR 0062). One more answer writes nothing: `503
/// server_busy` with `Retry-After` when no hashing permit became free in time
/// (recipe 10 step 1 of the project skill).
///
/// The guards are asked twice. First on a transaction of their own, which is
/// rolled back, so that a refused issue costs no hash; then the password is
/// hashed with no connection held, and the guards are asked again on the
/// transaction that stores it, which judges any change of the account (its
/// trash, its roles and extra grants) made while it was hashed. The expiry
/// comes from the one reading of the app clock, as the request came in.
///
/// # Errors
///
/// An internal error (`500`) when the database, the random source or the
/// hashing fails, or when the context lacks one of the parts above. Nothing
/// is changed then.
#[debug_handler]
pub async fn issue_temporary_password(
    State(ctx): State<AppContext>,
    session: AdminSession,
    ClientContext(client): ClientContext,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = id.ok().and_then(|Path(id)| v1_params::id(&id).ok()) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let settings = credential_settings(&ctx)?;
    let hashing = password_hashing(&ctx)?;
    let lifetime = settings.temporary_password_lifetime_secs;
    let expires_at = expires_at(clock(&ctx)?.now(), lifetime);
    let check = ctx.db.begin().await?;
    let checked = lock_target(&check, &session, id).await?;
    check.rollback().await?;
    if let Err(refusal) = checked {
        return Ok(refusal);
    }
    let password = new_temporary_password()?;
    let text = password.as_str().to_owned();
    let password_hash = match hashing.run(move || users::hash_password(&text)).await? {
        Ok(hash) => hash?,
        Err(busy) => return Ok(server_busy_response(busy.retry_after_secs)),
    };
    let txn = ctx.db.begin().await?;
    let user = match lock_target(&txn, &session, id).await? {
        Ok(user) => user,
        Err(refusal) => {
            txn.rollback().await?;
            return Ok(refusal);
        }
    };
    user.into_active_model()
        .issue_temporary_password(
            &txn,
            Actor::User(session.user.id),
            password_hash,
            expires_at,
            client,
        )
        .await?;
    txn.commit().await?;
    Ok(format::json(TemporaryPasswordResponse {
        password: password.as_str().to_owned(),
        expires_at,
    })?)
}

/// `POST /api/admin/auth/reset-password`: sets a new password with a one-time
/// reset link, and answers `204 No Content`. It starts no session: the person
/// signs in with the new password, also when failed sign-ins had locked the
/// account's e-mail address ([`users::Model::redeem_reset_link`]).
///
/// - `ctx`: the application context; the handler takes the database, the app
///   clock, the sign-in rules, places and metrics and the hashing permits from
///   it.
/// - `client`: the request id and the client address, for the throttle and
///   the entry.
/// - `body`: the JSON body, or why it could not be read.
///
/// The refusals, in this order; none of them uses the link up:
///
/// - `422 invalid_body` or `413 body_too_large` for a body that is not a JSON
///   `{token, new_password}`;
/// - `422 password.too_short` or `password.too_long`, on `new_password`. The
///   rule of ADR 0061 is for a forced change only;
/// - `503 server_busy` when no place in the database, or no connection, became
///   free in time for the throttle check, with nothing counted (ADR 0057 §2,
///   ADR 0066 §2);
/// - `429 too_many_attempts` while the link or the client address is locked,
///   also when others locked it while the password was being hashed;
/// - `422 reset.invalid_or_expired` for a link that is not open, once it is
///   counted in a step of its own, or `503 server_busy`, with nothing
///   counted, when no place or connection became free in time for that
///   count. It takes no hashing permit, so a flood of made-up tokens leaves
///   the hashing of the sign-ins alone; its two steps take the sign-ins'
///   places like a sign-in's, so such a flood holds no more of the pool than
///   those places (ADR 0066 §2). Its time tells nothing that a guesser could
///   use: a token has 256 random bits;
/// - `503 server_busy` when no hashing permit became free in time, or no place
///   or connection for the step that uses the link, with nothing counted;
/// - `422 reset.invalid_or_expired` again for a link that
///   [`users::Model::redeem_reset_link`] refuses, once it is counted. The
///   body is the one above. The answer comes after a hash, so its time shows
///   the holder of a link that was open that it was refused at its use, but
///   never why; nobody else holds such a link.
///
/// A link is judged open at the instant the request came in, on the app
/// clock, which a request reads once (recipe 7 step 1 of the project skill),
/// as a sign-in judges a temporary password. A request that came before the
/// link's end may therefore still use it once it has waited for a hashing
/// permit (at most `crate::domain::hashing_limits::MAX_WAIT_SECS`) and hashed.
///
/// The steps in the database are the sign-ins' (ADR 0066 §1): a client that
/// disconnects during one does not stop it, so the password is set and the
/// link used, or the refusal counted, without an answer.
///
/// # Errors
///
/// An internal error (`500`) when the database or the hashing fails, a
/// refused `password_changed` entry or a failure that cannot be counted
/// included, or when the context lacks one of the parts above. The link and
/// the old password stay as they were then. A failure in the database is
/// logged by its kind and constraint, never with the refused row
/// ([`HandlerResult`]).
#[debug_handler]
pub async fn reset_password(
    State(ctx): State<AppContext>,
    ClientContext(client): ClientContext,
    body: std::result::Result<Json<ResetPasswordRequest>, JsonRejection>,
) -> HandlerResult {
    let ResetPasswordRequest {
        token,
        new_password,
    } = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    if let Err(error) = check_new_password(&new_password) {
        let envelope = password_rule_envelope(error, "new_password");
        return Ok(envelope_response(envelope));
    }
    let token = reset_token_sha256(&token);
    let hashing = password_hashing(&ctx)?;
    let attempt = Attempt::with_key(&ctx, ThrottleKey::reset_link(token), client.clone())?;
    // The one reading of the app clock, for the lookup here and the
    // redemption after the hash alike (the handler's documentation says why).
    let now = attempt.now();
    let lookup = {
        let (attempt, db) = (attempt.clone(), ctx.db.clone());
        async move {
            let find = || password_reset_tokens::Model::find_open(&db, token, now);
            attempt.check(find).await
        }
    };
    match attempt.step(lookup).await? {
        Ok(Some(_)) => {}
        Ok(None) => return refused_link(attempt).await,
        Err(refusal) => return Ok(refusal),
    }
    let hashed = hashing.run(move || users::hash_password(&new_password));
    let password_hash = match hashed.await? {
        Ok(hash) => hash?,
        Err(busy) => return Ok(server_busy_response(busy.retry_after_secs)),
    };
    // Boxed, as the sign-in's record is.
    let redemption = Box::pin(redeem(attempt.clone(), token, password_hash, client));
    match attempt.step(redemption).await? {
        Ok(true) => Ok(format::render().status(StatusCode::NO_CONTENT).empty()?),
        Ok(false) => Ok(error_response(ErrorCode::ResetInvalidOrExpired)),
        Err(refusal) => Ok(refusal),
    }
}

/// Counts the use of a link that is not open, in a step of its own, and
/// answers it: `422 reset.invalid_or_expired`, or the `429` when the link or
/// the client address was locked meanwhile, or the `503` when no place or
/// connection was free in time.
///
/// - `attempt`: the attempt to use the link.
///
/// # Errors
///
/// An internal error when the failure cannot be counted.
async fn refused_link(attempt: Attempt) -> HandlerResult {
    // Without an account, so that it leaves no `login_failed` entry.
    let record = attempt.clone().record_failure(None);
    Ok(match attempt.step(record).await? {
        Ok(()) => error_response(ErrorCode::ResetInvalidOrExpired),
        Err(refusal) => refusal,
    })
}

/// The step of [`reset_password`] that records its outcome, in one place of
/// the sign-ins: on one transaction, it resets the link's throttle counter
/// ([`Attempt::begin_accepted`]), uses the link
/// ([`users::Model::redeem_reset_link`], which also ends the lock of the
/// account's e-mail address) and commits. A link that the redemption refuses
/// is counted instead, in the same step: waiting for a second place could
/// take long enough to tell why.
///
/// - `attempt`: the attempt to use the link, whose lookup found it open.
/// - `token_sha256`: the hash of the token as sent.
/// - `password_hash`: the new password's hash.
/// - `client`: the request id and the client address, for the entry.
///
/// Returns `true` once the new password is committed, and `false` once the
/// refusal is counted. Returns [`Locked`], with nothing written or counted,
/// when others locked the link or the client address while the password was
/// being hashed.
///
/// # Errors
///
/// [`ModelError`] when a statement fails, a refused entry included, or when
/// the refusal cannot be counted. Nothing is committed then.
async fn redeem(
    attempt: Attempt,
    token_sha256: [u8; 32],
    password_hash: String,
    client: RequestContext,
) -> ModelResult<Result<bool, Locked>> {
    let txn = match attempt.begin_accepted().await? {
        Ok(txn) => txn,
        Err(locked) => return Ok(Err(locked)),
    };
    let now = attempt.now();
    let redeemed =
        users::Model::redeem_reset_link(&txn, token_sha256, now, password_hash, client).await?;
    if redeemed.is_some() {
        txn.commit().await?;
        return Ok(Ok(true));
    }
    // Before the failure is counted: it takes the throttle's row locks, which
    // this transaction holds, on another connection.
    txn.rollback().await?;
    Ok(attempt.record_failure(None).await?.map(|()| false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_guard_has_its_own_code() {
        assert_eq!(
            guard_code(CredentialGuard::OwnAccount),
            ErrorCode::UserOwnCredential
        );
        assert_eq!(
            guard_code(CredentialGuard::AdminAccount),
            ErrorCode::UserAdminAccount
        );
        assert_eq!(
            guard_code(CredentialGuard::MoreRights),
            ErrorCode::UserMoreRights
        );
    }

    #[test]
    fn two_tokens_differ() {
        assert_ne!(
            new_reset_token().expect("random bytes").sha256(),
            new_reset_token().expect("random bytes").sha256()
        );
    }

    #[test]
    fn two_temporary_passwords_differ() {
        // 80 random bits each: equal ones would mean that the random source
        // is not read.
        assert_ne!(
            new_temporary_password().expect("random bytes"),
            new_temporary_password().expect("random bytes")
        );
    }
}
