//! The address at which a post can be seen outside the admin, and when its
//! preview link may be replaced (parity POS-H06, POS-H07, MEDIA-03; ADR 0018
//! §1.5).
//!
//! The post form's „Közzététel” tab offers one address, as the old admin's
//! „Publish” tab did: a draft's preview link, with which the public site shows
//! the draft without a sign-in, or a published post's public address
//! ([`post_link`]). A preview of a draft without an author would reach the
//! public site with `author: null`, which its post page cannot show
//! (public-api.md §7.3, O-6), so such a draft is offered no link until an
//! author is saved: the maintainer's answer to O-6 was "Require an author
//! before offering the link" (research: DECISIONS R9 (D14)).
//!
//! A draft's preview token can be replaced, which ends its old link
//! ([`check_preview_regeneration`]); a published post has no preview link, so
//! there is nothing to replace (ADR 0018 §1.5, its state diagram).
//!
//! The addresses themselves are built by `super::public_urls`, on
//! `settings.public_site_url`, which the caller passes in.
//!
//! Whoever has a draft's preview link reads the draft without signing in, so
//! the token is a credential: the `Debug` form of [`PostLink`] and
//! [`LinkedPost`] hides it, as `super::credentials::ResetToken`'s does, so that
//! no log line or test message prints it.

use std::fmt;

use super::{
    base_url::BaseUrl,
    public_urls::{post_preview_url, post_url},
};

/// What the `Debug` forms print in the place of a preview token.
const REDACTED: &str = "<redacted>";

/// The address at which a post can be seen outside the admin.
///
/// Its `Debug` form prints a preview link without its token.
#[derive(Clone, PartialEq, Eq)]
pub enum PostLink {
    /// A draft's preview link, `{site}/posts/preview/{id}?token=…`: whoever
    /// has it reads the draft on the public site without a sign-in.
    Preview(String),
    /// A draft without an author: no preview link is offered until one is
    /// saved, because the public site cannot show its preview (D14).
    PreviewNeedsAuthor,
    /// A published post's public address, `{site}/posts/{id}`.
    Public(String),
}

impl fmt::Debug for PostLink {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            // The site's address has no query (`BaseUrl`) and the path's
            // segments are percent-encoded, so the first `?` starts the
            // token's query: the address before it is no secret, and it
            // keeps a failing comparison readable.
            Self::Preview(url) => {
                let address = url.split_once('?').map_or(REDACTED, |(address, _)| address);
                formatter
                    .debug_tuple("Preview")
                    .field(&format_args!("{address}?token={REDACTED}"))
                    .finish()
            }
            Self::PreviewNeedsAuthor => formatter.write_str("PreviewNeedsAuthor"),
            Self::Public(url) => formatter.debug_tuple("Public").field(url).finish(),
        }
    }
}

/// What [`post_link`] reads of a stored post.
///
/// Its `Debug` form hides the token.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct LinkedPost<'a> {
    /// The post's id.
    pub id: i64,
    /// Whether the post is published, as stored.
    pub published: bool,
    /// Whether the post has an author, as stored. A post's author is always
    /// a live one: an author that posts have cannot go to the trash (ADR 0011
    /// §3).
    pub has_author: bool,
    /// The post's preview token, as stored.
    pub preview_token: &'a str,
}

impl fmt::Debug for LinkedPost<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LinkedPost")
            .field("id", &self.id)
            .field("published", &self.published)
            .field("has_author", &self.has_author)
            .field("preview_token", &format_args!("{REDACTED}"))
            .finish()
    }
}

/// The address that the admin offers for `post` (parity POS-H07).
///
/// - `site`: `settings.public_site_url`.
/// - `post`: the post as stored, not as a form holds it: the public site
///   shows what was saved.
///
/// A published post gets its public address, whatever its token; a draft its
/// preview link, or [`PostLink::PreviewNeedsAuthor`] without an author.
#[must_use]
pub fn post_link(site: &BaseUrl, post: LinkedPost<'_>) -> PostLink {
    if post.published {
        PostLink::Public(post_url(site, post.id))
    } else if post.has_author {
        PostLink::Preview(post_preview_url(site, post.id, post.preview_token))
    } else {
        PostLink::PreviewNeedsAuthor
    }
}

/// Why a post's preview token may not be replaced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum PreviewTokenRefusal {
    /// The post is published: only a draft has a preview link (ADR 0018
    /// §1.5), and the public site never shows a published post through a
    /// token (public-api.md §7.3).
    #[error("only a draft has a preview link to replace; the post is published")]
    NotDraft,
}

