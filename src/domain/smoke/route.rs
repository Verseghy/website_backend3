//! The operations of the public API that the suite knows, and the addresses
//! that it can ask for.
//!
//! [`Target`] is the only type that the HTTP client takes an address from,
//! and only the functions of this module build one. So the suite can ask for
//! the public API, the readiness probe and nothing else: no admin address, no
//! preview token, no address that an answer names.
//!
//! A new route of `/api/v1` gets a [`Route`] here and a check that calls it.
//! `tests/tasks/smoke_public_api/mod.rs` holds [`Route::ALL`] to the served
//! route table and to the OpenAPI document, so CI finds a route without one,
//! and a run reports it too ("no smoke test for ...").

use core::fmt;

use percent_encoding::utf8_percent_encode;
use url::form_urlencoded;

use super::checks::Check;
use crate::domain::{calendar_month::CalendarMonth, storage_rules::SEGMENT, v1_params::IsoWeek};

/// An operation that the OpenAPI document describes; each is a `GET`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Route {
    /// The months that have posts.
    Archive,
    /// The posts of one month.
    ArchiveMonth,
    /// One author.
    Author,
    /// The posts of one author.
    AuthorPosts,
    /// The partner banners.
    Banners,
    /// The canteen's current and next week.
    CanteenCurrent,
    /// One canteen week.
    CanteenWeek,
    /// The colleagues.
    Colleagues,
    /// The Diáktoll issues.
    Diaktoll,
    /// The events on one month's grid.
    Events,
    /// One label.
    Label,
    /// The posts of one label.
    LabelPosts,
    /// The menu of the information pages.
    Menu,
    /// The notices.
    Notices,
    /// One page by its slug.
    Page,
    /// The home page's list of posts.
    Posts,
    /// The search.
    Search,
    /// One post.
    Post,
    /// The site settings.
    Settings,
}

impl Route {
    /// Every operation that the suite has a check for.
    pub const ALL: [Self; 19] = [
        Self::Archive,
        Self::ArchiveMonth,
        Self::Author,
        Self::AuthorPosts,
        Self::Banners,
        Self::CanteenCurrent,
        Self::CanteenWeek,
        Self::Colleagues,
        Self::Diaktoll,
        Self::Events,
        Self::Label,
        Self::LabelPosts,
        Self::Menu,
        Self::Notices,
        Self::Page,
        Self::Posts,
        Self::Search,
        Self::Post,
        Self::Settings,
    ];

    /// The path template, as the OpenAPI document and the router write it.
    #[must_use]
    pub const fn template(self) -> &'static str {
        match self {
            Self::Archive => "/api/v1/archive",
            Self::ArchiveMonth => "/api/v1/archive/{year}/{month}",
            Self::Author => "/api/v1/authors/{id}",
            Self::AuthorPosts => "/api/v1/authors/{id}/posts",
            Self::Banners => "/api/v1/banners",
            Self::CanteenCurrent => "/api/v1/canteen/current",
            Self::CanteenWeek => "/api/v1/canteen/{isoYear}/{isoWeek}",
            Self::Colleagues => "/api/v1/colleagues",
            Self::Diaktoll => "/api/v1/diaktoll",
            Self::Events => "/api/v1/events/{year}/{month}",
            Self::Label => "/api/v1/labels/{id}",
            Self::LabelPosts => "/api/v1/labels/{id}/posts",
            Self::Menu => "/api/v1/menu",
            Self::Notices => "/api/v1/notices",
            Self::Page => "/api/v1/pages/{slug}",
            Self::Posts => "/api/v1/posts",
            Self::Search => "/api/v1/posts/search",
            Self::Post => "/api/v1/posts/{id}",
            Self::Settings => "/api/v1/settings",
        }
    }

    /// The check that asks for this operation with valid parameters.
    #[must_use]
    pub const fn check(self) -> Check {
        match self {
            Self::Archive | Self::ArchiveMonth => Check::Archive,
            Self::Author | Self::AuthorPosts => Check::Authors,
            Self::Banners => Check::Banners,
            Self::CanteenCurrent | Self::CanteenWeek => Check::Canteen,
            Self::Colleagues => Check::Colleagues,
            Self::Diaktoll => Check::Diaktoll,
            Self::Events => Check::Events,
            Self::Label | Self::LabelPosts => Check::Labels,
            Self::Menu => Check::Menu,
            Self::Notices => Check::Notices,
            Self::Page => Check::SitePages,
            Self::Posts => Check::HomePaging,
            Self::Search => Check::Search,
            Self::Post => Check::Posts,
            Self::Settings => Check::Settings,
        }
    }
}

