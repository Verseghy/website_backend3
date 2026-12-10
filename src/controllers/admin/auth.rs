//! The browser sign-in, `POST /api/admin/auth/login` (ADR 0006 §4), the
//! scripts' sign-in, `POST /api/admin/auth/token` (ADR 0006 §3), the
//! signed-in account, `GET /api/admin/auth/me` (ADR 0007 §7), and logout,
//! `POST /api/admin/auth/logout` (ADR 0006 §2). Below them, the explicit
//! refresh and the own password change. The own name and e-mail address are
//! [`super::account`]'s.
//!
//! A correct e-mail address and password answer `200 {"step": "done"}` and
//! set the `__Host-admin_session` cookie with a full `admin` session token
//! ([`crate::domain::session_cookie`]). An account that must change its
//! password first ([`crate::domain::password_step`]) gets
//! `{"step": "change_password"}` and a `password_change` session, which only
//! `auth/me`, `auth/change-password` and `auth/logout` accept and nothing
//! refreshes. The token is never in the body (ADR 0006 §3). Every credential
//! failure answers the same
//! `401 invalid_credentials` envelope, sets no cookie and costs the same
//! password verifications ([`users::Model::authenticate`]): a wrong password,
//! an unknown address, an account that may not sign in, an expired temporary
//! password, and a temporary password whose issuer could no longer issue it,
//! which the password step's record asks with the grants and the states
//! that both accounts have then (ADR 0062 §2, ADR 0070 §2).
//!
//! The right password of an account with two-factor sign-in on opens no
//! session: it answers `{"step": "totp"}` and sets the `__Host-admin_mfa`
//! cookie with an `mfa` token for five minutes, which only the TOTP step,
//! `POST /api/admin/auth/totp` ([`super::totp_step`]), accepts (ADR 0006 §4,
//! "Order of steps"). The code completes the sign-in there, with the session
//! that the password rules decided: the full one, or the forced password
//! change first.
//!
//! The sign-in throttle comes before any of it (ADR 0023 §3,
//! [`login_throttle`]). After 5 consecutive failures an address is locked,
//! for 1 minute at first, and every attempt that names it answers
//! `429 too_many_attempts` with `Retry-After`, before the account is looked
//! up or a hash is verified. An address without an account is counted and
//! locked exactly like one with an account, and both sign-ins share one
//! counter per address. A completed sign-in removes it.
//!
//! The throttle also counts per client address, and an IPv6 client by its
//! /64 network (ADR 0050 §3), whatever e-mail addresses the attempts name:
//! after 20 failures within 15 minutes, every attempt from there answers the
//! same `429`, until the window has room again. A completed sign-in clears
//! none of these failures. An attempt that was being verified while others
//! locked its e-mail or client address answers the `429` too, whether its
//! password was right or wrong.
//!
//! The passwords are hashed off the request threads, a few at a time
//! ([`crate::models::password_hashing`]), so other requests keep answering
//! while many sign-ins arrive at once. A sign-in waits for its turn without a
//! database connection. When its turn does not come in time, it answers
//! `503 server_busy` with `Retry-After`: no password was checked, so nothing
//! is counted or recorded. An address with an account and one without
//! wait in the same queue and get the same answer.
//!
//! The sign-ins also use only a part of the database pool at once
//! ([`crate::models::sign_in_connections`]): for the lookup before the
//! password check, and for the record of the outcome after it. A sign-in that
//! gets no connection in time for either step answers the same
//! `503 server_busy`, and nothing is counted or recorded (ADR 0057 §2). After
//! the check, a right and a wrong password wait in the same queue for the one
//! step that records either, so the answer does not tell them apart. A client
//! that disconnects during a step does not stop it (ADR 0057 §1): its sign-in
//! or its new password is still recorded, or its failure counted.
//!
//! A script signs in at `/auth/token` with the same `{email, password}` and
//! gets `200 {token, expires_at}`: a full `admin` session token for its
//! `Authorization: Bearer` header, which it never gets from the browser
//! sign-in, and when that token expires. No cookie is set. The token is the
//! session token of the browser sign-in in every other respect: the same
//! two-hour lifetime, the same `tv` check, the same permission checks, and
//! never a `password_change` or `mfa` token. It is never refreshed, so the
//! script signs in again (ADR 0006 §3; the explicit refresh answers it `204`
//! without a cookie, research: DECISIONS R35 (D154)). Its refusals are the
//! browser sign-in's, byte for byte: the one `401` for every credential
//! failure, the `429`, the `503`, the `422` and the `413`. Requests with the
//! Bearer token are exempt from the `Origin` check of cookie writes, as long
//! as they carry no credential cookie (ADR 0044 §2 and its reading 1,
//! research: DECISIONS R35 (D151)), so a script needs no `Origin` header. The
//! right password of an account that must change it answers
//! `403 password_change_required`, with no token (ADR 0006 §3).
//!
//! An account that has two-factor sign-in on needs the code of its
//! authenticator app beside the password, in the body's `code` (ADR 0006
//! §3): a script's sign-in is the browser's two steps in one request. The
//! code is checked after the password, behind the same throttle, against the
//! stored secret and the account's last used step, which both sign-ins share,
//! so a code that has signed in at either never signs in again
//! ([`users::ActiveModel::record_sign_in_with_code`]; ADR 0006 §6, "Replay").
//! A right code completes the sign-in as the browser's TOTP step does: the
//! token of a full `admin` session, or, when the password must change first,
//! the `403`, after which that code is used. A missing, wrong or used code
//! is a failed sign-in, counted with its `login_failed` entry, and answers
//! the one `401` of a wrong password, so the answer does not tell that
//! two-factor sign-in is on. When the password is the account's temporary
//! one, the record first asks whether its issuer could still issue it, as
//! the browser's password step does (ADR 0070 §2): the password comes
//! before the code (ADR 0072 §1), so a refusal there checks no code, leaves
//! it unused and answers the same counted `401`.
//!
//! The maintainer's answer of 2026-12-10 keeps five readings of a script's
//! code as built (research: DECISIONS R54 (D240)):
//!
//! - A code that is not six digits once its white space is gone answers
//!   `422 totp.code_malformed` on `code` before any lookup, the same for
//!   every address and password, and counts nothing.
//! - A missing, `null` or blank code is no code, as an optional text of the
//!   admin API is no value (SHR-09): for an account with two-factor sign-in
//!   on, that is the counted `401` of a wrong password.
//! - An account without two-factor sign-in needs no code, and one that is
//!   sent for it, once its format passes, is not checked and stores nothing.
//! - When the account's password rules changed between the password check
//!   and the record, so that the code would open another session than the
//!   answer was built for, the sign-in is refused like one whose account
//!   changed meanwhile, counted with the `401`
//!   ([`Attempt::check_script_code`]); the next attempt follows the new
//!   rules.
//! - The code is checked, and a wrong one counted, after the password, in
//!   the step that records the sign-in, so a right password with a wrong
//!   code may take a little longer to answer than a wrong password, while
//!   the answers are the same. That tells only that the password was right,
//!   which the browser's password step says outright (`{"step": "totp"}`).
//!
//! The code adds no database step: it is checked in the step that records
//! the sign-in ([`Attempt::record`]), which runs to its end after a
//! disconnect, so a right code whose client went away still signs in, and a
//! wrong one that was checked is still counted, as at the browser's TOTP
//! step (ADR 0072, which names this check in ADR 0057 §1; ADR 0067 §1;
//! research: DECISIONS R54 (D239)).
//!
//! Both sign-ins check the password the same way. A legacy bcrypt hash
//! (`$2y$`, `$2a$`, `$2b$`), which the importer copies unchanged, is
//! verified with the bcrypt crate and, when the sign-in succeeds, replaced
//! by an Argon2id hash of the same password in the sign-in's own `UPDATE`:
//! an account event, so no revision and no change of `updated_at`
//! (ADR 0006 §4, ADR 0011 §4). The next sign-in verifies the Argon2id hash.
//! A legacy password shorter than 12 characters must change while
//! `admin_auth.force_change_short_legacy_password` is on (ADR 0006 §6). Its
//! hash is replaced too, with `must_change_password` in the same `UPDATE`
//! ([`users::ActiveModel::require_password_change`]). The setting comes from
//! [`SignInRules`], which `App::after_context` stores.
//!
//! A body that is not a JSON `{email, password}`, with the scripts' optional
//! `code`, is not a credential
//! failure: it answers `422 invalid_body`, or `413 body_too_large` above the
//! request body limit ([`super::json_rejection_response`]; the maintainer's
//! answer of 2026-10-25, research: DECISIONS R15 (D74)). It is refused before
//! any lookup, so its answer is the same for every address and tells nothing
//! about the accounts. ADR 0006 §4's "same answer for every failure" covers
//! the credential failures.
//!
//! `auth/me` answers the account of the request's admin session
//! ([`super::session::AdminSession`]) as a [`MeResponse`], with the roles,
//! effective permissions and admin flag that the session read for the
//! request, and the access map computed from them, from which the admin's
//! `authProvider.canAccess` answers (ADR 0007 §7). It is one of the
//! three routes that a `password_change` session may reach (ADR 0006 §4), so
//! the admin UI can tell such a session to set a new password. Without a
//! valid session it answers `401 unauthorized`.
//!
//! Logout ends every session of the account, not only the one it is sent
//! with (ADR 0006 §2, "Logout therefore signs the user out on every
//! device"): it increments `token_version`
//! ([`users::ActiveModel::revoke_sessions`]), so every token issued before
//! it fails on its next request, and answers `204 No Content` with a
//! `Set-Cookie` that deletes the session cookie in this browser
//! ([`crate::domain::session_cookie::cleared_session_cookie`]). It is
//! `POST` only: a `GET` would let a link or an image sign the user out, so
//! every other method answers axum's `405` with `Allow: POST`. It is the
//! third route that a `password_change` session may reach (ADR 0006 §4).
//! Without a valid session it answers the route table's `401 unauthorized`
//! (ADR 0006 §1 refuses every such session with 401, and ADR 0007 §5 gives
//! "No valid session: 401" for every admin route), sets no cookie and
//! touches no account; the admin UI treats that answer as already signed
//! out. A request body, if any, is not read.
//!
//! Sign-in and logout write the account entries of the activity log
//! (ADR 0011 §5), each with the request id and the client address
//! ([`ClientContext`]), about the account, and without touching `updated_at`
//! or writing a revision (ADR 0011 §4):
//!
//! - a sign-in that issues the full `admin` session, the browser's or a
//!   script's, removes the throttle counter, sets `last_login_at`, stores the
//!   rehash of a legacy password and writes `login`, on one transaction with
//!   nothing else in it ([`users::ActiveModel::record_sign_in`]); if a write
//!   fails, all roll back and the answer is a `500` without the cookie or the
//!   token. A script's sign-in is a sign-in like the browser's: it shows in
//!   `last_login_at`, by which stale accounts are found (ADR 0006 §7). An
//!   account that was deactivated, trashed or had its sessions ended while
//!   its password was being verified gets no session and no rehash: the
//!   sign-in fails like any other;
//! - a sign-in that goes on to the forced password change removes the throttle
//!   counter too, since its password was right, but it is not complete: no
//!   `last_login_at` and no entry. The password change completes it (below).
//!   A temporary password whose issuer could not issue it now
//!   ([`users::ActiveModel::require_password_change`], ADR 0070 §2) fails it
//!   instead, like a wrong password: the counter's removal is rolled back
//!   and the failure counted, with its entries;
//! - a password step that goes on to the TOTP step is not complete either,
//!   and keeps the throttle counter: a reset there would give every password
//!   step five more guesses of the code (`login_throttle::reset`). It stores
//!   only the rehash of a legacy password and what the password rules decided
//!   ([`users::ActiveModel::record_password_step`]), and an account that
//!   changed meanwhile fails it like any other sign-in, and so does a temporary
//!   password whose issuer could not issue it now (ADR 0070 §2), with no
//!   `mfa` cookie. The code completes it
//!   ([`super::totp_step`]);
//! - a script's sign-in that brings a right code with the password records
//!   both steps on one transaction, the code's step against replay
//!   included, and then removes the counter, sets `last_login_at` and writes
//!   `login`, or, when the password must change first, neither of the two
//!   ([`users::ActiveModel::record_sign_in_with_code`]). A wrong or used code
//!   rolls all of it back and is counted as a failed sign-in (below);
//! - every failed sign-in commits one transaction of its own before its
//!   `401`: the throttle counters and, for an account that the sign-in finds,
//!   `login_failed`, with `account_locked` when the failure locks the account
//!   ([`users::record_failed_sign_in`], ADR 0050). A failed sign-in that
//!   names no such account does the same work and leaves no entry (research:
//!   DECISIONS R9 (D09), R32 (D149, D150)), and a body that is refused before
//!   any lookup counts and writes nothing. The answer stays the one `401` when
//!   only an entry cannot be written; the lost entry is logged as an error
//!   instead, with the account's id and the request id, never the typed
//!   address. When the failure cannot be counted (a read-only database, a
//!   full disk), every sign-in answers the same `500`, or the `503` when no
//!   database connection was free in time, with a right or a wrong password
//!   and for a known or an unknown address, so nobody can guess passwords or
//!   look for accounts while nothing is counted (ADR 0006 §4, "Same answer
//!   for every failure"; ADR 0023 §3);
//! - an attempt that the throttle refuses, or that finds the server busy,
//!   writes nothing. The sign-in metrics count the refusals, and the failures
//!   and locks of every address, with and without an account
//!   ([`LoginMetrics`], ADR 0023 §9);
//! - a logout writes `logout` on the transaction of its revocation
//!   ([`users::ActiveModel::log_out`]), so a failed entry keeps every session
//!   and the cookie.
//!
//! The explicit sliding refresh, `POST /api/admin/auth/refresh`
//! (ADR 0006 §1), renews the full `admin` session of the session cookie:
//! `204 No Content` with a new `__Host-admin_session` cookie that expires
//! two hours later, whatever was left of the old one, but never later than
//! the session's `auth_time` plus `admin_auth.session_absolute_max_secs`
//! (12 hours). The new token keeps the `auth_time`, so the limit counts
//! from the sign-in. The admin UI calls it on typing or clicking at most
//! every 10 minutes (`admin/src/auth/activity-refresh.ts`). At the absolute
//! limit, and for a Bearer token, which is never refreshed (ADR 0006 §3),
//! it answers `204` without a cookie: the session keeps the token it has
//! and ends with it. The maintainer kept both answers as built on
//! 2026-11-15, "Keep as built: 204 without a cookie" for a Bearer token and
//! "Keep 204 without a cookie (as built)" at the absolute limit (research:
//! DECISIONS R35 (D154, D155); ADR 0006 §1 quotes the questions). A
//! `password_change` session gets the route table's
//! `401`, since ADR 0006 §4 opens only three routes to it. The passive
//! refresh, which every other admin route gets from the route table's
//! guard, is the same renewal; its arithmetic for both is
//! [`crate::domain::session`]. A request body, if any, is not read.
//!
//! The own password change, `POST /api/admin/auth/change-password`
//! (ADR 0006 §6), takes `{current_password, new_password}`. A new password
//! outside the rule ([`check_new_password`]) answers `422` before anything is
//! counted or hashed. The current password goes through the sign-in throttle
//! (ADR 0023 §3), on the counter of the account's own e-mail address and on
//! the client address, so a stolen session gives no second place to guess
//! the password at: a wrong one counts as a failed sign-in, with the
//! `login_failed` and `account_locked` entries and the system as their actor
//! (research: DECISIONS R43 (D192)), and a right one resets the counter. A
//! wrong one answers `401 invalid_credentials` with the `field`
//! `current_password`, never `unauthorized`, because the session holds.
//!
//! A `password_change` session must set another password: the current one
//! again answers `422 password.unchanged` with the `field` `new_password`
//! (ADR 0061 §1). Whoever does not know the current password never gets that
//! answer: a wrong one is the same `401`, counted, whatever the new one is, and
//! a lock that others caused meanwhile is the `429`. The refusal counts no
//! failure and writes nothing, so the throttle counter stays as it was and the
//! session holds. A full session may keep its password.
//!
//! A success stores the Argon2id hash, ends every session of the account and
//! writes `password_changed` on one transaction
//! ([`users::Model::change_password`]), and answers `204 No Content` with a
//! new session cookie, so only the browser that changed the password stays
//! signed in (ADR 0006 §2). The cookie is the explicit refresh's: it keeps
//! the `auth_time`, so the absolute limit still counts from the sign-in. A
//! `password_change` session becomes a full one this way, which completes its
//! sign-in: `last_login_at` and the `login` entry are written with the change
//! (§4, "`last_login_at`"). A Bearer token, which is never refreshed
//! (ADR 0006 §3), ends with the change, and the script signs in again.

