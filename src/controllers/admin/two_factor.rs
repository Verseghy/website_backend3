//! Two-factor sign-in on the own account page, „Kétlépcsős azonosítás”
//! (ADR 0006 §6; parity AUTH-07, NEW-09): the signed-in account turns it on
//! and off for itself, and only for itself.
//!
//! - `POST /api/admin/account/totp/start` makes a new secret, stores it
//!   encrypted and answers it once, as an `otpauth://` URI for the QR code
//!   and as base32 text. Two-factor stays off.
//! - `POST /api/admin/account/totp/confirm` turns it on with the password and
//!   one valid code of that secret (ADR 0006 §6, "Enrolment", as ADR 0069
//!   amends it).
//! - `POST /api/admin/account/totp/disable` turns it off with the password
//!   and a current code (§6, "Turning it off").
//!
//! Turning it on or off ends every session of the account and gives the
//! browser that asked a new session cookie, as a password change does
//! (ADR 0006 §2), and writes `totp_enabled` or `totp_disabled`, with no
//! revision (ADR 0011 §4, §5). A start changes nothing that protects the
//! account, so it ends no session and writes no entry.
//!
//! The password of either change goes through the sign-in throttle as in the
//! own password change (`super::auth`, ADR 0023 §3): on the counter of the
//! account's address and on the client address, with the same entries for a
//! wrong one (research: DECISIONS R43 (D192)), the same hashing permits and
//! the same places for its database steps
//! ([`crate::models::sign_in_connections`]). A step that has started runs to
//! its end after a disconnect (ADR 0065, ADR 0069): the failure is still
//! counted, or two-factor turned on or off. The password is asked where the
//! change is made, with its code, as the own e-mail address change asks for
//! it with the new address (ADR 0069 §1): a session alone cannot turn
//! two-factor on for an authenticator of its own (research: DECISIONS R51
//! (D228)).
//!
//! The codes differ. A wrong or used code of a turn-off counts like a wrong
//! password, because the throttle covers every step that checks a secret
//! (ADR 0023 §3), so a session together with the password cannot try codes
//! without limit. A wrong code of a set-up is not counted, also after a right
//! password (research: DECISIONS R51 (D227)): whoever holds the session and
//! the password can start a set-up and read its secret anyway. The start
//! checks no password and takes no place, so a disconnect stops it
//! (ADR 0016 §3).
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
/// signed-in account with its password and one valid code of the secret that
/// the last start stored (ADR 0006 §6, as ADR 0069 amends it).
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
///   [`TotpConfirmRequest`];
/// - `422 field_required` on `current_password`, and `field_required` or
///   `totp.code_malformed` on `code`;
/// - `409 totp.already_enabled` when two-factor is on already, and
///   `409 totp.not_started` when no set-up was started, before the password
///   is checked;
/// - what the own password change answers to a password:
///   `429 too_many_attempts`, `503 server_busy`, and
///   `401 invalid_credentials` on `current_password` for a wrong one, once it
///   is counted. The stored secret stays, so the app's codes still confirm it
///   with the right password;
/// - `422 totp.code_wrong` on `code` when the code is not one of the
///   secret's codes now. It is not counted (research: DECISIONS R51 (D227)),
///   and the throttle counter stays as it was;
/// - `409` as above when another tab changed the set-up while the password
///   was being checked; the throttle counter stays as it was;
/// - `401 unauthorized` when the session ended meanwhile.
///
/// The answer is `204 No Content` with the new session cookie: every other
/// session of the account has ended (ADR 0006 §2). Where there is no cookie
/// to give (a Bearer token, or the absolute limit), it clears the cookie.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, a refused entry or a
/// failure that cannot be counted included, when the hashing fails, when the
/// stored secret does not decrypt, when the account has no e-mail address,
/// when the context lacks one of the parts above, or when the token or its
/// cookie cannot be built. Two-factor stays off then.
#[debug_handler]
pub async fn confirm(
    State(ctx): State<AppContext>,
    session: AdminSession,
    ClientContext(client): ClientContext,
    body: Result<Json<TotpConfirmRequest>, JsonRejection>,
) -> HandlerResult {
    let TotpConfirmRequest {
        current_password,
        code,
    } = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let code = match filled_fields(&current_password, &code) {
        Ok(code) => code,
        Err(refusal) => return Ok(envelope_response(refusal)),
    };
    let user = &session.user;
    // Before anything is hashed or counted, as the session saw the account;
    // the model checks again on the locked row, which another tab may have
    // changed since.
    if user.totp_enabled_at.is_some() {
        return Ok(error_response(ErrorCode::TotpAlreadyEnabled));
    }
    if user.totp_secret_encrypted.is_none() {
        return Ok(error_response(ErrorCode::TotpNotStarted));
    }
    let checked = Change::after_password(&ctx, &session, client, current_password, code);
    let change = match checked.await? {
        Ok(change) => change,
        Err(refusal) => return Ok(refusal),
    };
    let attempt = change.attempt.clone();
    // Boxed, as the sign-in's record is.
    changed_or_refused(attempt.step(Box::pin(change.turn_on())).await?)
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
    let code = match filled_fields(&current_password, &code) {
        Ok(code) => code,
        Err(refusal) => return Ok(envelope_response(refusal)),
    };
    // Before anything is hashed or counted: the session read the account
    // for this request. The model checks again on the locked row.
    if session.user.totp_enabled_at.is_none() {
        return Ok(error_response(ErrorCode::TotpNotEnabled));
    }
    let checked = Change::after_password(&ctx, &session, client, current_password, code);
    let change = match checked.await? {
        Ok(change) => change,
        Err(refusal) => return Ok(refusal),
    };
    let attempt = change.attempt.clone();
    // Boxed, as the sign-in's record is.
    changed_or_refused(attempt.step(Box::pin(change.turn_off())).await?)
}

