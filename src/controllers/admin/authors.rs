//! The authors, „szerzők”, of the admin API (parity AUT-01 to AUT-03): the
//! list, `GET /api/admin/authors`, one author, `GET /api/admin/authors/{id}`,
//! and the writes, `POST /api/admin/authors` (create),
//! `PUT /api/admin/authors/{id}` (edit) and
//! `POST /api/admin/authors/{id}/image` (a new image).
//!
//! The reads follow the shared admin list contract (recipe 11 of the project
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
//! The create and the edit follow the shared write contract (recipe 12), as
//! the labels' do, in this order: the body is an [`AuthorRequest`], or for an
//! edit an [`AuthorEditRequest`] that may also have `revert_of`, or it is
//! `422 invalid_body`; its text fields pass [`AuthorInput::check`], or the
//! first refused one is a `422` on that field; and the model writes the row,
//! its revision and its activity entry in one transaction (ADR 0011 §7), with
//! the signed-in account as the actor.
//!
//! **The image** (AUT-03) is uploaded on its own, as one multipart file part
//! (`super::media`): [`upload_image`] stores the optimised file under a new
//! random name and then saves it on the author, with a revision of its own. An
//! edit sends the image's address along: it keeps the image, clears it, or
//! brings an earlier one back from the author's history, and can name no other
//! file. No write here removes the file of an image that it replaces or
//! clears: the author's revisions still show it (ADR 0011 §6).
//!
//! Who may call them: the reads ([`READ`]) an account with `edit authors`, or
//! with `edit posts`, whose post form picks an author from this list (ADR
//! 0007 §4); the writes ([`WRITE`]) and the history ([`HISTORY`], served by
//! `super::history`) `edit authors` only. The access map offers every author
//! action to `edit authors` alone (`crate::domain::authz::RESOURCE_ACCESS`).

use axum::{
    Extension, Json,
    extract::{
        Multipart, RawQuery,
        multipart::MultipartRejection,
        rejection::{JsonRejection, PathRejection},
    },
    http::StatusCode,
};
use loco_rs::{controller::middleware::request_id::LocoRequestId, prelude::*};

use super::{
    envelope_response, error_response, json_rejection_response,
    media::{ImageFailure, MediaUploads, media_uploads, store_image_part},
    request_id_of,
    session::AdminSession,
};
use crate::{
    domain::{
        activity::Actor,
        authors::{AuthorInput, LIST},
        authz::{Permission, Requirement},
        list_query,
        media_rules::EntityImageFolder,
        storage_rules, v1_params,
    },
    dtos::admin::{
        authors::{AuthorEditRequest, AuthorRequest, AuthorResponse},
        error::ErrorCode,
        list::{ListResponse, list_query_error_envelope},
        write::{UpdateRequest, field_error_envelope, revert_of_envelope},
    },
    models::{
        authors, media::StoredImage, owned_files::refused_field, revisions::unknown_revert_of,
    },
};

/// What the author reads ask of the account: `edit authors`, or `edit posts`
/// for the post form's author picker (ADR 0007 §4).
pub const READ: Requirement =
    Requirement::AnyPermission(&[Permission::EditAuthors, Permission::EditPosts]);

/// What the author writes ask of the account: `edit authors` (ADR 0007 §4).
pub const WRITE: Requirement = Requirement::Permission(Permission::EditAuthors);

/// What an author's history asks of the account: `edit authors`, which the
/// access map offers the author list to (ADR 0007 §4, „Előzmények”). Its
/// routes are the generic ones of `super::history`.
pub const HISTORY: Requirement = Requirement::Permission(Permission::EditAuthors);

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

/// `POST /api/admin/authors`: creates an author, with its revision 1 and its
/// `create` entry, and answers `201 Created` with the saved author.
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `session`: the checked admin session; its account is the actor, the
///   author's `created_by` and `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record.
/// - `body`: the JSON body, or why axum could not read it.
///
/// The refusals, in order: `422 invalid_body` (or `413 body_too_large`), and
/// a `422` on the first refused field. A refused save writes nothing.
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
    body: std::result::Result<Json<AuthorRequest>, JsonRejection>,
) -> Result<Response> {
    let request = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let input = match AuthorInput::check(&request.name, request.description.as_deref()) {
        Ok(input) => input,
        Err(error) => return Ok(envelope_response(field_error_envelope(&error))),
    };
    let actor = Actor::User(session.user.id);
    let request_id = request_id_of(request_id);
    // A failed write drops `txn`, which rolls the row, the revision and the
    // entry back together (ADR 0011 §7).
    let txn = ctx.db.begin().await?;
    let author = authors::Model::create(&txn, actor, &input, request_id).await?;
    txn.commit().await?;
    format::render()
        .status(StatusCode::CREATED)
        .json(author_response(author))
}

