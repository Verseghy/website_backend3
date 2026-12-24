//! The posts, „bejegyzések”, of the admin API (parity POS-L01 to POS-L03,
//! POS-F01): the list, `GET /api/admin/posts`, one post, `GET
//! /api/admin/posts/{id}`, its body, `GET /api/admin/posts/{id}/content`,
//! the day that the post form fills in, `GET
//! /api/admin/posts/defaults`, and the writes, `POST /api/admin/posts`
//! (create), `PUT /api/admin/posts/{id}` (edit), `POST
//! /api/admin/posts/{id}/index_image` (a new index image) and `POST
//! /api/admin/posts/{id}/images` (a new image in the gallery), and the trash
//! (parity POS-H01, POS-H10): `DELETE /api/admin/posts/{id}`, `POST
//! /api/admin/posts/{id}/restore` and `POST /api/admin/posts/{id}/purge`, with
//! the list's bulk steps of `super::trash`.
//!
//! The reads follow the shared admin list contract (recipe 11 of the project
//! skill), as the authors do: the query is checked against
//! [`crate::domain::posts::LIST`], and a refused one is a `422` envelope that
//! names the parameter. By default the latest post comes first and the
//! drafts without a date last; `q` searches the titles and the authors'
//! names, and `published=false` lists the drafts. A post in the trash is
//! never read alone; the list shows it under `trashed=true` (ADR 0011 §8),
//! with when and by whom it was deleted.
//!
//! The reads of posts and the writes answer the same [`PostResponse`], without
//! the post's body, which the content tab of the post form reads on its own
//! from `GET /api/admin/posts/{id}/content` ([`show_content`]): the stored
//! bytes when their integrity tag verifies, and the sanitiser's copy of them
//! otherwise, so a body that backend3 did not write never reaches the editor
//! raw (editor.md §8.2, `crate::models::content_serve`). A body that must be
//! sanitised again takes a turn at the sanitiser, as a write does, and one
//! that gets none in time is `503 server_busy`. The index image and the
//! gallery go out as the root-relative addresses that the admin loads them
//! from (ADR 0015 §3). A stored value that names no file below the media root
//! goes out as no image, or is left out of the gallery, with a warning that
//! names the post, logged once per post and server process through the
//! once-log that the public API shares (`crate::controllers::row_warnings`):
//! a list loaded again and again does not repeat it (research: DECISIONS R77
//! (D358)). The first answer that meets the post logs a line for each stored
//! name it refuses and one that counts the gallery's items that are no text,
//! and none is logged for the post again until a restart. The public post logs
//! its own warnings about the same row, under kinds of its own. The warning
//! about an upload that was stored but not saved (`warn_of_orphan`) is about
//! its request, so it is logged every time.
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
//! **The body** (ADR 0013 §5, editor.md §7.7). An edit may also bring the
//! post's body, `content`, the rich-text editor's HTML; without the member the
//! stored body stays. Once its fields have passed, and before any
//! transaction, the content write service (`crate::models::content`)
//! sanitises the body on a blocking thread and checks it: a body that it
//! refuses is `422` with the field `content`, the first finding's code and
//! every finding in `problems` (ADR 0094), and one that gets no turn within
//! `settings.rich_text.wait_secs` is `503 server_busy`. The edit then stores
//! the sanitiser's output, its search text and the policy version in the
//! post's own `UPDATE`, and its revision holds the body. When the stored body
//! differs from the sent one, the answer carries `normalized`, the drift
//! canary.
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
//! **The trash** follows the trash convention (recipe 13), as the authors'
//! does. A delete and a restore lock the post's row, then ask the writer lock
//! (ADR 0018 §1.2, "Removing published posts"): a published post, or one that
//! was published when it was deleted, may be moved only by an account with
//! `publish posts`, or the step is `403 post.published_locked`, so a writer
//! trashes and restores only drafts. A restore is then refused with `409
//! post.restore_author_trashed` while the post's author is in the trash (ADR
//! 0011 §3). Both answer the post. A post in the trash keeps its author, its
//! labels and its files (parity POS-H10). The purge deletes the row, its links
//! to labels and its revisions, and enqueues the removal of its index image's
//! and its gallery's files after the commit (ADR 0011 §6); the editor's
//! uploads under `uploads/posts/<id>/` stay. The steps of one record are the
//! functions behind the global trash and the list's bulk steps too
//! ([`PostTrash`]), which refuse a record for the same reasons. No step of the
//! trash states a version (ADR 0064 §4): no form prepares it.
//!
//! Who may call them: the reads ([`READ`]), the writes ([`WRITE`]), the
//! delete and the restore of the trash ([`WRITE`] too) and the history
//! ([`HISTORY`], served by `super::history`) an account with `edit posts`
//! (ADR 0007 §4), and the purge ([`PURGE`]) one with the `admin` role (ADR
//! 0007 §2).

