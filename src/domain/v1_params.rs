//! The parameter rules of the public read API (public-api.md §2.5, §8).
//!
//! axum's `Path` and `Query` extractors answer a value they cannot
//! deserialize with their own `400 text/plain`, and Loco wraps only
//! JSON-body rejections (public-api.md §2.5). So a public handler takes its
//! path and query values as strings and checks them here, and the controller
//! turns every [`Rejection`] into the JSON error of §8
//! (`crate::dtos::v1::error::Error`). The checks need no database, and §8
//! runs them before any query: no value a client sends reaches PostgreSQL
//! unchecked, and none can make it fail (a `text` column cannot even hold
//! U+0000).
//!
//! What each rule of §2.1 and §2.5 becomes here:
//!
//! - **Query decoding** ([`Query::parse`]): the query string is read by the
//!   `application/x-www-form-urlencoded` rules that browsers write it with,
//!   the parser of the WHATWG URL Standard, which the `url` crate implements:
//!   pairs are separated by `&` only, `+` is a space, `%2B` is `+`, `%23` is
//!   `#`, names are decoded like values, and bytes that are not UTF-8 after
//!   percent-decoding become U+FFFD, as in a browser. A parameter without
//!   `=` (`?token`) is present with an empty value.
//! - **Repeated and unknown parameters** ([`Query::first`]): the first value
//!   of a name wins; later values and unknown names are ignored. Names are
//!   compared exactly, so `LIMIT` is an unknown parameter.
//! - **`{id}`** ([`id`]): ASCII digits only, no sign and no spaces, with the
//!   value 1 to [`MAX_ID`] (2^53 − 1, so that the id stays exact as a JSON
//!   number, ADR 0005); leading zeros are accepted, `007` is 7. Otherwise
//!   [`Rejection::Id`] (`400 invalid_id`).
//! - **`{isoYear}` and `{isoWeek}`** ([`iso_week`]): ASCII digits each, an
//!   ISO week-numbering year from 1 to 9999 and a week that the year has, 1
//!   to 52, or 53 in a long ISO year (2026-W53 exists, 2025-W53 and
//!   2027-W53 do not); leading zeros are accepted, as for `{id}`. Otherwise
//!   [`Rejection::Week`] (`400 invalid_week`, public-api.md §7.8: never a
//!   `500` and never `[]`). The rules are those of the canteen's week view
//!   (`super::canteen::week::CanteenWeek::parse`), which reads these two
//!   segments with the same text rules, but for one: the view also refuses
//!   a week with a day after 31 December of
//!   `super::budapest::CHRONO_TZ_LAST_CHANGE_YEAR`, which backend3 does not
//!   store (ADR 0041 §2), while the public API reads every week of the years
//!   1 to 9999 that §2.5 names. Such a week can hold no stored day after
//!   that 31 December, so its answer lists the days before it (2099-W53's
//!   Monday to Thursday) or none, as the public month bounds still take
//!   every year up to 9999 (ADR 0041, D122). The two weeks of
//!   `GET /api/v1/canteen/current`, which takes no parameter (§7.9), are
//!   weeks of the same kind, found from a day ([`IsoWeek::containing`],
//!   [`IsoWeek::next`]) by `super::canteen::current`.
//! - **`{year}` and `{month}`** ([`year_month`]): ASCII digits each, a
//!   calendar year from 1 to 9999 (DEC-13) and a month from 1 to 12; leading
//!   zeros are accepted, as for `{id}`. Otherwise [`Rejection::Year`] or
//!   [`Rejection::Month`], both `400 invalid_date`: unlike a week, each of
//!   the two is right or wrong by itself, so the answer can say which one is
//!   wrong (public-api.md §8). The two make one month of the school's
//!   calendar (`super::calendar_month::CalendarMonth`), and every year of
//!   the range has its twelve months, those after the last day that backend3
//!   can store included (ADR 0041, D122).
//! - **`{slug}`** ([`slug`]): any text of at most [`SLUG_MAX_CHARS`]
//!   characters without U+0000, as it is: never trimmed, lower-cased or
//!   checked against the form of a stored slug, because a page is found by
//!   the exact bytes of its slug (public-api.md §7.12, DEC-14). There is no
//!   `400` for a slug: a longer one, or one with U+0000, can equal no stored
//!   slug (ADR 0018 §2.1), so it is [`Rejection::Slug`] (`404 not_found`
//!   without a database query).
//! - **`limit`** ([`limit`]): absent means [`Limit::DEFAULT`]; present, it
//!   must be ASCII digits with the value 1 to [`Limit::MAX`], the cap that
//!   ADR 0023 §4 makes a hardening rule (parity PLT-38). `limit=` and
//!   `limit=+5` are not digits. Otherwise [`Rejection::Limit`]
//!   (`400 invalid_limit`).
//! - **`before`** ([`before`]): absent means the first page; present, it
//!   must be a cursor `YYYY-MM-DD#<id>` (`super::cursor`, public-api.md
//!   §5.2), so `before=` is refused too. Otherwise [`Rejection::Cursor`]
//!   (`400 invalid_cursor`), which carries backend2's text for the mistake.
//! - **`featured`** ([`featured`]): absent or exactly `false` means no
//!   filter, every visible post, and exactly `true` keeps only the featured
//!   ones (public-api.md §7.1: backend2's meaning; `false` is not
//!   "non-featured"). Any other value, `True`, `1` and `featured=` included,
//!   is [`Rejection::Featured`] (`400 invalid_query`).
//! - **`q`** ([`search`]): the term of the public search, which needs one.
//!   It is trimmed of Unicode white space and then has 1 to
//!   `super::search_term::MAX_CHARS` (200) characters and no U+0000: the
//!   rules that the admin's lists share ([`SearchTerm::parse`]), but for the
//!   empty term, which filters nothing there and is refused here. A missing
//!   `q`, an empty one, a longer one or one with U+0000 is
//!   [`Rejection::Search`] (`400 invalid_query`), with the reason.
//! - **`token`** ([`token`]): any string of at most [`MAX_TOKEN_CHARS`]
//!   characters without U+0000. Absent means "no preview"; present, even
//!   empty, means a preview (public-api.md §7.3). A longer token or one with
//!   U+0000 can match no stored token, so it is [`Rejection::Token`]
//!   (`404 not_found` without a database query).
//! - **The check order** (§8): when several parameters are wrong, the first
//!   failing check in this order wins: the path parameters, then `limit`,
//!   `before`, `featured` and `q`. [`Rejection`]'s variants are declared in
//!   that order, so its `Ord` is the check order and
//!   [`Rejection::CHECK_ORDER`] lists it. A handler checks its parameters in
//!   that order and returns the first rejection (`?`), so the answer does not
//!   depend on how the client ordered the query string. `token` is not in
//!   §8's list: its refusal is a `404`, which the endpoint would also answer
//!   for a token that matches nothing, so it comes after every `400` check.
//!
//! A path value that axum cannot percent-decode into UTF-8 never reaches
//! these functions: axum's `Path` refuses it first. A handler that takes
//! `Result<Path<String>, PathRejection>` answers that refusal with the
//! parameter's rejection, because such a value is not digits either, and no
//! stored slug, which is ASCII (ADR 0018 §2.1).

use std::borrow::Cow;

use chrono::{Datelike, Days, NaiveDate, Weekday};
use url::form_urlencoded;

use super::{
    calendar_month::{CalendarMonth, LAST_MONTH},
    canteen::week::{CanteenWeek, WeekError},
    cursor::{Cursor, CursorError},
    date_text::{FIRST_YEAR, LAST_YEAR},
    search_term::{SearchTerm, SearchTermError},
    slug::SLUG_MAX_CHARS,
};

/// The largest `{id}`: 2^53 − 1, the largest integer that every JSON client
/// reads exactly (public-api.md §2.5, ADR 0005 §3).
pub const MAX_ID: i64 = 9_007_199_254_740_991;

/// The most characters (Unicode scalar values) a `token` may have.
pub const MAX_TOKEN_CHARS: usize = 255;

/// The path parameter that names a calendar year, as the path template
/// writes it.
pub const YEAR_PARAM: &str = "year";

/// The path parameter that names a month of the year, as the path template
/// writes it.
pub const MONTH_PARAM: &str = "month";

/// The query parameter that sets the page size of a paged list.
pub const LIMIT_PARAM: &str = "limit";