use axum::{
    Json,
    extract::rejection::JsonRejection,
    http::{StatusCode, header::SET_COOKIE},
};
use chrono::{DateTime, Utc};
use loco_rs::{auth::jwt::JWT, config::JWT as JwtConfig, prelude::*};
use sea_orm::DatabaseTransaction;

use super::{
    client_context::ClientContext,
    envelope_response, error_response, json_rejection_response, login_metrics, password_hashing,
    server_busy_response,
    session::{
        AdminOrPasswordChange, AdminSession, renewed_session_cookie, session_limits, session_times,
    },
    sign_in_connections, too_many_attempts_response,
    two_factor::two_factor_settings,
};
use crate::{
    app::clock,
    controllers::{error::HandlerResult, metrics::logins::LoginMetrics},
    domain::{
        authz::RESOURCE_ACCESS,
        password_rule::check_new_password,
        password_step::PasswordStep,
        session::{SessionScope, explicit_renewal},
        session_cookie::{MFA_LIFETIME_SECS, cleared_session_cookie, mfa_cookie, session_cookie},
        throttle::{Locked, ThrottleKey},
        totp_enrolment::optional_typed_code,
        totp_secret::TotpEncryptionKey,
    },
    dtos::admin::{
        auth::{
            AccountState, ChangePasswordRequest, LoginRequest, LoginResponse, LoginStep,
            MeResponse, TokenRequest, TokenResponse, password_rule_envelope,
            unchanged_password_envelope, wrong_current_password_envelope,
        },
        error::ErrorCode,
        two_factor::code_format_envelope,
    },
    models::{
        activity_log::RequestContext,
        login_throttle,
        sign_in_connections::SignInConnections,
        users::{self, AcceptedSignIn, CodeSignInOutcome, PasswordChangeCheck, SignInOutcome},
    },
    settings::{LoginThrottleSettings, Settings},
};

