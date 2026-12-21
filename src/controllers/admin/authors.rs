//! The authors, „szerzők”, of the admin API (parity AUT-01 to AUT-04): the
//! list, `GET /api/admin/authors`, one author, `GET /api/admin/authors/{id}`,
//! the writes, `POST /api/admin/authors` (create),
//! `PUT /api/admin/authors/{id}` (edit) and
//! `POST /api/admin/authors/{id}/image` (a new image), and the trash:
//! `DELETE /api/admin/authors/{id}`, `POST .../{id}/restore` and
//! `POST .../{id}/purge`.
//!
//! The reads follow the shared admin list contract (recipe 11 of the project
//! skill), as the labels do: the query is checked against
//! [`crate::domain::authors::LIST`], and a refused one is a `422` envelope
//! that names the parameter. By default the authors come by name in the
//! Hungarian alphabet (ADR 0020 §4), then by id descending (SHR-03), 25 to a
//! page (SHR-02), and `q` searches their names and descriptions (SHR-04). An
//! author in the trash is neither listed nor read, but for `trashed=true`,
//! the list's „Lomtár” filter (ADR 0011 §8), as for the labels.
//!
//! An author's image goes out as the root-relative address that the admin
//! loads it from, `/storage/authors_images/<file name>` (ADR 0015 §3). A
//! stored image value that names no file below the media root goes out as no
//! image, with a warning that names the author, logged once per author and
//! server process through the once-log that the public API shares
//! (`crate::controllers::row_warnings`): a list loaded again and again does
//! not repeat it (research: DECISIONS R77 (D358)). The public post logs its
//! own warning about the same row once too, under a kind of its own. The
//! form then sends no image, so the next save clears the column; the value
//! stays in the author's revisions. A restart forgets what was logged, so the
//! warning comes once more after one while the value is stored.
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
//! **The trash** follows the shared convention (recipe 13) as the labels' does
//! (`super::labels`, also for the bulk routes and the global trash), with the
//! two rules of AUT-04: the delete is `409 author.has_live_posts` while a live
//! post has the author, and the purge `409 author.has_posts` while any post
//! has it, one in the trash included; both name the posts. A purge removes the
//! files of the author's images after its commit, with a `DeleteOwnedFiles`
//! job (`crate::workers::delete_owned_files`; ADR 0011 §6, parity SHR-15).
//!
//! Who may call them: the reads ([`READ`]) an account with `edit authors`, or
//! with `edit posts`, whose post form picks an author from this list (ADR
//! 0007 §4), which shows live authors only, so the list of the trash asks for
//! [`WRITE`]; the writes, the delete and the restore ([`WRITE`]) and the
//! history ([`HISTORY`], served by `super::history`) `edit authors` only; the
//! purge ([`PURGE`]) the `admin` role only. The access map offers every other
//! author action to `edit authors` alone
//! (`crate::domain::authz::RESOURCE_ACCESS`).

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
use sea_orm::sea_query::SelectStatement;

use super::{
    envelope_response, error_response,
    history::deletion_response,
    json_rejection_response,
    media::{
        ImageFailure, MediaUploads, discard_rest, media_uploads, opened, store_image_part,
        version_part,
    },
    refusal_envelope, request_id_of,
    session::AdminSession,
    trash::{StepCaller, StepOutcome, TrashedType},
};
use crate::{
    controllers::{
        error::HandlerResult,
        row_warnings::{ADMIN_IMAGE, RowWarning, RowWarnings, row_warnings},
    },
    domain::{
        activity::Actor,
        authors::{AuthorInput, LIST},
        authz::{Permission, Requirement},
        list_query,
        media_rules::EntityImageFolder,
        storage_rules, v1_params,
    },
    dtos::admin::{
        authors::{AuthorEditRequest, AuthorRequest, AuthorResponse, has_posts_envelope},
        error::{ErrorCode, ErrorEnvelope},
        list::{ListResponse, list_query_error_envelope},
        write::{UpdateRequest, field_error_envelope},
    },
    models::{
        authors::{self, posts_in_the_way},
        global_trash::trashed_rows,
        media::StoredImage,
        stale_save::{self, BasedOn},
    },
    workers::delete_owned_files::{commit_then_enqueue, owned_files},
};

