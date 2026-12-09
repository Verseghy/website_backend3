//! Two-factor sign-in on the own account page, „Kétlépcsős azonosítás”
//! (ADR 0006 §6; parity AUTH-07, NEW-09): the signed-in account turns it on
//! and off for itself, and only for itself.
//!
//! - `POST /api/admin/account/totp/start` makes a new secret, stores it
//!   encrypted and answers it once, as an `otpauth://` URI for the QR code
//!   and as base32 text. Two-factor stays off.
//! - `POST /api/admin/account/totp/confirm` turns it on with one valid code
//!   of that secret (ADR 0006 §6, "Enrolment").
//! - `POST /api/admin/account/totp/disable` turns it off with the password
//!   and a current code (§6, "Turning it off").
//!
//! Turning it on or off ends every session of the account and gives the
//! browser that asked a new session cookie, as a password change does
//! (ADR 0006 §2), and writes `totp_enabled` or `totp_disabled`, with no
//! revision (ADR 0011 §4, §5). A start changes nothing that protects the
//! account, so it ends no session and writes no entry.
//!
//! The password of a turn-off goes through the sign-in throttle as in the own
//! password change (`super::auth`, ADR 0023 §3): on the counter of the
//! account's address and on the client address, with the same entries for a
//! wrong one (research: DECISIONS R43 (D192)), the same hashing permits and
//! the same places for its database steps
//! ([`crate::models::sign_in_connections`]). A wrong or used code there counts
//! the same way, because the throttle covers every step that checks a secret
//! (ADR 0023 §3), so a session together with the password cannot try codes
//! without limit. A step that has started runs to its end after a disconnect
//! (ADR 0065): the failure is still counted, or two-factor turned off. The
//! start and the confirmation check no password and take no place, so a
//! disconnect stops them (ADR 0016 §3); the confirmation's code is not
//! counted either, because whoever holds the session can start a set-up and
//! read its secret anyway.
//!
//! The issuer that an authenticator app shows is the host of the admin
//! origin (`crate::domain::totp_enrolment::issuer`), and the account name its
//! e-mail address.

use axum::{
    Json,
    extract::rejection::JsonRejection,
    http::{StatusCode, header::SET_COOKIE},
};
use chrono::{DateTime, Utc};
use loco_rs::prelude::*;

use super::{
    auth::{Attempt, signed_in_email},
    client_context::ClientContext,
    envelope_response, error_response, json_rejection_response, password_hashing,
    server_busy_response,
    session::{AdminSession, renewed_session_cookie, session_limits, session_times},
};
use crate::{
    app::clock,
    controllers::error::HandlerResult,
    domain::{
        input::{FieldError, FieldRule},
        session::{Renewal, SessionTimes, explicit_renewal},
        session_cookie::cleared_session_cookie,
        throttle::Locked,
        totp::{SECRET_LEN, TotpSecret},
        totp_enrolment::{base32, issuer, otpauth_uri, typed_code},
        totp_secret::{NONCE_LEN, TotpEncryptionKey},
        users::CURRENT_PASSWORD_FIELD,
    },
    dtos::admin::{
        auth::wrong_current_password_envelope,
        error::{ErrorCode, ErrorEnvelope},
        two_factor::{
            TotpConfirmRequest, TotpDisableRequest, TotpStartResponse, code_format_envelope,
            wrong_current_code_envelope, wrong_setup_code_envelope,
        },
        write::field_error_envelope,
    },
    models::{
        activity_log::RequestContext,
        users::{self, DisableOutcome, EnableOutcome, StartOutcome},
    },
    settings::Settings,
};

/// What two-factor sign-in takes from the settings. `App::after_context`
/// builds it once and puts it into the shared store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TwoFactorSettings {
    /// The derived key of `settings.admin_auth.totp_encryption_key`, which
    /// encrypts every stored secret (ADR 0006 §6).
    pub key: TotpEncryptionKey,
    /// The issuer of the codes, the host of `settings.admin_auth.origin`.
    pub issuer: String,
}

