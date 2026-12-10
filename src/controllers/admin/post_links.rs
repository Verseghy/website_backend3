//! A post's address outside the admin, which the post form's „Közzététel” tab
//! shows and copies (parity POS-H06, POS-H07, MEDIA-03; ADR 0018 §1.5):
//! `GET /api/admin/posts/{id}/link`, and a draft's new preview token,
//! `POST /api/admin/posts/{id}/preview-token`.
//!
//! Both answer a [`PostLinkResponse`]: a draft's preview link,
//! `{public_site_url}/posts/preview/{id}?token=…`, or a published post's public
//! address, `{public_site_url}/posts/{id}` (`crate::domain::post_links`). A
//! draft without an author is answered with no link, because the public site
//! cannot show its preview (public-api.md O-6, as the maintainer answered it:
//! research: DECISIONS R9 (D14)). The address starts with
//! `settings.public_site_url`, which `App::after_context` stores in the
//! [`PostLinks`] handle.
//!
//! The link is a read of its own, not a member of `PostResponse`: the list
//! answers that shape too, and whoever holds a preview link reads the draft
//! without signing in, so the form asks for one post's link when it shows it.
//! The token never enters a URI that backend3 receives, so it reaches no
//! request log line (`controllers::request_log`).
//!
//! The new token replaces the old one, which ends the old link, and writes a
//! `preview_link_regenerated` entry with the signed-in account as its actor
//! (`models::posts`, ADR 0011 §5). It takes no body: it leaves the post's
//! `updated_at` and `updated_by` as they are and writes no revision (ADR
//! 0068), so it states no version (ADR 0064 §4). The refusals, in order:
//! an id that is not a live post's is `404 not_found`, and a published post is
//! `409 post.not_draft`, before anything is written: only a draft has a
//! preview link (ADR 0018 §1.5, its state diagram). A token and an entry go
//! together or not at all; an entry that cannot be written is a `500`.
//!
//! Who may call them: an account with `edit posts` ([`READ`], [`WRITE`]),
//! writers included (ADR 0018 §1.2: the writer lock covers publishing, not a
//! draft's preview link).

use axum::{Extension, extract::rejection::PathRejection};
use loco_rs::{controller::middleware::request_id::LocoRequestId, prelude::*};

use super::{error_response, posts::post_id, request_id_of, session::AdminSession};
use crate::{
    controllers::error::HandlerResult,
    domain::{
        activity::Actor,
        authz::{Permission, Requirement},
        base_url::BaseUrl,
        post_links::{PreviewTokenRefusal, post_link},
    },
    dtos::admin::{error::ErrorCode, posts::PostLinkResponse},
    models::posts::{self, LinkRow, refused_regeneration},
    settings::Settings,
};

/// What a post's link asks of the account: `edit posts`, as the post's own
/// record does (ADR 0007 §4).
pub const READ: Requirement = Requirement::Permission(Permission::EditPosts);

/// What a draft's new preview token asks of the account: `edit posts`, writers
/// included (ADR 0018 §1.2, §1.5).
pub const WRITE: Requirement = Requirement::Permission(Permission::EditPosts);

/// What the post links take from the settings. `App::after_context` puts it
/// into the shared store.
#[derive(Debug, Clone)]
pub struct PostLinks {
    /// `settings.public_site_url`, the start of every address.
    pub public_site_url: BaseUrl,
}

impl PostLinks {
    /// The handle for `settings`.
    ///
    /// - `settings`: the validated settings of the process.
    #[must_use]
    pub fn new(settings: &Settings) -> Self {
        Self {
            public_site_url: settings.public_site_url.clone(),
        }
    }

    /// The wire form of the address of `post`.
    ///
    /// - `post`: the stored post's link columns.
    #[must_use]
    pub fn response(&self, post: &LinkRow) -> PostLinkResponse {
        post_link(&self.public_site_url, post.linked()).into()
    }
}