/// What the password sign-ins take from the settings: the legacy password
/// rule of ADR 0006 §6, §8 and the sign-in throttle of ADR 0023 §3.
///
/// `App::after_context` builds it once from the validated settings and puts
/// it into the shared store; the sign-ins read it with [`sign_in_rules`] and
/// pass the values down (ADR 0008 rules 2 and 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignInRules {
    /// `settings.admin_auth.force_change_short_legacy_password`: a legacy
    /// password shorter than 12 characters opens no full session.
    pub force_change_short_legacy_password: bool,
    /// `settings.login_throttle`: when failed attempts lock an e-mail
    /// address or a client address, and for how long.
    pub throttle: LoginThrottleSettings,
}

impl SignInRules {
    /// The rules of `settings`.
    ///
    /// - `settings`: the validated settings of the process.
    #[must_use]
    pub fn new(settings: &Settings) -> Self {
        Self {
            force_change_short_legacy_password: settings
                .admin_auth
                .force_change_short_legacy_password,
            throttle: settings.login_throttle,
        }
    }
}

/// The sign-in rules of this app context.
///
/// - `ctx`: the request's app context.
///
/// # Errors
///
/// [`Error::Message`] when the context carries none: every context Loco
/// builds has them (`App::after_context`), one built by hand does not.
pub fn sign_in_rules(ctx: &AppContext) -> Result<SignInRules> {
    ctx.shared_store.get::<SignInRules>().ok_or_else(|| {
        Error::string(
            "the sign-in rules are missing from the shared store; App::after_context registers \
             them, so this context was not built by App::boot",
        )
    })
}

/// `POST /api/admin/auth/login`: signs in with an e-mail address and a
/// password.
///
/// - `ctx`: the application context; the handler takes the database, the app
///   clock, the sign-in rules and the `auth.jwt` configuration from it.
/// - `client`: the request id and the client address, for the activity
///   entry.
/// - `body`: the JSON body, or why it could not be read.
///
/// A body that is not a JSON `{email, password}` answers `422 invalid_body`,
/// and one above the request body limit `413 body_too_large`, before any
/// lookup (the module documentation says why). A locked e-mail or client
/// address answers `429 too_many_attempts`, and a server that hashes as many
/// passwords as it may, or has no database connection for the sign-in,
/// `503 server_busy`. A credential failure answers
/// `401 invalid_credentials`, once it is counted ([`Attempt::record`]). A
/// success sets `last_login_at`, replaces a legacy password hash and writes
/// the `login` entry before it answers `{"step": "done"}` with the session
/// cookie ([`sign_in_with_password`]). The right password of an account that
/// must change it answers `{"step": "change_password"}` with the cookie of a
/// `password_change` session, without `last_login_at` and the entry.
///
/// The right password of an account with two-factor sign-in on answers
/// `{"step": "totp"}` with the `__Host-admin_mfa` cookie, which carries an
/// `mfa` token for five minutes and sets no session (ADR 0006 §4): the code
/// comes next, at [`super::totp_step::totp`]. The password step stores a
/// legacy password's rehash and what the password rules decided
/// ([`users::ActiveModel::record_password_step`]), but neither resets the
/// throttle counter nor sets `last_login_at` nor writes `login`: only the
/// code completes the sign-in.
///
/// # Errors
///
/// An internal error (`500`) when the sign-in succeeds but its writes fail
/// (a refused `login` entry included), when the account lookup fails, when
/// the context has no app clock, no sign-in rules, no hashing permits, no
/// sign-in connections, no sign-in metrics or no `auth.jwt` section, when the
/// rehash of a legacy password cannot be made, when the hashing panics, or
/// when the token or its cookie cannot be built (a secret that is not
/// base64). Also when the throttle counter cannot be read or written; a failed
/// sign-in whose activity entry alone is refused still answers the one `401`
/// (the module documentation says why). A database that gives no connection
/// in time is the `503`, not an error.
#[debug_handler]
pub async fn login(
    State(ctx): State<AppContext>,
    ClientContext(client): ClientContext,
    body: Result<Json<LoginRequest>, JsonRejection>,
) -> HandlerResult {
    let request = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let sign_in = SignIn {
        email: &request.email,
        password: request.password,
        two_factor: TwoFactor::Step,
    };
    sign_in_with_password(&ctx, client, sign_in, |right| {
        // The token travels only in an `HttpOnly` cookie, never in the
        // body (ADR 0006 §3).
        let token = right.token()?;
        let (cookie, step) = match *right.next {
            Next::Session(step) => {
                let lifetime = right.jwt.expiration;
                let cookie = session_cookie(&token, lifetime).map_err(Error::wrap)?;
                (cookie, step.into())
            }
            Next::TwoFactor(_) => (mfa_cookie(&token).map_err(Error::wrap)?, LoginStep::Totp),
            // `TwoFactor::Step` sends the browser's code to its own step;
            // its body has no code.
            Next::Code(..) => {
                return Err(Error::string(
                    "the browser sign-in was handed a script's code, which TwoFactor::Step rules \
                     out",
                )
                .into());
            }
        };
        Ok(format::render()
            .header(SET_COOKIE, cookie)
            .json(LoginResponse { step })?)
    })
    .await
}

