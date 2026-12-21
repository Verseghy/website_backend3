//! The sign-in's TOTP step, `POST /api/admin/auth/totp` (ADR 0006 §4; parity
//! AUTH-01, AUTH-03, NEW-09): the code of the authenticator app completes a
//! browser sign-in whose password step answered `{"step": "totp"}`
//! (`super::auth::login`).
//!
//! **It reads its own cookie.** The password step carries the sign-in here in
//! the `__Host-admin_mfa` cookie, an `mfa` token for five minutes. Loco's
//! token location reads only the session cookie and the Bearer header, so the
//! route is `Public` in the route table, the guard opens no session for it,
//! and this handler reads the `mfa` cookie itself ([`pending_sign_in`]): the
//! signature and `exp`, with the session's JWT secret, the scope `mfa`, a `tv`
//! equal to the account's `token_version`, and a live, active account
//! ([`crate::domain::session::check_session`] with only
//! [`SessionScope::Mfa`] accepted). The same token sent as the session cookie
//! or as a Bearer token opens nothing anywhere, because no scope set of the
//! route table holds `mfa`; and this route reads no other credential.
//! Without a usable `mfa` cookie it answers `401 unauthorized`, before the
//! body is read.
//!
//! **The `Origin` check** is the route table guard's first step for every
//! route, `Public` ones included, and counts the `mfa` cookie as a credential
//! cookie (ADR 0044; research: DECISIONS R35 (D151)), so this handler adds
//! none of its own: a write that carries the cookie from another origin is
//! refused before it gets here.
//!
//! **The throttle** covers the code as every check of a secret
//! (ADR 0023 §3): the attempt counts on the account's e-mail address, the
//! counter that its password step uses, and on the client address, behind
//! [`super::auth::Attempt`]. A locked address answers `429` before the code is
//! checked, a wrong or used code counts as a failed sign-in, with the
//! `login_failed` and `account_locked` entries, and only a right code resets
//! the counter, on the transaction that completes the sign-in. The password
//! step resets nothing, so five wrong codes lock the address whatever the
//! password steps in between.
//!
//! **Its database steps**, the account's lookup for the cookie, the throttle
//! check and the code's check with its record, each run under one of the
//! sign-ins' places, as the password step's do
//! ([`super::sign_in_connections`], [`super::auth::Attempt::step`];
//! ADR 0067, which names this step in ADR 0057 §1 and §2; research:
//! DECISIONS R51 (D229)): no free place or connection in time answers
//! `503 server_busy` with `Retry-After` and counts nothing (ADR 0067 §2;
//! research: DECISIONS R45 (D198)), and a step that has started runs to its
//! end after a disconnect, so a wrong code is still counted and a right one
//! still signs in (ADR 0067 §1).
//!
//! **A right code** stores its step as `totp_last_step`, so neither it nor an
//! earlier step signs in again (ADR 0006 §6, "Replay"), and opens the session
//! that the password rules decided ([`users::Model::sign_in_with_code`]): the
//! full `admin` session, which sets `last_login_at` and writes `login`, or a
//! `password_change` session when the forced password change is due, which
//! writes neither, because the change completes the sign-in. The answer is
//! `200 {"step": "done"}` or `{"step": "change_password"}` with two
//! `Set-Cookie` headers: the `mfa` cookie cleared (`Max-Age=0`) and
//! `__Host-admin_session`. The session keeps the password step's
//! `auth_time`, so its absolute limit counts from the sign-in
//! (ADR 0006 §1). The password rules judge a temporary password's expiry at
//! that instant too, when the password was checked: the expiry is a rule of
//! the sign-in's password, and whoever typed it in time may finish
//! (ADR 0061 §2; research: DECISIONS R48 (D207)).
//!
//! **A recovery code** stands in for the code once (ADR 0006 §4,
//! `{recovery_code}`; §6, "Recovery codes"), with the same three database
//! steps (ADR 0067 §1 covers the route whichever body it holds; ADR 0074,
//! which amends it, records the steps of this body in its §1; research:
//! DECISIONS R54 (D242, D243)). The throttle check's step also reads the
//! account's open codes, and the typed one is compared with them in a
//! hashing permit between that step and the next
//! ([`users::Model::find_recovery_code`]), as the password step hashes
//! between its own two; no permit free in time answers `503 server_busy`
//! and counts nothing, as for a password that could not be hashed in time
//! (research: DECISIONS R41 (D183)). The comparison always costs ten
//! verifications, so its time tells neither which code matched nor how many
//! are left. The third step checks the account on its locked row first, as
//! for the app's code, so a sign-in that cannot complete spends and counts
//! no recovery code. Then a match is spent: the step marks the code as used
//! and writes `recovery_code_used` before `login`
//! ([`users::Model::sign_in_with_recovery_code`]); a recovery code that
//! matches none of the open ones, or that another request used meanwhile,
//! counts as a failed sign-in like a wrong code (ADR 0023 §3), and is
//! answered at its own field.