/// What the author reads ask of the account: `edit authors`, or `edit posts`
/// for the post form's author picker (ADR 0007 §4).
pub const READ: Requirement =
    Requirement::AnyPermission(&[Permission::EditAuthors, Permission::EditPosts]);

/// What the author writes, the delete and the restore among them, ask of the
/// account: `edit authors` (ADR 0007 §4).
pub const WRITE: Requirement = Requirement::Permission(Permission::EditAuthors);

/// What an author's history asks of the account: `edit authors`, which the
/// access map offers the author list to (ADR 0007 §4, „Előzmények”). Its
/// routes are the generic ones of `super::history`.
pub const HISTORY: Requirement = Requirement::Permission(Permission::EditAuthors);

/// What the permanent delete of an author asks of the account: the `admin`
/// role, which no permission stands in for (ADR 0007 §2, ADR 0011 §6).
pub const PURGE: Requirement = Requirement::AdminRole;

/// The author id of a record route's path, or `None` when it cannot name an
/// author (the public API's id rule, `crate::domain::v1_params::id`).
///
/// - `id`: the path's id, as text, or why axum could not read it.
fn author_id(id: std::result::Result<Path<String>, PathRejection>) -> Option<i64> {
    id.ok().and_then(|Path(id)| v1_params::id(&id).ok())
}

/// The table of an author's warnings ([`RowWarning::table`]).
const AUTHORS: &str = "authors";

/// The wire form of an author: the allow-listed columns only (ADR 0005).
///
/// - `warnings`: the once-log of the row warnings, which the process shares
///   (`crate::controllers::row_warnings`).
/// - `author`: the stored row.
///
/// A stored image value that cannot name a file below the media root is
/// answered as no image: one bad row must not fail the whole list. A
/// warning that names the author's id says so the first time that the
/// process answers the row, and never again until it restarts, however
/// often a list or a record shows it (research: DECISIONS R77 (D358)).
fn author_response(warnings: &RowWarnings, author: authors::Model) -> AuthorResponse {
    let image = author.image.and_then(|stored| {
        storage_rules::entity_image_url(EntityImageFolder::AuthorImages, &stored)
            .inspect_err(|error| {
                if warnings.first(RowWarning {
                    table: AUTHORS,
                    id: author.id,
                    kind: ADMIN_IMAGE,
                }) {
                    tracing::warn!(
                        author_id = author.id,
                        %error,
                        "the author's stored image names no file; answering no image"
                    );
                }
            })
            .ok()
    });
    AuthorResponse {
        id: author.id,
        name: author.name,
        description: author.description,
        image,
        version: author.updated_at.to_utc(),
        deleted: None,
    }
}

/// `GET /api/admin/authors`: one page of the live authors, or of those in the
/// trash, and their total.
///
/// - `ctx`: the application context; the handler takes the database and
///   the once-log of the row warnings from it.
/// - `session`: the checked admin session; its grants decide whether it may
///   see the trash.
/// - `raw`: the query string, still encoded: `page`, `perPage`, `sort`,
///   `order`, the `id` filter, the search `q` and the trash filter `trashed`
///   (`crate::domain::authors::LIST`).
///
/// A query that the list contract refuses answers its `422` envelope before
/// the database is asked anything, and so does `403 forbidden` for the trash
/// when the account does not meet [`WRITE`]: the route lets `edit posts` in
/// for the author picker, which never shows the trash (ADR 0011 §8).
///
/// # Errors
///
/// An internal error (`500`) when the database fails, or for a context
/// without the once-log.
#[debug_handler]
pub async fn list(
    State(ctx): State<AppContext>,
    session: AdminSession,
    RawQuery(raw): RawQuery,
) -> HandlerResult {
    let query = match list_query::parse(&LIST, raw.as_deref()) {
        Ok(query) => query,
        Err(error) => return Ok(envelope_response(list_query_error_envelope(&error))),
    };
    let warnings = row_warnings(&ctx)?;
    if query.in_trash() {
        if !WRITE.is_met_by(&session.grants) {
            return Ok(error_response(ErrorCode::Forbidden));
        }
        let page = authors::Model::list_trashed_page(&ctx.db, &query).await?;
        let trashed = |(author, deletion)| AuthorResponse {
            deleted: Some(deletion_response(deletion)),
            ..author_response(&warnings, author)
        };
        return Ok(format::json(ListResponse {
            data: page.rows.into_iter().map(trashed).collect(),
            total: page.total,
        })?);
    }
    let page = authors::Model::list_live_page(&ctx.db, &query).await?;
    Ok(format::json(ListResponse {
        data: page
            .rows
            .into_iter()
            .map(|author| author_response(&warnings, author))
            .collect(),
        total: page.total,
    })?)
}