/// The post links handle of this app context.
///
/// - `ctx`: the request's app context.
///
/// # Errors
///
/// An internal error when the handle is missing, which only a context that
/// `App::boot` did not build lacks.
fn links(ctx: &AppContext) -> Result<PostLinks> {
    ctx.shared_store.get::<PostLinks>().ok_or_else(|| {
        Error::string(
            "the post links handle is missing from the shared store; App::after_context \
             registers it, so this context was not built by App::boot",
        )
    })
}

/// `GET /api/admin/posts/{id}/link`: the address at which the post can be
/// seen outside the admin, as stored.
///
/// - `ctx`: the application context; the handler takes the [`PostLinks`]
///   from it.
/// - `id`: the post's id; anything that is not a positive id of a live post
///   is `404 not_found`, as for the post's record.
///
/// It writes nothing.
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
    let Some(id) = post_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    match posts::Model::find_live_link_row(&ctx.db, id).await {
        Ok(post) => Ok(format::json(links.response(&post))?),
        Err(ModelError::EntityNotFound) => Ok(error_response(ErrorCode::NotFound)),
        Err(error) => Err(error.into()),
    }
}

/// `POST /api/admin/posts/{id}/preview-token`: gives the draft a new preview
/// token, which ends its old preview link, and answers the new link
/// („Előnézeti link újragenerálása”, parity POS-H06).
///
/// - `ctx`: the application context; the handler takes the database and the
///   [`PostLinks`] from it.
/// - `session`: the signed-in account, the entry's actor.
/// - `request_id`: Loco's request id, which the entry records.
/// - `id`: the post's id; anything that is not a positive id of a live post
///   is `404 not_found`.
///
/// A published post is `409 post.not_draft`. A body, if one is sent, is not
/// read.
///
/// # Errors
///
/// An internal error (`500`) when the database fails, the activity entry
/// cannot be written (and then no token is replaced), or the handle is
/// missing.
#[debug_handler]
pub async fn regenerate_preview_token(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    id: std::result::Result<Path<String>, PathRejection>,
) -> HandlerResult {
    let links = links(&ctx)?;
    let Some(id) = post_id(id) else {
        return Ok(error_response(ErrorCode::NotFound));
    };
    let actor = Actor::User(session.user.id);
    let request_id = request_id_of(request_id);
    let txn = ctx.db.begin().await?;
    // Only the id goes in: the model locks the live row itself, which is the
    // lock that orders the replacement after a concurrent publish, and
    // answers `EntityNotFound` for an id that is no live post's. Locking it
    // here first would only add a second `SELECT ... FOR UPDATE`.
    let replaced = posts::ActiveModel {
        id: ActiveValue::Unchanged(id),
        ..Default::default()
    }
    .regenerate_preview_token(&txn, actor, request_id)
    .await;
    match replaced {
        Ok(post) => {
            txn.commit().await?;
            Ok(format::json(links.response(&LinkRow::from(post)))?)
        }
        Err(ModelError::EntityNotFound) => {
            txn.rollback().await?;
            Ok(error_response(ErrorCode::NotFound))
        }
        Err(error) => match refused_regeneration(&error) {
            Some(PreviewTokenRefusal::NotDraft) => {
                txn.rollback().await?;
                Ok(error_response(ErrorCode::PostNotDraft))
            }
            None => Err(error.into()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_handle_answers_the_link_of_the_stored_state_on_the_public_site() {
        let links = PostLinks {
            public_site_url: BaseUrl::parse("https://example.org/site").expect("a base URL"),
        };
        let row = |published, author_id| LinkRow {
            id: 9,
            published,
            author_id,
            preview_token: "Tok3n".to_owned(),
        };
        let draft = links.response(&row(false, Some(2)));
        assert_eq!(
            draft.url.as_deref(),
            Some("https://example.org/site/posts/preview/9?token=Tok3n")
        );
        assert_eq!(links.response(&row(false, None)).url, None);
        assert_eq!(
            links.response(&row(true, Some(2))).url.as_deref(),
            Some("https://example.org/site/posts/9")
        );
    }
}