/// The query parameter that carries a preview token.
pub const TOKEN_PARAM: &str = "token";

/// The query parameter that carries the cursor of a paged list's next page.
pub const BEFORE_PARAM: &str = "before";

/// The query parameter that keeps only the featured posts of `GET /posts`.
pub const FEATURED_PARAM: &str = "featured";

/// The query parameter that carries the term of the public search.
pub const SEARCH_PARAM: &str = "q";

/// Why the `q` of the public search was refused.
///
/// The message is the end of an English sentence that starts with the
/// parameter, like [`SearchTermError`]'s, for the answer's description. It
/// never holds the term.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, thiserror::Error)]
pub enum SearchRejection {
    /// There is no `q`, or nothing is left of it once it is trimmed: a
    /// search needs a term.
    #[error("must not be empty")]
    Missing,
    /// The term itself breaks a rule that every search has.
    #[error(transparent)]
    Term(#[from] SearchTermError),
}

/// A parameter that failed its check (public-api.md §2.5), one variant per
/// parameter.
///
/// The variants are declared in the check order of public-api.md §8, so the
/// derived `Ord` is that order: when several parameters are wrong, the
/// smallest rejection is the one to answer. A new parameter is added at its
/// place in that order and to [`Self::CHECK_ORDER`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rejection {
    /// A path `{id}` that is not digits or is outside 1 to [`MAX_ID`]:
    /// `400 invalid_id`.
    Id,
    /// A path `{isoYear}` or `{isoWeek}` that is not digits, a year outside
    /// 1 to 9999, or a week that the ISO year does not have:
    /// `400 invalid_week`. One variant for the pair: §8 gives both one
    /// code, and whether a week exists depends on both. No route has both
    /// an `{id}` and a week, so their order among the path parameters
    /// decides nothing yet.
    Week,
    /// A path `{year}` that is not digits or is outside 1 to 9999:
    /// `400 invalid_date`. No route has it together with an `{id}`, a week
    /// or a slug, so its place among them decides nothing yet; it comes
    /// before the month, as in the path.
    Year,
    /// A path `{month}` that is not digits or is outside 1 to 12:
    /// `400 invalid_date`.
    Month,
    /// A path `{slug}` longer than [`SLUG_MAX_CHARS`] or with U+0000, which
    /// no stored slug can equal: `404 not_found`, without a database query.
    /// A path parameter, so it comes before the query parameters; the one
    /// route that has it reads none.
    Slug,
    /// A `limit` that is not digits or is outside 1 to [`Limit::MAX`]:
    /// `400 invalid_limit`.
    Limit,
    /// A `before` that is no cursor (public-api.md §5.2), with the reason,
    /// whose text the answer's description carries: `400 invalid_cursor`.
    Cursor(CursorError),
    /// A `featured` that is neither exactly `true` nor exactly `false`:
    /// `400 invalid_query`.
    Featured,
    /// A `q` that is missing or empty once trimmed, or that no search term
    /// can be ([`SearchTerm::parse`]: too long, or with U+0000), with the
    /// reason, which the answer's description says: `400 invalid_query`.
    Search(SearchRejection),
    /// A `token` longer than [`MAX_TOKEN_CHARS`] or with U+0000, which no
    /// stored token can equal: `404 not_found`, without a database query.
    Token,
}

impl Rejection {
    /// Every rejection, in the check order of public-api.md §8. The cursor's
    /// and the search's are listed with their first reason; the reasons of
    /// one parameter share one place.
    pub const CHECK_ORDER: [Self; 10] = [
        Self::Id,
        Self::Week,
        Self::Year,
        Self::Month,
        Self::Slug,
        Self::Limit,
        Self::Cursor(CursorError::WrongFormat),
        Self::Featured,
        Self::Search(SearchRejection::Missing),
        Self::Token,
    ];

    /// The name of the parameter, as the path template or the query string
    /// writes it, for log lines and error descriptions. The week's two
    /// segments are named together, as the template writes them.
    #[must_use]
    pub const fn parameter(self) -> &'static str {
        match self {
            Self::Id => "id",
            Self::Week => WEEK_PARAMS,
            Self::Year => YEAR_PARAM,
            Self::Month => MONTH_PARAM,
            Self::Slug => "slug",
            Self::Limit => LIMIT_PARAM,
            Self::Cursor(_) => BEFORE_PARAM,
            Self::Featured => FEATURED_PARAM,
            Self::Search(_) => SEARCH_PARAM,
            Self::Token => TOKEN_PARAM,
        }
    }
}

/// The two path parameters of a week, as [`Rejection::parameter`] names
/// them.
pub const WEEK_PARAMS: &str = "isoYear/isoWeek";

/// One ISO week that a public path names with `{isoYear}` and `{isoWeek}`
/// (public-api.md §2.5, §7.8): any week of the ISO years 1 to 9999 that its
/// year has. Built only by [`iso_week`], from a path, and by
/// [`IsoWeek::containing`] and [`IsoWeek::next`], from a day or another week,
/// so a value is always such a week; ordered by time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IsoWeek {
    /// The week's Monday, which names it: its ISO year and week are the
    /// Monday's.
    monday: NaiveDate,
}

impl IsoWeek {
    /// The week that holds `day`, for the weeks that no path names but the
    /// calendar does: the one that contains today (public-api.md §7.9).
    ///
    /// - `day`: any calendar day.
    ///
    /// `None` for a day outside the ISO years 1 to 9999, which no public
    /// path could name (§2.5): before 0001-01-01, or after 10000-01-02, the
    /// Sunday of 9999-W52. The arithmetic is the week view's
    /// (`CanteenWeek::containing`), without the view's own last week, as for
    /// [`iso_week`].
    #[must_use]
    pub fn containing(day: NaiveDate) -> Option<Self> {
        public_week(CanteenWeek::containing(day))
    }

    /// The week after this one, or `None` for 9999-W52, the last week of the
    /// public API. After the last week of an ISO year, its week 52 or 53,
    /// comes week 1 of the next.
    #[must_use]
    pub fn next(self) -> Option<Self> {
        Self::containing(self.monday.checked_add_days(Days::new(7))?)
    }

    /// The week's Monday, its first day.
    #[must_use]
    pub const fn monday(self) -> NaiveDate {
        self.monday
    }

    /// The week's Sunday, its last day. 9999-W52 ends on 10000-01-02, which
    /// chrono holds (its range reaches far beyond the year 9999), so the sum
    /// never fails; no stored day is that late (ADR 0041 §2), so the read
    /// that takes it as its bound finds none there.
    #[must_use]
    pub fn sunday(self) -> NaiveDate {
        self.monday + Days::new(6)
    }

    /// The week's ISO week-numbering year, 1 to 9999.
    #[must_use]
    pub fn iso_year(self) -> i32 {
        self.monday.iso_week().year()
    }

    /// The week's number in its ISO year, 1 to 53.
    #[must_use]
    pub fn iso_week(self) -> u32 {
        self.monday.iso_week().week()
    }
}

/// The decoded query string of one request (public-api.md §2.1).
///
/// It keeps every pair in the order the client sent them, so that
/// [`Query::first`] can answer the first value of a name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Query<'a> {
    /// The decoded `(name, value)` pairs, in request order.
    pairs: Vec<(Cow<'a, str>, Cow<'a, str>)>,
}

impl<'a> Query<'a> {
    /// Decodes a raw query string by the `application/x-www-form-urlencoded`
    /// rules (the module documentation lists them).
    ///
    /// - `raw`: the query string as the request carried it, without the
    ///   leading `?` and still percent-encoded (axum's `RawQuery`), or `None`
    ///   when the request had no query.
    #[must_use]
    pub fn parse(raw: Option<&'a str>) -> Self {
        Self {
            pairs: raw
                .map(|raw| form_urlencoded::parse(raw.as_bytes()).collect())
                .unwrap_or_default(),
        }
    }

    /// The decoded value of the first parameter called `name`, or `None` when
    /// the query has no such parameter. Later parameters of the same name are
    /// ignored (public-api.md §2.1).
    ///
    /// - `name`: the decoded parameter name, compared exactly.
    #[must_use]
    pub fn first(&self, name: &str) -> Option<&str> {
        self.pairs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_ref())
    }
}

/// The page size of a paged list: 1 to [`Limit::MAX`] items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Limit(u8);