/// `PUT /api/admin/authors/{id}`: saves the name, the description and the
/// image of a live author, with its next revision and an `update` entry that
/// lists the changed fields, and answers `200` with the saved author. With
/// `revert_of` in the body, the revision and the entry are a `revert` (ADR
/// 0011 §4). The image is kept, cleared or brought back from the author's
/// history, never a new file ([`upload_image`]).
///
/// - `ctx`: the application context; the handler takes the database from
///   it.
/// - `session`: the checked admin session; its account is the actor, the
///   author's `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record.
/// - `id`: the path's id, as text, or why axum could not read it.
/// - `body`: the JSON body, or why axum could not read it.
///
/// The refusals, in order: `404 not_found` for an id that cannot name an
/// author, `422 invalid_body` (or `413 body_too_large`), a `422` on the first
/// refused text field, `404 not_found` for an author that is missing or in the
/// trash, `422 field_unknown_image` for an image that the author never had,
/// and `422 invalid_revert_of` for a revision that the author does not have. A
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
    body: std::result::Result<Json<UpdateRequest<AuthorEditRequest>>, JsonRejection>,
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
    let input = match AuthorInput::check(&request.name, request.description.as_deref()) {
        Ok(input) => input,
        Err(error) => return Ok(envelope_response(field_error_envelope(&error))),
    };
    let actor = Actor::User(session.user.id);
    let request_id = request_id_of(request_id);
    let image = request.image.as_deref();
    let txn = ctx.db.begin().await?;
    // The edit reads and writes only a live row, so an author trashed between
    // this read and the write is a `404` too.
    let saved = match authors::Model::find_live_by_id(&txn, id).await {
        Ok(author) => {
            author
                .into_active_model()
                .edit(&txn, actor, &input, image, revert_of, request_id)
                .await
        }
        Err(error) => Err(error),
    };
    match saved {
        Ok(author) => {
            txn.commit().await?;
            format::json(author_response(author))
        }
        Err(ModelError::EntityNotFound) => {
            txn.rollback().await?;
            Ok(error_response(ErrorCode::NotFound))
        }
        Err(error) => {
            let refusal = refused_field(&error)
                .map(|refused| field_error_envelope(&refused))
                .or_else(|| unknown_revert_of(&error).map(revert_of_envelope));
            match refusal {
                Some(envelope) => {
                    txn.rollback().await?;
                    Ok(envelope_response(envelope))
                }
                None => Err(error.into()),
            }
        }
    }
}

/// `POST /api/admin/authors/{id}/image`: stores the uploaded image, makes it
/// the image of a live author, with the author's next revision and an
/// `update` entry, and answers `200` with the saved author.
///
/// - `ctx`: the application context; the handler takes the database and the
///   [`MediaUploads`] from it.
/// - `session`: the checked admin session; its account is the actor, the
///   author's `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record.
/// - `id`: the path's id, as text, or why axum could not read it.
/// - `multipart`: the request's multipart reader, or why axum refused it.
///
/// The refusals, in order: `404 not_found` for an author that is missing or in
/// the trash, before the body is read, and the upload's own
/// (`super::media::upload_error_envelope`). A refused upload changes nothing.
/// An author that goes to the trash while its image arrives is a `404` too.
///
/// # Errors
///
/// An internal error (`500`) when the database or the volume fails.
#[debug_handler]
pub async fn upload_image(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
    multipart: std::result::Result<Multipart, MultipartRejection>,
) -> Result<Response> {
    let uploads = media_uploads(&ctx)?;
    let actor = Actor::User(session.user.id);
    let request_id = request_id_of(request_id);
    let record = uploads.metrics.start();
    let id = id.ok().and_then(|Path(id)| v1_params::id(&id).ok());
    match save_image(&ctx.db, &uploads, actor, request_id, id, multipart).await {
        Ok((author, stored)) => {
            record.stored(
                stored.received_bytes,
                stored.stored_bytes,
                Some(stored.optimise_time),
            );
            format::json(author_response(author))
        }
        Err(failure) => {
            record.end(failure.outcome());
            failure.response()
        }
    }
}

/// The work of [`upload_image`]: the saved author and its stored file.
///
/// - `db`: the pool. No connection is held while the body arrives and the
///   image is optimised, which can take minutes.
/// - `uploads`: the upload handles.
/// - `actor`: who uploads.
/// - `request_id`: Loco's request id, if any.
/// - `id`: the author's id, or `None` when the path cannot name one.
/// - `multipart`: as [`upload_image`] got it.
async fn save_image(
    db: &DatabaseConnection,
    uploads: &MediaUploads,
    actor: Actor,
    request_id: Option<String>,
    id: Option<i64>,
    multipart: std::result::Result<Multipart, MultipartRejection>,
) -> std::result::Result<(authors::Model, StoredImage), ImageFailure> {
    let id = id.ok_or(ModelError::EntityNotFound)?;
    let author = authors::Model::find_live_by_id(db, id).await?;
    let stored = store_image_part(multipart, EntityImageFolder::AuthorImages, uploads).await?;
    let value = stored.stored_value.clone();
    // The whole transaction: without a free connection, or when the commit
    // fails, the file stays behind just as it does when the author is gone.
    let saved = async {
        let txn = db.begin().await?;
        let saved = author
            .into_active_model()
            .set_image(&txn, actor, value, request_id)
            .await?;
        txn.commit().await?;
        Ok::<_, ModelError>(saved)
    }
    .await
    .inspect_err(|error| {
        tracing::warn!(
            author_id = id,
            path = %stored.path,
            %error,
            "the author's new image was stored but not saved; its file may be left as an orphan"
        );
    })?;
    Ok((saved, stored))
}