/// `POST /api/admin/auth/token`: signs a script in with an e-mail address,
/// a password and, for an account with two-factor sign-in on, the code of
/// its authenticator app, and answers a Bearer token of a full `admin`
/// session in the body (ADR 0006 §3).
///
/// - `ctx`: the application context; the handler takes the database, the app
///   clock, the sign-in rules, the `auth.jwt` configuration and, with a code,
///   the two-factor handle from it.
/// - `client`: the request id and the client address, for the activity
///   entry.
/// - `body`: the JSON body, or why it could not be read.
///
/// It checks and records the sign-in exactly as [`login`] does
/// ([`sign_in_with_password`]), so every refusal is the browser sign-in's,
/// byte for byte, and a success sets `last_login_at`, replaces a legacy
/// password hash and writes the `login` entry. Where [`login`] would open a
/// `password_change` session, it answers `403 password_change_required` and
/// signs no token. The answer is
/// `200 {token, expires_at}` ([`TokenResponse`]) and sets no cookie: the
/// token is for the script's `Authorization: Bearer` header, which the
/// route table's guard never refreshes (ADR 0006 §3). `expires_at` is the
/// token's own `exp`, read back from the token that Loco signed, because
/// Loco counts the lifetime from the system time (recipe 7 step 4 of the
/// project skill). The route is `Public`: a script holds no session yet,
/// and without a credential cookie the `Origin` check does not apply to it
/// (ADR 0044 §2).
///
/// Where [`login`] would go on to the TOTP step, the code of the body
/// decides, once it is checked in the step that records the sign-in: a
/// right one gives the token, or the `403` when the password must change
/// first, and a missing, wrong or used one the `401` of a wrong password,
/// counted (the module documentation says why). A code that is not six
/// digits answers `422 totp.code_malformed` on `code` before any lookup; one
/// that is blank is no code.
///
/// # Errors
///
/// The errors of [`login`]; an internal error when the signed token
/// cannot be read back for its `exp`, which only a defect can cause; and,
/// for a code, when the context has no two-factor handle, or the stored
/// secret is missing or does not decrypt.
#[debug_handler]
pub async fn token(
    State(ctx): State<AppContext>,
    ClientContext(client): ClientContext,
    body: Result<Json<TokenRequest>, JsonRejection>,
) -> HandlerResult {
    let TokenRequest {
        email,
        password,
        code,
    } = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    // Before any lookup, as the body is read: the same answer for every
    // address, which tells nothing about the account or its two-factor
    // (research: DECISIONS R54 (D240)).
    let code = match optional_typed_code(code.as_deref()) {
        Ok(code) => code,
        Err(error) => return Ok(envelope_response(code_format_envelope(error))),
    };
    let code = match code {
        Some(code) => Some(ScriptCode {
            code,
            key: two_factor_settings(&ctx)?.key,
        }),
        None => None,
    };
    let sign_in = SignIn {
        email: &email,
        password,
        two_factor: TwoFactor::Code(code),
    };
    sign_in_with_password(&ctx, client, sign_in, |right| match *right.next {
        Next::Session(PasswordStep::Done) | Next::Code(PasswordStep::Done, _) => {
            let token = right.token()?;
            let expires_at = token_expiry(&right.jwt.secret, &token)?;
            Ok(format::json(TokenResponse { token, expires_at })?)
        }
        // Built before the code is checked, as the token is; a wrong code
        // replaces it with the `401` (`sign_in_with_password`).
        Next::Session(PasswordStep::ChangePassword)
        | Next::Code(PasswordStep::ChangePassword, _) => {
            Ok(error_response(ErrorCode::PasswordChangeRequired))
        }
        // `TwoFactor::Code` checks the code itself; never an `mfa` token
        // for a script (ADR 0006 §3).
        Next::TwoFactor(_) => Err(Error::string(
            "the scripts' sign-in was handed a two-factor step, which TwoFactor::Code rules out",
        )
        .into()),
    })
    .await
}

/// What a password sign-in does with the right password of an account that
/// has two-factor sign-in on.
enum TwoFactor {
    /// Goes on to the TOTP step, with an `mfa` token: the browser sign-in
    /// (ADR 0006 §4).
    Step,
    /// Checks the code that came with the password when it records the
    /// sign-in: the scripts' sign-in (ADR 0006 §3). Without a code, the
    /// sign-in fails like one with a wrong password, and is counted.
    Code(Option<ScriptCode>),
}

/// The code that a script sends beside its password, with the key of the
/// stored secret that it is checked against (ADR 0006 §3, §6).
// No `Debug` on purpose: the code is a secret until it is used.
struct ScriptCode {
    /// The typed code, without white space
    /// ([`optional_typed_code`]).
    code: String,
    /// The derived key of `settings.admin_auth.totp_encryption_key`.
    key: TotpEncryptionKey,
}

/// How a sign-in with a right password goes on.
// No `Debug`, as for the `ScriptCode` in it.
enum Next {
    /// A session of the step's scope opens now.
    Session(PasswordStep),
    /// The TOTP step comes first, and opens the session of the step's scope
    /// once the code is right (ADR 0006 §4, "Order of steps").
    TwoFactor(PasswordStep),
    /// A session of the step's scope opens now if the code that came with
    /// the password is right, which the record of the sign-in checks: the
    /// scripts' sign-in of an account with two-factor on (ADR 0006 §3).
    Code(PasswordStep, ScriptCode),
}

/// A password sign-in, as [`login`] and [`token`] hand it to
/// [`sign_in_with_password`].
struct SignIn<'a> {
    /// The address as typed.
    email: &'a str,
    /// The password as typed; it moves to the thread that hashes it.
    password: String,
    /// What the right password of an account with two-factor on does.
    two_factor: TwoFactor,
}

/// A right password, from which [`login`] and [`token`] build their answer.
struct RightPassword<'a> {
    /// The account, as the sign-in checked it.
    user: &'a users::Model,
    /// How the sign-in goes on.
    next: &'a Next,
    /// The `auth.jwt` configuration, which signs the token.
    jwt: &'a JwtConfig,
    /// The instant of the attempt, the token's `auth_time`.
    now: DateTime<Utc>,
}

impl RightPassword<'_> {
    /// Signs the token of how the sign-in goes on: a session token of the
    /// step's scope for two hours, or an `mfa` token for
    /// [`MFA_LIFETIME_SECS`]. Either carries the attempt's instant as its
    /// `auth_time`, so the session that the TOTP step opens counts its
    /// absolute limit from the password step (ADR 0006 §1). A script's
    /// session token is signed before its code is checked: the code's check
    /// changes no `token_version`, so the token holds once the code is right,
    /// and a wrong code drops it unsent.
    ///
    /// # Errors
    ///
    /// The error of [`users::Model::generate_session_token`].
    fn token(&self) -> Result<String> {
        // Loco's `exp` still reads the system time (recipe 7 step 4 of the
        // project skill); in production the app clock is the system clock,
        // so the two agree.
        let JwtConfig {
            secret, expiration, ..
        } = self.jwt;
        let (scope, lifetime) = match *self.next {
            Next::Session(step) | Next::Code(step, _) => (step.scope(), *expiration),
            Next::TwoFactor(_) => (SessionScope::Mfa, MFA_LIFETIME_SECS),
        };
        let token = self
            .user
            .generate_session_token(scope, secret, lifetime, self.now)?;
        Ok(token)
    }
}

