//! The information pages, „oldalak”, of the admin API (parity PAGE-01,
//! PAGE-02; ADR 0018 §2.5): the list, `GET /api/admin/pages`, one page,
//! `GET /api/admin/pages/{id}`, the create of a page, `POST
//! /api/admin/pages`, the edit of its properties and its body, `PUT
//! /api/admin/pages/{id}`, the body that the page form's editor loads,
//! `GET /api/admin/pages/{id}/content`, the copy of a page,
//! `POST /api/admin/pages/{id}/clone` (Clone, ADR 0018 §2.4), a create that
//! takes its values from the source page: a hidden page with the source's
//! slug and the first free number, which the admin opens at once, the live
//! menu items that link a page, `GET /api/admin/pages/{id}/menu-items`,
//! which the page form's warning names before the editor hides it, and the
//! trash.
//!
//! The reads follow the shared admin list contract (recipe 11 of the project
//! skill), as the posts do: the query is checked against
//! [`crate::domain::pages::LIST`], and a refused one is a `422` envelope that
//! names the parameter. By default the newest page comes first; `q` searches
//! the titles, the internal notes and the slugs, `published` lists the
//! published or the hidden pages, and `without_menu_item`, „Nincs
//! menüpontja”, the pages that no live menu item links. Every page answer
//! says whether one does, `has_menu_item`, „Menüpont” (§2.5). A page in the
//! trash is neither listed nor read, but for `trashed=true`, the list of the
//! trash.
//!
//! The writes follow the shared write contract (recipe 12), in this order:
//!
//! 1. the body is a [`PageRequest`] for a create and a [`PageEditRequest`]
//!    for an edit, or `422 invalid_body` (parity SHR-10,
//!    `crate::dtos::admin::write`); an edit's also states the version that
//!    the form read and may have `revert_of`, the revision that the form was
//!    loaded from ([`UpdateRequest`], ADR 0064, ADR 0011 §4);
//! 2. its fields pass [`PageInput::check`], trimmed (SHR-09) and within every
//!    column limit, or the first refused field is a `422` on that field
//!    ([`page_input_envelope`]); a create may leave the slug empty, to have
//!    it made from the title, an edit may not (ADR 0018 §2.3);
//! 3. an edit's body, when it sends one, goes through the content write
//!    service before the transaction, as a post's does (`super::posts`,
//!    ADR 0013 §5): a body that the sanitiser or the checks of an admin
//!    write refuse is a `422` on `content` with every finding in `problems`
//!    (ADR 0094), and one that gets no turn at the sanitiser in time
//!    `503 server_busy`, both before the page is read. The empty body is a
//!    body, and no limit of the page's own is put on it: the sanitiser's
//!    `settings.rich_text.max_input_bytes` is the only one (ADR 0018 §2.1,
//!    "no 64 KiB cap");
//! 4. the model writes the row, the body included, its revision and its
//!    activity entry in one transaction (ADR 0011 §7), with the signed-in
//!    account as the actor; a slug that a live page already has is
//!    `409 page.slug_taken` on `slug`, an edit of a page that is missing or
//!    in the trash `404 not_found`, one based on a version that changed
//!    meanwhile `409 record_changed`, and a `revert_of` that names no
//!    revision of the page `422 invalid_revert_of`;
//! 5. the answer is the saved page, as the record route sends it, read again
//!    in the write's transaction for its `has_menu_item`: `201` for a
//!    create, `200` for an edit, with `normalized`, the drift canary, when
//!    the sanitiser changed the body that the edit sent (editor.md §7.7).
//!    Hiding a page that menu items link is never refused: the form warns
//!    first (ADR 0018 §2.5).
//!
//! **The trash** follows the shared convention (recipe 13) as the authors'
//! does (`super::authors`, also for the bulk routes and the global trash,
//! [`PageTrash`]), with the page's own refusals (ADR 0011 §3, §6, ADR 0018
//! §2.5): a delete is `409 page.has_live_menu_items` while a live menu item
//! links the page, and a purge `409 page.has_menu_items` while any item does,
//! one in the trash included; both name the items. A restore whose slug a
//! live page has taken meanwhile is `409 page.restore_slug_taken`. The list
//! of the trash needs [`WRITE`]: the route lets `edit menu` in for the menu
//! form's page picker, which offers live pages only (ADR 0011 §8).
//!
//! **The body.** Every page answer but the body's own sends [`PageResponse`],
//! without the page's body, and with the page's public address, which
//! „Megnyitás a honlapon” opens (ADR 0018 §2.5): it starts with
//! `settings.public_site_url`, which `App::after_context` stores in the
//! [`PageLinks`] handle, and is built by `crate::domain::public_urls`. The
//! page form's body editor reads the body from [`show_content`], through
//! `serve_content` (`crate::models::content_serve`, editor.md §8.2, ADR
//! 0108), as the post form does: the stored bytes when their tag verifies
//! under the current policy, otherwise the sanitiser's copy, or the empty
//! body with the refusal's reason when it refuses the body. A copy's body is
//! its source's as the service stores it, tagged for the copy
//! ([`clone_page`]); the history sends each revision's body as its display
//! copy (`super::history`, editor.md §12.4).
//!
//! Who may call them: the reads ([`READ`]) an account with `edit pages`, or
//! with `edit menu`, whose menu form picks a page from this list (ADR 0007
//! §4); the body, which only the page form reads, the writes ([`WRITE`]),
//! the copy among them ("Clone is a create", ADR 0007 §4), the delete and
//! the restore, the menu items of a page, and
//! the history ([`HISTORY`], served by `super::history`) `edit pages` only
//! (ADR 0018 §2.5: "Every page operation requires `edit pages`"); the purge
//! ([`PURGE`]) the `admin` role (ADR 0011 §6). The admin route table checks
//! that before any handler runs, so a refused account's body is never read.
//! The access map offers the page screens to `edit pages` alone
//! (`crate::domain::authz::RESOURCE_ACCESS`).
//!
//! The record routes read their id as text and answer `404 not_found` for
//! one that cannot name a page (the public API's id rule,
//! `crate::domain::v1_params::id`), never axum's plain-text `400`; an edit
//! reads its id before its body, and the copy and the trash steps read none.

