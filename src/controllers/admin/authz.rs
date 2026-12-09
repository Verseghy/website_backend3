//! The read-only roles and permissions lists, „Szerepkörök” and
//! „Jogosultságok” (parity RBAC-03, RBAC-04): `GET /api/admin/roles` and
//! `GET /api/admin/permissions`.
//!
//! Both are fixed lists. Their rows are the enums of `crate::domain::authz`,
//! in declaration order, with what each role grants (ADR 0007 §3: no table
//! holds it); only the numbers of accounts come from the database, read by
//! `count_live_users` of `user_roles` and `user_permissions`. A fixed list is
//! answered whole, as a `ListResponse` whose `total` is its length. It does
//! not follow the list contract (`crate::domain::list_query::parse`): there is
//! nothing to page, sort or search in 4 and 16 rows, and the contract sorts
//! and filters by column. So it takes no query parameter, and one that is
//! sent is a `422 unknown_filter` that names it
//! (`crate::domain::list_query::refuse_parameters`).
//!
//! Who may call them: an account with `edit users` ([`READ`], ADR 0007 §4).
//! There is no write: a role changes by a migration or a code change.

use axum::extract::RawQuery;
use loco_rs::prelude::*;

use super::envelope_response;
use crate::{
    controllers::error::HandlerResult,
    domain::{
        authz::{Permission, Requirement, Role},
        list_query,
    },
    dtos::admin::{
        authz::{PermissionResponse, RoleResponse},
        list::{ListResponse, list_query_error_envelope},
    },
    models::{user_permissions, user_roles},
};

/// What both lists ask of the account: `edit users` (ADR 0007 §4).
pub const READ: Requirement = Requirement::Permission(Permission::EditUsers);

/// `GET /api/admin/roles`: the four roles in id order, each with the
/// permissions it grants and the number of live accounts that hold it.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `raw`: the query string, which must name no parameter.
///
/// # Errors
///
/// An internal error (`500`) when the database fails or holds a role that
/// the code does not define.
#[debug_handler]
pub async fn roles(State(ctx): State<AppContext>, RawQuery(raw): RawQuery) -> HandlerResult {
    if let Err(error) = list_query::refuse_parameters(raw.as_deref()) {
        return Ok(envelope_response(list_query_error_envelope(&error)));
    }
    let counts = user_roles::Model::count_live_users(&ctx.db).await?;
    let rows = Role::ALL
        .into_iter()
        .map(|role| RoleResponse::new(role, counts.get(&role).copied().unwrap_or(0)))
        .collect();
    Ok(format::json(ListResponse::whole(rows))?)
}

/// `GET /api/admin/permissions`: the sixteen permissions in the order of
/// ADR 0007 §1, each with the roles that grant it and the number of live
/// accounts that hold it as an extra grant.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `raw`: the query string, which must name no parameter.
///
/// # Errors
///
/// An internal error (`500`) when the database fails or holds a permission
/// that the code does not define.
#[debug_handler]
pub async fn permissions(State(ctx): State<AppContext>, RawQuery(raw): RawQuery) -> HandlerResult {
    if let Err(error) = list_query::refuse_parameters(raw.as_deref()) {
        return Ok(envelope_response(list_query_error_envelope(&error)));
    }
    let counts = user_permissions::Model::count_live_users(&ctx.db).await?;
    let rows = Permission::ALL
        .into_iter()
        .map(|permission| {
            PermissionResponse::new(permission, counts.get(&permission).copied().unwrap_or(0))
        })
        .collect();
    Ok(format::json(ListResponse::whole(rows))?)
}