use axum::{
    Json,
    extract::{FromRequest as _, Request},
    http::{header::SET_COOKIE, request::Parts},
};
use loco_rs::{auth::jwt::JWT, controller::extractor::auth::extract_token_from_cookie, prelude::*};

use super::{
    auth::{Attempt, signed_in_email},
    client_context::ClientContext,
    envelope_response, error_response, json_rejection_response, password_hashing,
    server_busy_response,
    session::{scoped_session_cookie, session_limits, session_times},
    sign_in_connections,
    two_factor::{CheckedFactor, TypedFactor, two_factor_settings},
};
use crate::{
    controllers::error::HandlerResult,
    domain::{
        password_step::PasswordStep,
        session::{Renewal, SessionScope, SessionTimes, check_session, renewal},
        session_cookie::{MFA_COOKIE_NAME, cleared_mfa_cookie},
        throttle::Locked,
        totp_secret::TotpEncryptionKey,
    },
    dtos::admin::{
        auth::{LoginResponse, LoginTotpRequest},
        error::{ErrorCode, ErrorEnvelope},
        two_factor::{wrong_current_code_envelope, wrong_recovery_code_envelope},
    },
    models::{
        activity_log::RequestContext,
        user_recovery_codes,
        users::{self, CodeInstants, CodeSignInOutcome},
    },
};

/// The scopes that the `mfa` cookie may carry: `mfa` only (ADR 0006 §4,
/// "Restricted scopes").
const MFA_ONLY: &[SessionScope] = &[SessionScope::Mfa];