use axum::{
    Extension, Json,
    extract::{
        RawQuery,
        rejection::{JsonRejection, PathRejection},
    },
    http::StatusCode,
};
use chrono::Utc;
use loco_rs::{controller::middleware::request_id::LocoRequestId, prelude::*};
use sea_orm::sea_query::SelectStatement;

use super::{
    content_refusal_response, content_sanitising, content_serving, envelope_response,
    error_response,
    history::deletion_response,
    json_rejection_response, refusal_envelope, request_id_of, server_busy_response,
    session::AdminSession,
    trash::{StepCaller, StepOutcome, TrashedType},
};
use crate::{
    controllers::error::HandlerResult,
    domain::{
        activity::Actor,
        authz::{Permission, Requirement},
        base_url::BaseUrl,
        list_query,
        pages::{LIST, PageInput, PageSave},
        public_urls::page_url,
        rich_text::integrity::ContentEntity,
        sitemap::SitemapEffect,
        v1_params,
    },
    dtos::admin::{
        content::{ContentNormalized, ContentResponse},
        error::{ErrorCode, ErrorEnvelope},
        list::{ListResponse, list_query_error_envelope},
        pages::{
            PageEditRequest, PageMenuItemsResponse, PageRequest, PageResponse,
            clone_slug_taken_envelope, has_menu_items_envelope, page_input_envelope,
            restore_slug_taken_envelope, slug_taken_envelope,
        },
        write::UpdateRequest,
    },
    models::{
        content::AdminContent,
        global_trash::trashed_rows,
        pages::{self, PageEdit, PageRow, PreparedCopy, menu_items_in_the_way, slug_taken},
        stale_save,
    },
    settings::Settings,
    workers::generate_sitemap,
};

/// What the page reads ask of the account: `edit pages`, or `edit menu` for
/// the menu form's page picker (ADR 0007 §4).
pub const READ: Requirement =
    Requirement::AnyPermission(&[Permission::EditPages, Permission::EditMenu]);

/// What the page writes ask of the account: `edit pages` (ADR 0007 §4,
/// ADR 0018 §2.5). Publishing a page and hiding it need nothing more, and
/// neither do the delete, the restore, the list of the trash, the read of
/// a page's menu items, which only the page form's warning shows, and the
/// read of its body, which only the page form's editor loads.
pub const WRITE: Requirement = Requirement::Permission(Permission::EditPages);

/// What a page's history asks of the account: `edit pages`, which the access
/// map offers the page list to (ADR 0007 §4, „Előzmények”), never the menu
/// picker's `edit menu`. Its routes are the generic ones of `super::history`.
pub const HISTORY: Requirement = Requirement::Permission(Permission::EditPages);

/// What the permanent delete of a page asks of the account: the `admin`
/// role, which no permission stands in for (ADR 0007 §2, ADR 0011 §6).
pub const PURGE: Requirement = Requirement::AdminRole;

/// What the page answers take from the settings. `App::after_context` puts it
/// into the shared store.
#[derive(Debug, Clone)]
pub struct PageLinks {
    /// `settings.public_site_url`, the start of every page's address.
    pub public_site_url: BaseUrl,
}

impl PageLinks {
    /// The handle for `settings`.
    ///
    /// - `settings`: the validated settings of the process.
    #[must_use]
    pub fn new(settings: &Settings) -> Self {
        Self {
            public_site_url: settings.public_site_url.clone(),
        }
    }