use std::cell::LazyCell;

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
use sea_orm::{DatabaseTransaction, sea_query::SelectStatement};

use super::{
    content_refusal_response, content_sanitising, content_serving, envelope_response,
    error_response,
    history::deletion_response,
    json_rejection_response,
    media::{
        ImageFailure, MediaUploads, discard_rest, fields_part, media_uploads, opened,
        store_image_part, store_next_image, upload_error_response, version_part,
    },
    refusal_envelope, request_id_of, server_busy_response,
    session::AdminSession,
    trash::{StepCaller, StepOutcome, TrashedType},
};
use crate::{
    app::clock,
    controllers::{
        error::HandlerResult,
        row_warnings::{ADMIN_IMAGE, RowWarning, RowWarnings, row_warnings},
    },
    domain::{
        activity::Actor,
        authz::{
            AccountGrants, Permission, PostSaveRefusal, Requirement, check_post_save, may_edit_post,
        },
        budapest, list_query,
        media_rules::EntityImageFolder,
        owned_files::column_values,
        posts::{LIST, PostFlags, PostInput, PostInputError},
        rich_text::integrity::ContentEntity,
        sitemap::SitemapEffect,
        storage_rules, v1_params,
    },
    dtos::{
        admin::{
            content::{ContentNormalized, ContentResponse},
            error::{ErrorCode, ErrorEnvelope},
            list::{ListResponse, list_query_error_envelope},
            posts::{
                PostDefaultsResponse, PostEditRequest, PostRequest, PostResponse,
                post_input_envelope, post_save_refusal_code, publish_error_envelope,
                restore_author_trashed_envelope,
            },
            write::UpdateRequest,
        },
        shared::{CalendarDate, WireTimeError},
    },
    models::{
        content::AdminContent,
        global_trash::trashed_rows,
        media::StoredImage,
        posts::{self, EditedImages, PostEdit, PostRow},
        stale_save::{self, BasedOn},
    },
    workers::{
        delete_owned_files::{commit_then_enqueue, owned_files},
        generate_sitemap,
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

/// What the permanent delete of a post asks of the account: the `admin` role
/// (ADR 0007 §2), as for every record in the trash.
pub const PURGE: Requirement = Requirement::AdminRole;

/// The table of a post's warnings ([`RowWarning::table`]).
const POSTS: &str = "posts";

/// The wire form of a post: the allow-listed columns only (ADR 0005).
///
/// - `warnings`: the once-log of the row warnings, which the process shares
///   (`crate::controllers::row_warnings`).
/// - `post`: the stored row.
///
/// A stored image value that cannot name a file below the media root is
/// answered as no image and left out of the gallery: one bad row must not fail
/// the whole list. Warnings that name the post's id say so, one for each such
/// value and one that counts the gallery's items that are no text, the first
/// time that the process answers the row, and never again until it restarts,
/// however often a list or a record shows it (research: DECISIONS R77 (D358)).
///
/// # Errors
///
/// A [`WireTimeError`] for a date that is no Budapest midnight, which the
/// column's check rules out: a defect, so it is reported and not rounded
/// (ADR 0010).
fn post_response(
    warnings: &RowWarnings,
    post: PostRow,
) -> std::result::Result<PostResponse, WireTimeError> {
    // The row has one key in the once-log for all of its images. It is asked
    // at the first bad value and its answer is kept for the others, so that the
    // answer that is the first to meet the row logs every one of them; a row
    // without a bad value takes no key.
    let first_sighting = LazyCell::new(|| {
        warnings.first(RowWarning {
            table: POSTS,
            id: post.id,
            kind: ADMIN_IMAGE,
        })
    });
    let address = |folder: EntityImageFolder, stored: &str| {
        storage_rules::entity_image_url(folder, stored)
            .inspect_err(|error| {
                if *first_sighting {
                    tracing::warn!(
                        post_id = post.id,
                        folder = folder.path(),
                        %error,
                        "a stored image of the post names no file; answering none"
                    );
                }
            })
            .ok()
    };
    let index_image = post.index_image.as_deref();
    let index_image =
        index_image.and_then(|stored| address(EntityImageFolder::PostIndexImages, stored));
    let gallery = column_values(&post.images);
    if !gallery.unusable.is_empty() && *first_sighting {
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
        deleted: None,
        normalized: None,
    })
}

/// `GET /api/admin/posts`: one page of the live posts, drafts included, or of
/// those in the trash, and their total.
///
/// - `ctx`: the application context; the handler takes the database and the
///   once-log of the row warnings from it.
/// - `raw`: the query string, still encoded: `page`, `perPage`, `sort`,
///   `order`, the `id` and `published` filters, the search `q` and the trash
///   filter `trashed` (`crate::domain::posts::LIST`).
///
/// A query that the list contract refuses answers its `422` envelope before
/// the database is asked anything. The trash of posts asks for what their
/// delete and their restore ask, `edit posts` (ADR 0011 §8), which [`READ`]
/// is already: no picker reads posts, so every account that the route lets in
/// may see it. Each post in the trash comes with `deleted`.
///
/// # Errors
///
/// An internal error (`500`) when the database fails or a stored date is no
/// Budapest midnight, or for a context without the once-log.
#[debug_handler]
pub async fn list(State(ctx): State<AppContext>, RawQuery(raw): RawQuery) -> HandlerResult {
    let query = match list_query::parse(&LIST, raw.as_deref()) {
        Ok(query) => query,
        Err(error) => return Ok(envelope_response(list_query_error_envelope(&error))),
    };
    let warnings = row_warnings(&ctx)?;
    let (data, total) = if query.in_trash() {
        let page = posts::Model::list_trashed_page(&ctx.db, &query).await?;
        let trashed = |(post, deletion)| {
            post_response(&warnings, post).map(|post| PostResponse {
                deleted: Some(deletion_response(deletion)),
                ..post
            })
        };
        let data: std::result::Result<Vec<_>, _> = page.rows.into_iter().map(trashed).collect();
        (data, page.total)
    } else {
        let page = posts::Model::list_live_page(&ctx.db, &query).await?;
        let live = |post| post_response(&warnings, post);
        (page.rows.into_iter().map(live).collect(), page.total)
    };
    Ok(format::json(ListResponse {
        data: data.map_err(Error::wrap)?,
        total,
    })?)
}

/// `GET /api/admin/posts/{id}`: one live post, a draft or a published one.
///
/// - `ctx`: the application context; the handler takes the database and the
///   once-log of the row warnings from it.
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
    let warnings = row_warnings(&ctx)?;
    match posts::Model::find_live_row_by_id(&ctx.db, id).await {
        Ok(post) => Ok(format::json(
            post_response(&warnings, post).map_err(Error::wrap)?,
        )?),
        Err(ModelError::EntityNotFound) => Ok(error_response(ErrorCode::NotFound)),
        Err(error) => Err(error.into()),
    }
}