/// `GET /api/admin/authors/{id}`: one live author.
///
/// - `ctx`: the application context; the handler takes the database and
///   the once-log of the row warnings from it.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no live author, or that cannot name one (the public
/// API's id rule, `crate::domain::v1_params::id`), answers `404 not_found`,
/// never axum's plain-text `400`.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, or for a context
/// without the once-log.
#[debug_handler]
pub async fn show(
    State(ctx): State<AppContext>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = author_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let warnings = row_warnings(&ctx)?;
    match authors::Model::find_live_by_id(&ctx.db, id).await {
        Ok(author) => Ok(format::json(author_response(&warnings, author))?),
        Err(ModelError::EntityNotFound) => Ok(error_response(ErrorCode::NotFound)),
        Err(error) => Err(error.into()),
    }
}

/// `POST /api/admin/authors`: creates an author, with its revision 1 and its
/// `create` entry, and answers `201 Created` with the saved author.
///
/// - `ctx`: the application context; the handler takes the database and
///   the once-log of the row warnings from it.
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
/// revision or activity entry, which rolls the whole save back, or for a
/// context without the once-log, which is refused before the save starts.
#[debug_handler]
pub async fn create(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    body: std::result::Result<Json<AuthorRequest>, JsonRejection>,
) -> HandlerResult {
    let request = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let input = match AuthorInput::check(&request.name, request.description.as_deref()) {
        Ok(input) => input,
        Err(error) => return Ok(envelope_response(field_error_envelope(&error))),
    };
    let warnings = row_warnings(&ctx)?;
    let actor = Actor::User(session.user.id);
    let request_id = request_id_of(request_id);
    // A failed write drops `txn`, which rolls the row, the revision and the
    // entry back together (ADR 0011 §7).
    let txn = ctx.db.begin().await?;
    let author = authors::Model::create(&txn, actor, &input, request_id).await?;
    txn.commit().await?;
    Ok(format::render()
        .status(StatusCode::CREATED)
        .json(author_response(&warnings, author))?)
}

/// `PUT /api/admin/authors/{id}`: saves the name, the description and the
/// image of a live author, with its next revision and an `update` entry that
/// lists the changed fields, and answers `200` with the saved author. With
/// `revert_of` in the body, the revision and the entry are a `revert` (ADR
/// 0011 §4). The image is kept, cleared or brought back from the author's
/// history, never a new file ([`upload_image`]).
/// The body states the version of the author that the form read (`version`,
/// and `overwrite` to save over a newer one on purpose; ADR 0064).
///
/// - `ctx`: the application context; the handler takes the database and
///   the once-log of the row warnings from it.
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
/// trash, `409 record_changed` when the author was saved again after the
/// version that the body states, `422 field_unknown_image` for an image that the author never had,
/// and `422 invalid_revert_of` for a revision that the author does not have. A
/// refused save writes nothing.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// revision or activity entry, which rolls the whole save back, or for a
/// context without the once-log, which is refused before the save starts.
#[debug_handler]
pub async fn update(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
    body: std::result::Result<Json<UpdateRequest<AuthorEditRequest>>, JsonRejection>,
) -> HandlerResult {
    let Some(id) = author_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let UpdateRequest {
        fields: request,
        revert_of,
        based_on,
    } = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let input = match AuthorInput::check(&request.name, request.description.as_deref()) {
        Ok(input) => input,
        Err(error) => return Ok(envelope_response(field_error_envelope(&error))),
    };
    let warnings = row_warnings(&ctx)?;
    let actor = Actor::User(session.user.id);
    let request_id = request_id_of(request_id);
    let image = request.image.as_deref();
    let txn = ctx.db.begin().await?;
    // The row stays locked from the version check to the commit, so no other
    // save comes in between (ADR 0064). The edit reads and writes only a live
    // row, so an author trashed meanwhile is a `404` too.
    let saved = async {
        stale_save::lock_and_check::<authors::Entity>(&txn, id, based_on).await?;
        authors::Model::find_live_by_id(&txn, id)
            .await?
            .into_active_model()
            .edit(&txn, actor, &input, image, revert_of, request_id)
            .await
    }
    .await;
    match saved {
        Ok(author) => {
            txn.commit().await?;
            Ok(format::json(author_response(&warnings, author))?)
        }
        Err(ModelError::EntityNotFound) => {
            txn.rollback().await?;
            Ok(error_response(ErrorCode::NotFound))
        }
        Err(error) => match refusal_envelope(&error) {
            Some(envelope) => {
                txn.rollback().await?;
                Ok(envelope_response(envelope))
            }
            None => Err(error.into()),
        },
    }
}