    /// The wire form of a page: the allow-listed columns only (ADR 0005), its
    /// public address and whether a live menu item links it, without
    /// `deleted`, which only the list of the trash adds.
    ///
    /// - `page`: the stored row.
    #[must_use]
    pub fn response(&self, page: PageRow) -> PageResponse {
        let updated_at = page.updated_at.with_timezone(&Utc);
        PageResponse {
            public_url: page_url(&self.public_site_url, &page.slug),
            id: page.id,
            title: page.title,
            slug: page.slug,
            internal_note: page.internal_note,
            seo_description: page.seo_description,
            published: page.published,
            version: updated_at,
            updated_at,
            has_menu_item: page.has_menu_item,
            deleted: None,
            normalized: None,
        }
    }
}

/// The page links handle of this app context.
///
/// - `ctx`: the request's app context.
///
/// # Errors
///
/// An internal error when the handle is missing, which only a context that
/// `App::boot` did not build lacks.
fn links(ctx: &AppContext) -> Result<PageLinks> {
    ctx.shared_store.get::<PageLinks>().ok_or_else(|| {
        Error::string(
            "the page links handle is missing from the shared store; App::after_context \
             registers it, so this context was not built by App::boot",
        )
    })
}

/// The id of the page that a record route names, or `None` when the path
/// cannot name one (the public API's id rule).
///
/// - `id`: the path's id, as text, or why axum could not read it.
pub(super) fn page_id(id: std::result::Result<Path<String>, PathRejection>) -> Option<i64> {
    id.ok().and_then(|Path(id)| v1_params::id(&id).ok())
}

/// `GET /api/admin/pages`: one page of the live pages, hidden ones included,
/// and their total, or, with `trashed=true`, of the pages in the trash, each
/// with `deleted`.
///
/// - `ctx`: the application context; the handler takes the database and the
///   [`PageLinks`] from it.
/// - `session`: the checked admin session; its grants decide whether it may
///   see the trash.
/// - `raw`: the query string, still encoded: `page`, `perPage`, `sort`,
///   `order`, the `id`, `published` and `without_menu_item` filters, the
///   search `q` and the trash filter `trashed` (`crate::domain::pages::LIST`).
///
/// A query that the list contract refuses answers its `422` envelope before
/// the database is asked anything, and so does `403 forbidden` for the trash
/// when the account does not meet [`WRITE`]: the route lets `edit menu` in
/// for the menu form's page picker, which never shows the trash (ADR 0011
/// §8).
///
/// # Errors
///
/// An internal error (`500`) when the database fails or the handle is
/// missing.
#[debug_handler]
pub async fn list(
    State(ctx): State<AppContext>,
    session: AdminSession,
    RawQuery(raw): RawQuery,
) -> HandlerResult {
    let links = links(&ctx)?;
    let query = match list_query::parse(&LIST, raw.as_deref()) {
        Ok(query) => query,
        Err(error) => return Ok(envelope_response(list_query_error_envelope(&error))),
    };
    if query.in_trash() {
        if !WRITE.is_met_by(&session.grants) {
            return Ok(error_response(ErrorCode::Forbidden));
        }
        let page = pages::Model::list_trashed_page(&ctx.db, &query).await?;
        let trashed = |(page, deletion)| PageResponse {
            deleted: Some(deletion_response(deletion)),
            ..links.response(page)
        };
        return Ok(format::json(ListResponse {
            data: page.rows.into_iter().map(trashed).collect(),
            total: page.total,
        })?);
    }
    let page = pages::Model::list_live_page(&ctx.db, &query).await?;
    Ok(format::json(ListResponse {
        data: page
            .rows
            .into_iter()
            .map(|row| links.response(row))
            .collect(),
        total: page.total,
    })?)
}

/// `GET /api/admin/pages/{id}`: one live page, a published or a hidden one.
///
/// - `ctx`: the application context; the handler takes the database and the
///   [`PageLinks`] from it.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no live page, or that cannot name one, answers
/// `404 not_found`.
///
/// # Errors
///
/// An internal error (`500`) when the database fails or the handle is
/// missing.
#[debug_handler]
pub async fn show(
    State(ctx): State<AppContext>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let links = links(&ctx)?;
    let Some(id) = page_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    match pages::Model::find_live_row_by_id(&ctx.db, id).await {
        Ok(page) => Ok(format::json(links.response(page))?),
        Err(ModelError::EntityNotFound) => Ok(error_response(ErrorCode::NotFound)),
        Err(error) => Err(error.into()),
    }
}