/// `GET /api/admin/posts/{id}/content`: the body of one live post as the
/// editor loads it (editor.md §8.2, P7 (h)): the stored bytes when their
/// integrity tag verifies under the current policy, the sanitiser's copy
/// otherwise, empty when the sanitiser refuses the body, with the refusal's
/// reason beside it (ADR 0108 Q6; research: DECISIONS R69 (D325)), and
/// `null` for a post that has never had one ([`ContentResponse`],
/// `crate::models::content_serve`).
///
/// - `ctx`: the application context; the handler takes the database, the
///   cache and the read path from it.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no live post, or that cannot name one, answers
/// `404 not_found`, as [`show`] does. A body that must be sanitised again
/// and gets no turn at the sanitiser within `settings.rich_text.wait_secs`
/// answers `503 server_busy` with `Retry-After`: never the stored bytes,
/// and never an empty body, which the editor would save over the real one.
/// It writes nothing.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, the read path is
/// missing from the context or the sanitiser's run panicked.
#[debug_handler]
pub async fn show_content(
    State(ctx): State<AppContext>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let serving = content_serving(&ctx)?;
    let Some(id) = post_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    // The read holds no connection while the body is sanitised: the row is
    // read first, and the pool's connection goes back before the wait.
    let row = match posts::Model::find_live_body_row(&ctx.db, id).await {
        Ok(row) => row,
        Err(ModelError::EntityNotFound) => return Ok(error_response(ErrorCode::NotFound)),
        Err(error) => return Err(error.into()),
    };
    match serving
        .serve_content(&ctx.cache, &row.stored_body())
        .await?
    {
        Ok(served) => Ok(format::json(ContentResponse {
            content: served.content,
            refusal: served.refusal.map(Into::into),
        })?),
        Err(busy) => Ok(server_busy_response(busy.retry_after_secs)),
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
/// It is about this request's file and no stored value of a row, so it does not
/// go through the once-log: every such file has its own line.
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
/// - `ctx`: the application context; the handler takes the database, the
///   [`MediaUploads`] and the once-log of the row warnings from it.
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
/// a refused revision or activity entry, which rolls the whole save back, or
/// for a context without the once-log, which is refused before the body is
/// read.
#[debug_handler]
pub async fn create(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    multipart: std::result::Result<Multipart, MultipartRejection>,
) -> HandlerResult {
    let uploads = media_uploads(&ctx)?;
    let warnings = row_warnings(&ctx)?;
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
    match save_new(&ctx, &uploads, actor, request_id, &input, multipart).await {
        Ok((post, stored)) => {
            record.stored(
                stored.received_bytes,
                stored.stored_bytes,
                Some(stored.optimise_time),
            );
            let response = post_response(&warnings, post).map_err(Error::wrap)?;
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
/// - `ctx`: the application context: the pool, and the queue for the
///   sitemap's job. No connection is held while the file arrives and is
///   optimised, which can take minutes.
/// - `uploads`: the upload handles.
/// - `actor`: who creates the post.
/// - `request_id`: Loco's request id, if any.
/// - `input`: the checked fields.
/// - `multipart`: the request's reader, after [`new_post`].
async fn save_new(
    ctx: &AppContext,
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
        let txn = ctx.db.begin().await?;
        let post = posts::Model::create(&txn, actor, input, value, request_id).await?;
        let row = posts::Model::find_live_row_by_id(&txn, post.id).await?;
        let effect = SitemapEffect::of_post(None, Some(post.sitemap_entry()));
        generate_sitemap::commit_then_enqueue(ctx, txn, effect).await?;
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
/// - `ctx`: the application context; the handler takes the database, the
///   [`MediaUploads`] and the once-log of the row warnings from it.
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
/// An internal error (`500`) when the database or the volume fails, or for a
/// context without the once-log, which is refused before the body is read.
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
    let warnings = row_warnings(ctx)?;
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
                save_image(ctx, &uploads, session, request_id, upload, multipart).await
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
            Ok(format::json(
                post_response(&warnings, post).map_err(Error::wrap)?,
            )?)
        }
        Err(failure) => {
            record.end(failure.outcome());
            failure.response()
        }
    }
}

/// A live post whose images the account may change, asked before the body is
/// read, and by `super::editor_images` for an image of the post's body.
///
/// - `db`: the pool.
/// - `grants`: the account's roles and extra grants.
/// - `id`: the post's id, or `None` when the path cannot name one.
///
/// # Errors
///
/// The `404` and the `403` of [`upload_index_image`], and
/// [`ImageFailure::Record`] when the database fails.
pub(super) async fn unlocked_post(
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
/// - `ctx`: the application context: the pool, and the queue for the
///   sitemap's job. No connection is held while the file arrives and is
///   optimised, which can take minutes.
/// - `uploads`: the upload handles.
/// - `session`: the session; its account uploads the image.
/// - `request_id`: Loco's request id, if any.
/// - `upload`: the post, the version and where the image goes.
/// - `multipart`: the request's reader, after its first part.
async fn save_image(
    ctx: &AppContext,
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
        let txn = ctx.db.begin().await?;
        // Asked again of the locked row: the post may have been saved or
        // published while the file arrived.
        let post = posts::Model::lock_live_by_id(&txn, id).await?;
        stale_save::check_stored(post.updated_at, based_on).map_err(save_failure)?;
        let flags = flags_of(&post);
        check_post_save(&session.grants, flags, flags).map_err(locked)?;
        let before = post.sitemap_entry();
        let post = post.into_active_model();
        let saved = match target {
            ImageTarget::IndexImage => post.set_index_image(&txn, actor, value, request_id).await,
            ImageTarget::Gallery => post.add_gallery_image(&txn, actor, value, request_id).await,
        }?;
        let row = posts::Model::find_live_row_by_id(&txn, id).await?;
        let effect = SitemapEffect::of_post(Some(before), Some(saved.sitemap_entry()));
        generate_sitemap::commit_then_enqueue(ctx, txn, effect).await?;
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
/// - `warnings`: the once-log of the row warnings.
/// - `id`: the post's id.
///
/// # Errors
///
/// An internal error when the database fails.
async fn saved_response(
    txn: &DatabaseTransaction,
    warnings: &RowWarnings,
    id: i64,
) -> Result<PostResponse> {
    let post = posts::Model::find_live_row_by_id(txn, id).await?;
    post_response(warnings, post).map_err(Error::wrap)
}

/// `PUT /api/admin/posts/{id}`: saves the properties of a live post, with
/// its next revision and an `update` entry that lists the changed fields, and
/// answers `200` with the saved post. With `revert_of` in the body, the
/// revision and the entry are a `revert` (ADR 0011 §4). A save that publishes
/// or unpublishes the post also writes a `publish` or `unpublish` entry. The
/// index image and the gallery's are kept or brought back from the post's
/// history, never new files ([`upload_index_image`], [`upload_gallery_image`]).
/// The body states the version of the post that the form read (`version`, and
/// `overwrite` to save over a newer one on purpose; ADR 0064). With `content`,
/// the save also stores the post's body as the sanitiser writes it, and the
/// answer carries `normalized` when that differs from what was sent (the
/// module documentation, "The body").
///
/// - `ctx`: the application context; the handler takes the database, the
///   content sanitiser and the once-log of the row warnings from it.
/// - `session`: the checked admin session; its account is the actor, the
///   post's `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record.
/// - `id`: the path's id, as text, or why axum could not read it.
/// - `body`: the JSON body, or why axum could not read it.
///
/// The refusals, in order: `404 not_found` for an id that cannot name a post,
/// `422 invalid_body` (or `413 body_too_large`), a `422` on the first refused
/// field, the missing index image included (`post.index_image_required`), a
/// `422` on `content` for a body that the content write service refuses, with
/// every finding in `problems` (ADR 0094), `503 server_busy` with
/// `Retry-After` when the body got no turn at the sanitiser in time, `404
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
/// revision or activity entry, which rolls the whole save back, when the
/// sanitiser broke one of its own invariants on the body, which is logged,
/// and for a context without the once-log, which is refused before the save
/// starts.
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
                content,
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
    let warnings = row_warnings(&ctx)?;
    // The body before the transaction: the sanitiser can take seconds, and
    // no connection waits for it (`crate::models::content`).
    let content = match content {
        Some(body) => {
            let sanitising = content_sanitising(&ctx)?;
            match sanitising
                .check_admin_write(ContentEntity::Posts, id, body)
                .await?
            {
                Ok(AdminContent::Accepted(accepted)) => Some(accepted),
                Ok(AdminContent::Refused(findings)) => {
                    return content_refusal_response(&findings);
                }
                Err(busy) => return Ok(server_busy_response(busy.retry_after_secs)),
            }
        }
        None => None,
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
            let edit = PostEdit::new(&input, images);
            let edit = match &content {
                Some(accepted) => edit.with_content(&accepted.stored),
                None => edit,
            };
            let before = post.sitemap_entry();
            post.into_active_model()
                .edit(&txn, actor, edit, revert_of, request_id)
                .await
                .map(|saved| {
                    let effect = SitemapEffect::of_post(Some(before), Some(saved.sitemap_entry()));
                    (saved.id, effect)
                })
        }
        Err(error) => Err(error),
    };
    match saved {
        Ok((id, effect)) => {
            let mut response = saved_response(&txn, &warnings, id).await?;
            generate_sitemap::commit_then_enqueue(&ctx, txn, effect).await?;
            // The drift canary: only for a body that the sanitiser changed.
            if let Some(accepted) = content.filter(|accepted| accepted.changed) {
                let stored = accepted.stored.html();
                response.normalized = Some(ContentNormalized::new(stored, &accepted.report));
            }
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

/// `DELETE /api/admin/posts/{id}`: moves a live post to the trash, with a
/// `delete` entry and no revision, and answers `200` with the post. Its
/// author, its labels and its files stay (parity POS-H10).
///
/// - `ctx`: the application context; the handler takes the database and the
///   once-log of the row warnings from it.
/// - `session`: the checked admin session; its account is the actor, the
///   post's `deleted_by`, and its grants decide the writer lock.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// The refusals: `404 not_found` for an id that names no live post, or that
/// cannot name one, and `403 post.published_locked` for a published post
/// when the account lacks `publish posts` (ADR 0018 §1.2): a writer trashes
/// only drafts (parity POS-H01). A refused delete writes nothing.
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
    let Some(id) = post_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let warnings = row_warnings(&ctx)?;
    match delete_post(&ctx, &warnings, &session, request_id_of(request_id), id).await? {
        Ok(post) => Ok(format::json(post)?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// `POST /api/admin/posts/{id}/restore`: brings a post back from the trash,
/// with a `restore` entry and no revision, and answers `200` with the post,
/// a published one published again.
///
/// - `ctx`: the application context; the handler takes the database and the
///   once-log of the row warnings from it.
/// - `session`: the checked admin session; its account is the actor, the
///   post's `updated_by`, and its grants decide the writer lock.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// The refusals, in order: `404 not_found` for an id that names no post in
/// the trash, or that cannot name one, `403 post.published_locked` for a
/// post that was published when it was deleted, when the account lacks
/// `publish posts` (ADR 0018 §1.2), and `409 post.restore_author_trashed`
/// while the post's author is in the trash (ADR 0011 §3); it names the
/// author. A refused restore writes nothing.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// activity entry, which rolls the restore back, or for a context without the
/// once-log, which is refused before the step starts.
#[debug_handler]
pub async fn restore(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = post_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let warnings = row_warnings(&ctx)?;
    match restore_post(&ctx, &warnings, &session, request_id_of(request_id), id).await? {
        Ok(post) => Ok(format::json(post)?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// `POST /api/admin/posts/{id}/purge`, „Végleges törlés”: deletes a post in
/// the trash for good, with its links to labels and its revisions, writes a
/// `purge` entry that keeps its title, and answers `204 No Content` (ADR 0011
/// §6). The files of its index image and its gallery, of the row and of every
/// revision, go with a queue job after the commit; one that fails leaves them
/// behind, and the post is deleted all the same. The editor's uploads under
/// `uploads/posts/<id>/` stay.
///
/// - `ctx`: the application context; the handler takes the database, the
///   file-owner registry and the queue from it.
/// - `session`: the checked admin session, of an account with the `admin`
///   role ([`PURGE`]), which holds `publish posts` too; its account is the
///   actor.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no post in the trash, a live post's included, or that
/// cannot name one, answers `404 not_found`.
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
    let Some(id) = post_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match purge_post(&ctx, actor, request_id_of(request_id), id).await? {
        Ok(()) => Ok(format::render().status(StatusCode::NO_CONTENT).empty()?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// Moves one post to the trash in a transaction of its own, for [`delete`]
/// and for the bulk delete ([`PostTrash`]): the deleted post, or the refusal
/// that [`delete`] documents.
///
/// - `ctx`: the application context: the pool, and the queue for the
///   sitemap's job.
/// - `warnings`: the once-log of the row warnings, for the post's answer,
///   which is made before the commit. The bulk step drops the answer, and
///   the warning is then logged all the same, once.
/// - `session`: the checked session; its account deletes the post, and its
///   grants decide the writer lock.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the post's id, unchecked.
///
/// The row is locked before the writer lock is asked, so nobody publishes
/// the draft in between (ADR 0018 §1.2).
///
/// # Errors
///
/// An internal error when the database fails or a stored date is no
/// Budapest midnight.
async fn delete_post(
    ctx: &AppContext,
    warnings: &RowWarnings,
    session: &AdminSession,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<PostResponse>> {
    let txn = ctx.db.begin().await?;
    let post = match posts::Model::lock_live_by_id(&txn, id).await {
        Ok(post) => post,
        Err(ModelError::EntityNotFound) => {
            txn.rollback().await?;
            return Ok(Err(ErrorEnvelope::new(ErrorCode::NotFound)));
        }
        Err(error) => return Err(error.into()),
    };
    if !may_edit_post(post.published, &session.grants) {
        txn.rollback().await?;
        return Ok(Err(ErrorEnvelope::new(ErrorCode::PostPublishedLocked)));
    }
    let actor = Actor::User(session.user.id);
    let before = post.sitemap_entry();
    let post = post
        .into_active_model()
        .move_to_trash(&txn, actor, request_id)
        .await?;
    let row = posts::Model::find_trashed_row_by_id(&txn, post.id).await?;
    let response = post_response(warnings, row).map_err(Error::wrap)?;
    let effect = SitemapEffect::of_post(Some(before), Some(post.sitemap_entry()));
    generate_sitemap::commit_then_enqueue(ctx, txn, effect).await?;
    Ok(Ok(response))
}

/// Restores one post in a transaction of its own, for [`restore`], the bulk
/// restore and the global trash ([`PostTrash`]): the restored post, or the
/// refusal, in [`restore`]'s order.
///
/// - `ctx`, `warnings`, `session`, `request_id`, `id`: as for
///   [`delete_post`].
///
/// # Errors
///
/// As for [`delete_post`].
async fn restore_post(
    ctx: &AppContext,
    warnings: &RowWarnings,
    session: &AdminSession,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<PostResponse>> {
    let txn = ctx.db.begin().await?;
    let post = match posts::Model::lock_trashed_by_id(&txn, id).await {
        Ok(post) => post,
        Err(ModelError::EntityNotFound) => {
            txn.rollback().await?;
            return Ok(Err(ErrorEnvelope::new(ErrorCode::NotFound)));
        }
        Err(error) => return Err(error.into()),
    };
    // The writer lock comes first, so a writer learns that the post is not
    // theirs to restore and not which author is in the trash.
    if !may_edit_post(post.published, &session.grants) {
        txn.rollback().await?;
        return Ok(Err(ErrorEnvelope::new(ErrorCode::PostPublishedLocked)));
    }
    let actor = Actor::User(session.user.id);
    let before = post.sitemap_entry();
    let restored = post
        .into_active_model()
        .restore(&txn, actor, request_id)
        .await;
    match restored {
        Ok(post) => {
            let row = posts::Model::find_live_row_by_id(&txn, post.id).await?;
            let response = post_response(warnings, row).map_err(Error::wrap)?;
            let effect = SitemapEffect::of_post(Some(before), Some(post.sitemap_entry()));
            generate_sitemap::commit_then_enqueue(ctx, txn, effect).await?;
            Ok(Ok(response))
        }
        Err(error) => {
            let refusal = match posts::author_in_trash(&error) {
                Some(author) => restore_author_trashed_envelope(&author.name),
                None if matches!(error, ModelError::EntityNotFound) => {
                    ErrorEnvelope::new(ErrorCode::NotFound)
                }
                None => return Err(error.into()),
            };
            txn.rollback().await?;
            Ok(Err(refusal))
        }
    }
}

/// Deletes one post for good in a transaction of its own and enqueues the
/// removal of its images' files, for [`purge`] and for the global trash
/// ([`PostTrash`]), or says why not, as [`purge`] documents.
///
/// - `ctx`: the application context, whose queue takes the job.
/// - `actor`: who deletes it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the post's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn purge_post(
    ctx: &AppContext,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<()>> {
    let owners = owned_files(ctx)?.owners;
    // The purge marks this transaction as a permanent delete, so it is the
    // outermost one (`activity_log::with_permanent_delete_flag`).
    let txn = ctx.db.begin().await?;
    let purged = match posts::Model::find_trashed_by_id(&txn, id).await {
        Ok(post) => {
            post.into_active_model()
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
        Err(ModelError::EntityNotFound) => {
            txn.rollback().await?;
            Ok(Err(ErrorEnvelope::new(ErrorCode::NotFound)))
        }
        Err(error) => Err(error.into()),
    }
}

/// The posts as a type with a trash (`super::trash::REGISTRY`).
#[derive(Debug, Clone, Copy, Default)]
pub struct PostTrash;

#[async_trait::async_trait]
impl TrashedType for PostTrash {
    fn resource(&self) -> &'static str {
        "posts"
    }

    /// `edit posts`, the route's; the writer lock on a post that was
    /// published is asked of each record by [`restore_post`], whose `403
    /// post.published_locked` the global trash passes on.
    fn restore_requires(&self) -> Requirement {
        WRITE
    }

    fn rows(&self) -> ModelResult<SelectStatement> {
        trashed_rows::<posts::Entity>(self.resource())
    }

    async fn move_to_trash(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let warnings = row_warnings(caller.ctx)?;
        let request_id = caller.request_id.clone();
        let deleted = delete_post(caller.ctx, &warnings, caller.session, request_id, id).await?;
        Ok(deleted.map(|_| ()))
    }

    async fn restore(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let warnings = row_warnings(caller.ctx)?;
        let request_id = caller.request_id.clone();
        let restored = restore_post(caller.ctx, &warnings, caller.session, request_id, id).await?;
        Ok(restored.map(|_| ()))
    }

    async fn purge(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        purge_post(caller.ctx, caller.actor(), request_id, id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controllers::row_warnings::ROW_WARNING_CAPACITY;

    /// The stored row of an undated draft without images.
    ///
    /// - `id`: the post's id.
    fn row(id: i64) -> PostRow {
        PostRow {
            id,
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
        }
    }

    /// The key that post `id` has in the once-log.
    ///
    /// - `id`: the post's id.
    const fn key(id: i64) -> RowWarning {
        RowWarning {
            table: POSTS,
            id,
            kind: ADMIN_IMAGE,
        }
    }

    #[test]
    fn a_post_takes_its_key_of_the_once_log_only_for_a_bad_image() {
        let warnings = RowWarnings::new(ROW_WARNING_CAPACITY);
        let file = "0123456789abcdef0123456789abcdef.jpg";
        let good = PostRow {
            index_image: Some(format!("index/{file}")),
            images: serde_json::json!([file]),
            ..row(1)
        };
        let answered = post_response(&warnings, good).expect("a wire post");
        assert!(answered.index_image.is_some());
        assert_eq!(answered.images.len(), 1);
        assert!(warnings.first(key(1)), "a good row takes no key");

        for (id, index_image, images) in [
            (2, Some("../a.jpg"), serde_json::json!([file])),
            (3, None, serde_json::json!([file, ""])),
            (4, None, serde_json::json!([file, 7])),
            (5, Some(""), serde_json::json!(["/a.jpg", null, file])),
        ] {
            let bad = || PostRow {
                index_image: index_image.map(str::to_owned),
                images: images.clone(),
                ..row(id)
            };
            // The answer is the same whether it logs or not.
            for _ in 0..2 {
                let answered = post_response(&warnings, bad()).expect("a wire post");
                assert_eq!(answered.index_image, None, "post {id}");
                assert_eq!(
                    answered.images,
                    [format!("/storage/posts_images/{file}")],
                    "post {id}"
                );
            }
            assert!(!warnings.first(key(id)), "post {id} has taken its key");
        }
    }

    #[test]
    fn a_date_that_is_no_budapest_midnight_is_an_error_and_not_another_day() {
        let warnings = RowWarnings::new(ROW_WARNING_CAPACITY);
        let day = |date: &str| {
            let post = PostRow {
                date: Some(date.parse().expect("an instant")),
                ..row(1)
            };
            post_response(&warnings, post).map(|post| post.date)
        };
        assert_eq!(
            day("2026-10-23T22:00:00Z"),
            Ok(Some("2026-10-24".parse().expect("a day")))
        );
        assert!(day("2026-10-24T00:00:00Z").is_err());
    }

    #[test]
    fn the_version_is_the_rows_updated_at_in_utc() {
        let warnings = RowWarnings::new(ROW_WARNING_CAPACITY);
        let response = post_response(&warnings, row(1)).expect("a wire post");
        assert_eq!(
            serde_json::to_value(response).expect("serializes")["version"],
            "2026-12-09T08:15:30.123456Z"
        );
    }
}
