//! Two-factor sign-in on the own account page, „Kétlépcsős azonosítás”
//! (ADR 0006 §6; parity AUTH-07, NEW-09): the signed-in account turns it on
//! and off for itself, and only for itself.
//!
//! - `POST /api/admin/account/totp/start` makes a new secret, stores it
//!   encrypted and answers it once, as an `otpauth://` URI for the QR code
//!   and as base32 text. Two-factor stays off.
//! - `POST /api/admin/account/totp/confirm` turns it on with the password and
//!   one valid code of that secret (ADR 0006 §6, "Enrolment", as ADR 0069
//!   amends it), and answers the account's first ten recovery codes,
//!   „Helyreállító kódok”, once.
//! - `POST /api/admin/account/totp/disable` turns it off with the password
//!   and a current code, or a recovery code in place of the code (§6,
//!   "Turning it off").
//! - `POST /api/admin/account/totp/recovery-codes` replaces the recovery
//!   codes with a new set, with the password and a current code (§6,
//!   "Recovery codes"), and answers the new set once.
//!
//! Turning it on or off ends every session of the account and gives the
//! browser that asked a new session cookie, as a password change does
//! (ADR 0006 §2), and writes `totp_enabled` or `totp_disabled`, with no
//! revision (ADR 0011 §4, §5). A start changes nothing that protects the
//! account, so it ends no session and writes no entry. New recovery codes end
//! no session either: ADR 0006 §2 names only turning two-factor on and off.
//!
//! **Recovery codes** (`crate::domain::recovery_codes`) are made from the
//! operating system's random source and hashed with Argon2id in the hashing
//! permit of the password's check, before the step that stores them, so that
//! no database connection waits for the hashing
//! (`crate::models::password_hashing`); the answer shows them once, and only
//! the hashes are stored (`user_recovery_codes`). A typed recovery code is
//! compared with the account's open codes in the same way: the throttle
//! check's step reads them, the password's permit compares them, and the
//! turn-off's step marks the one that matched as used, under the account's
//! row lock. Both are done for a wrong password too, and dropped, so that a
//! refusal after the hashing (`429` when others locked the address
//! meanwhile, `503`) costs the same whether the password was right or not
//! (ADR 0023 §3; research: DECISIONS R39 (D171)).
//!
//! The password of either change goes through the sign-in throttle as in the
//! own password change (`super::auth`, ADR 0023 §3): on the counter of the
//! account's address and on the client address, with the same entries for a
//! wrong one (research: DECISIONS R43 (D192)), the same hashing permits and
//! the same places for its database steps
//! ([`crate::models::sign_in_connections`]). A step that has started runs to
//! its end after a disconnect (ADR 0065, ADR 0069): the failure is still
//! counted, or two-factor turned on or off, or the new codes stored. The
//! password is asked where the change is made, with its code, as the own
//! e-mail address change asks for it with the new address (ADR 0069 §1): a
//! session alone cannot turn two-factor on for an authenticator of its own
//! (research: DECISIONS R51 (D228)).
//!
//! The codes differ. A wrong or used code of a turn-off or of new recovery
//! codes counts like a wrong password, and so does a recovery code that is
//! none of the account's open ones, because the throttle covers every step
//! that checks a secret (ADR 0023 §3), so a session together with the
//! password cannot try codes without limit. A wrong code of a set-up is not
//! counted, also after a right password (research: DECISIONS R51 (D227)):
//! whoever holds the session and the password can start a set-up and read
//! its secret anyway. So the first set is hashed only for a set-up code that
//! confirms the set-up as the request read it
//! (`users::Model::confirm_password_for_set_up`): a wrong one costs one
//! password check, as before recovery codes, and its refusal still comes from
//! the step, after the throttle's check. The start checks no password and
//! takes no place, so a disconnect stops it (ADR 0016 §3).
//!
//! The issuer that an authenticator app shows is the host of the admin
//! origin (`crate::domain::totp_enrolment::issuer`), and the account name its
//! e-mail address.

use std::future::Future;

