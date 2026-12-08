//! The authors, „szerzők”, of the admin API (parity AUT-01): the list,
//! `GET /api/admin/authors`, and one author, `GET /api/admin/authors/{id}`.
//!
//! Both follow the shared admin list contract (recipe 11 of the project
//! skill), as the labels do: the query is checked against
//! [`crate::domain::authors::LIST`], and a refused one is a `422` envelope
//! that names the parameter. By default the authors come by name in the
//! Hungarian alphabet (ADR 0020 §4), then by id descending (SHR-03), 25 to a
//! page (SHR-02), and `q` searches their names and descriptions (SHR-04). An
//! author in the trash is neither listed nor read.
//!
//! An author's image goes out as the root-relative address that the admin
//! loads it from, `/storage/authors_images/<file name>` (ADR 0015 §3).
//!
//! Who may call them ([`READ`]): an account with `edit authors`, or with
//! `edit posts`, whose post form picks an author from this list (ADR 0007
//! §4). The access map offers the author screens to `edit authors` alone
//! (`crate::domain::authz::RESOURCE_ACCESS`).

use axum::extract::{RawQuery, rejection::PathRejection};
use loco_rs::prelude::*;

use super::{envelope_response, error_response};
use crate::{
    domain::{
        authors::LIST,
        authz::{Permission, Requirement},
        list_query,
        media_rules::EntityImageFolder,
        storage_rules, v1_params,
    },
    dtos::admin::{
        authors::AuthorResponse,
        error::ErrorCode,
        list::{ListResponse, list_query_error_envelope},
    },
    models::authors,
};

/// What the author reads ask of the account: `edit authors`, or `edit posts`
/// for the post form's author picker (ADR 0007 §4).
pub const READ: Requirement =
    Requirement::AnyPermission(&[Permission::EditAuthors, Permission::EditPosts]);

/// The wire form of an author: the allow-listed columns only (ADR 0005).
///
/// - `author`: the stored row.
///
/// A stored image value that cannot name a file below the media root is
/// answered as no image, with a warning that names the author's id: one bad
/// row must not fail the whole list.
fn author_response(author: authors::Model) -> AuthorResponse {
    let image = author.image.and_then(|stored| {
        storage_rules::entity_image_url(EntityImageFolder::AuthorImages, &stored)
            .inspect_err(|error| {
                tracing::warn!(
                    author_id = author.id,
                    %error,
                    "the author's stored image names no file; answering no image"
                );
            })
            .ok()
    });
    AuthorResponse {
        id: author.id,
        name: author.name,
        description: author.description,
        image,
    }
}

/// `GET /api/admin/authors`: one page of the live authors and their total.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `raw`: the query string, still encoded: `page`, `perPage`, `sort`,
///   `order`, the `id` filter and the search `q`
///   (`crate::domain::authors::LIST`).
///
/// A query that the list contract refuses answers its `422` envelope before
/// the database is asked anything.
///
/// # Errors
///
/// An internal error (`500`) when the database fails.
#[debug_handler]
pub async fn list(State(ctx): State<AppContext>, RawQuery(raw): RawQuery) -> Result<Response> {
    let query = match list_query::parse(&LIST, raw.as_deref()) {
        Ok(query) => query,
        Err(error) => return Ok(envelope_response(list_query_error_envelope(&error))),
    };
    let page = authors::Model::list_live_page(&ctx.db, &query).await?;
    format::json(ListResponse {
        data: page.rows.into_iter().map(author_response).collect(),
        total: page.total,
    })
}

/// `GET /api/admin/authors/{id}`: one live author.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no live author, or that cannot name one (the public
/// API's id rule, `crate::domain::v1_params::id`), answers `404 not_found`,
/// never axum's plain-text `400`.
///
/// # Errors
///
/// An internal error (`500`) when the database fails.
#[debug_handler]
pub async fn show(
    State(ctx): State<AppContext>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> Result<Response> {
    let Some(id) = id.ok().and_then(|Path(id)| v1_params::id(&id).ok()) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    match authors::Model::find_live_by_id(&ctx.db, id).await {
        Ok(author) => format::json(author_response(author)),
        Err(ModelError::EntityNotFound) => Ok(error_response(ErrorCode::NotFound)),
        Err(error) => Err(error.into()),
    }
}