/// Checks a password sign-in, builds the answer with `answer` and records the
/// sign-in; the one path of [`login`] and [`token`] (ADR 0006 §3, §4).
///
/// - `ctx`: the application context: the database, the app clock, the
///   sign-in rules and the `auth.jwt` configuration.
/// - `client`: the request id and the client address, for the activity
///   entry; the throttle counts on the address too.
/// - `sign_in`: the address and the password as typed, and what the right
///   password of an account with two-factor on does.
/// - `answer`: builds the answer to a right password: the session cookie of
///   the browser, or the token in the body for a script, which gets none when
///   the account must change its password; or the browser's `mfa` cookie
///   when the TOTP step comes next.
///
/// A locked e-mail or client address answers `429 too_many_attempts` before
/// anything is looked up or hashed ([`login_throttle::throttle_check`]), and
/// an attempt that gets no hashing permit or no database connection in time
/// `503 server_busy`. A credential failure answers the one
/// `401 invalid_credentials`, once it is counted ([`Attempt::record`]). The
/// token and the answer are built before anything is written, so that a
/// sign-in is recorded only when its answer could be built. Then the sign-in
/// is recorded on one transaction ([`Attempt::complete`]): a failed write
/// rolls all of it back, and the `500` carries neither the cookie nor the
/// token. An account that changed between the password check and the write
/// gets the failure's `401` and its `login_failed` entry, and no rehash; an
/// attempt whose e-mail or client address others locked in the meantime gets
/// the `429`. A script's code is checked in that same record, so a missing,
/// wrong or used one gets the failure's `401` too, in place of the answer
/// that `answer` built.
///
/// # Errors
///
/// The internal errors that [`login`] lists, and those of `answer`.
async fn sign_in_with_password<F>(
    ctx: &AppContext,
    client: RequestContext,
    sign_in: SignIn<'_>,
    answer: F,
) -> HandlerResult
where
    F: FnOnce(RightPassword<'_>) -> HandlerResult,
{
    let SignIn {
        email,
        password,
        two_factor,
    } = sign_in;
    let hashing = password_hashing(ctx)?;
    let force_change_short = sign_in_rules(ctx)?.force_change_short_legacy_password;
    let attempt = Attempt::new(ctx, email, client)?;
    let now = attempt.now;
    let lookup = {
        let (attempt, email) = (attempt.clone(), email.to_owned());
        async move {
            let find = || users::Model::find_for_sign_in(&attempt.db, &email);
            attempt.check(find).await
        }
    };
    let account = match attempt.step(lookup).await? {
        Ok(account) => account,
        Err(refusal) => return Ok(refusal),
    };
    let outcome =
        users::Model::authenticate(account, &hashing, password, force_change_short, now).await?;
    // Without two-factor on, the outcome is never `TwoFactorDue`, so a code
    // that a script sent is dropped unchecked: ADR 0006 §3 asks for one only
    // "when the account has two-factor enabled" (research: DECISIONS R54
    // (D240)).
    let (accepted, account_id) = match outcome {
        SignInOutcome::Busy(busy) => return Ok(server_busy_response(busy.retry_after_secs)),
        SignInOutcome::Accepted(sign_in) => {
            let account_id = sign_in.user.id;
            let accepted = (Next::Session(PasswordStep::Done), *sign_in);
            (Some(accepted), Some(account_id))
        }
        SignInOutcome::MustChangePassword(sign_in) => {
            let account_id = sign_in.user.id;
            let accepted = (Next::Session(PasswordStep::ChangePassword), *sign_in);
            (Some(accepted), Some(account_id))
        }
        SignInOutcome::TwoFactorDue { sign_in, step } => {
            let account_id = sign_in.user.id;
            let accepted = match two_factor {
                TwoFactor::Step => Some((Next::TwoFactor(step), *sign_in)),
                TwoFactor::Code(Some(code)) => Some((Next::Code(step, code), *sign_in)),
                // No code: a failed sign-in like a wrong password, and the
                // same `401`, which does not tell that two-factor is on
                // (ADR 0006 §3).
                TwoFactor::Code(None) => None,
            };
            (accepted, Some(account_id))
        }
        SignInOutcome::Refused { account_id } => (None, Some(account_id)),
        SignInOutcome::UnknownAccount => (None, None),
    };
    let success = match &accepted {
        Some((next, sign_in)) => Some(answer(RightPassword {
            user: &sign_in.user,
            next,
            jwt: ctx.config.get_jwt_config()?,
            now,
        })?),
        None => None,
    };
    // A sign-in that fails here after all, a failed write included, has
    // hashed as much as every other failure (`users::Model::authenticate`), so
    // its time does not tell that the password was right. Boxed, because the
    // future is larger than clippy's `large_futures` allows.
    let record = Box::pin(attempt.clone().record(accepted, account_id));
    Ok(match (attempt.step(record).await?, success) {
        (Ok(true), Some(success)) => success,
        (Ok(_), _) => error_response(ErrorCode::InvalidCredentials),
        (Err(refusal), _) => refusal,
    })
}

/// One attempt at a secret behind the sign-in throttle: a sign-in, its
/// password or its code ([`super::totp_step`]), the confirmation of an own
/// password or e-mail address change ([`super::account`]), turning
/// two-factor sign-in on or off ([`super::two_factor`]), or the use of a reset
/// link ([`super::credentials`]). It holds what its steps in the database
/// need.
///
/// A step owns a clone of it, because it outlives a request that is dropped
/// ([`SignInConnections::step`]; ADR 0057 §1, ADR 0060, ADR 0065, ADR 0066,
/// ADR 0067, ADR 0069, ADR 0072).
// No `Debug`, as for the `ThrottleKey` in it.
#[derive(Clone)]
pub(super) struct Attempt {
    /// The application's pool (`ctx.db`).
    db: DatabaseConnection,
    /// The places under which the steps run.
    connections: SignInConnections,
    /// The sign-in metrics, which count the failure and its locks, or the
    /// refusal.
    metrics: LoginMetrics,
    /// The rules of the sign-in throttle.
    throttle: LoginThrottleSettings,
    /// The instant of the attempt: one reading of the app clock for all of it
    /// (recipe 7 step 1 of the project skill), the throttle's "now" and the
    /// `auth_time` of a sign-in's token.
    now: DateTime<Utc>,
    /// The throttle key of the e-mail address or the reset link.
    key: ThrottleKey,
    /// The request id and the client address, for the activity entries; the
    /// throttle counts on the address too.
    client: RequestContext,
}

impl Attempt {
    /// An attempt at the password of an e-mail address that starts now.
    ///
    /// - `ctx`: the application context.
    /// - `email`: the address as typed, or the signed-in account's.
    /// - `client`: the request id and the client address of the attempt.
    ///
    /// # Errors
    ///
    /// As [`Attempt::with_key`].
    pub(super) fn new(ctx: &AppContext, email: &str, client: RequestContext) -> Result<Self> {
        Self::with_key(ctx, ThrottleKey::email(email), client)
    }

    /// An attempt that starts now and counts on `key`.
    ///
    /// - `ctx`: the application context.
    /// - `key`: the throttle key of the secret that the attempt tries.
    /// - `client`: the request id and the client address of the attempt.
    ///
    /// # Errors
    ///
    /// An internal error when the context has no sign-in rules, no sign-in
    /// connections, no sign-in metrics or no app clock.
    pub(super) fn with_key(
        ctx: &AppContext,
        key: ThrottleKey,
        client: RequestContext,
    ) -> Result<Self> {
        Ok(Self {
            db: ctx.db.clone(),
            connections: sign_in_connections(ctx)?,
            metrics: login_metrics(ctx)?,
            throttle: sign_in_rules(ctx)?.throttle,
            now: clock(ctx)?.now(),
            key,
            client,
        })
    }

    /// The instant of the attempt, one reading of the app clock: what a
    /// later check of the same attempt compares with, such as the steps of a
    /// two-factor code ([`super::two_factor`]) or the expiry of a reset link
    /// after its hash ([`super::credentials`]).
    pub(super) const fn now(&self) -> DateTime<Utc> {
        self.now
    }

    /// Runs `step` under one of the sign-ins' places
    /// ([`SignInConnections::step`]), and returns its result or the answer that
    /// refuses the attempt: `503 server_busy` when it got no database
    /// connection in time, and `429 too_many_attempts` when the throttle
    /// refuses it.
    ///
    /// - `step`: one step of this attempt, with a clone of it.
    ///
    /// # Errors
    ///
    /// The error of `step`.
    pub(super) async fn step<T, F>(&self, step: F) -> Result<Result<T, Response>>
    where
        F: Future<Output = ModelResult<Result<T, Locked>>> + Send + 'static,
        T: Send + 'static,
    {
        Ok(match self.connections.step(step).await? {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(locked)) => Err(too_many_attempts_response(&self.metrics, locked, self.now)),
            Err(refused) => Err(server_busy_response(refused.retry_after_secs)),
        })
    }

    /// [`login_throttle::throttle_check`] for this attempt.
    ///
    /// - `next`: what to look up when nothing is locked.
    ///
    /// # Errors
    ///
    /// [`ModelError`] when a query fails.
    pub(super) async fn check<T, F, Fut>(&self, next: F) -> ModelResult<Result<T, Locked>>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = ModelResult<T>>,
    {
        let ip = self.client.ip;
        login_throttle::throttle_check(&self.db, self.throttle, self.now, &self.key, ip, next).await
    }

    /// Begins the transaction that records an attempt whose password was
    /// right, with its throttle counter removed ([`login_throttle::reset`]).
    ///
    /// Returns [`Locked`], with nothing written, when other attempts locked
    /// the e-mail or the client address while the password was being verified.
    /// The throttle's rows come before the account's in every attempt, so
    /// that two of them cannot deadlock.
    ///
    /// # Errors
    ///
    /// [`ModelError`] when a statement fails.
    pub(super) async fn begin_accepted(&self) -> ModelResult<Result<DatabaseTransaction, Locked>> {
        let txn = self.db.begin().await?;
        let ip = self.client.ip;
        let reset = login_throttle::reset(&txn, self.throttle, self.now, &self.key, ip).await?;
        if let Err(locked) = reset {
            txn.rollback().await?;
            return Ok(Err(locked));
        }
        Ok(Ok(txn))
    }

    /// Confirms an attempt whose password was right but which changes nothing,
    /// so that its refusal may tell so: [`Attempt::begin_accepted`], rolled
    /// back, which keeps the throttle counter as it was.
    ///
    /// Returns [`Locked`] when other attempts locked the e-mail or the client
    /// address while the password was being verified. Without this step, one
    /// of many guesses sent at once would get the refusal after the lock.
    ///
    /// # Errors
    ///
    /// [`ModelError`] when a statement fails, also where no failure could be
    /// counted (a read-only database): a wrong password gets no other answer
    /// then.
    async fn confirm_accepted(&self) -> ModelResult<Result<(), Locked>> {
        match self.begin_accepted().await? {
            Ok(txn) => {
                txn.rollback().await?;
                Ok(Ok(()))
            }
            Err(locked) => Ok(Err(locked)),
        }
    }

    /// Records the outcome of a sign-in: the accepted one, or the failure.
    ///
    /// - `accepted`: the sign-in whose password was right, if it was, and how
    ///   it goes on.
    /// - `account_id`: the account that the sign-in found, if it found one.
    ///
    /// Returns whether the sign-in holds. An accepted one whose account
    /// changed meanwhile, whose temporary password's issuer could not issue
    /// it now (ADR 0070 §2), or whose script sent a wrong or used code
    /// ([`Attempt::complete`]), counts as a failure, in the same step:
    /// waiting for a second place could take long enough to tell that the
    /// password was right, and a wrong code must be counted even when its
    /// client has gone (ADR 0057 §1 and ADR 0072, as ADR 0067 §1 has it for
    /// the browser's code). Returns [`Locked`], with nothing counted, when
    /// other attempts locked the e-mail or the client address while the
    /// password was being verified.
    ///
    /// # Errors
    ///
    /// [`ModelError`] when a write fails or the failure cannot be counted, for
    /// a known and an unknown address alike (the module documentation says
    /// why).
    async fn record(
        self,
        accepted: Option<(Next, AcceptedSignIn)>,
        account_id: Option<i64>,
    ) -> ModelResult<Result<bool, Locked>> {
        if let Some((next, sign_in)) = accepted {
            let completed = self.complete(next, sign_in).await?;
            if completed != Ok(false) {
                return Ok(completed);
            }
        }
        Ok(self.record_failure(account_id).await?.map(|()| false))
    }

    /// Records the accepted `sign_in` on one transaction: removes its throttle
    /// counter, sets `last_login_at`, stores the rehash of a legacy password
    /// and writes the `login` entry ([`users::ActiveModel::record_sign_in`]).
    /// One that goes on to the forced password change writes neither
    /// `last_login_at` nor the entry
    /// ([`users::ActiveModel::require_password_change`]).
    ///
    /// One that goes on to the TOTP step is not complete either: it stores the
    /// rehash and what the password rules decided
    /// ([`users::ActiveModel::record_password_step`]), and keeps the throttle
    /// counter, which only the code's success resets (ADR 0023 §3;
    /// `login_throttle::reset` says why). It still answers [`Locked`] when
    /// others locked the address meanwhile ([`Attempt::confirm_accepted`]), so
    /// a burst of guesses learns no more than the rules allow.
    ///
    /// A script's sign-in that brought a code takes both steps here, on the
    /// transaction that removes the counter: the password step's writes,
    /// then the code's check against the locked row, with its step stored
    /// ([`users::ActiveModel::record_sign_in_with_code`]). Only a right code
    /// commits them, so the counter stays for a wrong or used one, which the
    /// caller then counts.
    ///
    /// - `next`: how the sign-in goes on. Either way the password was right,
    ///   which resets the throttle when the session opens now (ADR 0023 §3),
    ///   with the script's code right too.
    /// - `sign_in`: the sign-in whose password was right.
    ///
    /// Returns `true` once everything is committed. Returns [`Locked`] when
    /// other attempts locked the e-mail or the client address while the
    /// password was being verified, and `false` when the account was
    /// deactivated, trashed or had its sessions ended (a new password
    /// included) in that time, so that the session token is already void, or
    /// when its password is a temporary one whose issuer could not issue it
    /// now, which the records of the forced change
    /// ([`users::ActiveModel::require_password_change`]) and of the password
    /// step that goes on to the TOTP step
    /// ([`users::ActiveModel::record_password_step`]) ask on the account's
    /// locked row, a script's code step included, which takes the password
    /// step first and so checks no code after such a refusal; the browser's
    /// code step does not ask again (ADR 0070 §2). It is also `false` when a
    /// script's code is wrong or used, or the session that its code would
    /// open is not the one its answer was built for
    /// ([`Attempt::check_script_code`]). Nothing is written then, the rehash
    /// included, and the caller counts the sign-in as a failure.
    ///
    /// # Errors
    ///
    /// [`ModelError`] when a write fails, or when a script's code meets a
    /// stored secret that is missing or does not decrypt; every write is
    /// rolled back.
    async fn complete(
        &self,
        next: Next,
        sign_in: AcceptedSignIn,
    ) -> ModelResult<Result<bool, Locked>> {
        let txn = match next {
            Next::Session(_) | Next::Code(..) => match self.begin_accepted().await? {
                Ok(txn) => txn,
                Err(locked) => return Ok(Err(locked)),
            },
            Next::TwoFactor(_) => {
                // The check alone, on a transaction of its own that it rolls
                // back, so that the counter stays.
                if let Err(locked) = self.confirm_accepted().await? {
                    return Ok(Err(locked));
                }
                self.db.begin().await?
            }
        };
        let account_id = sign_in.user.id;
        let account = sign_in.into_active_model();
        let recorded = match next {
            Next::Session(PasswordStep::Done) => {
                account.record_sign_in(&txn, self.client.clone()).await?
            }
            Next::Session(PasswordStep::ChangePassword) => {
                account.require_password_change(&txn).await?
            }
            Next::TwoFactor(step) => account.record_password_step(&txn, step).await?,
            Next::Code(step, code) => {
                let check = self.check_script_code(&txn, account, account_id, step, code);
                check.await?
            }
        };
        let recorded = recorded.is_some();
        if recorded {
            txn.commit().await?;
        } else {
            // The counter stays too: the sign-in is about to count as a
            // failure.
            txn.rollback().await?;
        }
        Ok(Ok(recorded))
    }

    /// Records a script's sign-in whose password was right on `txn`, if the
    /// code that came with the password is right
    /// ([`users::ActiveModel::record_sign_in_with_code`]).
    ///
    /// - `txn`: the transaction of the record, on which the throttle counter
    ///   is removed. The caller commits it when this returns the account,
    ///   and rolls it back otherwise.
    /// - `account`: the active model of the sign-in whose password was right.
    /// - `account_id`: its account's id, for the log.
    /// - `step`: what the password rules decided for the right password.
    /// - `code`: the code that came with the password, and the key of the
    ///   stored secret.
    ///
    /// Returns the account as stored afterwards, or `None` when the code is
    /// wrong or was used already, the account changed since its password
    /// was checked, or its password is a temporary one whose issuer could
    /// not issue it now, which the password step asks before the code is
    /// checked (ADR 0070 §2, ADR 0072 §1: the password before the code); the
    /// caller then counts a failed sign-in. Each is logged at `DEBUG` with
    /// the account's id, never the code.
    ///
    /// The answer was built from `step` before this runs (the token, or the
    /// `403`), while the code's check decides the session again from the
    /// locked row, as the browser's TOTP step does. The two agree unless the
    /// account's password rules changed outside backend3 between the
    /// password check and the row lock (a temporary password's expiry set
    /// without ending the sessions, which the record's `UPDATE` does not
    /// compare). Such a sign-in is refused as one whose account changed, so
    /// that a script never gets an `admin` token for a row that records a
    /// due password change; the next attempt sees the new rules (research:
    /// DECISIONS R54 (D240)).
    ///
    /// # Errors
    ///
    /// [`ModelError`] when a write fails, or when the stored secret is
    /// missing or does not decrypt (a defect, not a wrong code).
    async fn check_script_code(
        &self,
        txn: &DatabaseTransaction,
        account: users::ActiveModel,
        account_id: i64,
        step: PasswordStep,
        code: ScriptCode,
    ) -> ModelResult<Option<users::Model>> {
        let ScriptCode { code, key } = code;
        let checked =
            account.record_sign_in_with_code(txn, step, &key, &code, self.now, self.client.clone());
        Ok(match checked.await? {
            CodeSignInOutcome::SignedIn {
                user,
                step: settled,
            } if settled == step => Some(*user),
            CodeSignInOutcome::SignedIn { step: settled, .. } => {
                tracing::debug!(
                    user_id = account_id,
                    answered = ?step,
                    ?settled,
                    "scripts' sign-in: the account's password rules changed since its password \
                     was checked"
                );
                None
            }
            CodeSignInOutcome::WrongCode(rejection) => {
                tracing::debug!(
                    user_id = account_id,
                    ?rejection,
                    "scripts' sign-in: wrong code"
                );
                None
            }
            // The record checks the app's code only: a recovery code is
            // taken only at the browser's TOTP step, never with a script's
            // password (ADR 0006 §3, §4), so this does not come back from
            // it. Were it to, nothing was written, and the sign-in fails as
            // with a wrong code.
            CodeSignInOutcome::WrongRecoveryCode => {
                tracing::debug!(
                    user_id = account_id,
                    "scripts' sign-in: wrong recovery code"
                );
                None
            }
            // The password step's `UPDATE` found the account changed, or,
            // once it matched and locked the row, its temporary password's
            // issuer could not issue it now (ADR 0070 §2), or the code's check
            // found two-factor off or the temporary password expired: changes
            // between the password check and the lock, the last two outside
            // backend3.
            CodeSignInOutcome::SessionEnded | CodeSignInOutcome::PasswordExpired => {
                tracing::debug!(
                    user_id = account_id,
                    "scripts' sign-in: the account changed since its password was checked, \
                     or its temporary password's issuer could not issue it now"
                );
                None
            }
        })
    }

    /// Counts this attempt as failed, with the activity entries of a known
    /// account and in the metrics ([`users::record_failed_sign_in`]).
    ///
    /// - `account_id`: the account that the attempt found, or `None`.
    ///
    /// The failure commits on a transaction of its own, outside any
    /// transaction of the request. An attempt whose e-mail or client address
    /// others locked while it was being verified is [`Locked`], and is not
    /// counted.
    ///
    /// # Errors
    ///
    /// [`ModelError`] when the failure cannot be counted.
    pub(super) async fn record_failure(
        self,
        account_id: Option<i64>,
    ) -> ModelResult<Result<(), Locked>> {
        let recorded = users::record_failed_sign_in(
            &self.db,
            self.throttle,
            self.now,
            &self.key,
            account_id,
            self.client,
        )
        .await?;
        Ok(recorded.map(|counted| self.metrics.failure(counted)))
    }
}