/// The typed code of a change that takes the password and a code, once both
/// are filled in, or the `422` refusal of the first field that is not:
/// `field_required` on `current_password` for an empty password, and what
/// [`code_format_envelope`] gives for the code.
///
/// - `current_password`: the password as typed. It is never trimmed, so
///   only an empty one is missing.
/// - `code`: the code as typed.
///
/// Nothing is hashed or counted for these refusals.
fn filled_fields(current_password: &str, code: &str) -> Result<String, ErrorEnvelope> {
    if current_password.is_empty() {
        let missing = FieldError::new(CURRENT_PASSWORD_FIELD, FieldRule::Required);
        return Err(field_error_envelope(&missing));
    }
    typed_code(code).map_err(code_format_envelope)
}

/// The answer to the step of a change: `204` with the cookie, the refusal
/// that the change gave, or the refusal of the step itself (`429`, `503`).
///
/// - `outcome`: what [`Attempt::step`] returned for [`Change::turn_on`] or
///   [`Change::turn_off`].
///
/// # Errors
///
/// An internal error when the answer cannot be built.
fn changed_or_refused(outcome: Result<Result<String, ErrorEnvelope>, Response>) -> HandlerResult {
    match outcome {
        Ok(Ok(cookie)) => changed_answer(cookie),
        Ok(Err(refusal)) => Ok(envelope_response(refusal)),
        Err(refusal) => Ok(refusal),
    }
}

