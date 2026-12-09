//! The posts, „bejegyzések”, of the admin API (parity POS-L01 to POS-L03,
//! POS-F01): the list, `GET /api/admin/posts`, one post, `GET
//! /api/admin/posts/{id}`, the day that the post form fills in, `GET
//! /api/admin/posts/defaults`, and the two writes, `POST /api/admin/posts`
//! (create) and `PUT /api/admin/posts/{id}` (edit).
//!
//! The reads follow the shared admin list contract (recipe 11 of the project
//! skill), as the authors do: the query is checked against
//! [`crate::domain::posts::LIST`], and a refused one is a `422` envelope that
//! names the parameter. By default the latest post comes first and the
//! drafts without a date last; `q` searches the titles and the authors'
//! names, and `published=false` lists the drafts. A post in the trash is
//! neither listed nor read.
//!
//! The reads of posts and the writes answer the same [`PostResponse`], without
//! the post's body, which comes with the content tab of the post form. The index image goes out as
//! the root-relative address that the admin loads it from (ADR 0015 §3).
//!
//! The writes follow the shared write contract (recipe 12), as the authors'
//! do, in this order: the body is a [`PostRequest`] (an edit's may also have
//! `revert_of`), or `422 invalid_body`; its fields pass [`PostInput::check`],
//! or the first refused one is a `422` on that field, a missing date as `422
//! post.date_required` (ADR 0018 §1.3); the account may make the save
//! ([`check_post_save`], the writer lock of ADR 0018 §1.2), or `403
//! post.published_locked` or `403 post.featured_requires_publish`; its labels
//! and its author are live ones, or `422 field_unavailable_record` on
//! `label_ids` or `author_id` (POS-H11; `models::posts` says which labels it
//! asks about); a published post has a live author and an index image, or
//! `422 post.author_required` or `422 post.index_image_required`; and the
//! model writes the row, its labels, its revision and its activity entries in
//! one transaction (SHR-11, ADR 0011 §7), with the signed-in account as the
//! actor. They write the title, the description, the date, the labels, the
//! author, the colour, `featured` and `published`.
//!
//! The lock comes before what publishing needs, so that a writer learns that
//! the post is not theirs to publish and not which author is missing.
//!
//! The form opens a new post and an undated draft with today's date, which
//! [`defaults`] computes from the app clock in Europe/Budapest (ADR 0018 §1.3,
//! ADR 0010 point 7): an editor's PC may have a wrong clock or another zone.
//!
//! Who may call them: the reads ([`READ`]), the writes ([`WRITE`]) and the
//! history ([`HISTORY`], served by `super::history`) an account with `edit
//! posts` (ADR 0007 §4).

use axum::{
    Extension, Json,
    extract::{
        RawQuery,
        rejection::{JsonRejection, PathRejection},
    },
    http::StatusCode,
};
use loco_rs::{controller::middleware::request_id::LocoRequestId, prelude::*};
use sea_orm::DatabaseTransaction;

use super::{
    envelope_response, error_response, json_rejection_response, refusal_envelope, request_id_of,
    session::AdminSession,
};
use crate::{
    app::clock,
    domain::{
        activity::Actor,
        authz::{Permission, Requirement, check_post_save},
        budapest, list_query,
        media_rules::EntityImageFolder,
        posts::{LIST, PostFlags, PostInput, PostInputError},
        storage_rules, v1_params,
    },
    dtos::{
        admin::{
            error::{ErrorCode, ErrorEnvelope},
            list::{ListResponse, list_query_error_envelope},
            posts::{
                PostDefaultsResponse, PostRequest, PostResponse, post_input_envelope,
                post_save_refusal_code, publish_error_envelope,
            },
            write::UpdateRequest,
        },
        shared::{CalendarDate, WireTimeError},
    },
    models::posts::{self, PostRow},
};

/// What the post reads ask of the account: `edit posts` (ADR 0007 §4).
pub const READ: Requirement = Requirement::Permission(Permission::EditPosts);