impl Limit {
    /// The page size when the request sets none (public-api.md §10).
    pub const DEFAULT: Self = Self(20);

    /// The largest page size a request may ask for (public-api.md §10, ADR
    /// 0023 §4).
    pub const MAX: Self = Self(100);

    /// The number of items, for the query's `LIMIT`.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }
}

/// Checks a path `{id}`.
///
/// - `raw`: the path segment as axum decoded it.
///
/// # Errors
///
/// [`Rejection::Id`] unless `raw` is ASCII digits with a value from 1 to
/// [`MAX_ID`].
pub fn id(raw: &str) -> Result<i64, Rejection> {
    decimal_in(raw, 1, MAX_ID.unsigned_abs())
        .and_then(|value| i64::try_from(value).ok())
        .ok_or(Rejection::Id)
}

/// Checks the path `{isoYear}` and `{isoWeek}` of
/// `GET /api/v1/canteen/{isoYear}/{isoWeek}` (public-api.md §2.5, §7.8).
///
/// - `iso_year`: the year's path segment, as axum decoded it.
/// - `iso_week`: the week's path segment, as axum decoded it.
///
/// Each is ASCII digits only (no sign, no space, no other digit of Unicode,
/// not empty), leading zeros accepted; the year is an ISO week-numbering
/// year from 1 to 9999, and the week one that the year has: 1 to 52, or 53
/// in a long ISO year. The checks are the week view's
/// (`CanteenWeek::parse`, ADR 0018 §4.7), in its order, so that both APIs
/// read a week's path alike. The one rule of the view that the public
/// API does not have is its last week, 2099-W52 (the module
/// documentation): a week whose days reach past the tz table is still a
/// week of the public API.
///
/// # Errors
///
/// [`Rejection::Week`] for either segment that is not digits, a year
/// outside 1 to 9999 or a week that the year does not have (week 0, a week
/// above 53, or 53 in a year with 52 weeks).
pub fn iso_week(iso_year: &str, iso_week: &str) -> Result<IsoWeek, Rejection> {
    public_week(CanteenWeek::parse(iso_year, iso_week)).ok_or(Rejection::Week)
}

/// The week of the public API for what the week view's arithmetic answered,
/// or `None` for a week that the public API does not have either (§2.5).
///
/// - `week`: the view's week, or why it has none.
fn public_week(week: Result<CanteenWeek, WeekError>) -> Option<IsoWeek> {
    match week {
        Ok(week) => Some(IsoWeek {
            monday: week.monday(),
        }),
        // The view's own limit (ADR 0041 §2), checked after every rule of
        // §2.5 passed: the year is 2099 to 9999 and has the week, so it has
        // a Monday. `from_isoywd_opt` answers for it as the view does
        // before this check.
        Err(WeekError::AfterTzTable { iso_year, iso_week }) => {
            NaiveDate::from_isoywd_opt(iso_year, iso_week, Weekday::Mon)
                .map(|monday| IsoWeek { monday })
        }
        Err(
            WeekError::NotDigits | WeekError::YearOutOfRange { .. } | WeekError::NoSuchWeek { .. },
        ) => None,
    }
}

/// Checks the path `{year}` and `{month}` of
/// `GET /api/v1/archive/{year}/{month}` and
/// `GET /api/v1/events/{year}/{month}` (public-api.md §2.5, §7.7, §7.10).
///
/// - `year`: the year's path segment, as axum decoded it.
/// - `month`: the month's path segment, as axum decoded it.
///
/// Each is ASCII digits only (no sign, no space, no other digit of Unicode,
/// not empty), leading zeros accepted, so `2026/01` is `2026/1`.
///
/// # Errors
///
/// [`Rejection::Year`] unless `year` is a calendar year from 1 to 9999, and
/// then [`Rejection::Month`] unless `month` is 1 to 12: when both are wrong,
/// the year is reported.
pub fn year_month(year: &str, month: &str) -> Result<CalendarMonth, Rejection> {
    let first_year = u64::from(FIRST_YEAR.unsigned_abs());
    let last_year = u64::from(LAST_YEAR.unsigned_abs());
    let year = decimal_in(year, first_year, last_year)
        .and_then(|value| i32::try_from(value).ok())
        .ok_or(Rejection::Year)?;
    decimal_in(month, 1, u64::from(LAST_MONTH))
        .and_then(|value| u32::try_from(value).ok())
        // Every checked year has each of the twelve months.
        .and_then(|month| CalendarMonth::new(year, month))
        .ok_or(Rejection::Month)
}

/// Checks the path `{slug}` of `GET /api/v1/pages/{slug}` (public-api.md
/// §2.5, §7.12).
///
/// - `raw`: the path segment as axum decoded it.
///
/// Returns the slug as it is, to be compared with the stored slugs byte for
/// byte (DEC-14): an upper-case or an accented form, or one with a space at
/// its end, is another text, which no page has.
///
/// # Errors
///
/// [`Rejection::Slug`] when the slug has more than [`SLUG_MAX_CHARS`]
/// characters or contains U+0000.
pub fn slug(raw: &str) -> Result<&str, Rejection> {
    if fits_text(raw, SLUG_MAX_CHARS) {
        Ok(raw)
    } else {
        Err(Rejection::Slug)
    }
}

/// Checks the `limit` query parameter.
///
/// - `raw`: its first value ([`Query::first`] of [`LIMIT_PARAM`]), or `None`
///   when the request has none.
///
/// # Errors
///
/// [`Rejection::Limit`] when a value is given and it is not ASCII digits with
/// a value from 1 to [`Limit::MAX`].
pub fn limit(raw: Option<&str>) -> Result<Limit, Rejection> {
    let Some(raw) = raw else {
        return Ok(Limit::DEFAULT);
    };
    decimal_in(raw, 1, u64::from(Limit::MAX.get()))
        .and_then(|value| u8::try_from(value).ok())
        .map(Limit)
        .ok_or(Rejection::Limit)
}

/// Checks the `before` query parameter of a paged post list (public-api.md
/// §5.2, §7.1).
///
/// - `raw`: its first value ([`Query::first`] of [`BEFORE_PARAM`]), or
///   `None` when the request has none.
///
/// Returns `None` without a cursor, for the first page, and the position
/// that the page starts below otherwise.
///
/// # Errors
///
/// [`Rejection::Cursor`] with the reason when a value is given and it is no
/// cursor, the empty value included.
pub fn before(raw: Option<&str>) -> Result<Option<Cursor>, Rejection> {
    raw.map(Cursor::decode)
        .transpose()
        .map_err(Rejection::Cursor)
}

/// Checks the `featured` query parameter of `GET /posts` (public-api.md
/// §7.1).
///
/// - `raw`: its first value ([`Query::first`] of [`FEATURED_PARAM`]), or
///   `None` when the request has none.
///
/// Returns whether the list keeps only the featured posts: `true` for
/// exactly `true`, and `false`, no filter, for exactly `false` and for no
/// value at all. `false` is backend2's "every post", never "the posts that
/// are not featured".
///
/// # Errors
///
/// [`Rejection::Featured`] for any other value, compared exactly, so `True`,
/// `1`, ` true` and the empty value are refused.
pub fn featured(raw: Option<&str>) -> Result<bool, Rejection> {
    match raw {
        None | Some("false") => Ok(false),
        Some("true") => Ok(true),
        Some(_) => Err(Rejection::Featured),
    }
}

/// Checks the `q` query parameter of `GET /posts/search` (public-api.md
/// §2.5, §7.2).
///
/// - `raw`: its first value ([`Query::first`] of [`SEARCH_PARAM`]), or
///   `None` when the request has none.
///
/// Returns the trimmed term, never empty.
///
/// # Errors
///
/// [`Rejection::Search`] with the reason: [`SearchRejection::Missing`]
/// without a value or for one that is empty or only white space, and
/// otherwise what [`SearchTerm::parse`] refuses.
pub fn search(raw: Option<&str>) -> Result<SearchTerm, Rejection> {
    raw.map(SearchTerm::parse)
        .transpose()
        .map_err(|error| Rejection::Search(error.into()))?
        .flatten()
        .ok_or(Rejection::Search(SearchRejection::Missing))
}

