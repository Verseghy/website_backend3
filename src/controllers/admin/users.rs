//! The admin accounts, „Felhasználók”, of the admin API (parity RBAC-02,
//! NEW-10): the list, `GET /api/admin/users`, and one account,
//! `GET /api/admin/users/{id}`.
//!
//! The list follows the shared admin list contract (recipe 11 of the project
//! skill) with the accounts' allow-list, [`crate::domain::users::LIST`],
//! which says what each filter means. It shows live accounts (ADR 0011 §3):
//! a deactivated account is live and is listed with `active: false`, one in
//! the trash is not listed, and an anonymised one is gone from both routes.
//! The record route also answers an account in the trash, with its
//! `deleted_at`, because other records keep naming it and their links must
//! say what became of it (ADR 0006 §7, "marked as inactive"). It is the one
//! record route that does (recipe 11 step 4).
//!
//! Who may call them: an account with `edit users` ([`READ`], ADR 0007 §4).
//!
//! The roles and extra grants of a page are read after the page itself, in
//! two more statements. A role change that commits in between shows the new
//! roles beside the old row, which the next load of the list corrects;
//! nothing is authorised from this answer.

use axum::extract::{RawQuery, rejection::PathRejection};
use chrono::Utc;
use loco_rs::prelude::*;

use super::{envelope_response, error_response};
use crate::{
    domain::{
        authz::{AccountGrants, Permission, Requirement},
        list_query,
        users::LIST,
        v1_params,
    },
    dtos::admin::{
        error::ErrorCode,
        list::{ListResponse, list_query_error_envelope},
        users::UserResponse,
    },
    models::users,
};

/// What both reads ask of the account: `edit users` (ADR 0007 §4).
pub const READ: Requirement = Requirement::Permission(Permission::EditUsers);

/// The wire form of an account: the allow-listed columns only (ADR 0005), so
/// never a secret.
///
/// - `user`: the stored row, live or in the trash.
/// - `grants`: its roles and extra grants.
///
/// # Errors
///
/// An internal error (`500`) for a row without an e-mail address. Only an
/// anonymised row has none (the CHECK `users_email_present`), and neither
/// route reads those.
fn user_response(user: users::Model, grants: AccountGrants) -> Result<UserResponse> {
    let email = user.email.ok_or_else(|| {
        Error::Message(format!(
            "the account {} has no e-mail address, so it is anonymised and must not be shown; \
             read accounts with users::Model::find_live or find_not_anonymised_by_id",
            user.id
        ))
    })?;
    Ok(UserResponse {
        id: user.id,
        name: user.name,
        email,
        roles: grants.roles.into_iter().map(Into::into).collect(),
        extra_permissions: grants.extra.into_iter().map(Into::into).collect(),
        active: user.active,
        last_login_at: user.last_login_at.map(|at| at.with_timezone(&Utc)),
        deleted_at: user.deleted_at.map(|at| at.with_timezone(&Utc)),
    })
}

/// `GET /api/admin/users`: one page of the live accounts and their total.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `raw`: the query string, still encoded: `page`, `perPage`, `sort`,
///   `order` and the filters of `crate::domain::users::LIST`.
///
/// A query that the list contract refuses answers its `422` envelope before
/// the database is asked anything.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, or holds a role or a
/// permission that the code does not define.
#[debug_handler]
pub async fn list(State(ctx): State<AppContext>, RawQuery(raw): RawQuery) -> Result<Response> {
    let query = match list_query::parse(&LIST, raw.as_deref()) {
        Ok(query) => query,
        Err(error) => return Ok(envelope_response(list_query_error_envelope(&error))),
    };
    let page = users::Model::list_live_page(&ctx.db, &query).await?;
    let mut grants = users::Model::grants_of(&ctx.db, &page.rows).await?;
    let data = page
        .rows
        .into_iter()
        .map(|user| {
            let grants = grants.remove(&user.id).unwrap_or_default();
            user_response(user, grants)
        })
        .collect::<Result<_>>()?;
    format::json(ListResponse {
        data,
        total: page.total,
    })
}

/// `GET /api/admin/users/{id}`: one account, live or in the trash.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no account, names an anonymised one, or cannot name one
/// answers `404 not_found`.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, or holds a role or a
/// permission that the code does not define.
#[debug_handler]
pub async fn show(
    State(ctx): State<AppContext>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> Result<Response> {
    // Read as text, so that a value that is no id is the admin's 404
    // envelope instead of axum's plain-text 400.
    let Some(id) = id.ok().and_then(|Path(id)| v1_params::id(&id).ok()) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let user = match users::Model::find_not_anonymised_by_id(&ctx.db, id).await {
        Ok(user) => user,
        Err(ModelError::EntityNotFound) => return Ok(error_response(ErrorCode::NotFound)),
        Err(error) => return Err(error.into()),
    };
    let grants = user.grants(&ctx.db).await?;
    format::json(user_response(user, grants)?)
}
