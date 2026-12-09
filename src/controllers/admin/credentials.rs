//! The credentials that an `edit users` holder issues for another account
//! (ADR 0006 §5): so far the one-time reset link,
//! `POST /api/admin/users/{id}/reset-link` (parity AUTH-05, AUTH-09).
//!
//! The server makes the credential and shows it once, in the answer. Who may
//! issue one for which account is
//! [`check_credential_issue`](crate::domain::authz::check_credential_issue):
//! never for one's own account, and only for an account none of whose
//! permissions the issuer lacks (ADR 0062).

use std::num::NonZeroU64;

use axum::extract::rejection::PathRejection;
use loco_rs::prelude::*;

use super::{client_context::ClientContext, error_response, session::AdminSession};
use crate::{
    app::clock,
    controllers::error::HandlerResult,
    domain::{
        activity::Actor,
        authz::{CredentialGuard, check_credential_issue},
        credentials::{RESET_TOKEN_BYTES, ResetToken, expires_at},
        origin::AdminOrigin,
        v1_params,
    },
    dtos::admin::{credentials::ResetLinkResponse, error::ErrorCode},
    models::users,
    settings::Settings,
};

/// What the reset links take from the settings. `App::after_context` puts it
/// into the shared store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResetLinks {
    /// `settings.admin_auth.origin`, the start of every link.
    pub origin: AdminOrigin,
    /// `settings.admin_auth.reset_link_ttl_secs`.
    pub lifetime_secs: NonZeroU64,
}

impl ResetLinks {
    /// The handle for `settings`.
    ///
    /// - `settings`: the validated settings of the process.
    #[must_use]
    pub fn new(settings: &Settings) -> Self {
        Self {
            origin: settings.admin_auth.origin.clone(),
            lifetime_secs: settings.admin_auth.reset_link_ttl_secs,
        }
    }
}

/// The reset link handle of this app context.
///
/// - `ctx`: the request's app context.
///
/// # Errors
///
/// [`Error::Message`] when the context carries none: every context Loco
/// builds has one (`App::after_context`), one built by hand does not.
fn reset_links(ctx: &AppContext) -> Result<ResetLinks> {
    ctx.shared_store.get::<ResetLinks>().ok_or_else(|| {
        Error::string(
            "the reset link handle is missing from the shared store; App::after_context \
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

/// `POST /api/admin/users/{id}/reset-link`: issues a one-time link with which
/// the person sets a new password, and answers `200` with the link, which
/// nothing can show again. The request has no body.
///
/// - `ctx`: the application context; the handler takes the database, the clock
///   and the [`ResetLinks`] from it.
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
    let links = reset_links(&ctx)?;
    let expires_at = expires_at(clock(&ctx)?.now(), links.lifetime_secs);
    let txn = ctx.db.begin().await?;
    // Locked before the grants are read: an edit of the account's roles and
    // extra grants takes the same lock, so the guard below judges the
    // permissions that the link meets.
    let user = match users::Model::lock_live_by_id(&txn, id).await {
        Ok(user) => user,
        Err(ModelError::EntityNotFound) => {
            txn.rollback().await?;
            return Ok(error_response(ErrorCode::NotFound));
        }
        Err(error) => return Err(error.into()),
    };
    let target = user.grants(&txn).await?;
    if let Err(guard) = check_credential_issue(&session.grants, session.user.id == user.id, &target)
    {
        txn.rollback().await?;
        return Ok(error_response(guard_code(guard)));
    }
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
        link: token.link(&links.origin),
        expires_at,
    })?)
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
}