/// What a request asks for, without the values in its address: what the
/// output names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Endpoint {
    /// Loco's readiness probe.
    Readiness,
    /// The OpenAPI document.
    Document,
    /// An address under `/api/v1` that no route has.
    Unknown,
    /// An operation of the document.
    Route(Route),
}

impl Endpoint {
    /// The path template.
    #[must_use]
    pub const fn template(self) -> &'static str {
        match self {
            Self::Readiness => "/_readiness",
            Self::Document => "/api/v1/openapi.json",
            Self::Unknown => "/api/v1/smoke-no-such-route",
            Self::Route(route) => route.template(),
        }
    }
}

impl fmt::Display for Endpoint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "GET {}", self.template())
    }
}

/// Which part of a paged list a request asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Page<'a> {
    /// The most posts of the page.
    pub limit: u32,
    /// The `endCursor` of the page before, `None` for the newest posts.
    pub before: Option<&'a str>,
}

/// One address that the suite asks for: a path below the server's address,
/// with its query.
///
/// Neither its `Debug` nor any other text shows the path, which can hold a
/// slug or a search word; the output names [`Self::endpoint`].
#[derive(Clone, PartialEq, Eq)]
pub struct Target {
    endpoint: Endpoint,
    path: String,
    post: Option<i64>,
}

impl fmt::Debug for Target {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Target({})", self.endpoint)
    }
}

impl Target {
    /// An address whose template has no parameter.
    ///
    /// - `endpoint`: what to ask for.
    #[must_use]
    pub fn plain(endpoint: Endpoint) -> Self {
        Self {
            endpoint,
            path: endpoint.template().to_owned(),
            post: None,
        }
    }

    /// The address of `route` with `values` in the place of its path
    /// parameters, in their order, each percent-encoded.
    ///
    /// - `route`: the operation.
    /// - `values`: one value per `{parameter}` of its template.
    #[must_use]
    pub fn with_values(route: Route, values: &[&str]) -> Self {
        let mut values = values.iter();
        let path = route
            .template()
            .split('/')
            .skip(1)
            .fold(String::new(), |mut path, segment| {
                path.push('/');
                match segment.starts_with('{').then(|| values.next()).flatten() {
                    Some(value) => path.extend(utf8_percent_encode(value, SEGMENT)),
                    None => path.push_str(segment),
                }
                path
            });
        Self {
            endpoint: Endpoint::Route(route),
            path,
            post: None,
        }
    }

    /// The address of one record.
    ///
    /// - `route`: an operation whose one parameter is an id.
    /// - `id`: the record's id.
    #[must_use]
    pub fn record(route: Route, id: i64) -> Self {
        Self {
            post: (route == Route::Post).then_some(id),
            ..Self::with_values(route, &[&id.to_string()])
        }
    }

    /// The address of one month.
    ///
    /// - `route`: [`Route::ArchiveMonth`] or [`Route::Events`].
    /// - `month`: the month.
    #[must_use]
    pub fn month(route: Route, month: CalendarMonth) -> Self {
        Self::with_values(
            route,
            &[&month.year().to_string(), &month.month().to_string()],
        )
    }

    /// The address of one canteen week.
    ///
    /// - `week`: the week.
    #[must_use]
    pub fn week(week: IsoWeek) -> Self {
        Self::with_values(
            Route::CanteenWeek,
            &[&week.iso_year().to_string(), &week.iso_week().to_string()],
        )
    }