/// Whether the preview token of a post may be replaced (ADR 0018 §1.2, §1.5):
/// a draft's may, by every account that may edit posts.
///
/// - `published`: whether the post is published, as stored.
///
/// # Errors
///
/// [`PreviewTokenRefusal::NotDraft`] for a published post.
pub const fn check_preview_regeneration(published: bool) -> Result<(), PreviewTokenRefusal> {
    if published {
        Err(PreviewTokenRefusal::NotDraft)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn site() -> BaseUrl {
        BaseUrl::parse("https://verseghy-gimnazium.net").expect("a base URL")
    }

    fn post(published: bool, has_author: bool, preview_token: &str) -> LinkedPost<'_> {
        LinkedPost {
            id: 42,
            published,
            has_author,
            preview_token,
        }
    }

    #[test]
    fn a_draft_with_an_author_links_to_its_preview() {
        assert_eq!(
            post_link(&site(), post(false, true, "Ab1")),
            PostLink::Preview(
                "https://verseghy-gimnazium.net/posts/preview/42?token=Ab1".to_owned()
            )
        );
    }

    #[test]
    fn a_draft_without_an_author_is_offered_no_link() {
        // D14: the public site could not show its preview.
        assert_eq!(
            post_link(&site(), post(false, false, "Ab1")),
            PostLink::PreviewNeedsAuthor
        );
    }

    #[test]
    fn a_published_post_links_to_its_public_address_and_never_to_its_token() {
        for has_author in [true, false] {
            let link = post_link(&site(), post(true, has_author, "Ab1"));
            assert_eq!(
                link,
                PostLink::Public("https://verseghy-gimnazium.net/posts/42".to_owned()),
                "{has_author}"
            );
        }
    }

    #[test]
    fn the_debug_forms_hide_the_token_and_keep_the_rest() {
        let preview = post_link(&site(), post(false, true, "Titok1"));
        assert_eq!(
            format!("{preview:?}"),
            "Preview(https://verseghy-gimnazium.net/posts/preview/42?token=<redacted>)"
        );
        assert_eq!(
            format!("{:?}", post(false, true, "Titok1")),
            "LinkedPost { id: 42, published: false, has_author: true, \
             preview_token: <redacted> }"
        );
        assert_eq!(
            format!("{:?}", PostLink::PreviewNeedsAuthor),
            "PreviewNeedsAuthor"
        );
        assert_eq!(
            format!("{:?}", post_link(&site(), post(true, true, "Titok1"))),
            r#"Public("https://verseghy-gimnazium.net/posts/42")"#
        );
        // Not a link that `post_link` builds: nothing of it is printed.
        assert_eq!(
            format!("{:?}", PostLink::Preview("Titok1".to_owned())),
            "Preview(<redacted>?token=<redacted>)"
        );
    }

    #[test]
    fn only_a_drafts_preview_token_may_be_replaced() {
        assert_eq!(check_preview_regeneration(false), Ok(()));
        assert_eq!(
            check_preview_regeneration(true),
            Err(PreviewTokenRefusal::NotDraft)
        );
    }

    proptest! {
        #[test]
        fn the_link_follows_the_state_and_only_a_preview_holds_the_token(
            id in any::<i64>(),
            published in any::<bool>(),
            has_author in any::<bool>(),
            token in "[A-Za-z0-9]{1,80}",
        ) {
            let linked = LinkedPost { id, published, has_author, preview_token: &token };
            match post_link(&site(), linked) {
                PostLink::Public(url) => {
                    prop_assert!(published);
                    prop_assert_eq!(url, post_url(&site(), id));
                }
                PostLink::Preview(url) => {
                    prop_assert!(!published && has_author);
                    prop_assert_eq!(&url, &post_preview_url(&site(), id, &token));
                    let suffix = format!("?token={token}");
                    prop_assert!(url.ends_with(&suffix), "{}", url);
                }
                PostLink::PreviewNeedsAuthor => prop_assert!(!published && !has_author),
            }
        }

        #[test]
        fn no_debug_form_prints_the_token(
            id in any::<i64>(),
            published in any::<bool>(),
            has_author in any::<bool>(),
            // An upper-case `Q` occurs nowhere else in either form, so a
            // token that it starts can only be found where it was printed.
            token in "Q[A-Za-z0-9]{0,79}",
        ) {
            let linked = LinkedPost { id, published, has_author, preview_token: &token };
            for text in [format!("{linked:?}"), format!("{:?}", post_link(&site(), linked))] {
                prop_assert!(!text.contains(&token), "{}", text);
            }
        }
    }
}