/// A change of two-factor sign-in whose password was right: what the step
/// that writes it owns, because it outlives a request that is dropped
/// (`SignInConnections::step`, ADR 0065, ADR 0069).
// No `Debug`: the attempt and the key have none to give.
struct Change {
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

impl Change {
    /// Checks `current_password` of the session's account behind the sign-in
    /// throttle, as the own password change does (`super::auth`), and
    /// returns the change that the right password lets go on.
    ///
    /// - `ctx`: the application context; the two-factor handle, the hashing
    ///   permits, the sign-in rules, the app clock and the session limits.
    /// - `session`: the checked admin session.
    /// - `client`: the request id and the client address.
    /// - `current_password`: the password as typed, not empty.
    /// - `code`: the typed code, for the change.
    ///
    /// Two steps in the database, each under one of the sign-ins' places: the
    /// throttle check before the hash, and for a wrong password the count of
    /// the failure, with its entries (research: DECISIONS R43 (D192)). The
    /// answer is the refusal otherwise: `429 too_many_attempts` or
    /// `503 server_busy` from a step, `503 server_busy` when no hashing permit
    /// was free in time, and `401 invalid_credentials` on `current_password`
    /// once a wrong password is counted.
    ///
    /// # Errors
    ///
    /// An internal error when the context lacks one of the parts above, when
    /// the account has no e-mail address, when the session's claims cannot be
    /// read, when the hashing fails or when a step fails, a failure that
    /// cannot be counted included.
    async fn after_password(
        ctx: &AppContext,
        session: &AdminSession,
        client: RequestContext,
        current_password: String,
        code: String,
    ) -> Result<Result<Self, Response>> {
        let user = &session.user;
        let settings = two_factor_settings(ctx)?;
        let hashing = password_hashing(ctx)?;
        let email = signed_in_email(user)?;
        // On the sign-in's key, so the two share one counter.
        let attempt = Attempt::new(ctx, email, client.clone())?;
        // The session check has read the account: there is nothing to look up.
        let check = {
            let attempt = attempt.clone();
            async move { attempt.check(|| async { Ok(()) }).await }
        };
        if let Err(refusal) = attempt.step(check).await? {
            return Ok(Err(refusal));
        }
        match user.confirm_password(&hashing, current_password).await? {
            Ok(true) => {}
            Ok(false) => {
                let record = attempt.clone().record_failure(Some(user.id));
                return Ok(Err(match attempt.step(record).await? {
                    Ok(()) => envelope_response(wrong_current_password_envelope()),
                    Err(refusal) => refusal,
                }));
            }
            Err(busy) => return Ok(Err(server_busy_response(busy.retry_after_secs))),
        }
        let times = session_times(&session.claims)?;
        let limit = session_limits(ctx)?.absolute;
        let renewal = explicit_renewal(session.carrier, attempt.now(), times, limit);
        Ok(Ok(Self {
            ctx: ctx.clone(),
            attempt,
            user: user.clone(),
            key: settings.key,
            code,
            times,
            renewal,
            client,
        }))
    }

    /// Resets the throttle and turns two-factor on with the code, on one
    /// transaction (ADR 0069).
    ///
    /// Returns the `Set-Cookie` value of the answer once everything is
    /// committed, or the refusal, with nothing written:
    /// `422 totp.code_wrong` on `code`, `409 totp.already_enabled`,
    /// `409 totp.not_started` or `401 unauthorized`. Returns [`Locked`] when
    /// other attempts locked the e-mail or the client address while the
    /// password was being verified; nothing is counted then.
    ///
    /// A wrong code is not counted (research: DECISIONS R51 (D227), as
    /// built): the right password changes nothing then, so the throttle
    /// counter stays as it was, as for a refused forced password change.
    ///
    /// # Errors
    ///
    /// [`ModelError`] when a write fails, the stored secret cannot be read or
    /// the cookie cannot be built; every write is rolled back.
    async fn turn_on(self) -> ModelResult<Result<Result<String, ErrorEnvelope>, Locked>> {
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
        let enabled = user.enable_two_factor(&txn, &key, &code, now.timestamp(), client);
        let refusal = match enabled.await? {
            EnableOutcome::Enabled(changed) => {
                // Built before the commit: a cookie that cannot be built
                // changes nothing.
                let cookie = reissued_cookie(&ctx, &changed, times, renewal)?;
                txn.commit().await?;
                return Ok(Ok(Ok(cookie)));
            }
            EnableOutcome::WrongCode(_) => wrong_setup_code_envelope(),
            EnableOutcome::AlreadyOn => ErrorEnvelope::new(ErrorCode::TotpAlreadyEnabled),
            EnableOutcome::NotStarted => ErrorEnvelope::new(ErrorCode::TotpNotStarted),
            EnableOutcome::SessionEnded => ErrorEnvelope::new(ErrorCode::Unauthorized),
        };
        txn.rollback().await?;
        Ok(Ok(Err(refusal)))
    }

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
    async fn turn_off(self) -> ModelResult<Result<Result<String, ErrorEnvelope>, Locked>> {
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
                // Built before the commit, as in `turn_on`.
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
