//! An account's sign-in lock on its page, „Bejelentkezési zárolás”, and
//! „Zárolás feloldása”, which ends it (parity AUTH-03; ADR 0006 §5, ADR 0023
//! §3): `GET /api/admin/users/{id}/sign-in-lock` and
//! `POST /api/admin/users/{id}/unlock`.
//!
//! Both answer a [`SignInLockResponse`]: when the lock that failed sign-ins
//! put on the account's e-mail address ends, or `null`. The end is computed
//! from the stored counter and `settings.login_throttle` at the app clock's
//! instant, as a sign-in at that instant is judged
//! (`models::login_throttle::account_lock`). The read is its own route, not a
//! member of the account's record, which the list and every write answer too.
//!
//! The unlock forgets the failures of the account's address and writes an
//! `account_unlocked` entry with the signed-in account as its actor, and
//! changes nothing else on the account (ADR 0006 §5). It takes no body. It
//! ends neither a lock of a client address nor of its IPv6 /64 network: those
//! stand for every account tried from there (ADR 0023 §3, ADR 0050 §3), and
//! the account's page says so. An account without a running lock answers the
//! same `null`: its failures, if any, are forgotten all the same, and the
//! entry is written, as for every unlock (the Audit row of ADR 0023 §3, as
//! ADR 0050 §4 gives it).
//!
//! The unlock states no version and moves none (ADR 0064). A version guards
//! the values that a form read (§1), and the unlock replaces none of them: it
//! is an account event that writes no column of the account (ADR 0011 §4),
//! not one of the account's single state steps that §2 names, which change
//! its `active`. So, as a draft's new preview link (§4, ADR 0068), it is
//! never refused as `409 record_changed`, and the account's page takes its
//! next step with the version that it read before the click.
//!
//! The refusals, in order, each with nothing written: an id that is not a live
//! account's is `404 not_found`; one's own lock is `403 user.own_unlock`, as
//! for the other account actions on one's own account (ADR 0071 §1); an
//! account with the `admin` role is `403 user.admin_unlock` unless the
//! signed-in account holds that role too (ADR 0007 §6); and an account with a
//! permission, from a role or an extra grant, that the signed-in account
//! lacks is `403 user.more_rights_unlock` (ADR 0071 §2), the rule of the
//! credentials (ADR 0062 §2). `check_unlock` holds the three guards and says
//! why. They judge the account's roles and extra grants as the unlock's
//! transaction reads them, before it touches the counter, and the signed-in
//! account's as the request's session check read them; the account's row is
//! read, not locked (`models::users::sign_in_lock` says why).
//!
//! Who may call them: an account with `edit users` ([`READ`], [`WRITE`]),
//! and no other permission stands in for it (ADR 0007 §4, §5).

use axum::extract::rejection::PathRejection;
use loco_rs::prelude::*;

use super::{
    auth::sign_in_rules, client_context::ClientContext, envelope_response, error_response,
    session::AdminSession,
};
use crate::{
    app::clock,
    controllers::error::HandlerResult,
    domain::{
        activity::Actor,
        authz::{Permission, Requirement, check_unlock},
        v1_params,
    },
    dtos::admin::{
        error::ErrorCode,
        users::{SignInLockResponse, unlock_refusal_envelope},
    },
    models::users,
};

/// What the read of an account's lock asks of the account: `edit users`, as
/// the account's own record does (ADR 0007 §4).
pub const READ: Requirement = Requirement::Permission(Permission::EditUsers);

/// What „Zárolás feloldása” asks of the account: `edit users` (ADR 0006 §5,
/// ADR 0023 §3).
pub const WRITE: Requirement = Requirement::Permission(Permission::EditUsers);

/// The account's id from the path, or `None` for anything that cannot name an
/// account, which is answered as an absent one.
///
/// - `id`: the path's id, as text, or why axum could not read it.
fn account_id(id: std::result::Result<Path<String>, PathRejection>) -> Option<i64> {
    // Read as text, so that a value that is no id is the admin's 404 envelope
    // instead of axum's plain-text 400.
    id.ok().and_then(|Path(id)| v1_params::id(&id).ok())
}

/// `GET /api/admin/users/{id}/sign-in-lock`: the sign-in lock that runs on a
/// live account now, if any.
///
/// - `ctx`: the application context; the handler takes the database, the app
///   clock and the sign-in rules from it.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no live account (missing, in the trash or anonymised),
/// or cannot name one, answers `404 not_found`. It writes nothing.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, or the context lacks
/// the clock or the rules.
#[debug_handler]
pub async fn show(
    State(ctx): State<AppContext>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = account_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let throttle = sign_in_rules(&ctx)?.throttle;
    let now = clock(&ctx)?.now();
    let user = match users::Model::find_live_by_id(&ctx.db, id).await {
        Ok(user) => user,
        Err(ModelError::EntityNotFound) => return Ok(error_response(ErrorCode::NotFound)),
        Err(error) => return Err(error.into()),
    };
    let locked = user.sign_in_lock(&ctx.db, throttle, now).await?;
    Ok(format::json(SignInLockResponse::from(locked))?)
}

/// `POST /api/admin/users/{id}/unlock`: forgets the sign-in failures of a
/// live account's e-mail address, and with them any lock that they put on it,
/// writes its `account_unlocked` entry, and answers `200` with the lock as it
/// is afterwards, `null` („Zárolás feloldása”).
///
/// - `ctx`: the application context; the handler takes the database, the app
///   clock and the sign-in rules from it.
/// - `session`: the checked admin session; its account is the entry's actor,
///   and its roles are what the guard reads.
/// - `client`: the request id and the client address, for the entry.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// The refusals, which write nothing: `404 not_found` for an id that names no
/// live account, `403 user.own_unlock` for the signed-in account's own,
/// `403 user.admin_unlock` for an account with the `admin` role when the
/// signed-in account does not have it, and `403 user.more_rights_unlock` for
/// an account with a permission that the signed-in account lacks. A body, if
/// one is sent, is not read.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// entry, which keeps the failures, or the context lacks the clock or the
/// rules.
#[debug_handler]
pub async fn unlock(
    State(ctx): State<AppContext>,
    session: AdminSession,
    ClientContext(client): ClientContext,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = account_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let throttle = sign_in_rules(&ctx)?.throttle;
    let now = clock(&ctx)?.now();
    // A refusal drops the transaction, which wrote nothing.
    let txn = ctx.db.begin().await?;
    // Read, not locked: `models::users::sign_in_lock` says why the account's
    // row stays unlocked, and the guards judge the roles and extra grants that
    // it holds now, in the transaction that clears the lock.
    let user = match users::Model::find_live_by_id(&txn, id).await {
        Ok(user) => user,
        Err(ModelError::EntityNotFound) => return Ok(error_response(ErrorCode::NotFound)),
        Err(error) => return Err(error.into()),
    };
    let target = user.grants(&txn).await?;
    let own_account = user.id == session.user.id;
    if let Err(guard) = check_unlock(&session.grants, own_account, &target) {
        return Ok(envelope_response(unlock_refusal_envelope(guard)));
    }
    let actor = Actor::User(session.user.id);
    user.clear_sign_in_lock(&txn, actor, throttle, now, client)
        .await?;
    txn.commit().await?;
    // Whether a lock ran or not, none runs now, and the next failure counts
    // from none (`clear_account_lock`).
    Ok(format::json(SignInLockResponse::from(None))?)
}