/// `POST /api/admin/authors/{id}/image`: stores the uploaded image, makes it
/// the image of a live author, with the author's next revision and an
/// `update` entry, and answers `200` with the saved author.
///
/// - `ctx`: the application context; the handler takes the database, the
///   [`MediaUploads`] and the once-log of the row warnings from it.
/// - `session`: the checked admin session; its account is the actor, the
///   author's `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record.
/// - `id`: the path's id, as text, or why axum could not read it.
/// - `multipart`: the request's multipart reader, or why axum refused it. Its
///   parts are `fields`, the version of the author that the editor saw (a
///   `VersionRequest`, ADR 0064), and then `file`, the image
///   (`super::media`).
///
/// The refusals, in order: `404 not_found` for an id that cannot name an
/// author and for an author that is missing or in the trash, both before the
/// body is read, then `422 invalid_body` for a request whose first part is
/// not the version, and `409 record_changed` when the author was saved again
/// after the version, both before the file is read, and the upload's own
/// (`super::media::upload_error_envelope`). A refused upload changes nothing.
/// An author that goes to the trash, or is saved again, while its image
/// arrives is refused so too.
///
/// # Errors
///
/// An internal error (`500`) when the database or the volume fails, or for a
/// context without the once-log, which is refused before the body is read.
#[debug_handler]
pub async fn upload_image(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
    multipart: std::result::Result<Multipart, MultipartRejection>,
) -> HandlerResult {
    let uploads = media_uploads(&ctx)?;
    let warnings = row_warnings(&ctx)?;
    let actor = Actor::User(session.user.id);
    let request_id = request_id_of(request_id);
    let record = uploads.metrics.start();
    let id = author_id(id);
    match save_image(&ctx.db, &uploads, actor, request_id, id, multipart).await {
        Ok((author, stored)) => {
            record.stored(
                stored.received_bytes,
                stored.stored_bytes,
                Some(stored.optimise_time),
            );
            Ok(format::json(author_response(&warnings, author))?)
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
    // Before the body: a missing author is refused without reading it.
    let author = authors::Model::find_live_by_id(db, id).await?;
    let mut multipart = opened(multipart)?;
    let based_on = match unchanged_author(&author, &mut multipart).await {
        Ok(based_on) => based_on,
        Err(failure) => {
            discard_rest(multipart).await;
            return Err(failure);
        }
    };
    let stored = store_image_part(multipart, EntityImageFolder::AuthorImages, uploads).await?;
    let value = stored.stored_value.clone();
    // The whole transaction: without a free connection, or when the commit
    // fails, the file stays behind just as it does when the author is gone.
    let saved = async {
        let txn = db.begin().await?;
        // Compared again on the locked row: the author may have been saved
        // while the file arrived.
        stale_save::lock_and_check::<authors::Entity>(&txn, id, based_on).await?;
        let saved = authors::Model::find_live_by_id(&txn, id)
            .await?
            .into_active_model()
            .set_image(&txn, actor, value, request_id)
            .await?;
        txn.commit().await?;
        Ok::<_, ModelError>(saved)
    }
    .await
    .map_err(refused_or_failed)
    .inspect_err(|failure| {
        tracing::warn!(
            author_id = id,
            path = %stored.path,
            error = %failure,
            "the author's new image was stored but not saved; its file may be left as an orphan"
        );
    })?;
    Ok((saved, stored))
}

/// The version that an image upload of a live author is based on, read from
/// the request's first part and compared with the author's before the file is
/// read, so that a refused upload neither optimises the file nor leaves it
/// behind. The author was read without a lock: only the comparison on the
/// locked row, after the file, lets the upload save.
///
/// - `author`: the live author, as read before the body.
/// - `multipart`: the request's reader, at its start.
///
/// # Errors
///
/// The refusals of [`upload_image`] that come after the author's lookup and
/// before the file.
async fn unchanged_author(
    author: &authors::Model,
    multipart: &mut Multipart,
) -> std::result::Result<BasedOn, ImageFailure> {
    let based_on = version_part(multipart).await?;
    stale_save::check_stored(author.updated_at, based_on).map_err(refused_or_failed)?;
    Ok(based_on)
}

/// The failure of an image save that the model refused for what the request
/// asked, such as `409 record_changed` ([`refusal_envelope`]), or that failed.
///
/// - `error`: the model's error.
fn refused_or_failed(error: ModelError) -> ImageFailure {
    match refusal_envelope(&error) {
        Some(envelope) => ImageFailure::Refused(envelope),
        None => ImageFailure::Record(error),
    }
}

/// `DELETE /api/admin/authors/{id}`: moves a live author to the trash, with a
/// `delete` entry and no revision, and answers `200` with the author. Its
/// image's file stays.
///
/// - `ctx`: the application context; the handler takes the database and
///   the once-log of the row warnings from it.
/// - `session`: the checked admin session; its account is the actor, the
///   author's `deleted_by`.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// The refusals: `404 not_found` for an id that names no live author, or that
/// cannot name one, and `409 author.has_live_posts` while a live post, a draft
/// included, has the author; it names the posts. A refused delete writes
/// nothing.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// activity entry, which rolls the delete back, or for a context without the
/// once-log, which is refused before the step starts.
#[debug_handler]
pub async fn delete(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = author_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let warnings = row_warnings(&ctx)?;
    let actor = Actor::User(session.user.id);
    match delete_author(&ctx.db, actor, request_id_of(request_id), id).await? {
        Ok(author) => Ok(format::json(author_response(&warnings, author))?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// `POST /api/admin/authors/{id}/restore`: brings an author back from the
/// trash, with a `restore` entry and no revision, and answers `200` with the
/// author.
///
/// - `ctx`: the application context; the handler takes the database and
///   the once-log of the row warnings from it.
/// - `session`: the checked admin session; its account is the actor, the
///   author's `updated_by`.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no author in the trash, or that cannot name one, answers
/// `404 not_found`.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// activity entry, which rolls the restore back, or for a context without
/// the once-log, which is refused before the step starts.
#[debug_handler]
pub async fn restore(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = author_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let warnings = row_warnings(&ctx)?;
    let actor = Actor::User(session.user.id);
    match restore_author(&ctx.db, actor, request_id_of(request_id), id).await? {
        Ok(author) => Ok(format::json(author_response(&warnings, author))?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// `POST /api/admin/authors/{id}/purge`, „Végleges törlés”: deletes an author
/// in the trash for good, with its revisions, writes a `purge` entry, and
/// answers `204 No Content` (ADR 0011 §6). The files of its images go with a
/// queue job after the commit; one that fails leaves them behind, and the
/// author is deleted all the same.
///
/// - `ctx`: the application context; the handler takes the database, the
///   file-owner registry and the queue from it.
/// - `session`: the checked admin session, of an account with the `admin`
///   role ([`PURGE`]); its account is the actor.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// The refusals: `404 not_found` for an id that names no author in the trash,
/// a live author's included, or that cannot name one, and
/// `409 author.has_posts` while a post, live or in the trash, has the author;
/// it names the posts. A refused purge writes nothing.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// activity entry, which rolls the purge back.
#[debug_handler]
pub async fn purge(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = author_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match purge_author(&ctx, actor, request_id_of(request_id), id).await? {
        Ok(()) => Ok(format::render().status(StatusCode::NO_CONTENT).empty()?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// The envelope of a trash step that the model refused: `404 not_found` for
/// an author on the other side of the trash or missing, and a `409` for posts
/// in the way.
///
/// - `error`: the model's error.
/// - `has_posts`: the step's code for posts in the way.
///
/// # Errors
///
/// `error` itself, as an internal error, when it is no refusal.
fn step_refusal(error: ModelError, has_posts: ErrorCode) -> Result<ErrorEnvelope> {
    if matches!(error, ModelError::EntityNotFound) {
        return Ok(ErrorEnvelope::new(ErrorCode::NotFound));
    }
    match posts_in_the_way(&error) {
        Some(posts) => Ok(has_posts_envelope(has_posts, posts)),
        None => Err(error.into()),
    }
}

/// Moves one author to the trash in a transaction of its own, for [`delete`]
/// and for the bulk delete ([`AuthorTrash`]): the deleted author, or the
/// refusal that [`delete`] documents.
///
/// - `db`: the pool.
/// - `actor`: who deletes it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the author's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn delete_author(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<authors::Model>> {
    let txn = db.begin().await?;
    let deleted = match authors::Model::find_live_by_id(&txn, id).await {
        Ok(author) => {
            author
                .into_active_model()
                .move_to_trash(&txn, actor, request_id)
                .await
        }
        Err(error) => Err(error),
    };
    match deleted {
        Ok(author) => {
            txn.commit().await?;
            Ok(Ok(author))
        }
        Err(error) => {
            let refusal = step_refusal(error, ErrorCode::AuthorHasLivePosts)?;
            txn.rollback().await?;
            Ok(Err(refusal))
        }
    }
}

/// Restores one author in a transaction of its own, for [`restore`], the bulk
/// restore and the global trash ([`AuthorTrash`]): the restored author, or the
/// refusal that [`restore`] documents.
///
/// - `db`: the pool.
/// - `actor`: who restores it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the author's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn restore_author(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<authors::Model>> {
    let txn = db.begin().await?;
    let restored = match authors::Model::find_trashed_by_id(&txn, id).await {
        Ok(author) => {
            author
                .into_active_model()
                .restore(&txn, actor, request_id)
                .await
        }
        Err(error) => Err(error),
    };
    match restored {
        Ok(author) => {
            txn.commit().await?;
            Ok(Ok(author))
        }
        Err(ModelError::EntityNotFound) => {
            txn.rollback().await?;
            Ok(Err(ErrorEnvelope::new(ErrorCode::NotFound)))
        }
        Err(error) => Err(error.into()),
    }
}

/// Deletes one author for good in a transaction of its own and enqueues the
/// removal of its images' files, for [`purge`] and for the global trash
/// ([`AuthorTrash`]), or says why not, as [`purge`] documents.
///
/// - `ctx`: the application context, whose queue takes the job.
/// - `actor`: who deletes it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the author's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn purge_author(
    ctx: &AppContext,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<()>> {
    let owners = owned_files(ctx)?.owners;
    // The purge marks this transaction as a permanent delete, so it is the
    // outermost one (`activity_log::with_permanent_delete_flag`).
    let txn = ctx.db.begin().await?;
    let purged = match authors::Model::find_trashed_by_id(&txn, id).await {
        Ok(author) => {
            author
                .into_active_model()
                .purge(&txn, actor, owners, request_id)
                .await
        }
        Err(error) => Err(error),
    };
    match purged {
        Ok((_, files)) => {
            commit_then_enqueue(ctx, txn, &files).await?;
            Ok(Ok(()))
        }
        Err(error) => {
            let refusal = step_refusal(error, ErrorCode::AuthorHasPosts)?;
            txn.rollback().await?;
            Ok(Err(refusal))
        }
    }
}

/// The authors as a type with a trash (`super::trash::REGISTRY`).
#[derive(Debug, Clone, Copy, Default)]
pub struct AuthorTrash;

#[async_trait::async_trait]
impl TrashedType for AuthorTrash {
    fn resource(&self) -> &'static str {
        "authors"
    }

    fn restore_requires(&self) -> Requirement {
        WRITE
    }

    fn rows(&self) -> ModelResult<SelectStatement> {
        trashed_rows::<authors::Entity>(self.resource())
    }

    async fn move_to_trash(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        let deleted = delete_author(&caller.ctx.db, caller.actor(), request_id, id).await?;
        Ok(deleted.map(|_| ()))
    }

    async fn restore(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        let restored = restore_author(&caller.ctx.db, caller.actor(), request_id, id).await?;
        Ok(restored.map(|_| ()))
    }

    async fn purge(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        purge_author(caller.ctx, caller.actor(), request_id, id).await
    }
}
