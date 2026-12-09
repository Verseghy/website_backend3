//! The information pages, „oldalak”, of the admin API (parity PAGE-01;
//! ADR 0018 §2.5): the list, `GET /api/admin/pages`, and one page, `GET
//! /api/admin/pages/{id}`.
//!
//! Both follow the shared admin list contract (recipe 11 of the project
//! skill), as the posts do: the query is checked against
//! [`crate::domain::pages::LIST`], and a refused one is a `422` envelope that
//! names the parameter. By default the newest page comes first; `q` searches
//! the titles, the internal notes and the slugs, and `published` lists the
//! published or the hidden pages. A page in the trash is neither listed nor
//! read.
//!
//! Both answer the same [`PageResponse`], without the page's body, which
//! comes with the page form.
//!
//! Who may call them ([`READ`]): an account with `edit pages`, or with `edit
//! menu`, whose menu form picks a page from this list (ADR 0007 §4). The
//! access map offers the page screens to `edit pages` alone
//! (`crate::domain::authz::RESOURCE_ACCESS`).

use axum::extract::{RawQuery, rejection::PathRejection};
use chrono::Utc;
use loco_rs::prelude::*;

use super::{envelope_response, error_response};
use crate::{
    controllers::error::HandlerResult,
    domain::{
        authz::{Permission, Requirement},
        list_query,
        pages::LIST,
        v1_params,
    },
    dtos::admin::{
        error::ErrorCode,
        list::{ListResponse, list_query_error_envelope},
        pages::PageResponse,
    },
    models::pages::{self, PageRow},
};

/// What the page reads ask of the account: `edit pages`, or `edit menu` for
/// the menu form's page picker (ADR 0007 §4).
pub const READ: Requirement =
    Requirement::AnyPermission(&[Permission::EditPages, Permission::EditMenu]);

/// The wire form of a page: the allow-listed columns only (ADR 0005).
///
/// - `page`: the stored row.
fn page_response(page: PageRow) -> PageResponse {
    PageResponse {
        id: page.id,
        title: page.title,
        slug: page.slug,
        published: page.published,
        updated_at: page.updated_at.with_timezone(&Utc),
    }
}

/// `GET /api/admin/pages`: one page of the live pages, hidden ones included,
/// and their total.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `raw`: the query string, still encoded: `page`, `perPage`, `sort`,
///   `order`, the `id` and `published` filters and the search `q`
///   (`crate::domain::pages::LIST`).
///
/// A query that the list contract refuses answers its `422` envelope before
/// the database is asked anything.
///
/// # Errors
///
/// An internal error (`500`) when the database fails.
#[debug_handler]
pub async fn list(State(ctx): State<AppContext>, RawQuery(raw): RawQuery) -> HandlerResult {
    let query = match list_query::parse(&LIST, raw.as_deref()) {
        Ok(query) => query,
        Err(error) => return Ok(envelope_response(list_query_error_envelope(&error))),
    };
    let page = pages::Model::list_live_page(&ctx.db, &query).await?;
    Ok(format::json(ListResponse {
        data: page.rows.into_iter().map(page_response).collect(),
        total: page.total,
    })?)
}

/// `GET /api/admin/pages/{id}`: one live page, a published or a hidden one.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no live page, or that cannot name one (the public API's
/// id rule, `crate::domain::v1_params::id`), answers `404 not_found`, never
/// axum's plain-text `400`.
///
/// # Errors
///
/// An internal error (`500`) when the database fails.
#[debug_handler]
pub async fn show(
    State(ctx): State<AppContext>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = id.ok().and_then(|Path(id)| v1_params::id(&id).ok()) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    match pages::Model::find_live_row_by_id(&ctx.db, id).await {
        Ok(page) => Ok(format::json(page_response(page))?),
        Err(ModelError::EntityNotFound) => Ok(error_response(ErrorCode::NotFound)),
        Err(error) => Err(error.into()),
    }
}