/// `GET /api/admin/pages/{id}/content`: the body of one live page as the
/// page form's editor loads it (editor.md §8.2, P7 (h)), as the post form's
/// does (`super::posts::show_content`): the stored bytes when their
/// integrity tag verifies under the current policy, the sanitiser's copy
/// otherwise, and the empty body, with the refusal's reason beside it, when
/// the sanitiser refuses the body (ADR 0108 Q6; research: DECISIONS R69
/// (D325)) ([`ContentResponse`], `crate::models::content_serve`). A page
/// always has a body, the empty one at least (ADR 0018 §2.1), so `content`
/// is never `null` here.
///
/// - `ctx`: the application context; the handler takes the database, the
///   cache and the read path from it.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no live page, or that cannot name one, answers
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
    let Some(id) = page_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    // The read holds no connection while the body is sanitised: the row is
    // read first, and the pool's connection goes back before the wait. A
    // page's row holds its body once (it has no search text), so the whole
    // row is read.
    let page = match pages::Model::find_live_by_id(&ctx.db, id).await {
        Ok(page) => page,
        Err(ModelError::EntityNotFound) => return Ok(error_response(ErrorCode::NotFound)),
        Err(error) => return Err(error.into()),
    };
    match serving
        .serve_content(&ctx.cache, &page.stored_body())
        .await?
    {
        Ok(served) => Ok(format::json(ContentResponse {
            content: served.content,
            refusal: served.refusal.map(Into::into),
        })?),
        Err(busy) => Ok(server_busy_response(busy.retry_after_secs)),
    }
}

/// The checked properties of a page save, from the request.
///
/// - `save`: whether the request creates a page or edits one: an edit must
///   state its slug (ADR 0018 §2.3).
/// - `request`: the request DTO.
///
/// # Errors
///
/// The envelope of the first field that breaks a rule, which the handler
/// answers with [`envelope_response`].
fn checked(save: PageSave, request: &PageRequest) -> std::result::Result<PageInput, ErrorEnvelope> {
    PageInput::check(
        save,
        &request.title,
        request.slug.as_deref(),
        request.internal_note.as_deref(),
        request.seo_description.as_deref(),
        request.published,
    )
    .map_err(|error| page_input_envelope(&error))
}

/// `POST /api/admin/pages`: creates a page, with its revision 1 and its
/// `create` entry, and answers `201 Created` with the saved page. The page's
/// body is the empty one, which a create's request cannot send, stored as
/// the content write service stores any body, tagged for the page
/// (`pages::Model::create`).
///
/// - `ctx`: the application context; the handler takes the database, the
///   content write service and the [`PageLinks`] from it.
/// - `session`: the checked admin session; its account is the actor, the
///   page's `created_by` and `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record (a content entry holds no client address, ADR 0011 §5).
/// - `body`: the JSON body, or why axum could not read it.
///
/// The refusals, in the module documentation's order: `422 invalid_body`
/// (or `413 body_too_large`), a `422` on the first refused field, and
/// `409 page.slug_taken`. A refused save writes nothing. The new page is
/// hidden unless the body publishes it (ADR 0018 §2.2).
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
    body: std::result::Result<Json<PageRequest>, JsonRejection>,
) -> HandlerResult {
    let links = links(&ctx)?;
    // The write contract's first two refusals, before any query: a body
    // that is not the DTO, then the first field that cannot be stored.
    let request = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let input = match checked(PageSave::Create, &request) {
        Ok(input) => input,
        Err(refusal) => return Ok(envelope_response(refusal)),
    };
    // The service that stores the new page's empty body, tagged for its row,
    // so that the edit form's first read of it is verbatim (no sanitiser
    // runs, so a create never waits for a permit).
    let sanitising = content_sanitising(&ctx)?;
    let actor = Actor::User(session.user.id);
    // A failed write drops `txn`, which rolls the row, the revision and the
    // entry back together (ADR 0011 §7). `READ COMMITTED`, whatever the
    // database's default: the retry of a made slug needs it.
    let txn = pages::begin_new_page(&ctx.db).await?;
    match pages::Model::create(&txn, &sanitising, actor, &input, request_id_of(request_id)).await {
        Ok(page) => {
            let row = pages::Model::find_live_row_by_id(&txn, page.id).await?;
            let effect = SitemapEffect::of_page(None, Some(page.sitemap_entry()));
            generate_sitemap::commit_then_enqueue(&ctx, txn, effect).await?;
            Ok(format::render()
                .status(StatusCode::CREATED)
                .json(links.response(row))?)
        }
        Err(error) => match slug_taken(&error) {
            Some(taken) => {
                // The index's refusal aborted `txn`; nothing was written.
                let envelope = slug_taken_envelope(&taken.slug);
                txn.rollback().await?;
                Ok(envelope_response(envelope))
            }
            None => Err(error.into()),
        },
    }
}

