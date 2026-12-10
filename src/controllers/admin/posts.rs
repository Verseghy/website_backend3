//! The posts, „bejegyzések”, of the admin API (parity POS-L01 to POS-L03,
//! POS-F01): the list, `GET /api/admin/posts`, one post, `GET
//! /api/admin/posts/{id}`, the day that the post form fills in, `GET
//! /api/admin/posts/defaults`, and the writes, `POST /api/admin/posts`
//! (create), `PUT /api/admin/posts/{id}` (edit), `POST
//! /api/admin/posts/{id}/index_image` (a new index image) and `POST
//! /api/admin/posts/{id}/images` (a new image in the gallery).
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
//! the post's body, which comes with the content tab of the post form. The
//! index image and the gallery go out as the root-relative addresses that the
//! admin loads them from (ADR 0015 §3).
//!
//! The writes follow the shared write contract (recipe 12), as the authors'
//! do, in this order: the body is a [`PostRequest`], or for an edit a
//! [`PostEditRequest`] that may also have `revert_of`, or it is `422
//! invalid_body`; its fields pass [`PostInput::check`], or the first refused
//! one is a `422` on that field, a missing date as `422 post.date_required`
//! (ADR 0018 §1.3); the account may make the save ([`check_post_save`], the
//! writer lock of ADR 0018 §1.2), or `403 post.published_locked` or `403
//! post.featured_requires_publish`; its labels and its author are live ones,
//! or `422 field_unavailable_record` on `label_ids` or `author_id` (POS-H11;
//! `models::posts` says which labels it asks about); a published post has a
//! live author, or `422 post.author_required`; and the model writes the row,
//! its labels, its revision and its activity entries in one transaction
//! (SHR-11, ADR 0011 §7), with the signed-in account as the actor. They write
//! the title, the description, the date, the labels, the author, the colour,
//! `featured` and `published`, and the images.
//!
//! **The index image is required** on every save and can be replaced, never
//! cleared (parity POS-H13), or the save is `422 post.index_image_required`.
//! A create brings the file with it, in one multipart request
//! (`super::media`): created first and given its image later, a post could
//! stay without one. An edit sends the image's address along, as an author's
//! does, and [`upload_index_image`] replaces the image, under the same writer
//! lock. No write here removes the file of a replaced image: the post's
//! revisions still show it (ADR 0011 §6).
//!
//! **The gallery** (POS-F02) is an ordered list of images.
//! [`upload_gallery_image`] adds one file to its end, under the writer lock,
//! and an edit sends the whole list of addresses along, without those to take
//! out. One file per request: each may then have the 128 MiB of an upload
//! (parity SHR-17), and a long gallery cannot outlast the router's 120 seconds
//! (ADR 0023). So each new image is a save of its own, with its revision and
//! its entry. A new post gets its gallery after the create.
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
        Multipart, RawQuery,
        multipart::MultipartRejection,
        rejection::{JsonRejection, PathRejection},
    },
    http::StatusCode,
};
use loco_rs::{controller::middleware::request_id::LocoRequestId, prelude::*};
use sea_orm::DatabaseTransaction;