impl TwoFactorSettings {
    /// The handle for `settings`.
    ///
    /// - `settings`: the validated settings of the process.
    #[must_use]
    pub fn new(settings: &Settings) -> Self {
        Self {
            key: settings.admin_auth.totp_encryption_key.clone(),
            issuer: issuer(&settings.admin_auth.origin),
        }
    }
}

/// The two-factor handle of this app context.
///
/// - `ctx`: the request's app context.
///
/// # Errors
///
/// [`Error::Message`] when the context carries none: every context Loco
/// builds has one (`App::after_context`), one built by hand does not.
pub(super) fn two_factor_settings(ctx: &AppContext) -> Result<TwoFactorSettings> {
    ctx.shared_store.get::<TwoFactorSettings>().ok_or_else(|| {
        Error::string(
            "the two-factor handle is missing from the shared store; App::after_context \
             registers it, so this context was not built by App::boot",
        )
    })
}

/// `N` bytes from the operating system's random source.
///
/// - `what`: what the bytes are for, for the error message.
///
/// # Errors
///
/// [`Error::Message`] when the random source fails.
fn random_bytes<const N: usize>(what: &str) -> Result<[u8; N]> {
    let mut random = [0; N];
    getrandom::fill(&mut random)
        .map_err(|error| Error::string(&format!("no random bytes for {what}: {error}")))?;
    Ok(random)
}

/// The `Set-Cookie` value of an answer that ended every session of the
/// account: the renewed session of `renewal`, or the cleared cookie where
/// there is none to give (a Bearer token, or the absolute limit), as the own
/// password change answers (ADR 0006 §1, §2).
///
/// - `ctx`: the application context; the `auth.jwt` configuration.
/// - `user`: the account as stored after the change, with its new
///   `token_version`.
/// - `times`: the session's `auth_time` and expiry.
/// - `renewal`: what [`explicit_renewal`] gave for the session.
///
/// # Errors
///
/// [`ModelError`] when the token or its cookie cannot be built.
fn reissued_cookie(
    ctx: &AppContext,
    user: &users::Model,
    times: SessionTimes,
    renewal: Option<Renewal>,
) -> ModelResult<String> {
    match renewal {
        Some(renewed) => {
            renewed_session_cookie(user, times, renewed, ctx).map_err(ModelError::wrap)
        }
        None => Ok(cleared_session_cookie()),
    }
}

/// The answer to a change that ended every session: `204 No Content` with
/// `cookie`.
///
/// - `cookie`: from [`reissued_cookie`].
///
/// # Errors
///
/// An internal error when the answer cannot be built.
fn changed_answer(cookie: String) -> HandlerResult {
    Ok(format::render()
        .status(StatusCode::NO_CONTENT)
        .header(SET_COOKIE, cookie)
        .empty()?)
}