use axum::{
    Json,
    extract::rejection::JsonRejection,
    http::{StatusCode, header::SET_COOKIE},
};
use chrono::{DateTime, Utc};
use loco_rs::prelude::*;
use sea_orm::DatabaseTransaction;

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
        recovery_codes::{
            RECOVERY_CODE_COUNT, RECOVERY_CODE_LEN, RecoveryCode, recovery_code_set,
            typed_recovery_code,
        },
        session::{Renewal, SessionTimes, explicit_renewal},
        session_cookie::cleared_session_cookie,
        throttle::Locked,
        totp::{CodeRejection, SECRET_LEN, TotpSecret},
        totp_enrolment::{base32, issuer, otpauth_uri, typed_code},
        totp_secret::{NONCE_LEN, TotpEncryptionKey},
        users::CURRENT_PASSWORD_FIELD,
    },
    dtos::admin::{
        auth::wrong_current_password_envelope,
        error::{ErrorCode, ErrorEnvelope},
        two_factor::{
            RecoveryCodesRequest, RecoveryCodesResponse, SecondFactor, TotpConfirmRequest,
            TotpDisableRequest, TotpStartResponse, code_format_envelope,
            recovery_code_format_envelope, wrong_current_code_envelope,
            wrong_recovery_code_envelope, wrong_setup_code_envelope,
        },
        write::field_error_envelope,
    },
    models::{
        activity_log::RequestContext,
        password_hashing::{Busy, PasswordHashing},
        user_recovery_codes::{self, OpenCode},
        users::{
            self, DisableOutcome, EnableOutcome, RecoveryCodeCheck, RegenerateOutcome, SetUpCheck,
            StartOutcome,
        },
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

/// The answer to a turn-off, which ended every session: `204 No Content`
/// with `cookie`.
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

/// The answer that shows a new set of recovery codes, once: `200` with a
/// [`RecoveryCodesResponse`], and with `cookie` when the change ended every
/// session (turning two-factor on).
///
/// - `codes`: the new codes, in their canonical form.
/// - `cookie`: from [`reissued_cookie`], or `None` when the sessions hold.
///
/// Like every admin answer it carries `Cache-Control: no-store`, so no cache
/// keeps the codes.
///
/// # Errors
///
/// An internal error when the answer cannot be built.
fn codes_answer(codes: Vec<String>, cookie: Option<String>) -> HandlerResult {
    let answer = format::render();
    let answer = match cookie {
        Some(cookie) => answer.header(SET_COOKIE, cookie),
        None => answer,
    };
    Ok(answer.json(RecoveryCodesResponse {
        recovery_codes: codes,
    })?)
}

/// How many sets [`new_recovery_codes`] draws before it gives up. A set is
/// drawn again only when two of its codes are the same
/// ([`recovery_code_set`]), which needs 50 random bits to repeat; failing
/// four times in a row means a broken random source.
const RECOVERY_SET_DRAWS: usize = 4;

/// A new set of recovery codes from the operating system's random source
/// (ADR 0008 rule 1: the domain takes the random bytes as an argument), with
/// no code twice.
///
/// # Errors
///
/// [`Error::Message`] when the random source fails, or gives a code twice in
/// each of [`RECOVERY_SET_DRAWS`] sets.
fn new_recovery_codes() -> Result<Vec<RecoveryCode>> {
    for _ in 0..RECOVERY_SET_DRAWS {
        let mut random = [[0; RECOVERY_CODE_LEN]; RECOVERY_CODE_COUNT];
        for bytes in &mut random {
            *bytes = random_bytes::<RECOVERY_CODE_LEN>("a recovery code")?;
        }
        if let Some(set) = recovery_code_set(random) {
            return Ok(set.to_vec());
        }
    }
    Err(Error::Message(
        "the random source gave a recovery code twice in every set it drew".to_owned(),
    ))
}

/// A new set of recovery codes, hashed before the step that stores it.
struct NewSet {
    /// The codes in their canonical form, for the answer.
    shown: Vec<String>,
    /// Their Argon2id hashes, in the same order, for the rows.
    hashes: Vec<String>,
}

/// The second factor of a turn-off or of the sign-in's TOTP step, read from
/// the request and checked for its form.
pub(super) enum TypedFactor {
    /// A code of the authenticator app, without white space.
    Code(String),
    /// A recovery code, in its canonical form.
    RecoveryCode(RecoveryCode),
}

impl TypedFactor {
    /// The factor that `factor` holds, or the `422` refusal of its field:
    /// what [`code_format_envelope`] and [`recovery_code_format_envelope`]
    /// give.
    ///
    /// - `factor`: the request's member, as sent.
    ///
    /// Nothing is compared or counted for these refusals.
    pub(super) fn of(factor: SecondFactor) -> Result<Self, ErrorEnvelope> {
        match factor {
            SecondFactor::Code { code } => typed_code(&code)
                .map(Self::Code)
                .map_err(code_format_envelope),
            SecondFactor::RecoveryCode { recovery_code } => typed_recovery_code(&recovery_code)
                .map(Self::RecoveryCode)
                .map_err(recovery_code_format_envelope),
        }
    }
}

/// The second factor of a turn-off, or of the sign-in's TOTP step, once the
/// hashing that it needs is done.
pub(super) enum CheckedFactor {
    /// A code of the authenticator app, which the step checks.
    Code(String),
    /// The row of the open recovery code that the typed one matched, or
    /// `None` when it matched none.
    RecoveryCode(Option<i64>),
}

/// `POST /api/admin/account/totp/confirm`: turns two-factor sign-in on for the
/// signed-in account with its password and one valid code of the secret that
/// the last start stored (ADR 0006 §6, as ADR 0069 amends it), and answers
/// the account's first recovery codes, once.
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
///   and the throttle counter stays as it was. The step that refuses it
///   still checks the throttle first, so an address that others locked
///   meanwhile answers `429` instead, as for a right code;
/// - `409` as above when another tab changed the set-up while the password
///   was being checked; the throttle counter stays as it was;
/// - `401 unauthorized` when the session ended meanwhile.
///
/// The answer is `200` with a [`RecoveryCodesResponse`], the ten recovery
/// codes, „Helyreállító kódok”, which no later answer shows again (ADR 0006
/// §6), and with the new session cookie: every other session of the account
/// has ended (ADR 0006 §2). Where there is no cookie to give (a Bearer
/// token, or the absolute limit), it clears the cookie. The codes are made
/// and hashed with the password's check, in its hashing permit, before the
/// step that stores them, so that no database connection waits for the
/// hashing; a refused change drops them. They are hashed only when the code
/// confirms the set-up as the request read it, for a right password and a
/// wrong one alike ([`users::Model::confirm_password_for_set_up`]).
///
/// # Errors
///
/// An internal error (`500`) when the database fails, a refused entry or a
/// failure that cannot be counted included, when the random source or the
/// hashing fails, when the stored secret does not decrypt, when the account
/// has no e-mail address, when the context lacks one of the parts above, or
/// when the token or its cookie cannot be built. Two-factor stays off then.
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
    let codes = new_recovery_codes()?;
    let key = two_factor_settings(&ctx)?.key;
    let typed = code.as_str();
    let check = |hashing: PasswordHashing, _, now: DateTime<Utc>| async move {
        let shown = codes.iter().map(|code| code.as_str().to_owned()).collect();
        // The set is hashed only for a code that confirms the set-up, and
        // whatever the password (`users::Model::confirm_password_for_set_up`).
        let checked = user
            .confirm_password_for_set_up(
                &hashing,
                &key,
                current_password,
                typed,
                now.timestamp(),
                codes,
            )
            .await?;
        Ok(checked.map(|check| match check {
            SetUpCheck::WrongPassword => None,
            SetUpCheck::Right(hashed) => Some(hashed.map(|hashes| NewSet { shown, hashes })),
        }))
    };
    let checked = Change::after_password(&ctx, &session, client, false, check);
    let (change, new_set) = match checked.await? {
        Ok(checked) => checked,
        Err(refusal) => return Ok(refusal),
    };
    let attempt = change.attempt.clone();
    // Boxed, as the sign-in's record is.
    let turned_on = attempt
        .step(Box::pin(change.turn_on(code, new_set)))
        .await?;
    answer_or_refusal(turned_on, |(cookie, codes)| {
        codes_answer(codes, Some(cookie))
    })
}