    /// This address with one more query parameter.
    ///
    /// - `name`: the parameter's name.
    /// - `value`: its value, encoded here.
    #[must_use]
    pub fn query(mut self, name: &str, value: &str) -> Self {
        self.path
            .push(if self.path.contains('?') { '&' } else { '?' });
        let pair = form_urlencoded::Serializer::new(String::new())
            .append_pair(name, value)
            .finish();
        self.path.push_str(&pair);
        self
    }

    /// This address of a post list with the parameters of one page.
    ///
    /// - `page`: which page.
    #[must_use]
    pub fn page(self, page: Page<'_>) -> Self {
        let target = self.query("limit", &page.limit.to_string());
        match page.before {
            Some(cursor) => target.query("before", cursor),
            None => target,
        }
    }

    /// What the address asks for.
    #[must_use]
    pub const fn endpoint(&self) -> Endpoint {
        self.endpoint
    }

    /// The id of the post that is asked for by its own address, the one value
    /// of an address that the output may name.
    #[must_use]
    pub const fn post(&self) -> Option<i64> {
        self.post
    }

    /// The path and the query, for the request line alone.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use proptest::prelude::*;
    use url::Url;

    use super::*;

    #[test]
    fn every_route_is_listed_once_below_the_public_api() {
        assert!(Route::ALL.is_sorted());
        assert_eq!(Route::Settings as usize + 1, Route::ALL.len());
        let templates: BTreeSet<&str> = Route::ALL.iter().map(|route| route.template()).collect();
        assert_eq!(templates.len(), Route::ALL.len());
        assert!(templates.iter().all(|path| path.starts_with("/api/v1/")));
        for route in Route::ALL {
            assert!(Check::ALL.contains(&route.check()));
        }
        for endpoint in [Endpoint::Document, Endpoint::Unknown] {
            assert!(!templates.contains(endpoint.template()));
        }
    }

    #[test]
    fn the_addresses_are_the_ones_of_the_specification() {
        let day = |text: &str| text.parse().expect("a day");
        let month = CalendarMonth::containing(day("2026-09-28")).expect("a month");
        let week = IsoWeek::containing(day("2027-01-01")).expect("a week");
        for (target, path) in [
            (Target::plain(Endpoint::Route(Route::Menu)), "/api/v1/menu"),
            (Target::plain(Endpoint::Readiness), "/_readiness"),
            (Target::record(Route::Post, 600), "/api/v1/posts/600"),
            (Target::month(Route::Events, month), "/api/v1/events/2026/9"),
            (Target::week(week), "/api/v1/canteen/2026/53"),
            (
                Target::with_values(Route::Page, &["a/../b ő"]),
                "/api/v1/pages/a%2F..%2Fb%20%C5%91",
            ),
            (
                Target::plain(Endpoint::Route(Route::Search))
                    .query("q", "ő & b")
                    .page(Page {
                        limit: 20,
                        before: Some("a+b="),
                    }),
                "/api/v1/posts/search?q=%C5%91+%26+b&limit=20&before=a%2Bb%3D",
            ),
        ] {
            assert_eq!(target.path(), path);
        }
    }

    proptest! {
        #[test]
        fn a_value_never_changes_which_endpoint_is_asked_nor_shows_in_debug(
            value in "\\PC{1,30}",
        ) {
            let target = Target::with_values(Route::AuthorPosts, &[&value]).query("before", &value);
            let url = Url::parse(&format!("http://localhost{}", target.path())).expect("a URL");
            // "." and ".." are the values that a URL parser drops; the server
            // gets the request line as it is, and they are no slug or id.
            if value != "." && value != ".." {
                let segments: Vec<&str> = url.path_segments().expect("a path").collect();
                prop_assert_eq!(segments.len(), 5);
                prop_assert_eq!(segments[4], "posts");
            }
            let before = url.query_pairs().find(|(name, _)| name == "before");
            prop_assert_eq!(before.map(|(_, text)| text.into_owned()), Some(value));
            prop_assert_eq!(
                format!("{target:?}"),
                "Target(GET /api/v1/authors/{id}/posts)"
            );
        }
    }
}