/// Checks the `token` query parameter of a preview (public-api.md §7.3).
///
/// - `raw`: its first value ([`Query::first`] of [`TOKEN_PARAM`]), or `None`
///   when the request has none.
///
/// Returns `None` without a token, and the token itself otherwise; an empty
/// token is a token, which matches nothing.
///
/// # Errors
///
/// [`Rejection::Token`] when the token has more than [`MAX_TOKEN_CHARS`]
/// characters or contains U+0000.
pub fn token(raw: Option<&str>) -> Result<Option<&str>, Rejection> {
    match raw {
        None => Ok(None),
        Some(raw) if fits_text(raw, MAX_TOKEN_CHARS) => Ok(Some(raw)),
        Some(_) => Err(Rejection::Token),
    }
}

/// Whether a stored text of at most `max_chars` characters could equal
/// `raw`: it has no more characters, and no U+0000, which PostgreSQL's
/// `text` cannot hold (public-api.md §2.5).
///
/// - `raw`: the value of a parameter that is compared with a stored text.
/// - `max_chars`: the most characters (Unicode scalar values) that the
///   stored text has.
fn fits_text(raw: &str, max_chars: usize) -> bool {
    // `nth` stops at the first character past the limit, so a long value is
    // not counted to its end.
    !raw.contains('\0') && raw.chars().nth(max_chars).is_none()
}

