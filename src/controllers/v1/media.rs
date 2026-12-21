//! The base of every absolute media URL that `/api/v1` answers
//! (public-api.md §2.3): `settings.media.public_base_url`, which
//! `App::after_context` puts into the shared store as [`PublicMedia`], so
//! that a public handler takes it from there and passes it down to the URL
//! builders of `crate::domain::public_media` (ADR 0008 rules 2 and 3), never
//! reading the settings itself.
//!
//! The base is checked once, at boot (`crate::domain::base_url`): absolute,
//! canonical and without a trailing slash, so every URL built on it is
//! `{base}/{disk}/{path}` with exactly one slash between the parts. Locally
//! it points at the fallback `/storage` router or a media server on
//! `localhost`; in production at the media server's public host
//! (`MEDIA_PUBLIC_BASE_URL`, ADR 0015 §3). It is never the admin's
//! root-relative `/storage` address.

use loco_rs::prelude::*;

use crate::{domain::base_url::BaseUrl, settings::Settings};

/// What the public API's media URLs take from the settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicMedia {
    /// `settings.media.public_base_url`, the start of every media URL.
    pub base: BaseUrl,
}

impl PublicMedia {
    /// The handle for `settings`.
    ///
    /// - `settings`: the validated settings of the process.
    #[must_use]
    pub fn new(settings: &Settings) -> Self {
        Self {
            base: settings.media.public_base_url.clone(),
        }
    }
}

/// The public media handle of this app context.
///
/// - `ctx`: the request's app context.
///
/// # Errors
///
/// [`Error::Message`] when the context carries none: every context Loco
/// builds has it (`App::after_context`), one built by hand does not.
pub fn public_media(ctx: &AppContext) -> Result<PublicMedia> {
    ctx.shared_store.get::<PublicMedia>().ok_or_else(|| {
        Error::string(
            "the public media handle is missing from the shared store; App::after_context \
             registers it, so this context was not built by App::boot",
        )
    })
}

// The handle and its accessor are tested by tests/requests/public_posts.rs
// (`the_media_handle_holds_the_configured_base_and_its_absence_is_a_500`),
// on the context that `App::boot` builds, since building `Settings` by hand
// takes the whole configuration.