/// `POST /api/admin/account/totp/disable`: turns two-factor sign-in off for
/// the signed-in account with its password and a current code, or one of its
/// recovery codes in place of the code (ADR 0006 §6, "Turning it off").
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
///   [`TotpDisableRequest`], one with both a code and a recovery code
///   included;
/// - `422 field_required` on `current_password`, `field_required` or
///   `totp.code_malformed` on `code`, and `field_required` or
///   `totp.recovery_code_malformed` on `recovery_code`;
/// - `409 totp.not_enabled` when two-factor is off already, before the
///   password is checked;
/// - what the own password change answers to a password:
///   `429 too_many_attempts`, `503 server_busy`, and
///   `401 invalid_credentials` on `current_password` for a wrong one, once it
///   is counted;
/// - `401 invalid_credentials` on `code` for a code that is wrong or was used
///   already, and on `recovery_code` for a recovery code that is none of the
///   account's unused ones, once it is counted as a failed attempt;
/// - `409 totp.not_enabled` when another tab turned two-factor off while the
///   password was being checked; the throttle counter stays as it was;
/// - `401 unauthorized` when the session ended meanwhile.
///
/// The answer is `204 No Content` with the new session cookie, as for
/// [`confirm`]. A recovery code that turned two-factor off is used: the
/// `recovery_code_used` entry comes before `totp_disabled`. Either way the
/// account's recovery codes are deleted with the secret.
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
        factor,
    } = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let factor = match filled_password(&current_password).and_then(|()| TypedFactor::of(factor)) {
        Ok(factor) => factor,
        Err(refusal) => return Ok(envelope_response(refusal)),
    };
    // Before anything is hashed or counted: the session read the account
    // for this request. The model checks again on the locked row.
    let user = &session.user;
    if user.totp_enabled_at.is_none() {
        return Ok(error_response(ErrorCode::TotpNotEnabled));
    }
    let reads_open_codes = matches!(factor, TypedFactor::RecoveryCode(_));
    let check = move |hashing: PasswordHashing, open: Vec<OpenCode>, _| async move {
        Ok::<_, ModelError>(match factor {
            TypedFactor::Code(code) => user
                .confirm_password(&hashing, current_password)
                .await?
                .map(|right| right.then_some(CheckedFactor::Code(code))),
            TypedFactor::RecoveryCode(typed) => user
                .confirm_password_and_recovery_code(&hashing, current_password, typed, open)
                .await?
                .map(|checked| match checked {
                    RecoveryCodeCheck::WrongPassword => None,
                    RecoveryCodeCheck::WrongCode => Some(CheckedFactor::RecoveryCode(None)),
                    RecoveryCodeCheck::Matched(id) => Some(CheckedFactor::RecoveryCode(Some(id))),
                }),
        })
    };
    let checked = Change::after_password(&ctx, &session, client, reads_open_codes, check);
    let (change, factor) = match checked.await? {
        Ok(checked) => checked,
        Err(refusal) => return Ok(refusal),
    };
    let attempt = change.attempt.clone();
    // Boxed, as the sign-in's record is.
    let turned_off = attempt.step(Box::pin(change.turn_off(factor))).await?;
    answer_or_refusal(turned_off, changed_answer)
}

