//! The posts, „bejegyzések”, of the admin API (parity POS-L01 to POS-L03):
//! the list, `GET /api/admin/posts`, and one post, `GET
//! /api/admin/posts/{id}`.
//!
//! Both follow the shared admin list contract (recipe 11 of the project
//! skill), as the authors do: the query is checked against
//! [`crate::domain::posts::LIST`], and a refused one is a `422` envelope that
//! names the parameter. By default the latest post comes first and the
//! drafts without a date last; `q` searches the titles and the authors'
//! names, and `published=false` lists the drafts. A post in the trash is
//! neither listed nor read.
//!
//! Both answer the same [`PostResponse`], without the post's body, which
//! comes with the post form. The index image goes out as the root-relative
//! address that the admin loads it from (ADR 0015 §3).

use axum::extract::{RawQuery, rejection::PathRejection};
use loco_rs::prelude::*;

use super::{envelope_response, error_response};
use crate::{
    domain::{
        authz::{Permission, Requirement},
        list_query,
        media_rules::EntityImageFolder,
        posts::LIST,
        storage_rules, v1_params,
    },
    dtos::{
        admin::{
            error::ErrorCode,
            list::{ListResponse, list_query_error_envelope},
            posts::PostResponse,
        },
        shared::{CalendarDate, WireTimeError},
    },
    models::posts::{self, PostRow},
};

/// What the post reads ask of the account: `edit posts` (ADR 0007 §4).
pub const READ: Requirement = Requirement::Permission(Permission::EditPosts);

/// The wire form of a post: the allow-listed columns only (ADR 0005).
///
/// - `post`: the stored row.
///
/// A stored image value that cannot name a file below the media root is
/// answered as no image, with a warning that names the post's id: one bad row
/// must not fail the whole list.
///
/// # Errors
///
/// A [`WireTimeError`] for a date that is no Budapest midnight, which the
/// column's check rules out: a defect, so it is reported and not rounded
/// (ADR 0010).
fn post_response(post: PostRow) -> std::result::Result<PostResponse, WireTimeError> {
    let index_image = post.index_image.and_then(|stored| {
        storage_rules::entity_image_url(EntityImageFolder::PostIndexImages, &stored)
            .inspect_err(|error| {
                tracing::warn!(
                    post_id = post.id,
                    %error,
                    "the post's stored index image names no file; answering no image"
                );
            })
            .ok()
    });
    let date = post
        .date
        .map(|midnight| CalendarDate::from_midnight(midnight.to_utc()))
        .transpose()?;
    Ok(PostResponse {
        id: post.id,
        title: post.title,
        color: post.color,
        index_image,
        author_name: post.author_name,
        featured: post.featured,
        date,
        published: post.published,
    })
}

/// `GET /api/admin/posts`: one page of the live posts, drafts included, and
/// their total.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `raw`: the query string, still encoded: `page`, `perPage`, `sort`,
///   `order`, the `id` and `published` filters and the search `q`
///   (`crate::domain::posts::LIST`).
///
/// A query that the list contract refuses answers its `422` envelope before
/// the database is asked anything.
///
/// # Errors
///
/// An internal error (`500`) when the database fails or a stored date is no
/// Budapest midnight.
#[debug_handler]
pub async fn list(State(ctx): State<AppContext>, RawQuery(raw): RawQuery) -> Result<Response> {
    let query = match list_query::parse(&LIST, raw.as_deref()) {
        Ok(query) => query,
        Err(error) => return Ok(envelope_response(list_query_error_envelope(&error))),
    };
    let page = posts::Model::list_live_page(&ctx.db, &query).await?;
    let data = page
        .rows
        .into_iter()
        .map(post_response)
        .collect::<std::result::Result<_, _>>()
        .map_err(Error::wrap)?;
    format::json(ListResponse {
        data,
        total: page.total,
    })
}

/// `GET /api/admin/posts/{id}`: one live post, a draft or a published one.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no live post, or that cannot name one (the public API's
/// id rule, `crate::domain::v1_params::id`), answers `404 not_found`, never
/// axum's plain-text `400`.
///
/// # Errors
///
/// As for [`list`].
#[debug_handler]
pub async fn show(
    State(ctx): State<AppContext>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> Result<Response> {
    let Some(id) = id.ok().and_then(|Path(id)| v1_params::id(&id).ok()) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    match posts::Model::find_live_row_by_id(&ctx.db, id).await {
        Ok(post) => format::json(post_response(post).map_err(Error::wrap)?),
        Err(ModelError::EntityNotFound) => Ok(error_response(ErrorCode::NotFound)),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_that_is_no_budapest_midnight_is_an_error_and_not_another_day() {
        let post = |date: &str| PostRow {
            id: 1,
            title: "Próba".to_owned(),
            color: "#123456".to_owned(),
            index_image: None,
            author_name: None,
            featured: false,
            date: Some(date.parse().expect("an instant")),
            published: false,
        };
        let day = |date| post_response(post(date)).map(|post| post.date);
        assert_eq!(
            day("2026-10-23T22:00:00Z"),
            Ok(Some("2026-10-24".parse().expect("a day")))
        );
        assert!(day("2026-10-24T00:00:00Z").is_err());
    }
}