/// When `token` expires: its `exp` claim, read back from the token.
///
/// - `secret`: the `auth.jwt` secret that signed the token.
/// - `token`: a session token that [`users::Model::generate_session_token`]
///   has just signed.
///
/// Loco's `JWT::generate_token` adds the lifetime to the system time, which
/// it reads itself, and returns only the token (recipe 7 step 4 of the
/// project skill), so the token is the one place that holds the instant the
/// script's token stops working. Validating it again is cheap, and the
/// claims come out as the session check reads them ([`session_times`]).
///
/// # Errors
///
/// An internal error when the token does not validate with `secret`, has no
/// integer `exp` or `auth_time`, or has an `exp` outside chrono's range.
/// None of them can happen to a token that was signed a moment ago with the
/// same secret.
fn token_expiry(secret: &str, token: &str) -> Result<DateTime<Utc>> {
    let claims = JWT::new(secret)
        .validate(token)
        .map_err(Error::wrap)?
        .claims;
    let expires_at = session_times(&claims)?.expires_at;
    DateTime::from_timestamp(expires_at, 0).ok_or_else(|| {
        Error::string(&format!(
            "the signed token's exp {expires_at} is outside chrono's range"
        ))
    })
}

/// `GET /api/admin/auth/me`: the account of the request's admin session, the
/// session's scope, and the account's roles, effective permissions, admin
/// flag and access map (ADR 0007 §7).
///
/// - `session`: the checked admin session; an `admin` or a `password_change`
///   one (ADR 0006 §4). Without one the route table's guard has already
///   answered `401 unauthorized`.
///
/// # Errors
///
/// An internal error (`500`) when the response cannot be built: an account
/// without an e-mail address or an `mfa` scope, both of which the session
/// check rules out ([`MeResponse::new`]). A failed lookup of the account or
/// of its roles and grants is the guard's `500`.
// `state` is named because the handler takes no `State`, from which the
// macro would otherwise infer it; the guard reads the `AppContext`.
#[debug_handler(state = AppContext)]
pub async fn me(session: AdminSession<AdminOrPasswordChange>) -> HandlerResult {
    // The model-to-DTO conversion happens here, at the controller boundary
    // (ADR 0005, ADR 0008 rule 6): only the allow-listed columns leave the
    // row, so the DTO never sees the password hash or the TOTP secret.
    // The roles and grants are the ones the guard read for this
    // request, so the answer shows a role change at once (ADR 0007 §5).
    let user = session.user;
    let me = MeResponse::new(
        user.pid,
        user.name,
        user.email,
        session.scope,
        &session.grants,
        RESOURCE_ACCESS,
        AccountState {
            totp_enabled: user.totp_enabled_at.is_some(),
            version: user.updated_at.to_utc(),
        },
    )
    .map_err(Error::wrap)?;
    Ok(format::json(me)?)
}