/// What the post writes ask of the account: `edit posts` (ADR 0007 §4). Each
/// save also passes [`check_post_save`], which asks for `publish posts`.
pub const WRITE: Requirement = Requirement::Permission(Permission::EditPosts);

/// What a post's history asks of the account: `edit posts`, as the post list
/// does (ADR 0007 §4, „Előzmények”). Its routes are the generic ones of
/// `super::history`.
pub const HISTORY: Requirement = Requirement::Permission(Permission::EditPosts);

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
        description: post.description,
        color: post.color,
        index_image,
        label_ids: post.label_ids,
        author_id: post.author_id,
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

/// `GET /api/admin/posts/defaults`: the values that the post form fills in
/// for a new post and for a draft without a date.
///
/// - `ctx`: the application context; the handler takes the app clock from it.
///
/// It writes nothing: the date is stored with the save that sends it. The
/// path is no `{id}` of [`show`]: axum prefers the fixed segment, and an id is
/// a number.
///
/// # Errors
///
/// An internal error (`500`) when the app clock is missing or gives an instant
/// without a Budapest day of the years 0001 to 9999.
#[debug_handler]
pub async fn defaults(State(ctx): State<AppContext>) -> Result<Response> {
    let today = budapest::today(clock(&ctx)?.now()).map_err(Error::wrap)?;
    format::json(PostDefaultsResponse {
        date: CalendarDate::new(today).map_err(Error::wrap)?,
    })
}

/// The checked properties of a write's body.
///
/// - `request`: the body.
///
/// # Errors
///
/// The [`PostInputError`] of the first refused field.
fn checked(request: &PostRequest) -> std::result::Result<PostInput, PostInputError> {
    PostInput::check(
        &request.title,
        request.description.as_deref(),
        request.date.map(CalendarDate::date),
        request.label_ids.iter().copied(),
        request.author_id,
        &request.color,
        PostFlags {
            featured: request.featured,
            published: request.published,
        },
    )
}

/// The `422` envelope of a save that the model refused for what the request
/// asked: what a published post lacks, or a refusal that every resource
/// shares ([`refusal_envelope`]).
///
/// - `error`: the error of the model's write method.
///
/// `None` for every other error.
fn save_refusal_envelope(error: &ModelError) -> Option<ErrorEnvelope> {
    posts::refused_publish(error)
        .map(publish_error_envelope)
        .or_else(|| refusal_envelope(error))
}

/// The wire form of a post that `txn` has just saved, read with its author's
/// name and its labels, which the post's own row does not hold.
///
/// - `txn`: the save's transaction, not committed yet, so that the answer is
///   what this save stored.
/// - `id`: the post's id.
///
/// # Errors
///
/// An internal error when the database fails.
async fn saved_response(txn: &DatabaseTransaction, id: i64) -> Result<PostResponse> {
    let post = posts::Model::find_live_row_by_id(txn, id).await?;
    post_response(post).map_err(Error::wrap)
}

/// `POST /api/admin/posts`: creates a post, with its revision 1 and its
/// `create` entry, and answers `201 Created` with the saved post.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `session`: the checked admin session; its account is the actor, the
///   post's `created_by` and `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record.
/// - `body`: the JSON body, or why axum could not read it.
///
/// The refusals, in order: `422 invalid_body` (or `413 body_too_large`), a
/// `422` on the first refused field, the writer lock's `403` for an account
/// without `publish posts` that publishes or features the post
/// ([`check_post_save`]), `422 field_unavailable_record` on the labels or the
/// author, and what a published post lacks, `422 post.author_required` or
/// `422 post.index_image_required`. A refused save writes nothing.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// revision or activity entry, which rolls the whole save back.
#[debug_handler]
pub async fn create(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    body: std::result::Result<Json<PostRequest>, JsonRejection>,
) -> Result<Response> {
    let request = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let input = match checked(&request) {
        Ok(input) => input,
        Err(error) => return Ok(envelope_response(post_input_envelope(&error))),
    };
    // A new post starts as a draft that is not featured.
    if let Err(refusal) = check_post_save(&session.grants, PostFlags::default(), input.flags()) {
        return Ok(error_response(post_save_refusal_code(refusal)));
    }
    let actor = Actor::User(session.user.id);
    let request_id = request_id_of(request_id);
    // A failed write drops `txn`, which rolls the row, its labels, the
    // revision and the entry back together (ADR 0011 §7).
    let txn = ctx.db.begin().await?;
    let post = match posts::Model::create(&txn, actor, &input, request_id).await {
        Ok(post) => post,
        Err(error) => match save_refusal_envelope(&error) {
            Some(envelope) => {
                txn.rollback().await?;
                return Ok(envelope_response(envelope));
            }
            None => return Err(error.into()),
        },
    };
    let response = saved_response(&txn, post.id).await?;
    txn.commit().await?;
    format::render().status(StatusCode::CREATED).json(response)
}