/// `PUT /api/admin/pages/{id}`: saves the properties of a live page and,
/// when the body sends one, its body, with its next revision and an `update`
/// entry that lists the changed fields, and answers `200` with the saved
/// page. With `revert_of` in the body, the revision and the entry are a
/// `revert` (ADR 0011 §4). The body states the version of the page that the
/// form read (`version`, and `overwrite` to save over a newer one on
/// purpose; ADR 0064).
///
/// - `ctx`: the application context; the handler takes the database, the
///   content write service and the [`PageLinks`] from it.
/// - `session`: the checked admin session; its account is the actor, the
///   page's `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record.
/// - `id`: the path's id, as text, or why axum could not read it.
/// - `body`: the JSON body, or why axum could not read it.
///
/// The refusals, in order: `404 not_found` for an id that cannot name a page,
/// `422 invalid_body` (or `413 body_too_large`), a `422` on the first refused
/// field, a `422` on `content` with every finding in `problems` for a body
/// that the content write service refuses and `503 server_busy` for one that
/// gets no turn at the sanitiser in time (both before the page is read),
/// `404 not_found` for a page that is missing or in the trash,
/// `409 record_changed` when the page was saved again after the version that
/// the body states, `409 page.slug_taken` for a slug that another live page
/// has, and `422 invalid_revert_of` for a revision that the page does not
/// have. A refused save writes nothing. The slug stays as the body sends it,
/// whatever the title: a changed title never changes it (parity PAGE-01),
/// and an empty one is `422 field_required` on `slug`, since only a create
/// makes a slug from the title (ADR 0018 §2.3). A body is stored as the
/// sanitiser writes it, tagged for this page, and the answer carries
/// `normalized` when those bytes differ from the sent ones (the drift
/// canary, editor.md §7.7); a save without one keeps the stored body.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// revision or activity entry, which rolls the whole save back, or when the
/// sanitiser broke one of its invariants.
#[debug_handler]
pub async fn update(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
    body: std::result::Result<Json<UpdateRequest<PageEditRequest>>, JsonRejection>,
) -> HandlerResult {
    let links = links(&ctx)?;
    let Some(id) = page_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    // The write contract's first two refusals, before any query: a body
    // that is not the DTO, then the first field that cannot be stored.
    let UpdateRequest {
        fields: PageEditRequest {
            properties,
            content,
        },
        revert_of,
        based_on,
    } = match body {
        Ok(Json(request)) => request,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let input = match checked(PageSave::Edit, &properties) {
        Ok(input) => input,
        Err(refusal) => return Ok(envelope_response(refusal)),
    };
    // The body before the transaction: the sanitiser can take seconds, and
    // no connection waits for it (`crate::models::content`). Its tag is made
    // for this page on the sanitiser's thread.
    let content = match content {
        Some(body) => {
            let sanitising = content_sanitising(&ctx)?;
            match sanitising
                .check_admin_write(ContentEntity::Pages, id, body)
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
    let edit = PageEdit::new(&input);
    let edit = match &content {
        Some(accepted) => edit.with_content(&accepted.stored),
        None => edit,
    };
    let actor = Actor::User(session.user.id);
    let txn = ctx.db.begin().await?;
    // The row stays locked from the version check to the commit, so no other
    // save comes in between (ADR 0064). The edit's `UPDATE` matches only a
    // live row, so a page trashed between the read and the write is a `404`
    // too. The answer's row is read in the same transaction, for its
    // `has_menu_item`.
    let saved = async {
        stale_save::lock_and_check::<pages::Entity>(&txn, id, based_on).await?;
        let page = pages::Model::find_live_by_id(&txn, id).await?;
        let before = page.sitemap_entry();
        let page = page
            .into_active_model()
            .edit(&txn, actor, edit, revert_of, request_id_of(request_id))
            .await?;
        let effect = SitemapEffect::of_page(Some(before), Some(page.sitemap_entry()));
        let row = pages::Model::find_live_row_by_id(&txn, id).await?;
        Ok((row, effect))
    }
    .await;
    let error = match saved {
        Ok((row, effect)) => {
            generate_sitemap::commit_then_enqueue(&ctx, txn, effect).await?;
            let mut response = links.response(row);
            // The drift canary: only for a body that the sanitiser changed.
            if let Some(accepted) = content.filter(|accepted| accepted.changed) {
                let stored = accepted.stored.html();
                response.normalized = Some(ContentNormalized::new(stored, &accepted.report));
            }
            return Ok(format::json(response)?);
        }
        Err(error) => error,
    };
    let refusal = if matches!(error, ModelError::EntityNotFound) {
        Some(ErrorEnvelope::new(ErrorCode::NotFound))
    } else if let Some(taken) = slug_taken(&error) {
        // The index's refusal aborted `txn`; nothing was written.
        Some(slug_taken_envelope(&taken.slug))
    } else {
        refusal_envelope(&error)
    };
    match refusal {
        Some(refusal) => {
            txn.rollback().await?;
            Ok(envelope_response(refusal))
        }
        None => Err(error.into()),
    }
}

/// `POST /api/admin/pages/{id}/clone`: copies a live page (Clone, ADR 0018
/// §2.4), with the copy's revision 1 and its `create` entry, which names the
/// source page, and answers `201 Created` with the copy.
///
/// - `ctx`: the application context; the handler takes the database, the
///   content write service and the [`PageLinks`] from it.
/// - `session`: the checked admin session; its account is the actor, the
///   copy's `created_by` and `updated_by`.
/// - `request_id`: Loco's request id, which the revision and the entry
///   record.
/// - `id`: the source page's id, as text, or why axum could not read it.
///
/// The copy has the source's title, internal note, content and SEO
/// description, starts hidden, and its slug is the source's with the first
/// number that no page, live or trashed, has. Its body is the one that every
/// read of the source serves, stored through the content write service and
/// tagged for the copy (`pages::Model::prepare_copy`), never the source's
/// tag: the source's stored bytes when their tag verifies, which need no
/// sanitiser, and the sanitiser's output of any other body. A body, if one
/// is sent, is not read, and the request states no version: a copy is a
/// create, which takes nothing from the form (ADR 0064, recipe 12 step 10 of
/// the project skill).
///
/// The refusals: `404 not_found` for an id that cannot name a page or names
/// none that is live, a `422` on `content` with the sanitiser's refusal in
/// `problems` for a source whose unverified body the sanitiser refuses,
/// which every read of the source serves empty, `503 server_busy` when such
/// a body gets no turn at the sanitiser in time, and
/// `409 page.clone_slug_taken` when other saves took the made slug twice at
/// the same moment (the one retry of §2.4). A refused copy writes nothing.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// revision or activity entry, which rolls the whole copy back, or when the
/// sanitiser broke one of its invariants.
#[debug_handler]
pub async fn clone_page(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let links = links(&ctx)?;
    let Some(id) = page_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    // The source is read and its body sanitised before the transaction: the
    // sanitiser can take seconds, and no connection waits for it.
    let sanitising = content_sanitising(&ctx)?;
    let copy = match pages::Model::prepare_copy(&ctx.db, &sanitising, id).await {
        Ok(Ok(PreparedCopy::Ready(copy))) => copy,
        Ok(Ok(PreparedCopy::Refused(finding))) => {
            return content_refusal_response(std::slice::from_ref(&finding));
        }
        Ok(Err(busy)) => return Ok(server_busy_response(busy.retry_after_secs)),
        Err(ModelError::EntityNotFound) => return Ok(error_response(ErrorCode::NotFound)),
        Err(error) => return Err(error.into()),
    };
    let actor = Actor::User(session.user.id);
    // A failed copy drops `txn`, which rolls the row, the revision and the
    // entry back together (ADR 0011 §7). `READ COMMITTED`, whatever the
    // database's default: the retry of the made slug needs it.
    let txn = pages::begin_new_page(&ctx.db).await?;
    let error = match pages::Model::create_copy(&txn, actor, &copy, request_id_of(request_id)).await
    {
        Ok(copied) => {
            let row = pages::Model::find_live_row_by_id(&txn, copied.id).await?;
            // A copy is hidden, so this queues nothing today.
            let effect = SitemapEffect::of_page(None, Some(copied.sitemap_entry()));
            generate_sitemap::commit_then_enqueue(&ctx, txn, effect).await?;
            return Ok(format::render()
                .status(StatusCode::CREATED)
                .json(links.response(row))?);
        }
        Err(error) => error,
    };
    // The index's refusal aborted `txn`; nothing was written.
    match slug_taken(&error).map(|taken| clone_slug_taken_envelope(&taken.slug)) {
        Some(refusal) => {
            txn.rollback().await?;
            Ok(envelope_response(refusal))
        }
        None => Err(error.into()),
    }
}

/// `GET /api/admin/pages/{id}/menu-items`: the live menu items that leave the
/// public menu while a live page is hidden, for the warning that the page
/// form shows before the editor hides it: those that link the page, and the
/// live items under them, which the public menu leaves out with them (ADR
/// 0018 §2.5, §3.5).
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// An id that names no live page, or that cannot name one, answers
/// `404 not_found`, as the record route does. It writes nothing, and it reads
/// the linking items with the query that refuses the page's delete, so the
/// warning and the refusal name the same items. The route asks for
/// [`WRITE`], what hiding the page asks, because only the page form shows
/// them.
///
/// # Errors
///
/// An internal error (`500`) when the database fails.
#[debug_handler]
pub async fn menu_items(
    State(ctx): State<AppContext>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let Some(id) = page_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    match pages::Model::live_menu_items(&ctx.db, id).await {
        Ok(items) => Ok(format::json(PageMenuItemsResponse::new(
            &items.linking,
            &items.under,
        ))?),
        Err(ModelError::EntityNotFound) => Ok(error_response(ErrorCode::NotFound)),
        Err(error) => Err(error.into()),
    }
}

/// `DELETE /api/admin/pages/{id}`: moves a live page to the trash, with a
/// `delete` entry and no revision, and answers `200` with the page.
///
/// - `ctx`: the application context; the handler takes the database and the
///   [`PageLinks`] from it.
/// - `session`: the checked admin session; its account is the actor, the
///   page's `deleted_by`.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// The refusals: `404 not_found` for an id that names no live page, or that
/// cannot name one, and `409 page.has_live_menu_items` while a live menu item
/// links the page (ADR 0018 §2.5); it names the items. A refused delete
/// writes nothing.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// activity entry, which rolls the delete back.
#[debug_handler]
pub async fn delete(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let links = links(&ctx)?;
    let Some(id) = page_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match delete_page(&ctx, actor, request_id_of(request_id), id).await? {
        Ok(page) => Ok(format::json(links.response(page))?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// `POST /api/admin/pages/{id}/restore`: brings a page back from the trash,
/// published or hidden as it was, with a `restore` entry and no revision, and
/// answers `200` with the page.
///
/// - `ctx`: the application context; the handler takes the database and the
///   [`PageLinks`] from it.
/// - `session`: the checked admin session; its account is the actor, the
///   page's `updated_by`.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// The refusals: `404 not_found` for an id that names no page in the trash,
/// or that cannot name one, and `409 page.restore_slug_taken` while a live
/// page has the page's slug, which names that page by its title (ADR 0011
/// §3, ADR 0018 §2.1). A refused restore writes nothing.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, including a refused
/// activity entry, which rolls the restore back.
#[debug_handler]
pub async fn restore(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let links = links(&ctx)?;
    let Some(id) = page_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match restore_page(&ctx, actor, request_id_of(request_id), id).await? {
        Ok(page) => Ok(format::json(links.response(page))?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// `POST /api/admin/pages/{id}/purge`, „Végleges törlés”: deletes a page in
/// the trash for good, with its revisions, writes a `purge` entry, and
/// answers `204 No Content` (ADR 0011 §6). A page owns no file, so no job
/// follows.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `session`: the checked admin session, of an account with the `admin`
///   role ([`PURGE`]); its account is the actor.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the path's id, as text, or why axum could not read it.
///
/// The refusals: `404 not_found` for an id that names no page in the trash,
/// a live page's included, or that cannot name one, and
/// `409 page.has_menu_items` while a menu item, live or in the trash, links
/// the page; it names the items. A refused purge writes nothing.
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
    let Some(id) = page_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    match purge_page(&ctx.db, actor, request_id_of(request_id), id).await? {
        Ok(()) => Ok(format::render().status(StatusCode::NO_CONTENT).empty()?),
        Err(refusal) => Ok(envelope_response(refusal)),
    }
}

/// The envelope of a delete or a purge that the model refused: `404
/// not_found` for a page on the other side of the trash or missing, and a
/// `409` for menu items in the way.
///
/// - `error`: the model's error.
/// - `has_items`: the step's code for menu items in the way.
///
/// # Errors
///
/// `error` itself, as an internal error, when it is no refusal.
fn step_refusal(error: ModelError, has_items: ErrorCode) -> Result<ErrorEnvelope> {
    if matches!(error, ModelError::EntityNotFound) {
        return Ok(ErrorEnvelope::new(ErrorCode::NotFound));
    }
    match menu_items_in_the_way(&error) {
        Some(items) => Ok(has_menu_items_envelope(has_items, items)),
        None => Err(error.into()),
    }
}

/// Moves one page to the trash in a transaction of its own, for [`delete`]
/// and for the bulk delete ([`PageTrash`]): the deleted page, as the list of
/// the trash shows it, or the refusal that [`delete`] documents.
///
/// - `ctx`: the application context: the pool, and the queue for the
///   sitemap's job.
/// - `actor`: who deletes it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the page's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn delete_page(
    ctx: &AppContext,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<PageRow>> {
    let txn = pages::begin_trash_step(&ctx.db).await?;
    let deleted = async {
        let page = pages::Model::find_live_by_id(&txn, id)
            .await?
            .into_active_model()
            .move_to_trash(&txn, actor, request_id)
            .await?;
        // The row before the step is the returned one outside the trash, and
        // not the one read above, which was not locked: another save may have
        // published the page since.
        let after = page.sitemap_entry();
        let mut before = after.clone();
        before.state.in_trash = false;
        let effect = SitemapEffect::of_page(Some(before), Some(after));
        let row = pages::Model::find_trashed_row_by_id(&txn, page.id).await?;
        Ok((row, effect))
    }
    .await;
    match deleted {
        Ok((page, effect)) => {
            generate_sitemap::commit_then_enqueue(ctx, txn, effect).await?;
            Ok(Ok(page))
        }
        Err(error) => {
            let refusal = step_refusal(error, ErrorCode::PageHasLiveMenuItems)?;
            txn.rollback().await?;
            Ok(Err(refusal))
        }
    }
}

/// Restores one page in a transaction of its own, for [`restore`], the bulk
/// restore and the global trash ([`PageTrash`]): the restored page, or the
/// refusal that [`restore`] documents.
///
/// - `ctx`: as for [`delete_page`].
/// - `actor`: who restores it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the page's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn restore_page(
    ctx: &AppContext,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<PageRow>> {
    let txn = pages::begin_trash_step(&ctx.db).await?;
    let trashed = match pages::Model::find_trashed_by_id(&txn, id).await {
        Ok(page) => page,
        Err(ModelError::EntityNotFound) => {
            txn.rollback().await?;
            return Ok(Err(ErrorEnvelope::new(ErrorCode::NotFound)));
        }
        Err(error) => return Err(error.into()),
    };
    // The slug of a page in the trash never changes, so the one read here is
    // the one that the index refuses.
    let slug = trashed.slug.clone();
    let before = trashed.sitemap_entry();
    let restored = async {
        let page = trashed
            .into_active_model()
            .restore(&txn, actor, request_id)
            .await?;
        let effect = SitemapEffect::of_page(Some(before), Some(page.sitemap_entry()));
        let row = pages::Model::find_live_row_by_id(&txn, page.id).await?;
        Ok((row, effect))
    }
    .await;
    match restored {
        Ok((page, effect)) => {
            generate_sitemap::commit_then_enqueue(ctx, txn, effect).await?;
            Ok(Ok(page))
        }
        Err(ModelError::EntityNotFound) => {
            txn.rollback().await?;
            Ok(Err(ErrorEnvelope::new(ErrorCode::NotFound)))
        }
        Err(ModelError::EntityAlreadyExists) => {
            // The index's refusal aborted `txn`, so nothing was written, and
            // the live page is read on the pool after the rollback. It may
            // have moved to another slug or to the trash since; the slug
            // then stands for its title.
            txn.rollback().await?;
            let title = pages::Model::live_title_by_slug(&ctx.db, &slug).await?;
            let title = title.unwrap_or_else(|| slug.clone());
            Ok(Err(restore_slug_taken_envelope(&slug, &title)))
        }
        Err(error) => Err(error.into()),
    }
}

/// Deletes one page for good in a transaction of its own, for [`purge`] and
/// for the global trash ([`PageTrash`]), or says why not, as [`purge`]
/// documents.
///
/// - `db`: the pool.
/// - `actor`: who deletes it.
/// - `request_id`: Loco's request id, for the entry.
/// - `id`: the page's id, unchecked.
///
/// # Errors
///
/// An internal error when the database fails.
async fn purge_page(
    db: &DatabaseConnection,
    actor: Actor,
    request_id: Option<String>,
    id: i64,
) -> Result<StepOutcome<()>> {
    // The purge marks this transaction as a permanent delete, so it is the
    // outermost one (`activity_log::with_permanent_delete_flag`).
    let txn = pages::begin_trash_step(db).await?;
    let purged = match pages::Model::find_trashed_by_id(&txn, id).await {
        Ok(page) => {
            page.into_active_model()
                .purge(&txn, actor, request_id)
                .await
        }
        Err(error) => Err(error),
    };
    match purged {
        Ok(_) => {
            txn.commit().await?;
            Ok(Ok(()))
        }
        Err(error) => {
            let refusal = step_refusal(error, ErrorCode::PageHasMenuItems)?;
            txn.rollback().await?;
            Ok(Err(refusal))
        }
    }
}

/// The pages as a type with a trash (`super::trash::REGISTRY`).
#[derive(Debug, Clone, Copy, Default)]
pub struct PageTrash;

#[async_trait::async_trait]
impl TrashedType for PageTrash {
    fn resource(&self) -> &'static str {
        "pages"
    }

    fn restore_requires(&self) -> Requirement {
        WRITE
    }

    fn rows(&self) -> ModelResult<SelectStatement> {
        trashed_rows::<pages::Entity>(self.resource())
    }

    async fn move_to_trash(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        let deleted = delete_page(caller.ctx, caller.actor(), request_id, id).await?;
        Ok(deleted.map(|_| ()))
    }

    async fn restore(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        let restored = restore_page(caller.ctx, caller.actor(), request_id, id).await?;
        Ok(restored.map(|_| ()))
    }

    async fn purge(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>> {
        let request_id = caller.request_id.clone();
        purge_page(&caller.ctx.db, caller.actor(), request_id, id).await
    }
}