/// `POST /api/admin/auth/totp`: completes a browser sign-in with the code of
/// the authenticator app, or with one of the account's recovery codes in its
/// place (ADR 0006 §4, §6).
///
/// - `ctx`: the application context; the handler takes the database, the
///   sign-ins' places, the app clock, the sign-in rules, the two-factor
///   handle, the session limits and the `auth.jwt` configuration from it.
/// - `client`: the request id and the client address, for the throttle and
///   the activity entries.
/// - `request`: the request, whose `__Host-admin_mfa` cookie carries the
///   sign-in and whose body is a [`LoginTotpRequest`]. Taken whole, because
///   the cookie is read from the head before the body is read, which axum's
///   extractors cannot do in this order.
///
/// The refusals, in this order; none of them opens a session:
///
/// - `401 unauthorized` without a usable `mfa` cookie: none, one that fails
///   validation or has expired, one of another scope or `tv`, or one whose
///   account was deactivated, trashed or has two-factor off by now
///   ([`pending_sign_in`]); and `503 server_busy` when the account's lookup
///   gets no database connection in time;
/// - `422 invalid_body` or `413 body_too_large` for a body that is not a
///   [`LoginTotpRequest`];
/// - `422 field_required` or `totp.code_malformed` on `code`, and
///   `field_required` or `totp.recovery_code_malformed` on `recovery_code`;
/// - `429 too_many_attempts` when the account's address or the client
///   address is locked, and `503 server_busy` when the sign-in gets no
///   database connection in time;
/// - `503 server_busy` when no hashing permit is free in time for a
///   recovery code; nothing is counted;
/// - `401 invalid_credentials` on `code` for a code that is wrong or was used
///   already, and on `recovery_code` for a recovery code that is none of the
///   account's unused ones, once it is counted as a failed sign-in; the `mfa`
///   cookie stays, so the next code may follow;
/// - `401 unauthorized` when the account changed meanwhile: the sign-in
///   starts again. A temporary password that expired after the password
///   step is no such change: its expiry is judged at the password step.
///
/// The answer is `200` with [`LoginResponse`] (`done` or `change_password`)
/// and the cookies that the module documentation names. A recovery code that
/// signed in is used up, with its `recovery_code_used` entry.
///
/// # Errors
///
/// An internal error (`500`) when the database fails other than by having
/// no connection to give, a refused `login` entry or a failure that cannot
/// be counted included, when the hashing fails, when the stored secret is
/// missing or does not decrypt, when the `mfa` token's `auth_time` is outside chrono's range,
/// when the context lacks one of the parts above, or when the session token
/// or its cookie cannot be built. Nothing is written then.
#[debug_handler]
pub async fn totp(
    State(ctx): State<AppContext>,
    ClientContext(client): ClientContext,
    request: Request,
) -> HandlerResult {
    let (parts, body) = request.into_parts();
    let pending = match pending_sign_in(&ctx, &parts).await? {
        Ok(pending) => pending,
        Err(refusal) => return Ok(refusal),
    };
    // The head goes back with its extensions, so the route's body limit
    // still applies.
    let body = Json::<LoginTotpRequest>::from_request(Request::from_parts(parts, body), &ctx);
    let LoginTotpRequest(factor) = match body.await {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let factor = match TypedFactor::of(factor) {
        Ok(factor) => factor,
        Err(refusal) => return Ok(envelope_response(refusal)),
    };
    let settings = two_factor_settings(&ctx)?;
    // On the account's address: the counter of its password step.
    let attempt = Attempt::new(&ctx, signed_in_email(&pending.user)?, client.clone())?;
    // The cookie's check has read the account: only the open recovery codes
    // are left to read, for a recovery code. Behind the check, so a locked
    // address reads nothing.
    let check = {
        let attempt = attempt.clone();
        let db = ctx.db.clone();
        let user_id = pending.user.id;
        let reads_open_codes = matches!(factor, TypedFactor::RecoveryCode(_));
        async move {
            attempt
                .check(|| async move {
                    if reads_open_codes {
                        user_recovery_codes::Model::open_of(&db, user_id).await
                    } else {
                        Ok(Vec::new())
                    }
                })
                .await
        }
    };
    let open = match attempt.step(check).await? {
        Ok(open) => open,
        Err(refusal) => return Ok(refusal),
    };
    let limit = session_limits(&ctx)?.absolute;
    // At most five minutes after the password step, so the two hours fit
    // unless the limit is barely above them; only a clock that jumped leaves
    // none, and then no session opens.
    let Some(renewed) = renewal(attempt.now(), pending.times.auth_time, limit) else {
        tracing::debug!(
            user_id = pending.user.id,
            "two-factor sign-in refused: the session's absolute limit has passed"
        );
        return Ok(error_response(ErrorCode::Unauthorized));
    };
    // The instant of the password step, at which a temporary password's
    // expiry is judged (ADR 0061 §2).
    let password_checked = chrono::DateTime::from_timestamp(pending.times.auth_time, 0)
        .ok_or_else(|| {
            Error::string(&format!(
                "the mfa token's auth_time {} is outside chrono's range",
                pending.times.auth_time
            ))
        })?;
    let factor = match factor {
        TypedFactor::Code(code) => CheckedFactor::Code(code),
        TypedFactor::RecoveryCode(typed) => {
            let hashing = password_hashing(&ctx)?;
            match users::Model::find_recovery_code(&hashing, typed, open).await? {
                Ok(found) => CheckedFactor::RecoveryCode(found),
                Err(busy) => return Ok(server_busy_response(busy.retry_after_secs)),
            }
        }
    };
    let code_step = CodeStep {
        ctx: ctx.clone(),
        attempt: attempt.clone(),
        user: pending.user,
        key: settings.key,
        factor,
        instants: CodeInstants {
            now: attempt.now(),
            password_checked,
        },
        times: pending.times,
        renewed,
        client,
    };
    // Boxed, as the sign-in's record is.
    match attempt.step(Box::pin(code_step.run())).await? {
        Ok(Ok((cookie, step))) => Ok(format::render()
            // The `mfa` cookie first: a browser keeps both, and it has no
            // use for that cookie once the session is open (ADR 0006 §4).
            .header(SET_COOKIE, cleared_mfa_cookie())
            .header(SET_COOKIE, cookie)
            .json(LoginResponse { step: step.into() })?),
        Ok(Err(refusal)) => Ok(envelope_response(refusal)),
        Err(refusal) => Ok(refusal),
    }
}

/// A sign-in whose password step has passed: what the `mfa` cookie names.
struct PendingSignIn {
    /// The account, as read for this request and checked against the token.
    user: users::Model,
    /// The token's `auth_time`, the instant of the password step, and its
    /// `exp`.
    times: SessionTimes,
}

/// The sign-in that the request's `__Host-admin_mfa` cookie carries, or the
/// answer that refuses the request: `401 unauthorized` when the cookie
/// carries no sign-in that may complete (ADR 0006 §4, "The TOTP step reads
/// its own cookie"), and `503 server_busy` when the account's lookup gets no
/// database connection in time (ADR 0067 §2).
///
/// - `ctx`: the application context; the `auth.jwt` configuration, the
///   database and the sign-ins' places.
/// - `parts`: the request's head.
///
/// Read with Loco's own cookie reader, as the `Origin` check reads it
/// (`super::origin`), and validated with Loco's JWT validation: the
/// signature with `auth.jwt.secret`, and `exp` against the system time, as
/// for every session token. Then the account that its `pid` names must hold
/// the token's `tv`, be live and active ([`check_session`]), and have
/// two-factor on. Each refusal is logged at `DEBUG` with its reason, as the
/// session guard logs its own: an expired code step is routine.
///
/// The lookup runs under one of the sign-ins' places
/// ([`crate::models::sign_in_connections::SignInConnections::step`]), as
/// the password step's lookup does, so a busy pool gives this step the
/// sign-in's `503` rather than an internal error (ADR 0067 §2; research:
/// DECISIONS R45 (D198)). It runs before the attempt exists, because the
/// attempt counts on the account's address, which only the lookup knows.
///
/// # Errors
///
/// An internal error when the context has no `auth.jwt` section or no
/// sign-in places, when the account lookup fails other than by having no
/// connection, or when a token that validated holds no integer `auth_time`
/// or `exp`, which only a defect in the code that signed it can cause.
async fn pending_sign_in(
    ctx: &AppContext,
    parts: &Parts,
) -> Result<Result<PendingSignIn, Response>> {
    let refused = || Ok(Err(error_response(ErrorCode::Unauthorized)));
    let Ok(token) = extract_token_from_cookie(MFA_COOKIE_NAME, parts) else {
        tracing::debug!("two-factor sign-in refused: no mfa cookie");
        return refused();
    };
    let jwt = ctx.config.get_jwt_config()?;
    let claims = match JWT::new(&jwt.secret).validate(&token) {
        Ok(data) => data.claims,
        Err(error) => {
            tracing::debug!(%error, "two-factor sign-in refused: the mfa token does not validate");
            return refused();
        }
    };
    let lookup = {
        let db = ctx.db.clone();
        let pid = claims.pid.clone();
        async move {
            match users::Model::find_by_pid(&db, &pid).await {
                Ok(user) => Ok(Some(user)),
                Err(ModelError::EntityNotFound) => Ok(None),
                Err(error) => Err(error),
            }
        }
    };
    let user = match sign_in_connections(ctx)?.step(lookup).await? {
        Ok(Some(user)) => user,
        Ok(None) => {
            tracing::debug!("two-factor sign-in refused: the mfa token names no account");
            return refused();
        }
        Err(busy) => return Ok(Err(server_busy_response(busy.retry_after_secs))),
    };
    if let Err(refusal) = check_session(user.session_state(), &claims.claims, MFA_ONLY) {
        tracing::debug!(user_id = user.id, %refusal, "two-factor sign-in refused");
        return refused();
    }
    if user.totp_enabled_at.is_none() {
        tracing::debug!(
            user_id = user.id,
            "two-factor sign-in refused: two-factor sign-in is off"
        );
        return refused();
    }
    let times = session_times(&claims)?;
    Ok(Ok(PendingSignIn { user, times }))
}

/// The step of [`totp`] that checks the code and writes: what it owns,
/// because it outlives a request that is dropped (`SignInConnections::step`;
/// ADR 0067 §1).
// No `Debug`: the attempt and the key have none to give.
struct CodeStep {
    /// The application context, for the `auth.jwt` configuration.
    ctx: AppContext,
    /// The attempt, on the account's address.
    attempt: Attempt,
    /// The account, as the `mfa` cookie's check read it.
    user: users::Model,
    /// The derived key of the stored secrets.
    key: TotpEncryptionKey,
    /// The code, or the recovery code's row.
    factor: CheckedFactor,
    /// The attempt's instant and the password step's, which the code's check
    /// and the password rules judge by.
    instants: CodeInstants,
    /// The `mfa` token's times, whose `auth_time` the session keeps.
    times: SessionTimes,
    /// The new session's expiry.
    renewed: Renewal,
    /// The request id and the client address, for the entries.
    client: RequestContext,
}

/// What [`CodeStep::run`] gives [`totp`] for a right code: the session
/// cookie and the step that it opens.
type SignedIn = (String, PasswordStep);

impl CodeStep {
    /// Resets the throttle and completes the sign-in on one transaction, or
    /// counts a wrong code or recovery code as a failed sign-in.
    ///
    /// Returns the session cookie and its step once everything is committed,
    /// or the refusal, with nothing written: `401 invalid_credentials` on
    /// `code` or `recovery_code` once a wrong one is counted, or
    /// `401 unauthorized`. Returns
    /// [`Locked`] when other attempts locked the e-mail or the client address
    /// since the check; nothing is counted then.
    ///
    /// A wrong code is counted in this same step, as a sign-in that turns out
    /// to fail is (`super::auth`): waiting for a second place could take long
    /// enough to tell the codes apart. A recovery code that matched none of
    /// the open ones is counted the same way, once the locked row has passed
    /// the same checks as for a code: a sign-in that cannot complete counts
    /// neither.
    ///
    /// # Errors
    ///
    /// [`ModelError`] when a write fails, the failure cannot be counted, the
    /// stored secret cannot be read or the cookie cannot be built; every
    /// write is rolled back.
    async fn run(self) -> ModelResult<Result<Result<SignedIn, ErrorEnvelope>, Locked>> {
        let Self {
            ctx,
            attempt,
            user,
            key,
            factor,
            instants,
            times,
            renewed,
            client,
        } = self;
        let txn = match attempt.begin_accepted().await? {
            Ok(txn) => txn,
            Err(locked) => return Ok(Err(locked)),
        };
        let signed_in = match factor {
            CheckedFactor::Code(code) => {
                user.sign_in_with_code(&txn, &key, &code, instants, client)
                    .await?
            }
            // One that matched none is refused there too, after the same
            // checks of the locked row as a code: a sign-in that cannot
            // complete counts nothing.
            CheckedFactor::RecoveryCode(code_id) => {
                let checked = instants.password_checked;
                user.sign_in_with_recovery_code(&txn, code_id, checked, client)
                    .await?
            }
        };
        let refusal = match signed_in {
            CodeSignInOutcome::SignedIn { user, step } => {
                // Built before the commit: a cookie that cannot be built
                // records nothing.
                let cookie = scoped_session_cookie(&user, step.scope(), times, renewed, &ctx)
                    .map_err(ModelError::wrap)?;
                txn.commit().await?;
                return Ok(Ok(Ok((cookie, step))));
            }
            CodeSignInOutcome::WrongCode(rejection) => {
                // The counter stays too: the attempt is about to count as a
                // failure.
                txn.rollback().await?;
                tracing::debug!(
                    user_id = user.id,
                    ?rejection,
                    "two-factor sign-in: wrong code"
                );
                let counted = attempt.record_failure(Some(user.id)).await?;
                return Ok(counted.map(|()| Err(wrong_current_code_envelope())));
            }
            CodeSignInOutcome::WrongRecoveryCode => {
                // The counter stays too, as for a wrong code.
                txn.rollback().await?;
                tracing::debug!(user_id = user.id, "two-factor sign-in: wrong recovery code");
                let counted = attempt.record_failure(Some(user.id)).await?;
                return Ok(counted.map(|()| Err(wrong_recovery_code_envelope())));
            }
            CodeSignInOutcome::SessionEnded | CodeSignInOutcome::PasswordExpired => {
                ErrorEnvelope::new(ErrorCode::Unauthorized)
            }
        };
        // Nothing completed, so the counter stays as it was.
        txn.rollback().await?;
        Ok(Ok(Err(refusal)))
    }
}