/// The value of `raw` when it is ASCII digits only and the value lies in
/// `min..=max`; `None` otherwise.
///
/// Rust's integer parsing accepts a leading `+` (public-api.md §2.5), so the
/// digits are checked first. Leading zeros are dropped before the length
/// check, so `0007` is 7 however many zeros it has, while a value too large
/// for `u64` is out of every range without being parsed.
fn decimal_in(raw: &str, min: u64, max: u64) -> Option<u64> {
    if raw.is_empty() || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let significant = raw.trim_start_matches('0');
    // `u64::MAX` has 20 digits; anything longer is above every range.
    if significant.len() > 20 {
        return None;
    }
    let value = if significant.is_empty() {
        0
    } else {
        significant.parse::<u64>().ok()?
    };
    (min..=max).contains(&value).then_some(value)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn ids_are_digits_from_one_to_two_to_the_53_minus_one() {
        for (raw, expected) in [
            ("1", 1),
            ("7", 7),
            ("600", 600),
            // Leading zeros are accepted (public-api.md §2.5).
            ("007", 7),
            ("0000000000000000000000000000000000000001", 1),
            ("9007199254740991", MAX_ID),
            ("09007199254740991", MAX_ID),
        ] {
            assert_eq!(id(raw), Ok(expected), "{raw:?}");
        }
        assert_eq!(MAX_ID, (1_i64 << 53) - 1);
    }

    #[test]
    fn other_ids_are_invalid() {
        for raw in [
            "",
            "0",
            "000",
            "9007199254740992",
            "18446744073709551616",
            "99999999999999999999999999999999",
            "+5",
            "-5",
            " 5",
            "5 ",
            "5a",
            "1e3",
            "0x10",
            "1.0",
            "1_000",
            // Digits outside ASCII: fullwidth one and Arabic-Indic three.
            "\u{ff11}",
            "\u{663}",
            "5\0",
            "%35",
        ] {
            assert_eq!(id(raw), Err(Rejection::Id), "{raw:?}");
        }
    }

    #[test]
    fn an_absent_limit_is_twenty() {
        assert_eq!(limit(None), Ok(Limit::DEFAULT));
        assert_eq!(Limit::DEFAULT.get(), 20);
    }

    #[test]
    fn limits_are_digits_from_one_to_a_hundred() {
        for (raw, expected) in [("1", 1), ("2", 2), ("20", 20), ("100", 100), ("0100", 100)] {
            assert_eq!(limit(Some(raw)).map(Limit::get), Ok(expected), "{raw:?}");
        }
        assert_eq!(Limit::MAX.get(), 100);
    }

    #[test]
    fn other_limits_are_invalid() {
        // `0`, `101` and `+5` are the cases public-api.md §7.1 names.
        for raw in [
            "",
            "0",
            "00",
            "101",
            "1000",
            "+5",
            "-1",
            " 5",
            "5 ",
            "1.5",
            "ten",
            "\u{ff15}",
            "99999999999999999999999",
        ] {
            assert_eq!(limit(Some(raw)), Err(Rejection::Limit), "{raw:?}");
        }
    }

    #[test]
    fn tokens_up_to_255_characters_without_nul_are_kept() {
        assert_eq!(token(None), Ok(None));
        // public-api.md §7.3: an empty token is present and matches nothing.
        assert_eq!(token(Some("")), Ok(Some("")));
        // The legacy shape: 80 characters of [A-Za-z0-9] (§7.3).
        let legacy = "aZ09".repeat(20);
        assert_eq!(token(Some(&legacy)), Ok(Some(legacy.as_str())));
        let longest = "t".repeat(MAX_TOKEN_CHARS);
        assert_eq!(token(Some(&longest)), Ok(Some(longest.as_str())));
        // Characters, not bytes: 255 two-byte characters are 510 bytes.
        let accented = "é".repeat(MAX_TOKEN_CHARS);
        assert_eq!(token(Some(&accented)), Ok(Some(accented.as_str())));
        // A space is kept as it is: the decoded `+` of a token that a hop
        // turned into a space then matches nothing (§7.3).
        assert_eq!(token(Some("a b")), Ok(Some("a b")));
    }

    #[test]
    fn longer_tokens_and_tokens_with_nul_are_not_found() {
        let too_long = "t".repeat(MAX_TOKEN_CHARS + 1);
        let accented = "é".repeat(MAX_TOKEN_CHARS + 1);
        for raw in [too_long.as_str(), accented.as_str(), "\0", "abc\0", "\0abc"] {
            assert_eq!(token(Some(raw)), Err(Rejection::Token), "{raw:?}");
        }
    }

    #[test]
    fn slugs_up_to_191_characters_without_nul_are_kept_as_they_are() {
        assert_eq!(SLUG_MAX_CHARS, 191, "public-api.md §2.5");
        let longest = "a".repeat(SLUG_MAX_CHARS);
        // Characters, not bytes: 191 two-byte characters are 382 bytes.
        let accented = "é".repeat(SLUG_MAX_CHARS);
        for raw in [
            "beiskolazas",
            longest.as_str(),
            accented.as_str(),
            // Texts that no page has as its slug are no error of the
            // client's: they match nothing (§2.5, §7.12). Nothing is
            // trimmed or lower-cased, so they cannot match one by accident.
            "Beiskolazas",
            "beiskolázás",
            " beiskolazas",
            "beiskolazas ",
            "a/b",
            "%00",
            "",
        ] {
            assert_eq!(slug(raw), Ok(raw), "{raw:?}");
        }
    }

    #[test]
    fn longer_slugs_and_slugs_with_nul_are_not_found() {
        let too_long = "a".repeat(SLUG_MAX_CHARS + 1);
        let accented = "é".repeat(SLUG_MAX_CHARS + 1);
        for raw in [
            too_long.as_str(),
            accented.as_str(),
            "\0",
            "beiskolazas\0",
            "\0beiskolazas",
        ] {
            assert_eq!(slug(raw), Err(Rejection::Slug), "{raw:?}");
        }
    }

    #[test]
    fn plus_is_a_space_and_escapes_are_decoded() {
        // public-api.md §2.1: `+` is a space, `%2B` is `+`, `%23` is `#`.
        let query = Query::parse(Some("q=a+b&plus=%2B&hash=%23&mixed=1%2B1+%3D+2"));
        assert_eq!(query.first("q"), Some("a b"));
        assert_eq!(query.first("plus"), Some("+"));
        assert_eq!(query.first("hash"), Some("#"));
        assert_eq!(query.first("mixed"), Some("1+1 = 2"));
        // UTF-8 and the NUL of `%00` come through decoded, for the checks.
        let query = Query::parse(Some("q=%C3%BCnnep&token=a%00b"));
        assert_eq!(query.first("q"), Some("ünnep"));
        assert_eq!(query.first("token"), Some("a\0b"));
        // Bytes that are not UTF-8 become U+FFFD, as in a browser.
        assert_eq!(Query::parse(Some("q=%FF")).first("q"), Some("\u{fffd}"));
    }

    #[test]
    fn names_are_decoded_too() {
        let query = Query::parse(Some("%6Cimit=5&a+b=c"));
        assert_eq!(query.first(LIMIT_PARAM), Some("5"));
        assert_eq!(query.first("a b"), Some("c"));
    }

    #[test]
    fn the_first_of_a_repeated_parameter_wins() {
        let query = Query::parse(Some("limit=5&limit=7&token=a&token=b"));
        assert_eq!(query.first(LIMIT_PARAM), Some("5"));
        assert_eq!(query.first(TOKEN_PARAM), Some("a"));
        // A first value that is invalid still wins over a later valid one.
        let query = Query::parse(Some("limit=0&limit=5"));
        assert_eq!(limit(query.first(LIMIT_PARAM)), Err(Rejection::Limit));
    }

    #[test]
    fn missing_and_unknown_parameters_are_absent() {
        for raw in [
            None,
            Some(""),
            Some("&"),
            Some("&&"),
            Some("other=1&LIMIT=5"),
        ] {
            let query = Query::parse(raw);
            assert_eq!(query.first(LIMIT_PARAM), None, "{raw:?}");
            assert_eq!(limit(query.first(LIMIT_PARAM)), Ok(Limit::DEFAULT));
        }
        assert_eq!(Query::parse(None), Query::default());
    }

    #[test]
    fn a_parameter_without_a_value_is_present_and_empty() {
        let query = Query::parse(Some("token&limit="));
        assert_eq!(query.first(TOKEN_PARAM), Some(""));
        assert_eq!(token(query.first(TOKEN_PARAM)), Ok(Some("")));
        assert_eq!(query.first(LIMIT_PARAM), Some(""));
        assert_eq!(limit(query.first(LIMIT_PARAM)), Err(Rejection::Limit));
    }

    #[test]
    fn only_ampersands_separate_pairs() {
        // The WHATWG parser does not split on `;`, unlike some servers.
        let query = Query::parse(Some("limit=5;limit=7&&=x&token==a"));
        assert_eq!(query.first(LIMIT_PARAM), Some("5;limit=7"));
        assert_eq!(query.first(""), Some("x"));
        // Only the first `=` separates the name from the value.
        assert_eq!(query.first(TOKEN_PARAM), Some("=a"));
    }

    #[test]
    fn rejections_follow_the_check_order_of_section_8() {
        // public-api.md §8: path parameters, then `limit`, `before`,
        // `featured` and `q`; the `404` of a token comes after every `400`.
        assert_eq!(
            Rejection::CHECK_ORDER,
            [
                Rejection::Id,
                Rejection::Week,
                Rejection::Year,
                Rejection::Month,
                Rejection::Slug,
                Rejection::Limit,
                Rejection::Cursor(CursorError::WrongFormat),
                Rejection::Featured,
                Rejection::Search(SearchRejection::Missing),
                Rejection::Token
            ]
        );
        assert!(
            Rejection::CHECK_ORDER
                .windows(2)
                .all(|pair| pair[0] < pair[1])
        );
        // Every variant is listed at its place: this match stops compiling
        // when a variant is added, until this test, and so CHECK_ORDER, name
        // it too.
        let place = |rejection: Rejection| match rejection {
            Rejection::Id => 0,
            Rejection::Week => 1,
            Rejection::Year => 2,
            Rejection::Month => 3,
            Rejection::Slug => 4,
            Rejection::Limit => 5,
            Rejection::Cursor(_) => 6,
            Rejection::Featured => 7,
            Rejection::Search(_) => 8,
            Rejection::Token => 9,
        };
        for (index, rejection) in Rejection::CHECK_ORDER.into_iter().enumerate() {
            assert_eq!(place(rejection), index, "{rejection:?}");
        }
        // Each reason of a cursor shares the cursor's place.
        for reason in [
            CursorError::WrongFormat,
            CursorError::WrongDate,
            CursorError::InvalidId,
        ] {
            let cursor = Rejection::Cursor(reason);
            assert_eq!(place(cursor), 6, "{reason:?}");
            assert!(Rejection::Limit < cursor && cursor < Rejection::Featured);
        }
        // So does each reason of a search term.
        for reason in [
            SearchRejection::Missing,
            SearchRejection::Term(SearchTermError::InvalidCharacter),
            SearchRejection::Term(SearchTermError::TooLong),
        ] {
            let search = Rejection::Search(reason);
            assert_eq!(place(search), 8, "{reason:?}");
            assert!(Rejection::Featured < search && search < Rejection::Token);
        }
        // The smallest rejection is the one to answer.
        let all_wrong = [Rejection::Token, Rejection::Limit, Rejection::Id];
        assert_eq!(all_wrong.iter().min(), Some(&Rejection::Id));
        // A week is a path parameter: it comes before every query check.
        let week_and_query = [Rejection::Token, Rejection::Limit, Rejection::Week];
        assert_eq!(week_and_query.iter().min(), Some(&Rejection::Week));
        // So are a year and a month, the year first.
        let month_and_query = [Rejection::Limit, Rejection::Month, Rejection::Year];
        assert_eq!(month_and_query.iter().min(), Some(&Rejection::Year));
        assert_eq!(month_and_query[..2].iter().min(), Some(&Rejection::Month));
        // So is a slug, although its refusal is a `404` like the token's.
        let slug_and_query = [Rejection::Token, Rejection::Limit, Rejection::Slug];
        assert_eq!(slug_and_query.iter().min(), Some(&Rejection::Slug));
        let query = [
            Rejection::Featured,
            Rejection::Cursor(CursorError::InvalidId),
            Rejection::Limit,
        ];
        assert_eq!(query.iter().min(), Some(&Rejection::Limit));
        assert_eq!(
            query[..2].iter().min(),
            Some(&Rejection::Cursor(CursorError::InvalidId))
        );
    }

    #[test]
    fn an_absent_before_is_the_first_page() {
        assert_eq!(before(None), Ok(None));
    }

    #[test]
    fn a_before_is_a_cursor() {
        let cursor = before(Some("2026-02-13#6"))
            .expect("a cursor")
            .expect("given");
        assert_eq!(cursor.to_string(), "2026-02-13#6");
        // The `#` arrives percent-encoded and is decoded first (§5.2).
        let query = Query::parse(Some("before=2026-02-13%236"));
        assert_eq!(
            before(query.first(BEFORE_PARAM)).map(|cursor| cursor.map(|c| c.to_string())),
            Ok(Some("2026-02-13#6".to_owned()))
        );
    }

    #[test]
    fn other_befores_are_refused_with_the_reason() {
        for (raw, reason) in [
            // Present but empty is no cursor either.
            ("", CursorError::WrongFormat),
            ("2026-02-13", CursorError::WrongFormat),
            ("2026-2-13#6", CursorError::WrongDate),
            ("2026-02-13#0", CursorError::InvalidId),
            ("2026-02-13#+6", CursorError::InvalidId),
        ] {
            assert_eq!(before(Some(raw)), Err(Rejection::Cursor(reason)), "{raw:?}");
        }
        // An unencoded `#` ends the query in a URL, so the server receives
        // the value without it: the wrong format.
        let query = Query::parse(Some("before=2026-02-13"));
        assert_eq!(
            before(query.first(BEFORE_PARAM)),
            Err(Rejection::Cursor(CursorError::WrongFormat))
        );
    }

    #[test]
    fn featured_is_exactly_true_or_false_and_false_is_no_filter() {
        assert_eq!(featured(None), Ok(false));
        assert_eq!(featured(Some("false")), Ok(false));
        assert_eq!(featured(Some("true")), Ok(true));
        // The values public-api.md §7.1 names, and their near misses.
        for raw in [
            "yes", "no", "", "True", "TRUE", "False", "1", "0", " true", "true ", "t", "on",
        ] {
            assert_eq!(featured(Some(raw)), Err(Rejection::Featured), "{raw:?}");
        }
    }

    #[test]
    fn the_query_of_a_post_list_is_checked_limit_before_featured() {
        // `/api/v1/posts?featured=yes&before=x&limit=0`: the limit is
        // reported, then the cursor, then `featured`, however the client
        // ordered them (§8).
        let check = |raw: &str| {
            let query = Query::parse(Some(raw));
            limit(query.first(LIMIT_PARAM))
                .and_then(|_| before(query.first(BEFORE_PARAM)))
                .and_then(|_| featured(query.first(FEATURED_PARAM)))
                .map(|_| ())
        };
        assert_eq!(
            check("featured=yes&before=x&limit=0"),
            Err(Rejection::Limit)
        );
        assert_eq!(
            check("featured=yes&before=x"),
            Err(Rejection::Cursor(CursorError::WrongFormat))
        );
        assert_eq!(check("featured=yes"), Err(Rejection::Featured));
        assert_eq!(
            check("featured=true&before=2026-01-01%2312&limit=5"),
            Ok(())
        );
    }

    /// The text of the term that `q` holds.
    fn searched(raw: Option<&str>) -> Result<String, Rejection> {
        search(raw).map(|term| term.as_str().to_owned())
    }

    #[test]
    fn a_search_has_a_trimmed_term_of_1_to_200_characters() {
        let longest = "ő".repeat(200);
        let padded = format!(" \u{3000}{longest}\t");
        for (raw, term) in [
            ("ünnep", "ünnep"),
            ("  őszi  kirándulás ", "őszi  kirándulás"),
            // Unicode white space, a no-break space among it.
            ("\u{a0}ő\u{85}", "ő"),
            // Wildcards are text, and so is a byte that was not UTF-8.
            ("%", "%"),
            ("\u{fffd}", "\u{fffd}"),
            (longest.as_str(), longest.as_str()),
            // Counted after the trim.
            (padded.as_str(), longest.as_str()),
        ] {
            assert_eq!(searched(Some(raw)), Ok(term.to_owned()), "{raw:?}");
        }
    }

    #[test]
    fn other_searches_are_refused_with_the_reason() {
        let too_long = "ő".repeat(201);
        for (raw, reason) in [
            (None, SearchRejection::Missing),
            (Some(""), SearchRejection::Missing),
            (Some(" \t\r\n"), SearchRejection::Missing),
            (Some("\u{a0}\u{2003}\u{3000}"), SearchRejection::Missing),
            (
                Some("\0"),
                SearchRejection::Term(SearchTermError::InvalidCharacter),
            ),
            (
                Some("ünnep\0"),
                SearchRejection::Term(SearchTermError::InvalidCharacter),
            ),
            (
                Some(&too_long),
                SearchRejection::Term(SearchTermError::TooLong),
            ),
        ] {
            assert_eq!(searched(raw), Err(Rejection::Search(reason)), "{raw:?}");
        }
    }

    #[test]
    fn a_search_reads_the_first_decoded_q_and_is_checked_after_the_paging() {
        let check = |raw: &str| {
            let query = Query::parse(Some(raw));
            limit(query.first(LIMIT_PARAM))
                .and_then(|_| before(query.first(BEFORE_PARAM)))
                .and_then(|_| searched(query.first(SEARCH_PARAM)))
        };
        // public-api.md §2.1: `+` is a space, `%2B` a plus sign, and a `%`
        // that starts no escape is itself.
        for (raw, term) in [
            ("q=%C5%91szi+kir%C3%A1ndul%C3%A1s", "őszi kirándulás"),
            ("q=+c%2B%2B+", "c++"),
            ("q=50%", "50%"),
            ("q=50%25", "50%"),
            ("q=%zz", "%zz"),
            ("q=%FF", "\u{fffd}"),
            ("q=a&q=b", "a"),
            ("q=a&q=", "a"),
            ("Q=b&q=a", "a"),
        ] {
            assert_eq!(check(raw), Ok(term.to_owned()), "{raw}");
        }
        // The first value counts although a later one is a term.
        for raw in ["", "Q=a", "q", "q=", "q=+%C2%A0", "q=&q=a"] {
            assert_eq!(
                check(raw),
                Err(Rejection::Search(SearchRejection::Missing)),
                "{raw}"
            );
        }
        // §8: the limit is reported first, then the cursor, then `q`.
        assert_eq!(check("q=&before=x&limit=0"), Err(Rejection::Limit));
        assert_eq!(
            check("q=%00&before=x"),
            Err(Rejection::Cursor(CursorError::WrongFormat))
        );
    }

    #[test]
    fn a_refused_search_says_why_without_the_term() {
        for (reason, text) in [
            (SearchRejection::Missing, "must not be empty"),
            (
                SearchRejection::Term(SearchTermError::TooLong),
                "is longer than 200 characters once trimmed",
            ),
            (
                SearchRejection::Term(SearchTermError::InvalidCharacter),
                "holds the character U+0000, which no text contains",
            ),
        ] {
            assert_eq!(reason.to_string(), text);
        }
    }

    /// The day `text`, `YYYY-MM-DD`.
    fn day(text: &str) -> NaiveDate {
        text.parse().expect("a day")
    }

    #[test]
    fn weeks_are_an_iso_year_from_1_to_9999_and_a_week_that_it_has() {
        for (year, week, monday) in [
            // public-api.md §7.8: ISO week 1 of 2026 runs from 2025-12-29 to
            // 2026-01-04, and 2026 is a long year.
            ("2026", "1", "2025-12-29"),
            ("2025", "52", "2025-12-22"),
            ("2026", "2", "2026-01-05"),
            ("2026", "53", "2026-12-28"),
            ("2027", "1", "2027-01-04"),
            ("2027", "2", "2027-01-11"),
            ("2027", "52", "2027-12-27"),
            // Leading zeros are accepted, as for `{id}` (§2.5).
            ("02026", "053", "2026-12-28"),
            ("2026", "01", "2025-12-29"),
            (
                "0000000000000000002026",
                "0000000000000000000001",
                "2025-12-29",
            ),
            // The first and the last week of §2.5's years.
            ("1", "1", "0001-01-01"),
            ("0001", "01", "0001-01-01"),
            ("9999", "52", "9999-12-27"),
            // The weeks that the admin's week view does not show, because a
            // day of them is after 2099-12-31 (ADR 0041 §2), are weeks of
            // the public API all the same (the module documentation).
            ("2099", "52", "2099-12-21"),
            ("2099", "53", "2099-12-28"),
            ("2100", "1", "2100-01-04"),
            ("5000", "20", "5000-05-12"),
        ] {
            let checked = iso_week(year, week).unwrap_or_else(|rejection| {
                panic!("{year}-W{week}: {rejection:?}");
            });
            assert_eq!(checked.monday(), day(monday), "{year}-W{week}");
            assert_eq!(
                checked.sunday(),
                day(monday) + Days::new(6),
                "{year}-W{week}"
            );
            assert_eq!(
                (checked.iso_year(), checked.iso_week()),
                (
                    year.parse::<i32>().expect("digits"),
                    week.parse::<u32>().expect("digits")
                ),
                "{year}-W{week}"
            );
        }
    }

    #[test]
    fn the_last_week_of_9999_ends_in_the_year_10000() {
        let last = iso_week("9999", "52").expect("the last week of 9999");
        assert_eq!(Some(last.sunday()), NaiveDate::from_ymd_opt(10_000, 1, 2));
        assert_eq!(iso_week("9999", "53"), Err(Rejection::Week));
        // No path names the week after it, so there is none.
        assert_eq!(last.next(), None);
    }

    #[test]
    fn the_week_of_a_day_is_the_one_that_its_path_names() {
        for (date, year, week) in [
            // A Monday, a Sunday, and the days around a new year, which the
            // ISO year does not follow (public-api.md §7.8).
            ("2026-10-12", "2026", "42"),
            ("2026-10-18", "2026", "42"),
            ("2025-12-28", "2025", "52"),
            ("2025-12-29", "2026", "1"),
            ("2026-01-04", "2026", "1"),
            ("2026-12-28", "2026", "53"),
            ("2027-01-03", "2026", "53"),
            ("2027-01-04", "2027", "1"),
            // The ends of §2.5's years, and the weeks that only the admin's
            // week view refuses (ADR 0041 §2).
            ("0001-01-01", "1", "1"),
            ("2099-12-31", "2099", "53"),
            ("2100-01-04", "2100", "1"),
            ("9999-12-31", "9999", "52"),
        ] {
            assert_eq!(
                IsoWeek::containing(day(date)),
                Some(iso_week(year, week).expect("a week")),
                "{date}"
            );
        }
        // Days of no ISO year from 1 to 9999: no week, and no panic, up to
        // the ends of chrono's range.
        for date in [
            NaiveDate::MIN,
            day("0001-01-01") - Days::new(1),
            day("9999-12-27") + Days::new(7),
            NaiveDate::MAX,
        ] {
            assert_eq!(IsoWeek::containing(date), None, "{date}");
        }
        assert_eq!(
            IsoWeek::containing(day("9999-12-27") + Days::new(6)),
            iso_week("9999", "52").ok()
        );
    }

    #[test]
    fn week_1_follows_the_last_week_of_a_short_and_of_a_long_year() {
        for (week, next) in [
            (("2026", "42"), ("2026", "43")),
            // 2025 has 52 weeks and 2026 has 53.
            (("2025", "52"), ("2026", "1")),
            (("2026", "52"), ("2026", "53")),
            (("2026", "53"), ("2027", "1")),
            (("2099", "53"), ("2100", "1")),
        ] {
            assert_eq!(
                iso_week(week.0, week.1).expect("a week").next(),
                iso_week(next.0, next.1).ok(),
                "{week:?}"
            );
        }
    }

    #[test]
    fn other_weeks_are_invalid() {
        for (year, week) in [
            // public-api.md §7.8: 2025 has no week 53, 2027 neither, and
            // weeks 0 and 54 exist nowhere. The Angular site asks for some
            // of these in the last days of December.
            ("2025", "53"),
            ("2027", "53"),
            ("2026", "54"),
            ("2027", "54"),
            ("2026", "0"),
            ("2026", "00"),
            ("2026", "100"),
            ("2026", "4294967296"),
            // Years outside 1 to 9999.
            ("0", "1"),
            ("0000", "1"),
            ("10000", "1"),
            ("99999999999999999999", "1"),
            // Not digits.
            ("", "1"),
            ("2026", ""),
            ("+2026", "1"),
            ("2026", "+1"),
            ("-2026", "1"),
            (" 2026", "1"),
            ("2026", "1 "),
            ("2026.0", "1"),
            ("2026", "1e1"),
            ("2026", "W01"),
            ("2026-W01", "1"),
            ("\u{ff12}\u{ff10}\u{ff12}\u{ff16}", "1"),
            ("2026", "\u{663}"),
            ("2026", "1\0"),
            ("%32026", "1"),
            ("abc", "def"),
        ] {
            assert_eq!(
                iso_week(year, week),
                Err(Rejection::Week),
                "{year:?}/{week:?}"
            );
        }
    }

    #[test]
    fn months_are_a_year_from_1_to_9999_and_a_month_from_1_to_12() {
        for (year, month, expected) in [
            ("2026", "10", (2026, 10)),
            ("2025", "12", (2025, 12)),
            // The first and the last month of §2.5's years (§7.7).
            ("1", "1", (1, 1)),
            ("9999", "12", (9999, 12)),
            // A month that backend3 stores no day of is a month too (ADR
            // 0041 §2 bounds only what is stored).
            ("2100", "1", (2100, 1)),
            // Leading zeros are accepted, as for `{id}` (§2.5).
            ("2026", "01", (2026, 1)),
            ("0001", "01", (1, 1)),
            (
                "0000000000000000002026",
                "0000000000000000000010",
                (2026, 10),
            ),
        ] {
            let checked = year_month(year, month)
                .unwrap_or_else(|rejection| panic!("{year}/{month}: {rejection:?}"));
            assert_eq!(
                (checked.year(), checked.month()),
                expected,
                "{year}/{month}"
            );
        }
    }

    #[test]
    fn other_years_and_months_are_invalid_and_the_year_is_reported_first() {
        // `0`, `10000`, `13` and `ab` are the cases public-api.md §7.7 names.
        let wrong = [
            "",
            "0",
            "000",
            "ab",
            "+1",
            "-1",
            " 1",
            "1 ",
            "1.0",
            "1e1",
            "0x1",
            "\u{ff11}",
            "\u{663}",
            "1\0",
            "%31",
            "99999999999999999999999",
        ];
        for raw in wrong.into_iter().chain(["10000", "2026-10", "4294969322"]) {
            assert_eq!(year_month(raw, "1"), Err(Rejection::Year), "{raw:?}/1");
            assert_eq!(year_month(raw, "13"), Err(Rejection::Year), "{raw:?}/13");
        }
        for raw in wrong.into_iter().chain(["13", "100", "4294967297", "jan"]) {
            assert_eq!(
                year_month("2026", raw),
                Err(Rejection::Month),
                "2026/{raw:?}"
            );
        }
    }

    #[test]
    fn the_week_is_checked_before_the_query() {
        // `/api/v1/canteen/2025/53?limit=0`: the week is the one reported,
        // as every path parameter is (§8).
        let query = Query::parse(Some("limit=0"));
        let checked = iso_week("2025", "53").and_then(|_| limit(query.first(LIMIT_PARAM)));
        assert_eq!(checked.map(|_| ()), Err(Rejection::Week));
    }

    #[test]
    fn a_path_parameter_is_reported_before_the_query() {
        // `/api/v1/authors/abc/posts?limit=0&token=<NUL>` has three wrong
        // parameters: checked in order, the id is the one reported.
        let query = Query::parse(Some("token=%00&limit=0"));
        let checked = id("abc")
            .and_then(|_| limit(query.first(LIMIT_PARAM)))
            .and_then(|_| token(query.first(TOKEN_PARAM)));
        assert_eq!(checked.map(|_| ()), Err(Rejection::Id));
        let checked = id("1")
            .and_then(|_| limit(query.first(LIMIT_PARAM)))
            .and_then(|_| token(query.first(TOKEN_PARAM)));
        assert_eq!(checked.map(|_| ()), Err(Rejection::Limit));
    }

    #[test]
    fn rejections_name_their_parameter() {
        assert_eq!(Rejection::Id.parameter(), "id");
        assert_eq!(Rejection::Week.parameter(), "isoYear/isoWeek");
        assert_eq!(Rejection::Year.parameter(), "year");
        assert_eq!(Rejection::Month.parameter(), "month");
        assert_eq!(Rejection::Slug.parameter(), "slug");
        assert_eq!(Rejection::Limit.parameter(), "limit");
        assert_eq!(
            Rejection::Cursor(CursorError::WrongDate).parameter(),
            "before"
        );
        assert_eq!(Rejection::Featured.parameter(), "featured");
        assert_eq!(Rejection::Search(SearchRejection::Missing).parameter(), "q");
        assert_eq!(Rejection::Token.parameter(), "token");
    }

    /// The reference reading of a digit parameter: the value of `raw` when it
    /// is non-empty ASCII digits, as a `u128` (saturated), or `None`.
    fn reference_value(raw: &str) -> Option<u128> {
        if raw.is_empty() || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        Some(raw.bytes().fold(0_u128, |value, digit| {
            value
                .saturating_mul(10)
                .saturating_add(u128::from(digit - b'0'))
        }))
    }

    /// Strings that look like parameter values: digits with signs, spaces and
    /// other characters mixed in, and any text at all.
    fn parameter_values() -> impl Strategy<Value = String> {
        prop_oneof![
            "[0-9]{0,25}",
            "[0-9+ \\-.a-z\u{ff10}-\u{ff19}]{0,12}",
            "0{0,30}[1-9][0-9]{0,18}",
            any::<String>(),
        ]
    }

    proptest! {
        #[test]
        fn no_value_makes_a_check_panic(raw in any::<String>(), name in any::<String>()) {
            let query = Query::parse(Some(&raw));
            let _ = query.first(&name);
            let _ = id(&raw);
            let _ = iso_week(&raw, &name);
            let _ = iso_week(&name, &raw);
            let _ = year_month(&raw, &name);
            let _ = year_month("2026", &raw);
            let _ = slug(&raw);
            let _ = limit(Some(&raw));
            let _ = before(Some(&raw));
            let _ = featured(Some(&raw));
            let _ = search(Some(&raw));
            let _ = token(Some(&raw));
        }

        #[test]
        fn a_slug_is_kept_exactly_when_a_stored_one_could_equal_it(
            raw in prop_oneof![
                any::<String>(),
                "[a-zA-Z0-9 é-]{185,197}",
                "[a-z-]{0,8}\0?[a-z-]{0,8}",
            ],
        ) {
            let expected = if raw.chars().count() <= SLUG_MAX_CHARS && !raw.contains('\0') {
                Ok(raw.as_str())
            } else {
                Err(Rejection::Slug)
            };
            prop_assert_eq!(slug(&raw), expected, "{:?}", raw);
        }

        #[test]
        fn a_before_is_read_exactly_as_a_cursor(raw in any::<String>()) {
            prop_assert_eq!(
                before(Some(&raw)),
                Cursor::decode(&raw).map(Some).map_err(Rejection::Cursor)
            );
        }

        #[test]
        fn featured_is_accepted_for_exactly_two_values(raw in prop_oneof![
            any::<String>(),
            "(true|false)",
            "[tTfF][a-zA-Z ]{0,5}",
        ]) {
            let expected = match raw.as_str() {
                "true" => Ok(true),
                "false" => Ok(false),
                _ => Err(Rejection::Featured),
            };
            prop_assert_eq!(featured(Some(&raw)), expected, "{:?}", raw);
        }

        #[test]
        fn a_search_is_accepted_exactly_when_a_term_of_1_to_200_characters_is_left(
            raw in prop_oneof![
                any::<String>(),
                "[\\s\0a-c]{0,8}",
                "[ ő\u{a0}]{195,210}",
            ],
        ) {
            let term = raw.trim();
            let expected = if term.is_empty() {
                Err(Rejection::Search(SearchRejection::Missing))
            } else if term.contains('\0') {
                Err(Rejection::Search(SearchTermError::InvalidCharacter.into()))
            } else if term.chars().count() > 200 {
                Err(Rejection::Search(SearchTermError::TooLong.into()))
            } else {
                Ok(term.to_owned())
            };
            prop_assert_eq!(searched(Some(&raw)), expected, "{:?}", raw);
        }

        #[test]
        fn a_week_is_accepted_exactly_when_its_iso_year_has_it(
            year in -2_i32..=10_002,
            week in 0_u32..=56,
            zeros in 0_usize..4,
        ) {
            // The reference is chrono's ISO week calendar, with §2.5's
            // years. A negative year is sent with its sign, which is no
            // digit.
            let expected = (1..=9999)
                .contains(&year)
                .then(|| NaiveDate::from_isoywd_opt(year, week, Weekday::Mon))
                .flatten();
            let padding = "0".repeat(zeros);
            let result = iso_week(&format!("{padding}{year}"), &format!("{padding}{week}"));
            prop_assert_eq!(result.ok().map(IsoWeek::monday), expected, "{}-W{}", year, week);
            if expected.is_none() {
                prop_assert_eq!(result, Err(Rejection::Week));
            }
            if let Ok(checked) = result {
                prop_assert_eq!((checked.iso_year(), checked.iso_week()), (year, week));
                prop_assert_eq!(checked.monday().weekday(), Weekday::Mon);
                prop_assert_eq!(checked.sunday().weekday(), Weekday::Sun);
                // All seven days are in the week that the path names.
                let sunday = checked.sunday().iso_week();
                prop_assert_eq!((sunday.year(), sunday.week()), (year, week));
            }
        }

        #[test]
        fn a_day_is_in_its_week_and_the_next_week_starts_seven_days_later(
            // From a year before the first day of §2.5's years to about two
            // years after their last.
            days_from_ce in -365_i32..=3_652_800,
        ) {
            let date = NaiveDate::from_num_days_from_ce_opt(days_from_ce).expect("a day");
            let iso = date.iso_week();
            // The reference is chrono's ISO week calendar, as above.
            let path = iso_week(&iso.year().to_string(), &iso.week().to_string());
            let week = IsoWeek::containing(date);
            prop_assert_eq!(week, path.ok(), "{}", date);
            prop_assert_eq!(week.is_some(), (1..=9999).contains(&iso.year()), "{}", date);
            if let Some(week) = week {
                prop_assert!(week.monday() <= date && date <= week.sunday(), "{}", date);
                if let Some(next) = week.next() {
                    prop_assert_eq!(next.monday(), week.monday() + Days::new(7));
                    prop_assert_eq!(next.iso_week() == 1, next.iso_year() > week.iso_year());
                } else {
                    prop_assert_eq!((week.iso_year(), week.iso_week()), (9999, 52));
                }
            }
        }

        #[test]
        fn a_week_is_refused_unless_both_segments_are_digits(
            year in parameter_values(),
            week in parameter_values(),
        ) {
            let result = iso_week(&year, &week);
            if reference_value(&year).is_none() || reference_value(&week).is_none() {
                prop_assert_eq!(result, Err(Rejection::Week), "{:?}/{:?}", year, week);
            } else if let Ok(checked) = result {
                // Digits that are accepted name the week they read as.
                prop_assert_eq!(
                    u128::try_from(checked.iso_year()).ok(),
                    reference_value(&year)
                );
                prop_assert_eq!(Some(u128::from(checked.iso_week())), reference_value(&week));
            }
        }

        #[test]
        fn a_month_is_accepted_exactly_when_both_segments_are_digits_in_range(
            year in prop_oneof![parameter_values(), "0{0,3}[0-9]{1,5}"],
            month in prop_oneof![parameter_values(), "0{0,3}[0-9]{1,2}"],
        ) {
            let expected_year = reference_value(&year)
                .filter(|value| (1..=9999).contains(value))
                .ok_or(Rejection::Year);
            let expected = expected_year.and_then(|year| {
                reference_value(&month)
                    .filter(|value| (1..=12).contains(value))
                    .map(|month| (Some(year), month))
                    .ok_or(Rejection::Month)
            });
            prop_assert_eq!(
                year_month(&year, &month).map(|checked| {
                    (
                        u128::try_from(checked.year()).ok(),
                        u128::from(checked.month()),
                    )
                }),
                expected,
                "{:?}/{:?}",
                year,
                month
            );
        }

        #[test]
        fn an_id_is_accepted_exactly_when_it_is_digits_in_range(raw in parameter_values()) {
            let expected = reference_value(&raw)
                .filter(|value| (1..=u128::from(MAX_ID.unsigned_abs())).contains(value));
            prop_assert_eq!(
                id(&raw).ok().map(|value| u128::from(value.unsigned_abs())),
                expected,
                "{:?}",
                raw
            );
        }

        #[test]
        fn every_id_in_range_is_read_back_with_any_leading_zeros(
            value in 1..=MAX_ID,
            zeros in 0_usize..40,
        ) {
            let raw = format!("{}{value}", "0".repeat(zeros));
            prop_assert_eq!(id(&raw), Ok(value));
        }

        #[test]
        fn a_limit_is_accepted_exactly_when_it_is_digits_from_1_to_100(raw in parameter_values()) {
            let expected = reference_value(&raw).filter(|value| (1..=100).contains(value));
            let result = limit(Some(&raw));
            prop_assert_eq!(result.ok().map(|limit| u128::from(limit.get())), expected, "{:?}", raw);
            if let Ok(limit) = result {
                prop_assert!((1..=Limit::MAX.get()).contains(&limit.get()));
            }
        }

        #[test]
        fn a_token_is_kept_exactly_when_it_is_short_and_has_no_nul(raw in any::<String>()) {
            let expected = raw.chars().count() <= MAX_TOKEN_CHARS && !raw.contains('\0');
            match token(Some(&raw)) {
                Ok(kept) => {
                    prop_assert!(expected);
                    prop_assert_eq!(kept, Some(raw.as_str()));
                }
                Err(rejection) => {
                    prop_assert!(!expected);
                    prop_assert_eq!(rejection, Rejection::Token);
                }
            }
        }

        #[test]
        fn a_long_token_is_never_kept(extra in 1_usize..64, character in any::<char>()) {
            let raw: String = std::iter::repeat_n(character, MAX_TOKEN_CHARS + extra).collect();
            prop_assert_eq!(token(Some(&raw)), Err(Rejection::Token));
        }

        #[test]
        fn encoded_pairs_decode_back_and_the_first_of_a_name_wins(
            pairs in proptest::collection::vec(("[a-c+& =%#]{0,3}", any::<String>()), 0..8),
        ) {
            // The encoder browsers use for forms: a space becomes `+`, every
            // other special byte `%XX`.
            let raw = form_urlencoded::Serializer::new(String::new())
                .extend_pairs(&pairs)
                .finish();
            let query = Query::parse(Some(&raw));
            for (name, _) in &pairs {
                let first = pairs
                    .iter()
                    .find(|(key, _)| key == name)
                    .map(|(_, value)| value.as_str());
                prop_assert_eq!(query.first(name), first, "{:?}", raw);
            }
        }
    }
}