/// `POST /api/admin/account/totp/recovery-codes`: replaces the signed-in
/// account's recovery codes with a new set, with its password and a current
/// code of the authenticator app (ADR 0006 §6: "The user can generate a new
/// set with the password and a current code; the old set stops working").
///
/// - `ctx`: the application context; the handler takes the database, the app
///   clock, the sign-in rules, the hashing permits, the two-factor handle and
///   the session limits from it.
/// - `session`: the checked admin session; a full `admin` one only.
/// - `client`: the request id and the client address, for the throttle and
///   the activity entry.
/// - `body`: the JSON body, or why it could not be read.
///
/// The refusals, in this order; none of them changes the account:
///
/// - `422 invalid_body` or `413 body_too_large` for a body that is not a
///   [`RecoveryCodesRequest`];
/// - `422 field_required` on `current_password`, and `field_required` or
///   `totp.code_malformed` on `code`;
/// - `409 totp.not_enabled` when two-factor is off, before the password is
///   checked;
/// - what [`disable`] answers to a password and a code: `429`, `503`, and
///   `401 invalid_credentials` on `current_password` or on `code`, once it is
///   counted;
/// - `409 totp.not_enabled` when another tab turned two-factor off
///   meanwhile, and `401 unauthorized` when the session ended meanwhile.
///
/// The answer is `200` with a [`RecoveryCodesResponse`], the new set, once,
/// as for [`confirm`]. The code's step is used up, as at the sign-in, the old
/// codes are deleted, used or not, and `recovery_codes_regenerated` is
/// written. The sessions hold, and the session cookie stays: ADR 0006 §2 ends
/// them for turning two-factor on or off only. The password's and the code's
/// database steps are those of [`disable`], covered by ADR 0065 ("new
/// recovery codes"), so a step that has started runs to its end after a
/// disconnect.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, a refused entry or a
/// failure that cannot be counted included, when the random source or the
/// hashing fails, when the stored secret is missing or does not decrypt, when
/// the account has no e-mail address or when the context lacks one of the
/// parts above. The old codes stay then.
#[debug_handler]
pub async fn regenerate(
    State(ctx): State<AppContext>,
    session: AdminSession,
    ClientContext(client): ClientContext,
    body: Result<Json<RecoveryCodesRequest>, JsonRejection>,
) -> HandlerResult {
    let RecoveryCodesRequest {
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
    if user.totp_enabled_at.is_none() {
        return Ok(error_response(ErrorCode::TotpNotEnabled));
    }
    let codes = new_recovery_codes()?;
    // Hashed whatever the code: a wrong one is counted here, so it is
    // bounded, and a refusal after the hashing must not tell by its time
    // that the code was right.
    let check = |hashing, _, _| hash_new_set(user, hashing, current_password, codes);
    let checked = Change::after_password(&ctx, &session, client, false, check);
    let (change, new_set) = match checked.await? {
        Ok(checked) => checked,
        Err(refusal) => return Ok(refusal),
    };
    let attempt = change.attempt.clone();
    // Boxed, as the sign-in's record is.
    let regenerated = attempt
        .step(Box::pin(change.regenerate(code, new_set)))
        .await?;
    answer_or_refusal(regenerated, |codes| codes_answer(codes, None))
}

/// The `422 field_required` refusal of an empty current password, or `Ok`.
///
/// - `current_password`: the password as typed. It is never trimmed, so only
///   an empty one is missing.
fn filled_password(current_password: &str) -> Result<(), ErrorEnvelope> {
    if current_password.is_empty() {
        let missing = FieldError::new(CURRENT_PASSWORD_FIELD, FieldRule::Required);
        return Err(field_error_envelope(&missing));
    }
    Ok(())
}

/// The typed code of a change that takes the password and a code, once both
/// are filled in, or the `422` refusal of the first field that is not:
/// `field_required` on `current_password` for an empty password, and what
/// [`code_format_envelope`] gives for the code.
///
/// - `current_password`: the password as typed.
/// - `code`: the code as typed.
///
/// Nothing is hashed or counted for these refusals.
fn filled_fields(current_password: &str, code: &str) -> Result<String, ErrorEnvelope> {
    filled_password(current_password)?;
    typed_code(code).map_err(code_format_envelope)
}

/// The password's check of new recovery codes, for
/// [`Change::after_password`]: the codes are hashed in the password's
/// hashing permit, whatever the password
/// (`users::Model::confirm_password_for_new_codes`).
///
/// - `user`: the session's account.
/// - `hashing`: the process's hashing permits.
/// - `current_password`: the password as typed, not empty.
/// - `codes`: the new set.
///
/// Gives the set, shown and hashed, for a right password, `None` for a wrong
/// one, and [`Busy`] when no permit became free in time.
///
/// # Errors
///
/// [`ModelError`] when the hashing fails.
async fn hash_new_set(
    user: &users::Model,
    hashing: PasswordHashing,
    current_password: String,
    codes: Vec<RecoveryCode>,
) -> ModelResult<Result<Option<NewSet>, Busy>> {
    let shown = codes.iter().map(|code| code.as_str().to_owned()).collect();
    let hashed = user
        .confirm_password_for_new_codes(&hashing, current_password, codes)
        .await?;
    Ok(hashed.map(|hashes| hashes.map(|hashes| NewSet { shown, hashes })))
}

/// The answer to the step of a change: what `answer` makes of its value, the
/// refusal that the change gave, or the refusal of the step itself (`429`,
/// `503`).
///
/// - `outcome`: what [`Attempt::step`] returned for the change.
/// - `answer`: the answer to a change that was made.
///
/// # Errors
///
/// An internal error when the answer cannot be built.
fn answer_or_refusal<T>(
    outcome: Result<Result<T, ErrorEnvelope>, Response>,
    answer: impl FnOnce(T) -> HandlerResult,
) -> HandlerResult {
    match outcome {
        Ok(Ok(value)) => answer(value),
        Ok(Err(refusal)) => Ok(envelope_response(refusal)),
        Err(refusal) => Ok(refusal),
    }
}

/// Rolls back `txn`, the transaction of a change that the locked row refused,
/// and gives the refusal of `code`.
///
/// - `txn`: the change's transaction, on which the throttle was reset.
/// - `code`: the refusal.
///
/// The right password changes nothing then, so the throttle counter stays as
/// it was, as for a refused forced password change.
///
/// # Errors
///
/// [`ModelError::DbErr`] when the rollback fails.
async fn refused<T>(
    txn: DatabaseTransaction,
    code: ErrorCode,
) -> ModelResult<Result<Result<T, ErrorEnvelope>, Locked>> {
    txn.rollback().await?;
    Ok(Ok(Err(ErrorEnvelope::new(code))))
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
    /// The session's `auth_time` and expiry.
    times: SessionTimes,
    /// The renewal of the session, if it gets one.
    renewal: Option<Renewal>,
    /// The request id and the client address, for the entries.
    client: RequestContext,
}

impl Change {
    /// Checks the current password of the session's account behind the
    /// sign-in throttle, as the own password change does (`super::auth`), and
    /// returns the change that the right password lets go on, with what
    /// `check` gave.
    ///
    /// - `ctx`: the application context; the two-factor handle, the hashing
    ///   permits, the sign-in rules, the app clock and the session limits.
    /// - `session`: the checked admin session.
    /// - `client`: the request id and the client address.
    /// - `reads_open_codes`: whether the throttle check's step also reads the
    ///   account's open recovery codes, for a recovery code that `check`
    ///   compares with them.
    /// - `check`: the hashing of the change, given the hashing permits, the
    ///   open codes (none unless `reads_open_codes`) and the attempt's
    ///   instant, at which the change's step checks a code: the password's
    ///   check, with what the change hashes beside it in the same permit. It
    ///   gives `None` for a wrong password and the change's value for a right
    ///   one, or [`Busy`]. What it hashes beside the password must not depend
    ///   on the password, so that a refusal after it costs the same either
    ///   way.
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
    async fn after_password<T, F, Fut>(
        ctx: &AppContext,
        session: &AdminSession,
        client: RequestContext,
        reads_open_codes: bool,
        check: F,
    ) -> Result<Result<(Self, T), Response>>
    where
        F: FnOnce(PasswordHashing, Vec<OpenCode>, DateTime<Utc>) -> Fut,
        Fut: Future<Output = ModelResult<Result<Option<T>, Busy>>>,
    {
        let user = &session.user;
        let settings = two_factor_settings(ctx)?;
        let hashing = password_hashing(ctx)?;
        let email = signed_in_email(user)?;
        // On the sign-in's key, so the two share one counter.
        let attempt = Attempt::new(ctx, email, client.clone())?;
        // The session check has read the account: only the open codes are
        // left to read, when a recovery code needs them. Behind the check,
        // so a locked address reads nothing.
        let lookup = {
            let attempt = attempt.clone();
            let db = ctx.db.clone();
            let user_id = user.id;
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
        let open = match attempt.step(lookup).await? {
            Ok(open) => open,
            Err(refusal) => return Ok(Err(refusal)),
        };
        let value = match check(hashing, open, attempt.now()).await? {
            Ok(Some(value)) => value,
            Ok(None) => {
                let record = attempt.clone().record_failure(Some(user.id));
                return Ok(Err(match attempt.step(record).await? {
                    Ok(()) => envelope_response(wrong_current_password_envelope()),
                    Err(refusal) => refusal,
                }));
            }
            Err(busy) => return Ok(Err(server_busy_response(busy.retry_after_secs))),
        };
        let times = session_times(&session.claims)?;
        let limit = session_limits(ctx)?.absolute;
        let renewal = explicit_renewal(session.carrier, attempt.now(), times, limit);
        let change = Self {
            ctx: ctx.clone(),
            attempt,
            user: user.clone(),
            key: settings.key,
            times,
            renewal,
            client,
        };
        Ok(Ok((change, value)))
    }

    /// Resets the throttle and turns two-factor on with the code, storing the
    /// first set of recovery codes, on one transaction (ADR 0069).
    ///
    /// - `code`: the typed code, without white space.
    /// - `new_set`: the account's first recovery codes, hashed, or the
    ///   rejection of a code that did not confirm the set-up as the request
    ///   read it, for which no set was hashed.
    ///
    /// Returns the `Set-Cookie` value of the answer and the codes to show
    /// once everything is committed, or the refusal, with nothing written:
    /// `422 totp.code_wrong` on `code`, `409 totp.already_enabled`,
    /// `409 totp.not_started` or `401 unauthorized`. Returns [`Locked`] when
    /// other attempts locked the e-mail or the client address while the
    /// password was being verified; nothing is counted then.
    ///
    /// A wrong code is not counted (research: DECISIONS R51 (D227), as
    /// built): the right password changes nothing then, so the throttle
    /// counter stays as it was, as for a refused forced password change. It
    /// still goes through this step, whose throttle check comes first: the
    /// refusal of a wrong code would tell that the password was right, so an
    /// address that others locked meanwhile gets `429` (ADR 0069 §1).
    ///
    /// # Errors
    ///
    /// [`ModelError`] when a write fails, the stored secret cannot be read or
    /// the cookie cannot be built; every write is rolled back.
    async fn turn_on(
        self,
        code: String,
        new_set: Result<NewSet, CodeRejection>,
    ) -> ModelResult<Result<Result<(String, Vec<String>), ErrorEnvelope>, Locked>> {
        let Self {
            ctx,
            attempt,
            user,
            key,
            times,
            renewal,
            client,
        } = self;
        let txn = match attempt.begin_accepted().await? {
            Ok(txn) => txn,
            Err(locked) => return Ok(Err(locked)),
        };
        let now: DateTime<Utc> = attempt.now();
        let (shown, hashes) = match new_set {
            Ok(NewSet { shown, hashes }) => (shown, Ok(hashes)),
            Err(rejection) => (Vec::new(), Err(rejection)),
        };
        let hashes = hashes.as_deref().map_err(|rejection| *rejection);
        let enabled = user.enable_two_factor(&txn, &key, &code, now.timestamp(), hashes, client);
        let refusal = match enabled.await? {
            EnableOutcome::Enabled(changed) => {
                // Built before the commit: a cookie that cannot be built
                // changes nothing.
                let cookie = reissued_cookie(&ctx, &changed, times, renewal)?;
                txn.commit().await?;
                return Ok(Ok(Ok((cookie, shown))));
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
    /// counts a wrong second factor as a failed attempt.
    ///
    /// - `factor`: the code, or the recovery code's row.
    ///
    /// Returns the `Set-Cookie` value of the answer once everything is
    /// committed, or the refusal, with nothing written: `401
    /// invalid_credentials` on `code` or `recovery_code` once a wrong one is
    /// counted, `409 totp.not_enabled`, or `401 unauthorized`. Returns
    /// [`Locked`] when other attempts locked the e-mail or the client address
    /// while the password was being verified; nothing is counted then.
    ///
    /// A wrong code is counted in this same step, as a sign-in that turns
    /// out to fail is (`super::auth`): waiting for a second place could take
    /// long enough to tell that the password was right. A recovery code that
    /// matched none of the open ones is counted the same way, once the locked
    /// row has passed the checks that come before a code's: a turn-off that
    /// can no longer happen counts neither.
    ///
    /// # Errors
    ///
    /// [`ModelError`] when a write fails, the failure cannot be counted, the
    /// stored secret cannot be read or the cookie cannot be built; every
    /// write is rolled back.
    async fn turn_off(
        self,
        factor: CheckedFactor,
    ) -> ModelResult<Result<Result<String, ErrorEnvelope>, Locked>> {
        let Self {
            ctx,
            attempt,
            user,
            key,
            times,
            renewal,
            client,
        } = self;
        let txn = match attempt.begin_accepted().await? {
            Ok(txn) => txn,
            Err(locked) => return Ok(Err(locked)),
        };
        let now: DateTime<Utc> = attempt.now();
        let disabled = match factor {
            CheckedFactor::Code(code) => {
                let at = now.timestamp();
                user.disable_two_factor(&txn, &key, &code, at, client)
                    .await?
            }
            // One that matched none is refused there too, after the same
            // checks of the locked row as a code.
            CheckedFactor::RecoveryCode(code_id) => {
                user.disable_two_factor_with_recovery_code(&txn, code_id, client)
                    .await?
            }
        };
        let wrong = match disabled {
            DisableOutcome::Disabled(changed) => {
                // Built before the commit, as in `turn_on`.
                let cookie = reissued_cookie(&ctx, &changed, times, renewal)?;
                txn.commit().await?;
                return Ok(Ok(Ok(cookie)));
            }
            DisableOutcome::WrongCode(_) => wrong_current_code_envelope(),
            DisableOutcome::WrongRecoveryCode => wrong_recovery_code_envelope(),
            DisableOutcome::NotOn => return refused(txn, ErrorCode::TotpNotEnabled).await,
            DisableOutcome::SessionEnded => return refused(txn, ErrorCode::Unauthorized).await,
        };
        // The counter stays too: the attempt is about to count as a failure.
        txn.rollback().await?;
        let counted = attempt.record_failure(Some(user.id)).await?;
        Ok(counted.map(|()| Err(wrong)))
    }

    /// Resets the throttle and replaces the recovery codes with a new set on
    /// one transaction, or counts a wrong code as a failed attempt, as
    /// [`Change::turn_off`] does.
    ///
    /// - `code`: the typed code, without white space.
    /// - `new_set`: the new recovery codes, hashed.
    ///
    /// Returns the codes to show once everything is committed, or the
    /// refusal, with nothing written: `401 invalid_credentials` on `code` once
    /// a wrong one is counted, `409 totp.not_enabled`, or `401 unauthorized`.
    /// Returns [`Locked`] as [`Change::turn_off`] does.
    ///
    /// # Errors
    ///
    /// [`ModelError`] when a write fails, the failure cannot be counted or the
    /// stored secret cannot be read; every write is rolled back.
    async fn regenerate(
        self,
        code: String,
        new_set: NewSet,
    ) -> ModelResult<Result<Result<Vec<String>, ErrorEnvelope>, Locked>> {
        let Self {
            attempt,
            user,
            key,
            client,
            ..
        } = self;
        let txn = match attempt.begin_accepted().await? {
            Ok(txn) => txn,
            Err(locked) => return Ok(Err(locked)),
        };
        let now: DateTime<Utc> = attempt.now();
        let NewSet { shown, hashes } = new_set;
        let regenerated =
            user.regenerate_recovery_codes(&txn, &key, &code, now.timestamp(), &hashes, client);
        let refusal = match regenerated.await? {
            RegenerateOutcome::Regenerated => {
                txn.commit().await?;
                return Ok(Ok(Ok(shown)));
            }
            RegenerateOutcome::WrongCode(_) => {
                // The counter stays too: the attempt is about to count as a
                // failure.
                txn.rollback().await?;
                let counted = attempt.record_failure(Some(user.id)).await?;
                return Ok(counted.map(|()| Err(wrong_current_code_envelope())));
            }
            RegenerateOutcome::NotOn => ErrorEnvelope::new(ErrorCode::TotpNotEnabled),
            RegenerateOutcome::SessionEnded => ErrorEnvelope::new(ErrorCode::Unauthorized),
        };
        // The right password changes nothing then, so the counter stays as
        // it was.
        txn.rollback().await?;
        Ok(Ok(Err(refusal)))
    }
}