/// `POST /api/admin/auth/logout`: ends every session of the signed-in
/// account and deletes the session cookie (ADR 0006 §2).
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `session`: the checked admin session; an `admin` or a
///   `password_change` one (ADR 0006 §4). Without one the route table's
///   guard has already answered `401 unauthorized`.
/// - `client`: the request id and the client address, for the activity
///   entry.
///
/// The answer is `204 No Content` with the cookie-clearing `Set-Cookie`,
/// also when the token came as a Bearer header: the browser that sent no
/// cookie ignores it. It is the answer's only `Set-Cookie`, also for a
/// token close to its expiry: the passive sliding refresh of ADR 0006 §1
/// must leave this route out, because a browser keeps the last cookie of a
/// name that an answer sets, so a refreshed token after the clearing value
/// would keep a cookie behind the logout. The request test
/// `logout_near_expiry_sets_only_the_clearing_cookie` pins it. The
/// revocation and the `logout` entry (ADR 0011 §5) are written on one
/// transaction.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// activity entry, never a `401`, which would sign the admin UI out while
/// the sessions still hold (ADR 0006, follow-up work). A failed account
/// lookup is the guard's `500`.
#[debug_handler]
pub async fn logout(
    State(ctx): State<AppContext>,
    session: AdminSession<AdminOrPasswordChange>,
    ClientContext(client): ClientContext,
) -> HandlerResult {
    // An account event: no revision, and `updated_at` stays as it is
    // (ADR 0011 §4). The active model holds no change, so the `UPDATE`
    // writes `token_version` alone. A failed write drops `txn`, which rolls
    // the revocation back: the sessions hold and the `500` keeps the cookie.
    let txn = ctx.db.begin().await?;
    session
        .user
        .into_active_model()
        .log_out(&txn, client)
        .await?;
    txn.commit().await?;
    Ok(format::render()
        .status(StatusCode::NO_CONTENT)
        .header(SET_COOKIE, cleared_session_cookie())
        .empty()?)
}