/// `POST /api/admin/account/totp/start`: makes a new two-factor secret for the
/// signed-in account, stores it and answers it once ([`TotpStartResponse`]).
///
/// - `ctx`: the application context; the handler takes the database and the
///   two-factor handle from it.
/// - `session`: the checked admin session; a full `admin` one only. Without
///   one the route table's guard has already answered `401 unauthorized`.
///
/// The request has no body. Two-factor stays off until a code confirms the
/// secret ([`confirm`]); a later start replaces the secret, so only the last
/// one shown can be confirmed. The answer is `200`, and like every admin
/// answer `Cache-Control: no-store`, so no cache keeps the secret.
///
/// The refusals, which store nothing:
///
/// - `409 totp.already_enabled` when two-factor is on already;
/// - `401 unauthorized` when the session ended meanwhile.
///
/// # Errors
///
/// An internal error (`500`) when the random source or the database fails,
/// when the account has no e-mail address (the session check rules it out)
/// or when the context lacks the two-factor handle.
#[debug_handler]
pub async fn start(State(ctx): State<AppContext>, session: AdminSession) -> HandlerResult {
    let user = &session.user;
    if user.totp_enabled_at.is_some() {
        return Ok(error_response(ErrorCode::TotpAlreadyEnabled));
    }
    let settings = two_factor_settings(&ctx)?;
    let email = signed_in_email(user)?;
    let secret = TotpSecret::from_bytes(random_bytes::<SECRET_LEN>("a TOTP secret")?);
    let nonce = random_bytes::<NONCE_LEN>("the nonce of a TOTP secret")?;
    let txn = ctx.db.begin().await?;
    let refusal = match user
        .start_two_factor(&txn, &settings.key, &secret, nonce)
        .await?
    {
        StartOutcome::Started => {
            txn.commit().await?;
            return Ok(format::json(TotpStartResponse {
                otpauth_uri: otpauth_uri(&settings.issuer, email, &secret),
                secret: base32(secret.as_bytes()),
            })?);
        }
        StartOutcome::AlreadyOn => ErrorCode::TotpAlreadyEnabled,
        StartOutcome::SessionEnded => ErrorCode::Unauthorized,
    };
    txn.rollback().await?;
    Ok(error_response(refusal))
}

/// `POST /api/admin/account/totp/confirm`: turns two-factor sign-in on for the
/// signed-in account with one valid code of the secret that the last start
/// stored.
///
/// - `ctx`: the application context; the handler takes the database, the app
///   clock, the two-factor handle, the session limits and the `auth.jwt`
///   configuration from it.
/// - `session`: the checked admin session; a full `admin` one only.
/// - `client`: the request id and the client address, for the entry.
/// - `body`: the JSON body, or why it could not be read.
///
/// The refusals, in this order; none of them changes the account:
///
/// - `422 invalid_body` or `413 body_too_large` for a body that is not a
///   [`TotpConfirmRequest`];
/// - `422 field_required` or `totp.code_malformed` on `code`;
/// - `409 totp.already_enabled` when two-factor is on already, and
///   `409 totp.not_started` when no set-up was started;
/// - `422 totp.code_wrong` on `code` when the code is not one of the
///   secret's codes now;
/// - `401 unauthorized` when the session ended meanwhile.
///
/// The answer is `204 No Content` with the new session cookie: every other
/// session of the account has ended (ADR 0006 §2). Where there is no cookie
/// to give (a Bearer token, or the absolute limit), it clears the cookie.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, a refused entry
/// included, when the stored secret does not decrypt, when the context lacks
/// one of the parts above, or when the token or its cookie cannot be built.
/// Two-factor stays off then.
#[debug_handler]
pub async fn confirm(
    State(ctx): State<AppContext>,
    session: AdminSession,
    ClientContext(client): ClientContext,
    body: Result<Json<TotpConfirmRequest>, JsonRejection>,
) -> HandlerResult {
    let TotpConfirmRequest { code } = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let code = match typed_code(&code) {
        Ok(code) => code,
        Err(error) => return Ok(envelope_response(code_format_envelope(error))),
    };
    let user = &session.user;
    // As the session saw the account; the model checks again on the locked
    // row, which another tab may have changed since.
    if user.totp_enabled_at.is_some() {
        return Ok(error_response(ErrorCode::TotpAlreadyEnabled));
    }
    if user.totp_secret_encrypted.is_none() {
        return Ok(error_response(ErrorCode::TotpNotStarted));
    }
    let settings = two_factor_settings(&ctx)?;
    let now = clock(&ctx)?.now();
    let times = session_times(&session.claims)?;
    let limit = session_limits(&ctx)?.absolute;
    let renewal = explicit_renewal(session.carrier, now, times, limit);
    let txn = ctx.db.begin().await?;
    let enabled = user.enable_two_factor(&txn, &settings.key, &code, now.timestamp(), client);
    let refusal = match enabled.await? {
        EnableOutcome::Enabled(changed) => {
            // Built before the commit: a cookie that cannot be built
            // changes nothing.
            let cookie = reissued_cookie(&ctx, &changed, times, renewal)?;
            txn.commit().await?;
            return changed_answer(cookie);
        }
        EnableOutcome::WrongCode(_) => wrong_setup_code_envelope(),
        EnableOutcome::AlreadyOn => ErrorEnvelope::new(ErrorCode::TotpAlreadyEnabled),
        EnableOutcome::NotStarted => ErrorEnvelope::new(ErrorCode::TotpNotStarted),
        EnableOutcome::SessionEnded => ErrorEnvelope::new(ErrorCode::Unauthorized),
    };
    txn.rollback().await?;
    Ok(envelope_response(refusal))
}