use super::{
    envelope_response, error_response, json_rejection_response,
    media::{
        ImageFailure, MediaUploads, discard_rest, fields_part, media_uploads, opened,
        store_image_part, store_next_image, upload_error_response, version_part,
    },
    refusal_envelope, request_id_of,
    session::AdminSession,
};
use crate::{
    app::clock,
    controllers::error::HandlerResult,
    domain::{
        activity::Actor,
        authz::{AccountGrants, Permission, PostSaveRefusal, Requirement, check_post_save},
        budapest, list_query,
        media_rules::EntityImageFolder,
        owned_files::column_values,
        posts::{LIST, PostFlags, PostInput, PostInputError},
        storage_rules, v1_params,
    },
    dtos::{
        admin::{
            error::{ErrorCode, ErrorEnvelope},
            list::{ListResponse, list_query_error_envelope},
            posts::{
                PostDefaultsResponse, PostEditRequest, PostRequest, PostResponse,
                post_input_envelope, post_save_refusal_code, publish_error_envelope,
            },
            write::UpdateRequest,
        },
        shared::{CalendarDate, WireTimeError},
    },
    models::{
        media::StoredImage,
        posts::{self, EditedImages, PostRow},
        stale_save::{self, BasedOn},
    },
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
/// answered as no image and left out of the gallery, with a warning that names
/// the post's id: one bad row must not fail the whole list.
///
/// # Errors
///
/// A [`WireTimeError`] for a date that is no Budapest midnight, which the
/// column's check rules out: a defect, so it is reported and not rounded
/// (ADR 0010).
fn post_response(post: PostRow) -> std::result::Result<PostResponse, WireTimeError> {
    let address = |folder: EntityImageFolder, stored: &str| {
        storage_rules::entity_image_url(folder, stored)
            .inspect_err(|error| {
                tracing::warn!(
                    post_id = post.id,
                    folder = folder.path(),
                    %error,
                    "a stored image of the post names no file; answering none"
                );
            })
            .ok()
    };
    let index_image = post.index_image.as_deref();
    let index_image =
        index_image.and_then(|stored| address(EntityImageFolder::PostIndexImages, stored));
    let gallery = column_values(&post.images);
    if !gallery.unusable.is_empty() {
        tracing::warn!(
            post_id = post.id,
            items = gallery.unusable.len(),
            "the post's stored gallery has items that are no file names; answering it without them"
        );
    }
    let images = gallery.values.into_iter();
    let images = images
        .filter_map(|stored| address(EntityImageFolder::PostImages, stored))
        .collect();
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
        images,
        label_ids: post.label_ids,
        author_id: post.author_id,
        author_name: post.author_name,
        featured: post.featured,
        date,
        published: post.published,
        version: post.updated_at.to_utc(),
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
pub async fn list(State(ctx): State<AppContext>, RawQuery(raw): RawQuery) -> HandlerResult {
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
    Ok(format::json(ListResponse {
        data,
        total: page.total,
    })?)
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
) -> HandlerResult {
    let Some(id) = post_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    match posts::Model::find_live_row_by_id(&ctx.db, id).await {
        Ok(post) => Ok(format::json(post_response(post).map_err(Error::wrap)?)?),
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
pub async fn defaults(State(ctx): State<AppContext>) -> HandlerResult {
    let today = budapest::today(clock(&ctx)?.now()).map_err(Error::wrap)?;
    Ok(format::json(PostDefaultsResponse {
        date: CalendarDate::new(today).map_err(Error::wrap)?,
    })?)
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

/// The post id of a record route's path, or `None` when it cannot name a post
/// (the public API's id rule, `crate::domain::v1_params::id`).
///
/// - `id`: the path's id, as text, or why axum could not read it.
pub(super) fn post_id(id: std::result::Result<Path<String>, PathRejection>) -> Option<i64> {
    id.ok().and_then(|Path(id)| v1_params::id(&id).ok())
}

/// The stored flags of `post`, which the writer lock compares.
///
/// - `post`: the stored row.
const fn flags_of(post: &posts::Model) -> PostFlags {
    PostFlags {
        featured: post.featured,
        published: post.published,
    }
}

/// The failure of a save with a file that the writer lock refused.
///
/// - `refusal`: the refusal of [`check_post_save`].
fn locked(refusal: PostSaveRefusal) -> ImageFailure {
    ImageFailure::Refused(ErrorEnvelope::new(post_save_refusal_code(refusal)))
}

/// The failure of a save with a file that the model refused, or that failed.
///
/// - `error`: the error of the model's write method.
fn save_failure(error: ModelError) -> ImageFailure {
    match save_refusal_envelope(&error) {
        Some(envelope) => ImageFailure::Refused(envelope),
        None => ImageFailure::Record(error),
    }
}

/// Logs that the file of a save that failed may stay behind (ADR 0011 §6).
///
/// - `post_id`: the post that was to get it, or `None` for a new post, which
///   has no id then.
/// - `stored`: the file.
/// - `failure`: why no post has it.
fn warn_of_orphan(post_id: Option<i64>, stored: &StoredImage, failure: &ImageFailure) {
    tracing::warn!(
        post_id,
        path = %stored.path,
        error = %failure,
        "a post's new image was stored but not saved; its file may be left as an orphan"
    );
}

/// `POST /api/admin/posts`: creates a post with its index image, with its
/// revision 1 and its `create` entry, and answers `201 Created` with the saved
/// post.
///
/// - `ctx`: the application context; the handler takes the database and the
///   [`MediaUploads`] from it.
/// - `session`: the checked admin session; its account is the actor, the
///   post's `created_by` and `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record.
/// - `multipart`: the request's multipart reader, or why axum refused it. Its
///   parts are `fields`, a [`PostRequest`] as JSON, and then `file`, the image
///   (`super::media`).
///
/// The refusals, in order: `422 invalid_body` (or `413 body_too_large`), a
/// `422` on the first refused field, the writer lock's `403` for an account
/// without `publish posts` that publishes or features the post
/// ([`check_post_save`]), `422 field_unavailable_record` on the labels or the
/// author, and `422 post.author_required` for a published post without one.
/// All of these come before the file is read, so it is neither optimised nor
/// left behind for them. Then `422 post.index_image_required` for a request
/// without a file, and the upload's own refusals
/// (`super::media::upload_error_envelope`). A refused save writes nothing.
///
/// # Errors
///
/// An internal error (`500`) when the volume or the database fails, including
/// a refused revision or activity entry, which rolls the whole save back.
#[debug_handler]
pub async fn create(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    multipart: std::result::Result<Multipart, MultipartRejection>,
) -> HandlerResult {
    let uploads = media_uploads(&ctx)?;
    let mut multipart = match opened(multipart) {
        Ok(multipart) => multipart,
        Err(error) => return upload_error_response(&error),
    };
    let input = match new_post(&ctx.db, &session.grants, &mut multipart).await {
        Ok(input) => input,
        Err(failure) => {
            discard_rest(multipart).await;
            return failure.response();
        }
    };
    let actor = Actor::User(session.user.id);
    let request_id = request_id_of(request_id);
    // A post whose fields are refused is no upload, so it is counted from here.
    let record = uploads.metrics.start();
    match save_new(&ctx.db, &uploads, actor, request_id, &input, multipart).await {
        Ok((post, stored)) => {
            record.stored(
                stored.received_bytes,
                stored.stored_bytes,
                Some(stored.optimise_time),
            );
            let response = post_response(post).map_err(Error::wrap)?;
            Ok(format::render()
                .status(StatusCode::CREATED)
                .json(response)?)
        }
        Err(failure) => {
            record.end(failure.outcome());
            failure.response()
        }
    }
}

/// The checked fields of a new post that the account may save, read from the
/// request before its file.
///
/// - `db`: the pool; the connection is given back before the file is read.
/// - `grants`: the account's roles and extra grants.
/// - `multipart`: the request's reader, at its start.
///
/// # Errors
///
/// The refusals that [`create`] documents up to the file, and
/// [`ImageFailure::Record`] when the database fails.
async fn new_post(
    db: &DatabaseConnection,
    grants: &AccountGrants,
    multipart: &mut Multipart,
) -> std::result::Result<PostInput, ImageFailure> {
    let request: PostRequest = fields_part(multipart).await?;
    let input =
        checked(&request).map_err(|error| ImageFailure::Refused(post_input_envelope(&error)))?;
    // A new post starts as a draft that is not featured.
    check_post_save(grants, PostFlags::default(), input.flags()).map_err(locked)?;
    let txn = db.begin().await?;
    let outcome = posts::Model::check_new(&txn, &input).await;
    txn.rollback().await?;
    outcome.map_err(save_failure)?;
    Ok(input)
}

/// Stores the file of a new post and creates the post with it: the saved post
/// and its file.
///
/// - `db`: the pool. No connection is held while the file arrives and is
///   optimised, which can take minutes.
/// - `uploads`: the upload handles.
/// - `actor`: who creates the post.
/// - `request_id`: Loco's request id, if any.
/// - `input`: the checked fields.
/// - `multipart`: the request's reader, after [`new_post`].
async fn save_new(
    db: &DatabaseConnection,
    uploads: &MediaUploads,
    actor: Actor,
    request_id: Option<String>,
    input: &PostInput,
    multipart: Multipart,
) -> std::result::Result<(PostRow, StoredImage), ImageFailure> {
    let stored = store_next_image(multipart, EntityImageFolder::PostIndexImages, uploads)
        .await?
        .ok_or_else(|| {
            ImageFailure::Refused(post_input_envelope(&PostInputError::IndexImageRequired))
        })?;
    let value = stored.stored_value.clone();
    // A failed write drops `txn`, which rolls the row, its labels, the
    // revision and the entry back together (ADR 0011 §7). The model checks the
    // labels and the author again: they may have gone to the trash since.
    let post = async {
        let txn = db.begin().await?;
        let post = posts::Model::create(&txn, actor, input, value, request_id).await?;
        let row = posts::Model::find_live_row_by_id(&txn, post.id).await?;
        txn.commit().await?;
        Ok::<_, ModelError>(row)
    }
    .await
    .map_err(save_failure)
    .inspect_err(|failure| warn_of_orphan(None, &stored, failure))?;
    Ok((post, stored))
}

/// `POST /api/admin/posts/{id}/index_image`: stores the uploaded image, makes
/// it the index image of a live post, with the post's next revision and an
/// `update` entry, and answers `200` with the saved post.
///
/// - `ctx`: the application context; the handler takes the database and the
///   [`MediaUploads`] from it.
/// - `session`: the checked admin session; its account is the actor, the
///   post's `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record.
/// - `id`: the path's id, as text, or why axum could not read it.
/// - `multipart`: the request's multipart reader, or why axum refused it.
///
/// The request's parts are `fields`, the version of the post that the editor
/// saw (a `VersionRequest`, ADR 0064), and then `file`, the image
/// (`super::media`).
///
/// The refusals, in order: `404 not_found` for an id that cannot name a post
/// and for a post that is missing or in the trash, `403
/// post.published_locked` for a published one without `publish posts` (ADR
/// 0018 §1.2), all before the body is read, then `422 invalid_body` for a
/// request whose first part is not the version and `409 record_changed` when
/// the post was saved again after the version, both before the file is read, and the upload's own
/// (`super::media::upload_error_envelope`). A refused upload changes nothing.
/// A post that goes to the trash, is saved again or is published while its
/// image arrives is refused so too.
///
/// # Errors
///
/// An internal error (`500`) when the database or the volume fails.
#[debug_handler]
pub async fn upload_index_image(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
    multipart: std::result::Result<Multipart, MultipartRejection>,
) -> HandlerResult {
    let request_id = request_id_of(request_id);
    let target = ImageTarget::IndexImage;
    upload(&ctx, &session, request_id, post_id(id), multipart, target).await
}

/// `POST /api/admin/posts/{id}/images`: stores the uploaded image, adds it to
/// the end of a live post's gallery, with the post's next revision and an
/// `update` entry, and answers `200` with the saved post, whose last gallery
/// address is the new image's.
///
/// The arguments, the refusals and their order are those of
/// [`upload_index_image`]: a file that is no JPEG, PNG, GIF or WebP image is
/// `422 image_not_allowed` (ADR 0015 §6).
///
/// # Errors
///
/// As for [`upload_index_image`].
#[debug_handler]
pub async fn upload_gallery_image(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
    multipart: std::result::Result<Multipart, MultipartRejection>,
) -> HandlerResult {
    let request_id = request_id_of(request_id);
    let target = ImageTarget::Gallery;
    upload(&ctx, &session, request_id, post_id(id), multipart, target).await
}

/// Where an uploaded image of a post goes.
#[derive(Debug, Clone, Copy)]
enum ImageTarget {
    /// In the place of the index image.
    IndexImage,
    /// To the end of the gallery.
    Gallery,
}

impl ImageTarget {
    /// The folder of the file.
    const fn folder(self) -> EntityImageFolder {
        match self {
            Self::IndexImage => EntityImageFolder::PostIndexImages,
            Self::Gallery => EntityImageFolder::PostImages,
        }
    }
}

/// The whole of [`upload_index_image`] and [`upload_gallery_image`].
///
/// - `ctx`, `session`, `request_id`, `multipart`: as the handlers got them.
/// - `id`: the post's id, or `None` when the path cannot name one.
/// - `target`: where the image goes.
async fn upload(
    ctx: &AppContext,
    session: &AdminSession,
    request_id: Option<String>,
    id: Option<i64>,
    multipart: std::result::Result<Multipart, MultipartRejection>,
    target: ImageTarget,
) -> HandlerResult {
    let uploads = media_uploads(ctx)?;
    let db = &ctx.db;
    let record = uploads.metrics.start();
    let saved = async {
        // Before the body: a path that names no post, a post that is
        // missing, and one that the account may not change are refused
        // without reading it, and the rest of the body is read and dropped,
        // so that the browser sees the answer (`discard_rest`).
        let post = match unlocked_post(db, &session.grants, id).await {
            Ok(post) => post,
            Err(failure) => {
                if let Ok(multipart) = multipart {
                    discard_rest(multipart).await;
                }
                return Err(failure);
            }
        };
        let mut multipart = opened(multipart)?;
        match unchanged_post(&post, &mut multipart).await {
            Ok(based_on) => {
                let upload = Upload {
                    id: post.id,
                    based_on,
                    target,
                };
                save_image(db, &uploads, session, request_id, upload, multipart).await
            }
            Err(failure) => {
                discard_rest(multipart).await;
                Err(failure)
            }
        }
    }
    .await;
    match saved {
        Ok((post, stored)) => {
            record.stored(
                stored.received_bytes,
                stored.stored_bytes,
                Some(stored.optimise_time),
            );
            Ok(format::json(post_response(post).map_err(Error::wrap)?)?)
        }
        Err(failure) => {
            record.end(failure.outcome());
            failure.response()
        }
    }
}

/// A live post whose images the account may change, asked before the body is
/// read.
///
/// - `db`: the pool.
/// - `grants`: the account's roles and extra grants.
/// - `id`: the post's id, or `None` when the path cannot name one.
///
/// # Errors
///
/// The `404` and the `403` of [`upload_index_image`], and
/// [`ImageFailure::Record`] when the database fails.
async fn unlocked_post(
    db: &DatabaseConnection,
    grants: &AccountGrants,
    id: Option<i64>,
) -> std::result::Result<posts::Model, ImageFailure> {
    let id = id.ok_or(ModelError::EntityNotFound)?;
    let post = posts::Model::find_live_by_id(db, id).await?;
    let flags = flags_of(&post);
    check_post_save(grants, flags, flags).map_err(locked)?;
    Ok(post)
}

/// The version that an image upload of a live post is based on, read from the
/// request's first part and compared with the post's before the file is read,
/// so that a refused upload neither optimises the file nor leaves it behind.
/// The post was read without a lock: only the comparison on the locked row,
/// after the file, lets the upload save.
///
/// - `post`: the live post, as [`unlocked_post`] read it.
/// - `multipart`: the request's reader, at its start.
///
/// # Errors
///
/// The `422` and the `409` of [`upload_index_image`].
async fn unchanged_post(
    post: &posts::Model,
    multipart: &mut Multipart,
) -> std::result::Result<BasedOn, ImageFailure> {
    let based_on = version_part(multipart).await?;
    stale_save::check_stored(post.updated_at, based_on).map_err(save_failure)?;
    Ok(based_on)
}

/// What an image upload of a post saves, once its first part was read.
#[derive(Debug, Clone, Copy)]
struct Upload {
    /// The post's id.
    id: i64,
    /// The version of the post that the upload is based on.
    based_on: BasedOn,
    /// Where the image goes.
    target: ImageTarget,
}

/// Stores the file of a post's new image and saves it on the post: the saved
/// post and its file.
///
/// - `db`: the pool. No connection is held while the file arrives and is
///   optimised, which can take minutes.
/// - `uploads`: the upload handles.
/// - `session`: the session; its account uploads the image.
/// - `request_id`: Loco's request id, if any.
/// - `upload`: the post, the version and where the image goes.
/// - `multipart`: the request's reader, after its first part.
async fn save_image(
    db: &DatabaseConnection,
    uploads: &MediaUploads,
    session: &AdminSession,
    request_id: Option<String>,
    upload: Upload,
    multipart: Multipart,
) -> std::result::Result<(PostRow, StoredImage), ImageFailure> {
    let Upload {
        id,
        based_on,
        target,
    } = upload;
    let stored = store_image_part(multipart, target.folder(), uploads).await?;
    let value = stored.stored_value.clone();
    let actor = Actor::User(session.user.id);
    let post = async {
        let txn = db.begin().await?;
        // Asked again of the locked row: the post may have been saved or
        // published while the file arrived.
        let post = posts::Model::lock_live_by_id(&txn, id).await?;
        stale_save::check_stored(post.updated_at, based_on).map_err(save_failure)?;
        let flags = flags_of(&post);
        check_post_save(&session.grants, flags, flags).map_err(locked)?;
        let post = post.into_active_model();
        match target {
            ImageTarget::IndexImage => post.set_index_image(&txn, actor, value, request_id).await,
            ImageTarget::Gallery => post.add_gallery_image(&txn, actor, value, request_id).await,
        }?;
        let row = posts::Model::find_live_row_by_id(&txn, id).await?;
        txn.commit().await?;
        Ok::<_, ImageFailure>(row)
    }
    .await
    .inspect_err(|failure| warn_of_orphan(Some(id), &stored, failure))?;
    Ok((post, stored))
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

/// `PUT /api/admin/posts/{id}`: saves the properties of a live post, with
/// its next revision and an `update` entry that lists the changed fields, and
/// answers `200` with the saved post. With `revert_of` in the body, the
/// revision and the entry are a `revert` (ADR 0011 §4). A save that publishes
/// or unpublishes the post also writes a `publish` or `unpublish` entry. The
/// index image and the gallery's are kept or brought back from the post's
/// history, never new files ([`upload_index_image`], [`upload_gallery_image`]).
/// The body states the version of the post that the form read (`version`, and
/// `overwrite` to save over a newer one on purpose; ADR 0064).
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
/// field, the missing index image included (`post.index_image_required`), `404
/// not_found` for a post that is missing or in the trash, `409 record_changed`
/// when the post was saved again after the version that the body states, and
/// for an account without `publish posts` the writer lock ([`check_post_save`]): `403
/// post.published_locked` for a post that is published or would be, and `403
/// post.featured_requires_publish` for a changed `featured`. Then `422
/// field_unavailable_record` on the labels or the author, `422
/// post.author_required` for a published post without one, `422
/// field_unknown_image` on `index_image` or `images` for an image that the
/// post never had there, and `422 invalid_revert_of` for a revision that the
/// post does not have. A refused save writes nothing.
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
    body: std::result::Result<Json<UpdateRequest<PostEditRequest>>, JsonRejection>,
) -> HandlerResult {
    let Some(id) = post_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let UpdateRequest {
        fields:
            PostEditRequest {
                properties,
                index_image,
                images: gallery,
            },
        revert_of,
        based_on,
    } = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let required = index_image.ok_or(PostInputError::IndexImageRequired);
    let (input, index_image) = match checked(&properties).and_then(|input| Ok((input, required?))) {
        Ok(fields) => fields,
        Err(error) => return Ok(envelope_response(post_input_envelope(&error))),
    };
    let actor = Actor::User(session.user.id);
    let request_id = request_id_of(request_id);
    let txn = ctx.db.begin().await?;
    // The row is locked, so its version and the flags that the rule compares
    // stay as they are until this save is committed. The version comes first:
    // a save based on an older one is refused for that, whatever the newer one
    // holds (ADR 0064).
    let locked = posts::Model::lock_live_by_id(&txn, id)
        .await
        .and_then(|post| stale_save::check_stored(post.updated_at, based_on).map(|()| post));
    let saved = match locked {
        Ok(post) => {
            let allowed = check_post_save(&session.grants, flags_of(&post), input.flags());
            if let Err(refusal) = allowed {
                txn.rollback().await?;
                return Ok(error_response(post_save_refusal_code(refusal)));
            }
            let images = EditedImages {
                index_image: &index_image,
                gallery: &gallery,
            };
            post.into_active_model()
                .edit(&txn, actor, &input, images, revert_of, request_id)
                .await
        }
        Err(error) => Err(error),
    };
    match saved {
        Ok(post) => {
            let response = saved_response(&txn, post.id).await?;
            txn.commit().await?;
            Ok(format::json(response)?)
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
            images: serde_json::json!([]),
            label_ids: Vec::new(),
            author_id: None,
            author_name: None,
            featured: false,
            date: Some(date.parse().expect("an instant")),
            published: false,
            updated_at: "2026-12-09T08:15:30.5+01:00".parse().expect("an instant"),
        };
        let day = |date| post_response(post(date)).map(|post| post.date);
        assert_eq!(
            day("2026-10-23T22:00:00Z"),
            Ok(Some("2026-10-24".parse().expect("a day")))
        );
        assert!(day("2026-10-24T00:00:00Z").is_err());
    }

    #[test]
    fn the_version_is_the_rows_updated_at_in_utc() {
        let post = PostRow {
            id: 1,
            title: "Próba".to_owned(),
            description: None,
            color: "#123456".to_owned(),
            index_image: None,
            images: serde_json::json!([]),
            label_ids: Vec::new(),
            author_id: None,
            author_name: None,
            featured: false,
            date: None,
            published: false,
            updated_at: "2026-12-09T09:15:30.123456+01:00"
                .parse()
                .expect("an instant"),
        };
        let response = post_response(post).expect("a wire post");
        assert_eq!(
            serde_json::to_value(response).expect("serializes")["version"],
            "2026-12-09T08:15:30.123456Z"
        );
    }
}