/// `POST /api/admin/auth/refresh`: renews the signed-in session's cookie
/// (ADR 0006 §1, "Sliding refresh, explicit").
///
/// - `ctx`: the application context; the handler takes the app clock, the
///   session limits and the `auth.jwt` configuration from it.
/// - `session`: the checked admin session; a full `admin` one only. Without
///   one the route table's guard has already answered `401 unauthorized`.
///
/// The answer is `204 No Content`. For the session cookie it carries a new
/// cookie and token that expire two hours after the request, or at the
/// session's absolute end, whichever comes first
/// ([`explicit_renewal`]); the `Max-Age` is the new token's lifetime. At
/// the absolute end, and for a Bearer token, it carries none (the module
/// documentation says why). The guard adds no passive refresh beside it:
/// it leaves an answer that sets the session cookie alone.
///
/// # Errors
///
/// An internal error (`500`) when the context has no app clock, no session
/// limits or no `auth.jwt` section, when the token lacks an integer
/// `auth_time` or `exp` (a defect of the code that signed it), or when the
/// token or its cookie cannot be built. Never a `401` while the session
/// still holds: on every admin route a `401` means no valid session
/// (research: DECISIONS R35 (D155)).
#[debug_handler]
pub async fn refresh(State(ctx): State<AppContext>, session: AdminSession) -> HandlerResult {
    let times = session_times(&session.claims)?;
    let now = clock(&ctx)?.now();
    let limit = session_limits(&ctx)?.absolute;
    let answer = format::render().status(StatusCode::NO_CONTENT);
    let Some(renewed) = explicit_renewal(session.carrier, now, times, limit) else {
        tracing::debug!(
            user_id = session.user.id,
            carrier = ?session.carrier,
            "explicit session refresh: nothing to renew (a Bearer token, or the absolute limit)"
        );
        return Ok(answer.empty()?);
    };
    let cookie = renewed_session_cookie(&session.user, times, renewed, &ctx)?;
    Ok(answer.header(SET_COOKIE, cookie).empty()?)
}

/// `POST /api/admin/auth/change-password`: gives the signed-in account a new
/// password (ADR 0006 §6).
///
/// - `ctx`: the application context; the handler takes the database, the app
///   clock, the sign-in rules, the hashing permits, the session limits and
///   the `auth.jwt` configuration from it.
/// - `session`: the checked admin session; an `admin` or a `password_change`
///   one (ADR 0006 §4). Without one the route table's guard has already
///   answered `401 unauthorized`.
/// - `client`: the request id and the client address, for the throttle and
///   the activity entries.
/// - `body`: the JSON body, or why it could not be read.
///
/// The refusals, in this order; none of them changes the password:
///
/// - `422 invalid_body` or `413 body_too_large` for a body that is not a JSON
///   `{current_password, new_password}`;
/// - `422 password.too_short` or `password.too_long`, on `new_password`;
/// - `429 too_many_attempts` while the account's e-mail address or the client
///   address is locked, also when others locked it while the password was
///   being checked;
/// - `503 server_busy` when no hashing permit or no database connection for
///   the change became free in time;
/// - `401 invalid_credentials` on `current_password` for a wrong one, once it
///   is counted;
/// - `422 password.unchanged` on `new_password`, for a `password_change`
///   session whose new password is the current one again;
/// - `401 unauthorized` when the session ended while the passwords were being
///   hashed ([`users::Model::change_password`]).
///
/// The answer is `204 No Content` with the new session cookie. Where there is
/// none to give (a Bearer token, or the absolute limit), it clears the
/// cookie, as logout does: the old token is void.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, a refused
/// `password_changed` entry or a failure that cannot be counted included,
/// when the hashing fails, when the account has no e-mail address (the
/// session check rules it out), when the context lacks one of the parts
/// above, or when the token or its cookie cannot be built. The old password
/// and every session hold then.
#[debug_handler]
pub async fn change_password(
    State(ctx): State<AppContext>,
    session: AdminSession<AdminOrPasswordChange>,
    ClientContext(client): ClientContext,
    body: Result<Json<ChangePasswordRequest>, JsonRejection>,
) -> HandlerResult {
    let ChangePasswordRequest {
        current_password,
        new_password,
    } = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    if let Err(error) = check_new_password(&new_password) {
        return Ok(envelope_response(password_rule_envelope(
            error,
            "new_password",
        )));
    }
    let hashing = password_hashing(&ctx)?;
    let user = &session.user;
    let email = signed_in_email(user)?;
    // On the sign-in's key, so both count on one counter.
    let attempt = Attempt::new(&ctx, email, client)?;
    // The session check has read the account, so there is nothing to look up.
    let check = {
        let attempt = attempt.clone();
        async move { attempt.check(|| async { Ok(()) }).await }
    };
    if let Err(refusal) = attempt.step(check).await? {
        return Ok(refusal);
    }
    let forced = session.scope == SessionScope::PasswordChange;
    let checked = user
        .check_password_change(&hashing, current_password, new_password, forced)
        .await?;
    let password_hash = match checked {
        Err(busy) => return Ok(server_busy_response(busy.retry_after_secs)),
        Ok(PasswordChangeCheck::Accepted { password_hash }) => password_hash,
        Ok(PasswordChangeCheck::WrongCurrent) => {
            let record = attempt.clone().record_failure(Some(user.id));
            return Ok(match attempt.step(record).await? {
                Ok(()) => envelope_response(wrong_current_password_envelope()),
                Err(refusal) => refusal,
            });
        }
        Ok(PasswordChangeCheck::Unchanged) => {
            let confirm = {
                let attempt = attempt.clone();
                async move { attempt.confirm_accepted().await }
            };
            return Ok(match attempt.step(confirm).await? {
                Ok(()) => envelope_response(unchanged_password_envelope()),
                Err(refusal) => refusal,
            });
        }
    };
    // Boxed, as the sign-in's record is.
    let change = Box::pin(store_new_password(
        ctx,
        attempt.clone(),
        session,
        password_hash,
    ));
    let cookie = match attempt.step(change).await? {
        Ok(Some(cookie)) => cookie,
        Ok(None) => return Ok(error_response(ErrorCode::Unauthorized)),
        Err(refusal) => return Ok(refusal),
    };
    Ok(format::render()
        .status(StatusCode::NO_CONTENT)
        .header(SET_COOKIE, cookie)
        .empty()?)
}

/// The e-mail address of the signed-in account `user`.
///
/// - `user`: the account of an open admin session.
///
/// # Errors
///
/// An internal error for an account without one, which only an anonymised
/// account may lack, and the session check refuses those (ADR 0006 §7).
pub(super) fn signed_in_email(user: &users::Model) -> Result<&str> {
    user.email.as_deref().ok_or_else(|| {
        Error::string(
            "the signed-in account has no e-mail address, which only an anonymised account may \
             lack, and the session check refuses those (ADR 0006 §7)",
        )
    })
}

/// The step of [`change_password`] that writes: resets the throttle, stores
/// the new password and, for a `password_change` session that becomes a full
/// one, records the sign-in, on one transaction.
///
/// - `ctx`: the application context; the step takes the session limits and
///   the `auth.jwt` configuration from it.
/// - `attempt`: the attempt whose current password was right.
/// - `session`: the session that changes its password.
/// - `password_hash`: the new password's hash.
///
/// Returns the `Set-Cookie` value of the answer, once everything is committed:
/// the renewed session, or the cleared cookie where there is none to give.
/// Returns `None` when the session ended while the passwords were being
/// hashed, and [`Locked`] when other attempts locked the e-mail or the client
/// address in that time. Nothing is written then.
///
/// # Errors
///
/// [`ModelError`] when a write fails or the cookie cannot be built; every
/// write is rolled back.
async fn store_new_password(
    ctx: AppContext,
    attempt: Attempt,
    session: AdminSession<AdminOrPasswordChange>,
    password_hash: String,
) -> ModelResult<Result<Option<String>, Locked>> {
    let txn = match attempt.begin_accepted().await? {
        Ok(txn) => txn,
        Err(locked) => return Ok(Err(locked)),
    };
    let Attempt { now, client, .. } = attempt;
    let times = session_times(&session.claims).map_err(ModelError::wrap)?;
    let limit = session_limits(&ctx).map_err(ModelError::wrap)?.absolute;
    let renewal = explicit_renewal(session.carrier, now, times, limit);
    let change = session
        .user
        .change_password(&txn, password_hash, client.clone());
    let mut changed = change.await?;
    if session.scope == SessionScope::PasswordChange && renewal.is_some() {
        // The first full session since the sign-in, which is complete only
        // now (ADR 0006 §4, "`last_login_at`").
        if let Some(user) = changed {
            let account = user.into_active_model();
            changed = account.record_sign_in(&txn, client).await?;
        }
    }
    let Some(changed) = changed else {
        txn.rollback().await?;
        return Ok(Ok(None));
    };
    // Built before the commit: a cookie that cannot be built changes nothing.
    let cookie = match renewal {
        Some(renewed) => {
            renewed_session_cookie(&changed, times, renewed, &ctx).map_err(ModelError::wrap)?
        }
        None => cleared_session_cookie(),
    };
    txn.commit().await?;
    Ok(Ok(Some(cookie)))
}
