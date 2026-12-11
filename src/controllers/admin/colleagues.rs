//! The colleagues, „munkatársak”, of the admin API (parity COL-01, COL-06):
//! the list, `GET /api/admin/colleagues`, and one colleague,
//! `GET /api/admin/colleagues/{id}`.
//!
//! Both follow the shared admin list contract (recipe 11 of the project
//! skill), as the labels and the authors do: the query is checked against
//! [`crate::domain::colleagues::LIST`], and a refused one is a `422`
//! envelope that names the parameter. By default the colleagues come by
//! name in the Hungarian alphabet with a leading `Dr. ` left out, the public
//! page's order (ADR 0020 §4), then by id descending (SHR-03), 25 to a page
//! (SHR-02), and `q` searches their names and jobs (COL-01, SHR-04). A
//! colleague in the trash is neither listed nor read.
//!
//! A colleague's image goes out as the root-relative address that the admin
//! loads it from, `/storage/colleagues_images/<file name>` (ADR 0015 §3),
//! and the category as its name (ADR 0005).
//!
//! Who may call them ([`READ`]): an account with `edit colleagues`, the
//! secretary's permission (ADR 0007 §3, §4). The admin route table checks
//! that before any handler runs. The forms, the image upload and the trash
//! come with their own slices.
//!
//! The record route reads its id as text and answers `404 not_found` for one
//! that cannot name a colleague (the public API's id rule,
//! `crate::domain::v1_params::id`), never axum's plain-text `400`.

use axum::extract::{RawQuery, rejection::PathRejection};
use loco_rs::prelude::*;

use super::{envelope_response, error_response};
use crate::{
    controllers::error::HandlerResult,
    domain::{
        authz::{Permission, Requirement},
        colleagues::{ColleagueCategory as StoredCategory, LIST},
        list_query,
        media_rules::EntityImageFolder,
        storage_rules, v1_params,
    },
    dtos::admin::{
        colleagues::{ColleagueCategory, ColleagueResponse},
        error::ErrorCode,
        list::{ListResponse, list_query_error_envelope},
    },
    models::colleagues,
};

/// What the colleague reads ask of the account: `edit colleagues`
/// (ADR 0007 §4).
pub const READ: Requirement = Requirement::Permission(Permission::EditColleagues);

/// The wire form of a colleague: the allow-listed columns only (ADR 0005).
///
/// - `colleague`: the stored row.
///
/// A stored image value that cannot name a file below the media root is
/// answered as no image, with a warning that names the colleague's id: one
/// bad row must not fail the whole list.
///
/// # Errors
///
/// An internal error for a stored category that is none of the five, which
/// the table's CHECK (`colleagues_category_known`) keeps out of the column.
fn colleague_response(colleague: colleagues::Model) -> Result<ColleagueResponse> {
    let category = StoredCategory::from_code(colleague.category).ok_or_else(|| {
        Error::string(&format!(
            "colleague {} has the category {}, which the colleagues_category_known CHECK refuses",
            colleague.id, colleague.category
        ))
    })?;
    let image = colleague.image.and_then(|stored| {
        storage_rules::entity_image_url(EntityImageFolder::ColleagueImages, &stored)
            .inspect_err(|error| {
                tracing::warn!(
                    colleague_id = colleague.id,
                    %error,
                    "the colleague's stored image names no file; answering no image"
                );
            })
            .ok()
    });
    Ok(ColleagueResponse {
        id: colleague.id,
        name: colleague.name,
        jobs: colleague.jobs,
        subjects: colleague.subjects,
        roles: colleague.roles,
        awards: colleague.awards,
        image,
        category: ColleagueCategory::from(category),
    })
}

/// `GET /api/admin/colleagues`: one page of the live colleagues and their
/// total.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `raw`: the query string, still encoded: `page`, `perPage`, `sort`,
///   `order`, the `id` filter and the search `q`
///   (`crate::domain::colleagues::LIST`).
///
/// A query that the list contract refuses answers its `422` envelope before
/// the database is asked anything.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, or for a stored
/// category that the table's CHECK refuses.
#[debug_handler]
pub async fn list(State(ctx): State<AppContext>, RawQuery(raw): RawQuery) -> HandlerResult {
    let query = match list_query::parse(&LIST, raw.as_deref()) {
        Ok(query) => query,
        Err(error) => return Ok(envelope_response(list_query_error_envelope(&error))),
    };
    let page = colleagues::Model::list_live_page(&ctx.db, &query).await?;
    Ok(format::json(ListResponse {
        data: page
            .rows
            .into_iter()
            .map(colleague_response)
            .collect::<Result<Vec<_>>>()?,
        total: page.total,
    })?)
}

/// `GET /api/admin/colleagues/{id}`: one live colleague.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no live colleague, or that cannot name one (the public
/// API's id rule, `crate::domain::v1_params::id`), answers `404 not_found`,
/// never axum's plain-text `400`.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, or for a stored
/// category that the table's CHECK refuses.
#[debug_handler]
pub async fn show(
    State(ctx): State<AppContext>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = id.ok().and_then(|Path(id)| v1_params::id(&id).ok()) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    match colleagues::Model::find_live_by_id(&ctx.db, id).await {
        Ok(colleague) => Ok(format::json(colleague_response(colleague)?)?),
        Err(ModelError::EntityNotFound) => Ok(error_response(ErrorCode::NotFound)),
        Err(error) => Err(error.into()),
    }
}
