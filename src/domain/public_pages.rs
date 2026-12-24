//! Which information pages the public read API shows (public-api.md §3;
//! ADR 0018 §2.2; parity PUB-11).
//!
//! **Visibility** ([`PageState::is_visible`], [`VISIBLE`]): the public API
//! shows a page only while it is published, which the admin calls
//! „Közzétéve” and the opposite „Rejtett”, and not in the trash (§3). This is
//! the one place that states the rule. `models::pages` builds the query of
//! every visible-page read from [`VISIBLE`], and its tests check the query
//! against [`PageState::is_visible`] over every state, so the page by slug
//! (§7.12) reads the same pages as the menu, which leaves out a link to any
//! other page (§7.11, DEC-4b), and as the sitemap (`super::sitemap`, ADR 0019
//! §4). A hidden page has no preview: unlike a draft post, nothing opens it on
//! the public site.
//!
//! The rest of a page's public answer needs no rule: its fields go out as
//! they are stored, or are constants of the wire type
//! (`crate::dtos::v1::pages`, ADR 0018 §2.6), and its body goes through the
//! read path of stored rich text (`super::rich_text::serve`).

/// A page's state as far as the visibility rule of public-api.md §3 looks
/// at it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PageState {
    /// Whether the page is published (`pages.published`); `false` for a
    /// hidden page.
    pub published: bool,
    /// Whether the page is in the trash (`pages.deleted_at` is set).
    pub in_trash: bool,
}

/// The state of every page that the public read API shows: published and
/// not in the trash (public-api.md §3). The query of every visible-page
/// read takes its values from here (`models::pages::Model::find_live_visible`).
pub const VISIBLE: PageState = PageState {
    published: true,
    in_trash: false,
};

impl PageState {
    /// Whether the public read API shows a page in this state: only a
    /// published page outside the trash (public-api.md §3). A hidden page,
    /// and any page in the trash, answer `404 not_found`, as a missing page
    /// does.
    #[must_use]
    pub const fn is_visible(self) -> bool {
        self.published == VISIBLE.published && self.in_trash == VISIBLE.in_trash
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_published_page_outside_the_trash_is_visible() {
        // Every state there is: the rule of public-api.md §3.
        for (published, in_trash, visible) in [
            (true, false, true),
            (true, true, false),
            (false, false, false),
            (false, true, false),
        ] {
            assert_eq!(
                PageState {
                    published,
                    in_trash
                }
                .is_visible(),
                visible,
                "published {published}, in the trash {in_trash}"
            );
        }
        assert!(VISIBLE.is_visible());
    }
}