/// `PUT /api/admin/posts/{id}`: saves the properties of a live post, with
/// its next revision and an `update` entry that lists the changed fields, and
/// answers `200` with the saved post. With `revert_of` in the body, the
/// revision and the entry are a `revert` (ADR 0011 §4). A save that publishes
/// or unpublishes the post also writes a `publish` or `unpublish` entry.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `session`: the checked admin session; its account is the actor, the
///   post's `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record.
/// - `id`: the path's id, as text, or why axum could not read it.
/// - `body`: the JSON body, or why axum could not read it.
///
/// The refusals, in order: `404 not_found` for an id that cannot name a post,
/// `422 invalid_body` (or `413 body_too_large`), a `422` on the first refused
/// field, `404 not_found` for a post that is missing or in the trash, and for
/// an account without `publish posts` the writer lock ([`check_post_save`]):
/// `403 post.published_locked` for a post that is published or would be, and
/// `403 post.featured_requires_publish` for a changed `featured`. Then `422
/// field_unavailable_record` on the labels or the author, what a published
/// post lacks, `422 post.author_required` or `422 post.index_image_required`,
/// and `422 invalid_revert_of` for a revision that the post does not have. A
/// refused save writes nothing.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// revision or activity entry, which rolls the whole save back.
#[debug_handler]
pub async fn update(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
    body: std::result::Result<Json<UpdateRequest<PostRequest>>, JsonRejection>,
) -> Result<Response> {
    let Some(id) = id.ok().and_then(|Path(id)| v1_params::id(&id).ok()) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let UpdateRequest {
        fields: request,
        revert_of,
    } = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let input = match checked(&request) {
        Ok(input) => input,
        Err(error) => return Ok(envelope_response(post_input_envelope(&error))),
    };
    let actor = Actor::User(session.user.id);
    let request_id = request_id_of(request_id);
    let txn = ctx.db.begin().await?;
    // The row is locked, so the flags that the rule compares stay as they are
    // until this save is committed.
    let saved = match posts::Model::lock_live_by_id(&txn, id).await {
        Ok(post) => {
            let stored = PostFlags {
                featured: post.featured,
                published: post.published,
            };
            if let Err(refusal) = check_post_save(&session.grants, stored, input.flags()) {
                txn.rollback().await?;
                return Ok(error_response(post_save_refusal_code(refusal)));
            }
            post.into_active_model()
                .edit(&txn, actor, &input, revert_of, request_id)
                .await
        }
        Err(error) => Err(error),
    };
    match saved {
        Ok(post) => {
            let response = saved_response(&txn, post.id).await?;
            txn.commit().await?;
            format::json(response)
        }
        Err(ModelError::EntityNotFound) => {
            txn.rollback().await?;
            Ok(error_response(ErrorCode::NotFound))
        }
        Err(error) => match save_refusal_envelope(&error) {
            Some(envelope) => {
                txn.rollback().await?;
                Ok(envelope_response(envelope))
            }
            None => Err(error.into()),
        },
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
            description: None,
            color: "#123456".to_owned(),
            index_image: None,
            label_ids: Vec::new(),
            author_id: None,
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
