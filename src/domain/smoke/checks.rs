//! The checks of the smoke suite, by name.
//!
//! The names are part of the output that the nightly job's record and gate
//! G8 of the cut-over read, so they never change without cutover.md §5.2,
//! which lists them.

use core::fmt;

/// One check of the suite, in the order in which the output lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Check {
    /// `/_readiness` answers `200`.
    Readiness,
    /// The served OpenAPI document is the one of this binary.
    Contract,
    /// Every operation of the document has a check and was called.
    Operations,
    /// The home list visits every published post once, in order.
    HomePaging,
    /// The archive's months add up to the same posts.
    Archive,
    /// Every post answers on its own address with what a post always has.
    Posts,
    /// Every author that a post names, with exactly the posts that name it.
    Authors,
    /// Every label that a post carries, with exactly the posts that do.
    Labels,
    /// A search finds a post by a word of its title, and nothing for nonsense.
    Search,
    /// The pages that the site's templates link to by a fixed slug.
    SitePages,
    /// The menu: two levels, every item with its kind of link, and every
    /// linked page answers.
    Menu,
    /// The canteen weeks, the current and the next one among them.
    Canteen,
    /// The events of every month.
    Events,
    /// The colleagues.
    Colleagues,
    /// The notices.
    Notices,
    /// The partner banners.
    Banners,
    /// The site settings.
    Settings,
    /// The Diáktoll issues.
    Diaktoll,
    /// Every address of a picture or file in every answer, those of the
    /// pictures in the HTML bodies too.
    MediaAddresses,
    /// The markup of every HTML body in every answer.
    HtmlBodies,
    /// The headers of a good answer, and its revalidation.
    Caching,
    /// The documented answers to unknown and wrong addresses.
    Errors,
}

impl Check {
    /// Every check, in the order of the output.
    pub const ALL: [Self; 22] = [
        Self::Readiness,
        Self::Contract,
        Self::Operations,
        Self::HomePaging,
        Self::Archive,
        Self::Posts,
        Self::Authors,
        Self::Labels,
        Self::Search,
        Self::SitePages,
        Self::Menu,
        Self::Canteen,
        Self::Events,
        Self::Colleagues,
        Self::Notices,
        Self::Banners,
        Self::Settings,
        Self::Diaktoll,
        Self::MediaAddresses,
        Self::HtmlBodies,
        Self::Caching,
        Self::Errors,
    ];

    /// The name in the output and in both report files.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Readiness => "readiness",
            Self::Contract => "contract",
            Self::Operations => "operations",
            Self::HomePaging => "home_paging",
            Self::Archive => "archive",
            Self::Posts => "posts",
            Self::Authors => "authors",
            Self::Labels => "labels",
            Self::Search => "search",
            Self::SitePages => "site_pages",
            Self::Menu => "menu",
            Self::Canteen => "canteen",
            Self::Events => "events",
            Self::Colleagues => "colleagues",
            Self::Notices => "notices",
            Self::Banners => "banners",
            Self::Settings => "settings",
            Self::Diaktoll => "diaktoll",
            Self::MediaAddresses => "media_addresses",
            Self::HtmlBodies => "html_bodies",
            Self::Caching => "caching",
            Self::Errors => "errors",
        }
    }
}

impl fmt::Display for Check {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn every_check_is_listed_once_in_order_under_a_name_of_its_own() {
        assert!(Check::ALL.is_sorted());
        let names: BTreeSet<&str> = Check::ALL.iter().map(|check| check.name()).collect();
        assert_eq!(names.len(), Check::ALL.len());
        for check in Check::ALL {
            let name = check.to_string();
            assert!(
                name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'),
                "{name}"
            );
        }
        // The last variant is the last of the list, so none is missing.
        assert_eq!(Check::Errors as usize + 1, Check::ALL.len());
    }
}