/// `POST /api/admin/account/totp/disable`: turns two-factor sign-in off for
/// the signed-in account with its password and a current code (ADR 0006 §6).
///
/// - `ctx`: the application context; the handler takes the database, the app
///   clock, the sign-in rules, the hashing permits, the two-factor handle,
///   the session limits and the `auth.jwt` configuration from it.
/// - `session`: the checked admin session; a full `admin` one only.
/// - `client`: the request id and the client address, for the throttle and
///   the activity entries.
/// - `body`: the JSON body, or why it could not be read.
///
/// The refusals, in this order; none of them changes the account:
///
/// - `422 invalid_body` or `413 body_too_large` for a body that is not a
///   [`TotpDisableRequest`];
/// - `422 field_required` on `current_password`, and `field_required` or
///   `totp.code_malformed` on `code`;
/// - `409 totp.not_enabled` when two-factor is off already, before the
///   password is checked;
/// - what the own password change answers to a password:
///   `429 too_many_attempts`, `503 server_busy`, and
///   `401 invalid_credentials` on `current_password` for a wrong one, once it
///   is counted;
/// - `401 invalid_credentials` on `code` for a code that is wrong or was used
///   already, once it is counted as a failed attempt;
/// - `409 totp.not_enabled` when another tab turned two-factor off while the
///   password was being checked; the throttle counter stays as it was;
/// - `401 unauthorized` when the session ended meanwhile.
///
/// The answer is `204 No Content` with the new session cookie, as for
/// [`confirm`].
///
/// # Errors
///
/// An internal error (`500`) when the database fails, a refused entry or a
/// failure that cannot be counted included, when the hashing fails, when the
/// stored secret is missing or does not decrypt, when the account has no
/// e-mail address, when the context lacks one of the parts above, or when
/// the token or its cookie cannot be built. Two-factor stays on then.
#[debug_handler]
pub async fn disable(
    State(ctx): State<AppContext>,
    session: AdminSession,
    ClientContext(client): ClientContext,
    body: Result<Json<TotpDisableRequest>, JsonRejection>,
) -> HandlerResult {
    let TotpDisableRequest {
        current_password,
        code,
    } = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    if current_password.is_empty() {
        let missing = FieldError::new(CURRENT_PASSWORD_FIELD, FieldRule::Required);
        return Ok(envelope_response(field_error_envelope(&missing)));
    }
    let code = match typed_code(&code) {
        Ok(code) => code,
        Err(error) => return Ok(envelope_response(code_format_envelope(error))),
    };
    let user = &session.user;
    // Before anything is hashed or counted: the session read the account
    // for this request. The model checks again on the locked row.
    if user.totp_enabled_at.is_none() {
        return Ok(error_response(ErrorCode::TotpNotEnabled));
    }
    let settings = two_factor_settings(&ctx)?;
    let hashing = password_hashing(&ctx)?;
    let email = signed_in_email(user)?;
    // On the sign-in's key, so the two share one counter.
    let attempt = Attempt::new(&ctx, email, client.clone())?;
    // The session check has read the account: there is nothing to look up.
    let check = {
        let attempt = attempt.clone();
        async move { attempt.check(|| async { Ok(()) }).await }
    };
    if let Err(refusal) = attempt.step(check).await? {
        return Ok(refusal);
    }
    match user.confirm_password(&hashing, current_password).await? {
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
    let times = session_times(&session.claims)?;
    let limit = session_limits(&ctx)?.absolute;
    let renewal = explicit_renewal(session.carrier, attempt.now(), times, limit);
    let turn_off = TurnOff {
        ctx: ctx.clone(),
        attempt: attempt.clone(),
        user: user.clone(),
        key: settings.key,
        code,
        times,
        renewal,
        client,
    };
    // Boxed, as the sign-in's record is.
    match attempt.step(Box::pin(turn_off.run())).await? {
        Ok(Ok(cookie)) => changed_answer(cookie),
        Ok(Err(refusal)) => Ok(envelope_response(refusal)),
        Err(refusal) => Ok(refusal),
    }
}

/// The step of [`disable`] that writes, once the password was right: what it
/// owns, because it outlives a request that is dropped
/// (`SignInConnections::step`, ADR 0065).
// No `Debug`: the attempt and the key have none to give.
struct TurnOff {
    /// The application context, for the `auth.jwt` configuration.
    ctx: AppContext,
    /// The attempt whose password was right.
    attempt: Attempt,
    /// The session's account, as the guard read it.
    user: users::Model,
    /// The derived key of the stored secrets.
    key: TotpEncryptionKey,
    /// The typed code, without white space.
    code: String,
    /// The session's `auth_time` and expiry.
    times: SessionTimes,
    /// The renewal of the session, if it gets one.
    renewal: Option<Renewal>,
    /// The request id and the client address, for the entry.
    client: RequestContext,
}

impl TurnOff {
    /// Resets the throttle and turns two-factor off on one transaction, or
    /// counts a wrong code as a failed attempt.
    ///
    /// Returns the `Set-Cookie` value of the answer once everything is
    /// committed, or the refusal, with nothing written: `401
    /// invalid_credentials` on `code` once a wrong code is counted,
    /// `409 totp.not_enabled`, or `401 unauthorized`. Returns [`Locked`] when
    /// other attempts locked the e-mail or the client address while the
    /// password was being verified; nothing is counted then.
    ///
    /// A wrong code is counted in this same step, as a sign-in that turns
    /// out to fail is (`super::auth`): waiting for a second place could take
    /// long enough to tell that the password was right.
    ///
    /// # Errors
    ///
    /// [`ModelError`] when a write fails, the failure cannot be counted, the
    /// stored secret cannot be read or the cookie cannot be built; every
    /// write is rolled back.
    async fn run(self) -> ModelResult<Result<Result<String, ErrorEnvelope>, Locked>> {
        let Self {
            ctx,
            attempt,
            user,
            key,
            code,
            times,
            renewal,
            client,
        } = self;
        let txn = match attempt.begin_accepted().await? {
            Ok(txn) => txn,
            Err(locked) => return Ok(Err(locked)),
        };
        let now: DateTime<Utc> = attempt.now();
        let disabled = user.disable_two_factor(&txn, &key, &code, now.timestamp(), client);
        let refusal = match disabled.await? {
            DisableOutcome::Disabled(changed) => {
                // Built before the commit, as in `confirm`.
                let cookie = reissued_cookie(&ctx, &changed, times, renewal)?;
                txn.commit().await?;
                return Ok(Ok(Ok(cookie)));
            }
            DisableOutcome::WrongCode(_) => {
                // The counter stays too: the attempt is about to count as a
                // failure.
                txn.rollback().await?;
                let counted = attempt.record_failure(Some(user.id)).await?;
                return Ok(counted.map(|()| Err(wrong_current_code_envelope())));
            }
            DisableOutcome::NotOn => ErrorEnvelope::new(ErrorCode::TotpNotEnabled),
            DisableOutcome::SessionEnded => ErrorEnvelope::new(ErrorCode::Unauthorized),
        };
        // The right password changes nothing then, so the counter stays as
        // it was, as for a refused forced password change.
        txn.rollback().await?;
        Ok(Ok(Err(refusal)))
    }
}
