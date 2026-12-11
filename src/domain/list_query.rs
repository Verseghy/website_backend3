//! The query of an admin list endpoint: paging, sorting and filtering, the
//! shared admin list contract (parity SHR-02, SHR-03, SHR-04; ADR 0005,
//! ADR 0020 §3 and §4).
//!
//! Why this module exists: every stored admin resource is listed the same
//! way. ra-core's list screens, its pickers and its `getMany` call all ask one
//! `GET /api/admin/<resource>` endpoint for a page of rows and the total, and
//! the answer is one shape (`dtos::admin::list::ListResponse`). This module
//! reads the endpoint's query string into a checked [`ListQuery`]; the model
//! turns that into SQL (`models::list_page`), and the controller turns a
//! refusal into the admin error envelope. Each resource declares what may be
//! sorted and filtered in a [`ListSpec`], an allow-list: a client can never
//! name a column the spec does not list, so no request text reaches the SQL
//! as an identifier.
//!
//! A fixed list, whose few rows the code defines (the roles, the
//! permissions), is answered whole in the same shape and takes no parameter:
//! its endpoint checks the query with [`refuse_parameters`].
//!
//! The parameters, read by the `application/x-www-form-urlencoded` rules
//! that browsers write (the same decoder as the public API's,
//! `super::v1_params::Query`):
//!
//! | Parameter | Absent | Present |
//! |---|---|---|
//! | `page` | 1 | ASCII digits, 1 to 4,294,967,295 |
//! | `perPage` | 25 | one of 10, 25, 50 and 100; there is no "all" (SHR-02) |
//! | `sort` | the spec's default field | a field of the spec's allow-list, compared exactly |
//! | `order` | the spec's default direction without `sort`, else `ASC` | `ASC` or `DESC`, as ra-core spells them |
//! | a filter of the spec | no filter | its kind's values ([`FilterKind`]) |
//!
//! `page`, `perPage`, `sort`, `order` and every filter but an id list
//! ([`FilterKind::Ids`]), the search term `q` included, may appear once
//! each: a second value would leave the meaning to a guess, so it is refused
//! like a wrong value.
//! Every other parameter must be a filter of the spec; an unknown one is
//! refused, so a misspelt filter never silently lists everything. Leading
//! zeros are accepted (`07` is 7), as in the public API (public-api.md
//! §2.5).
//!
//! The order of the rows ([`ListQuery::order`]): the chosen field, text
//! fields in the Hungarian alphabet (`COLLATE hu_icu`, ADR 0020 §4), then
//! `id` as the tie-break, so the order is total and a row never appears on
//! two pages. A sort on `id` itself needs no tie-break. A text field may
//! leave one leading prefix out of its values before it compares them
//! ([`Collation::HungarianWithoutPrefix`]), as the colleagues' names leave
//! out `Dr. ` (ADR 0020 §4).
//!
//! The tie-break is `id` descending, whichever way the field is sorted, as
//! parity SHR-03 says ("default sort per entity, then id descending") and as
//! backend1 appended `id DESC` to every list order (research: SYNTHESIS
//! §2.2). ADR 0020 §4 wrote the admin name sorts as
//! `ORDER BY <column> COLLATE hu_icu, id`, which is ascending, so the
//! maintainer was asked whether ties should stay `id` descending after every
//! sort, be ascending, or follow the direction of the sort, and answered
//! "Keep id descending after every sort (SHR-03, as built)" on 2026-11-15
//! (research: DECISIONS R37 (D157)). ADR 0020 §4 now reads
//! `<column> COLLATE hu_icu, id DESC` for admin lists; the public lists do
//! not use this contract and keep their own orders. So among rows with equal
//! sort values the highest `id` comes first, and flipping a column header
//! reverses the sort but not the order of the tied rows. The rule is the one
//! constant [`TIE_BREAK`].
//!
//! A column of a spec is one of the entity's own (`title`), or, written
//! `<table>.<column>`, one of a table that the list's select joins to at
//! most one row per record (`authors.name`, the name of a post's author). A
//! join to many rows would repeat records and change the total.
//!
//! When several parameters are wrong, the answer names the first failing
//! check in this order, whatever order the query string has: `page`,
//! `perPage`, `sort`, `order`, an unknown parameter (the first one the query
//! names), then the filters' values in the order of the spec.
//! [`ListQueryError`]'s variants are declared in that order.

use std::{borrow::Cow, collections::BTreeSet, fmt};

use chrono::{DateTime, Utc};
use url::form_urlencoded;

use super::{
    activity::{Action, Actor},
    authz::{Permission, Role},
    budapest, date_text,
    search_term::{SearchTerm, SearchTermError},
    v1_params,
};

/// The query parameter of the page number, counted from 1.
pub const PAGE_PARAM: &str = "page";

/// The query parameter of the page size, ra-core's name for it.
pub const PER_PAGE_PARAM: &str = "perPage";

/// The query parameter of the sort field.
pub const SORT_PARAM: &str = "sort";

/// The query parameter of the sort direction.
pub const ORDER_PARAM: &str = "order";

/// The query parameter of the search term, the list's one search box (parity
/// SHR-04): the name of every [`FilterKind::Search`] filter, and of no other.
pub const SEARCH_PARAM: &str = "q";

/// The query parameter that asks for the trash instead of the live rows, the
/// list's „Lomtár” filter (ADR 0011 §8): the name of every
/// [`FilterKind::Trash`] filter, and of no other.
pub const TRASH_PARAM: &str = "trashed";

/// The column that is set on a trashed row and NULL on a live one, in every
/// table with a trash (ADR 0011 §2).
pub const DELETED_AT_COLUMN: &str = "deleted_at";

/// The columns of an activity entry's actor (ADR 0011 §5), which
/// [`FilterKind::Actor`] reads: the account's id, NULL for the system and the
/// importer, and the kind of actor.
pub const ACTOR_COLUMNS: [&str; 2] = ["actor_id", "actor_kind"];

/// The parameters that are not filters, which no [`ListSpec`] may use as a
/// filter's name.
pub const RESERVED_PARAMS: [&str; 4] = [PAGE_PARAM, PER_PAGE_PARAM, SORT_PARAM, ORDER_PARAM];

/// The page sizes an admin list offers (parity SHR-02): no other size, and
/// no "all", which would read a whole table into one answer.
pub const PAGE_SIZES: [u8; 4] = [10, 25, 50, 100];

/// The page size when the request sets none (parity SHR-02).
pub const DEFAULT_PER_PAGE: u8 = 25;

/// The most values an id-list filter takes ([`FilterKind::Ids`]): the
/// largest page, so every row it names fits on one page of the answer when
/// the request also sends `perPage=100`. The filter does not change the
/// page size: without `perPage`, a request for 26 to 100 ids gets the first
/// 25 rows, with a `total` that counts them all. So ra-core's `getMany` and
/// `getManyReference` send `perPage=100` and at most this many ids per
/// request, and split a larger set.
pub const MAX_FILTER_IDS: usize = 100;

/// The primary-key column of every entity table (ADR 0009), which the
/// tie-break sorts on.
pub const ID_COLUMN: &str = "id";

/// The tie-break after every sort but one on `id` itself: `id` descending,
/// whatever the sort's direction, as parity SHR-03 says and as the
/// maintainer answered on 2026-11-15 (research: DECISIONS R37 (D157); the
/// module documentation says why). ADR 0020 §4 gives the same order for
/// admin lists.
pub const TIE_BREAK: OrderTerm = OrderTerm {
    column: ID_COLUMN,
    collation: Collation::Default,
    direction: Direction::Desc,
};

/// A sort direction, as ra-core spells it in `order`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    /// `ASC`: smallest first; A to Zs for a name.
    Asc,
    /// `DESC`: largest first.
    Desc,
}

impl Direction {
    /// Both directions.
    pub const ALL: [Self; 2] = [Self::Asc, Self::Desc];

    /// The spelling in the query string and in SQL.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Asc => "ASC",
            Self::Desc => "DESC",
        }
    }

    /// The direction spelt exactly `name`, or `None`.
    ///
    /// - `name`: the value of `order`. The comparison is exact, as ra-core
    ///   writes it: `asc` and `Desc` are no direction.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|direction| direction.name() == name)
    }
}

impl fmt::Display for Direction {
    /// Writes [`Direction::name`].
    ///
    /// - `formatter`: where to write.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

/// How a column's values compare when a list sorts on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Collation {
    /// The column's own order: numbers, instants, booleans.
    Default,
    /// The Hungarian alphabet, `COLLATE hu_icu` (ADR 0020 §4): every text
    /// column, so that `cs` follows every `c…` and `zs` every `z…`.
    Hungarian,
    /// The column's own order, with NULL before every value: a date or an
    /// instant that some rows do not have, such as the date of a draft or an
    /// account's last sign-in. Descending lists the latest first and the rows
    /// without one last, ascending the other way round, as MySQL ordered
    /// backend1's lists. PostgreSQL's own order puts NULL after every value,
    /// so a list of the latest first would open on the rows that have no
    /// value at all.
    NullSmallest,
    /// The Hungarian alphabet, `COLLATE hu_icu`, after one leading prefix is
    /// left out of every value: `regexp_replace(<column>, '^<prefix>', '')
    /// COLLATE hu_icu`. The colleagues' names sort this way, so that
    /// `Dr. Kovács Anna` comes among the K names (ADR 0020 §4). Only the
    /// exact prefix, in its case and with its spaces, is left out, and only
    /// once: `dr. ` stays, and so does the second `Dr. ` of
    /// `Dr. Dr. Kovács`. [`Collation::sort_text`] is the same rule in Rust.
    ///
    /// It holds the prefix as text, never a pattern: the SQL matches it
    /// through [`prefix_pattern`], which escapes every character that a
    /// regular expression would read as an operator, so the prefix is
    /// matched letter for letter.
    HungarianWithoutPrefix(&'static str),
}

impl Collation {
    /// The SQL collation name to sort with, or `None` for the column's own
    /// order. `hu_icu` is the collation that the search-support migration
    /// creates (ADR 0020 §1).
    #[must_use]
    pub const fn sql_name(self) -> Option<&'static str> {
        match self {
            Self::Default | Self::NullSmallest => None,
            Self::Hungarian | Self::HungarianWithoutPrefix(_) => Some("hu_icu"),
        }
    }

    /// The prefix that the order leaves out of every value, or `None` for an
    /// order that compares the values whole.
    #[must_use]
    pub const fn ignored_prefix(self) -> Option<&'static str> {
        match self {
            Self::HungarianWithoutPrefix(prefix) => Some(prefix),
            Self::Default | Self::Hungarian | Self::NullSmallest => None,
        }
    }

    /// The part of `value` that the order compares: `value` without
    /// [`Collation::ignored_prefix`] when it starts with it, once, and
    /// otherwise `value` itself. It is the Rust form of the SQL that
    /// `models::list_page` writes, which the model tests hold to it, and it
    /// does not apply the collation: the database compares the parts in the
    /// Hungarian alphabet.
    ///
    /// - `value`: a stored value of the sorted column.
    #[must_use]
    pub fn sort_text(self, value: &str) -> &str {
        self.ignored_prefix()
            .and_then(|prefix| value.strip_prefix(prefix))
            .unwrap_or(value)
    }
}

/// The PostgreSQL regular expression that matches `prefix` at the start of a
/// text and nothing else, for `regexp_replace` ([`Collation::HungarianWithoutPrefix`]).
///
/// - `prefix`: the text to match, letter for letter.
///
/// The pattern is `^` and then `prefix` with a backslash before each of the
/// characters that PostgreSQL's advanced regular expressions read as an
/// operator: `\ ^ $ . [ ] | ( ) * + ? { }`. A backslash before any other
/// character that is not a letter or a digit would match that character too,
/// but before a letter or a digit it starts an escape such as `\d`, so only
/// the operators get one. `Dr. ` becomes `^Dr\. `, the pattern of ADR 0020
/// §4. The pattern goes to the database as a bound value, never as SQL
/// text, so it needs no SQL quoting.
#[must_use]
pub fn prefix_pattern(prefix: &str) -> String {
    let mut pattern = String::with_capacity(prefix.len() * 2 + 1);
    pattern.push('^');
    for letter in prefix.chars() {
        if REGEX_OPERATORS.contains(letter) {
            pattern.push('\\');
        }
        pattern.push(letter);
    }
    pattern
}

/// The characters that [`prefix_pattern`] escapes.
const REGEX_OPERATORS: &str = "\\^$.[]|()*+?{}";

/// A field that a list may be sorted on: one entry of a [`ListSpec`]'s
/// allow-list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SortKey {
    /// The name in `sort`, as the DTO serialises the field (ra-core sorts
    /// on the record's field names).
    pub field: &'static str,
    /// The column that holds it: the entity's own, or a joined table's as
    /// `<table>.<column>` (the module documentation), each part a lower-case
    /// `snake_case` identifier.
    pub column: &'static str,
    /// How its values compare.
    pub collation: Collation,
}

impl SortKey {
    /// A text field, sorted in the Hungarian alphabet.
    ///
    /// - `field`: its name in `sort`.
    /// - `column`: its column.
    #[must_use]
    pub const fn text(field: &'static str, column: &'static str) -> Self {
        Self {
            field,
            column,
            collation: Collation::Hungarian,
        }
    }

    /// A field sorted in its column's own order: an id, a number or an
    /// instant.
    ///
    /// - `field`: its name in `sort`.
    /// - `column`: its column.
    #[must_use]
    pub const fn plain(field: &'static str, column: &'static str) -> Self {
        Self {
            field,
            column,
            collation: Collation::Default,
        }
    }

    /// A nullable field sorted in its column's own order, NULL first when
    /// ascending and last when descending ([`Collation::NullSmallest`]).
    ///
    /// - `field`: its name in `sort`.
    /// - `column`: its column.
    #[must_use]
    pub const fn null_smallest(field: &'static str, column: &'static str) -> Self {
        Self {
            field,
            column,
            collation: Collation::NullSmallest,
        }
    }

    /// A text field sorted in the Hungarian alphabet with one leading
    /// `prefix` left out of every value
    /// ([`Collation::HungarianWithoutPrefix`]), such as a colleague's name
    /// without its `Dr. ` (ADR 0020 §4).
    ///
    /// - `field`: its name in `sort`.
    /// - `column`: its column, a text one.
    /// - `prefix`: the prefix to leave out, matched exactly; never empty
    ///   ([`ListSpec::problems`]).
    #[must_use]
    pub const fn text_without_prefix(
        field: &'static str,
        column: &'static str,
        prefix: &'static str,
    ) -> Self {
        Self {
            field,
            column,
            collation: Collation::HungarianWithoutPrefix(prefix),
        }
    }
}

/// What a filter's values are, and the columns it filters, each named as
/// [`SortKey::column`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FilterKind {
    /// One or more record ids, the parameter repeated once per id
    /// (`id=3&id=7`): the rows whose `column` holds one of them. Each id is
    /// ASCII digits from 1 to `v1_params::MAX_ID`, as a path id is, and at
    /// most [`MAX_FILTER_IDS`] are given; repeats count once. ra-core's
    /// `getMany`, which reads the records a form refers to, asks for them
    /// this way.
    Ids {
        /// The column that holds the ids.
        column: &'static str,
    },
    /// A search term ([`SearchTerm`]), given once: the rows in which one of
    /// `columns` contains it, without regard to case and accents
    /// (`models::search`, ADR 0020 §3). An empty term, or one of only white
    /// space, sets no filter. Its parameter is [`SEARCH_PARAM`].
    Search {
        /// The text columns the search box covers (parity SHR-04), at least
        /// one.
        columns: &'static [&'static str],
    },
    /// A role's name ([`Role::from_name`]), given once: the rows whose
    /// `column` holds the id of an account with that role (`user_roles`).
    Role {
        /// The column that holds the account's id.
        column: &'static str,
    },
    /// A permission's name ([`Permission::from_name`]), given once: the rows
    /// whose `column` holds the id of an account that has it as an extra
    /// grant (`user_permissions`, ADR 0007 §3). An account that has the
    /// permission only through a role does not match.
    ExtraPermission {
        /// The column that holds the account's id.
        column: &'static str,
    },
    /// `true`, given once: the rows whose `column` is NULL. No other value:
    /// a list without the filter shows the rows of both kinds.
    IsNull {
        /// The nullable column.
        column: &'static str,
    },
    /// A calendar day, `YYYY-MM-DD` (`super::date_text`), given once: the
    /// rows whose `column` is earlier than the start of that day in
    /// Europe/Budapest (ADR 0010). NULL is not earlier than any day, so a
    /// row without a value never matches.
    BeforeDay {
        /// The column that holds the instant.
        column: &'static str,
    },
    /// A calendar day as [`FilterKind::BeforeDay`] takes it: the rows whose
    /// `column` is the start of that day or later, so the first day of a range.
    FromDay {
        /// The column that holds the instant.
        column: &'static str,
    },
    /// A calendar day as [`FilterKind::BeforeDay`] takes it: the rows whose
    /// `column` is earlier than the end of that day, so the last day of a
    /// range, which belongs to the range.
    ThroughDay {
        /// The column that holds the instant.
        column: &'static str,
    },
    /// Who acted, given once: the id of an account, `system` or `import`
    /// ([`Actor`]). It reads the [`ACTOR_COLUMNS`] of the activity log.
    Actor,
    /// The stored name of an [`Action`], given once: the rows whose `column`
    /// holds it.
    Action {
        /// The column that holds the action.
        column: &'static str,
    },
    /// The name of a type of record, a table's, given once: the rows whose
    /// `column` holds it. The types are not a closed list (the importer logs
    /// tables that have no screen), so any lower-case `snake_case` name is
    /// accepted, and one that no row holds matches none.
    TypeName {
        /// The text column that holds the type.
        column: &'static str,
    },
    /// `true` or `false`, given once: the rows whose `column` holds it.
    Flag {
        /// The boolean column, `NOT NULL`, so that every row has one of the
        /// two values.
        column: &'static str,
    },
    /// `true`, given once: the rows in the trash ([`DELETED_AT_COLUMN`] is
    /// set) instead of the live ones. No other value: a list without the
    /// filter shows the live rows, and none shows both (ADR 0011 §8). Its
    /// parameter is [`TRASH_PARAM`].
    ///
    /// The kind only narrows the rows, so a finder of live rows answers it
    /// with none. A list that offers it asks [`ListQuery::in_trash`], checks
    /// that the account may see the trash, and reads its trashed rows.
    Trash,
}

impl FilterKind {
    /// The columns the filter reads.
    #[must_use]
    pub const fn columns(&self) -> &[&'static str] {
        match self {
            Self::Ids { column }
            | Self::Role { column }
            | Self::ExtraPermission { column }
            | Self::IsNull { column }
            | Self::BeforeDay { column }
            | Self::FromDay { column }
            | Self::ThroughDay { column }
            | Self::Action { column }
            | Self::TypeName { column }
            | Self::Flag { column } => std::slice::from_ref(column),
            Self::Search { columns } => columns,
            Self::Actor => &ACTOR_COLUMNS,
            Self::Trash => &[DELETED_AT_COLUMN],
        }
    }
}

/// A filter that a list accepts: one entry of a [`ListSpec`]'s allow-list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FilterKey {
    /// The query parameter's name.
    pub param: &'static str,
    /// What its values are, and the columns it filters.
    pub kind: FilterKind,
}

impl FilterKey {
    /// An id-list filter ([`FilterKind::Ids`]).
    ///
    /// - `param`: the query parameter's name.
    /// - `column`: the column that holds the ids.
    #[must_use]
    pub const fn ids(param: &'static str, column: &'static str) -> Self {
        Self {
            param,
            kind: FilterKind::Ids { column },
        }
    }

    /// The list's search box ([`FilterKind::Search`]), under
    /// [`SEARCH_PARAM`].
    ///
    /// - `columns`: the columns it covers, those backend1's search box covered
    ///   (ADR 0020 §3 and the resource's parity row). Text columns only: on
    ///   any other type every search is a `500`, which
    ///   [`ListSpec::problems`] can tell only for the id.
    #[must_use]
    pub const fn search(columns: &'static [&'static str]) -> Self {
        Self {
            param: SEARCH_PARAM,
            kind: FilterKind::Search { columns },
        }
    }

    /// A filter by a role the account holds ([`FilterKind::Role`]).
    ///
    /// - `param`: the query parameter's name.
    /// - `column`: the column that holds the account's id.
    #[must_use]
    pub const fn role(param: &'static str, column: &'static str) -> Self {
        Self {
            param,
            kind: FilterKind::Role { column },
        }
    }

    /// A filter by an extra grant of the account
    /// ([`FilterKind::ExtraPermission`]).
    ///
    /// - `param`: the query parameter's name.
    /// - `column`: the column that holds the account's id.
    #[must_use]
    pub const fn extra_permission(param: &'static str, column: &'static str) -> Self {
        Self {
            param,
            kind: FilterKind::ExtraPermission { column },
        }
    }

    /// A filter for the rows without a value ([`FilterKind::IsNull`]).
    ///
    /// - `param`: the query parameter's name.
    /// - `column`: the nullable column.
    #[must_use]
    pub const fn is_null(param: &'static str, column: &'static str) -> Self {
        Self {
            param,
            kind: FilterKind::IsNull { column },
        }
    }

    /// A filter for the instants before a day ([`FilterKind::BeforeDay`]).
    ///
    /// - `param`: the query parameter's name.
    /// - `column`: the column that holds the instant, a `timestamptz`.
    #[must_use]
    pub const fn before_day(param: &'static str, column: &'static str) -> Self {
        Self {
            param,
            kind: FilterKind::BeforeDay { column },
        }
    }

    /// The first day of a range ([`FilterKind::FromDay`]).
    ///
    /// - `param`: the query parameter's name.
    /// - `column`: the column that holds the instant, a `timestamptz`.
    #[must_use]
    pub const fn from_day(param: &'static str, column: &'static str) -> Self {
        Self {
            param,
            kind: FilterKind::FromDay { column },
        }
    }

    /// The last day of a range ([`FilterKind::ThroughDay`]).
    ///
    /// - `param`: the query parameter's name.
    /// - `column`: the column that holds the instant, a `timestamptz`.
    #[must_use]
    pub const fn through_day(param: &'static str, column: &'static str) -> Self {
        Self {
            param,
            kind: FilterKind::ThroughDay { column },
        }
    }

    /// A filter by who acted ([`FilterKind::Actor`]).
    ///
    /// - `param`: the query parameter's name.
    #[must_use]
    pub const fn actor(param: &'static str) -> Self {
        Self {
            param,
            kind: FilterKind::Actor,
        }
    }

    /// A filter by what was done ([`FilterKind::Action`]).
    ///
    /// - `param`: the query parameter's name.
    /// - `column`: the column that holds the action.
    #[must_use]
    pub const fn action(param: &'static str, column: &'static str) -> Self {
        Self {
            param,
            kind: FilterKind::Action { column },
        }
    }

    /// A filter by a record's type ([`FilterKind::TypeName`]).
    ///
    /// - `param`: the query parameter's name.
    /// - `column`: the text column that holds the type.
    #[must_use]
    pub const fn type_name(param: &'static str, column: &'static str) -> Self {
        Self {
            param,
            kind: FilterKind::TypeName { column },
        }
    }

    /// A filter by a boolean column ([`FilterKind::Flag`]).
    ///
    /// - `param`: the query parameter's name.
    /// - `column`: the boolean column.
    #[must_use]
    pub const fn flag(param: &'static str, column: &'static str) -> Self {
        Self {
            param,
            kind: FilterKind::Flag { column },
        }
    }

    /// The list's „Lomtár” filter ([`FilterKind::Trash`]), under
    /// [`TRASH_PARAM`].
    #[must_use]
    pub const fn trash() -> Self {
        Self {
            param: TRASH_PARAM,
            kind: FilterKind::Trash,
        }
    }
}

/// What one admin list accepts: its sort fields, its default order and its
/// filters. Each resource declares one as a constant beside its other pure
/// rules (for labels, `super::labels::LIST`).
///
/// [`ListSpec::problems`] holds a spec to the contract; every spec's unit
/// tests assert that it has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ListSpec {
    /// The fields `sort` may name. One of them must sort on `id`, which
    /// ra-core asks for when a screen sets no sort of its own.
    pub sort_keys: &'static [SortKey],
    /// The field a request without `sort` is sorted on.
    pub default_sort: &'static str,
    /// The direction of a request without `sort` and `order`.
    pub default_direction: Direction,
    /// The filters the list accepts.
    pub filters: &'static [FilterKey],
}

impl ListSpec {
    /// The sort key of `field`, or `None` when the spec does not list it.
    ///
    /// - `field`: the value of `sort`, compared exactly.
    #[must_use]
    pub fn sort_key(&self, field: &str) -> Option<SortKey> {
        self.sort_keys
            .iter()
            .copied()
            .find(|key| key.field == field)
    }

    /// The filter called `param`, or `None` when the spec does not list it.
    ///
    /// - `param`: a query parameter's name, compared exactly.
    #[must_use]
    pub fn filter(&self, param: &str) -> Option<FilterKey> {
        self.filters.iter().copied().find(|key| key.param == param)
    }

    /// What is wrong with this spec against the list contract, one line per
    /// defect; empty for a spec the contract accepts.
    ///
    /// A spec is a constant in the code, so a defect is a programming
    /// error: each resource's unit tests assert that this is empty. The
    /// rules: at least one sort key; sort fields and filter names unique;
    /// a sort key on [`ID_COLUMN`], and every key on it plain
    /// ([`Collation::Default`]); the default sort among the keys; no
    /// filter named like a [`RESERVED_PARAMS`] parameter or an empty name;
    /// a search, and nothing else, under [`SEARCH_PARAM`], with at least one
    /// column and never [`ID_COLUMN`]; a trash filter, and nothing else,
    /// under [`TRASH_PARAM`]; and every column a lower-case `snake_case`
    /// identifier, or two of them as `<table>.<column>` for a joined one, the
    /// only names the SQL may receive from a spec.
    #[must_use]
    pub fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if self.sort_keys.is_empty() {
            problems.push("the spec has no sort key".to_owned());
        }
        let mut fields = BTreeSet::new();
        for key in self.sort_keys {
            if key.field.is_empty() {
                problems.push("a sort key has an empty field name".to_owned());
            }
            if !fields.insert(key.field) {
                problems.push(format!("sort field {:?} is listed twice", key.field));
            }
            if !is_column(key.column) {
                problems.push(format!(
                    "sort field {:?}: column {:?} is not a lower-case snake_case identifier",
                    key.field, key.column
                ));
            }
            // An empty prefix would make the order a plain Hungarian one
            // through a regular expression that every row pays for.
            if key.collation.ignored_prefix() == Some("") {
                problems.push(format!(
                    "sort field {:?}: the prefix that its order leaves out is empty; \
                     use SortKey::text",
                    key.field
                ));
            }
        }
        if !self.sort_keys.iter().any(|key| key.column == ID_COLUMN) {
            problems.push(format!(
                "no sort key on {ID_COLUMN:?}, which ra-core sorts on by default"
            ));
        }
        // A collation on the bigint id would make PostgreSQL refuse every
        // request sorted on it ("collations are not supported by type
        // bigint"), a 500 that no request test of another field would see.
        for key in self
            .sort_keys
            .iter()
            .filter(|key| key.column == ID_COLUMN && key.collation != Collation::Default)
        {
            problems.push(format!(
                "sort field {:?}: the sort key on {ID_COLUMN:?} must be SortKey::plain",
                key.field
            ));
        }
        if self.sort_key(self.default_sort).is_none() {
            problems.push(format!(
                "the default sort {:?} is not a sort key",
                self.default_sort
            ));
        }
        let mut params = BTreeSet::new();
        for key in self.filters {
            if key.param.is_empty() {
                problems.push("a filter has an empty name".to_owned());
            }
            if RESERVED_PARAMS.contains(&key.param) {
                problems.push(format!(
                    "filter {:?} has the name of a paging or sort parameter",
                    key.param
                ));
            }
            if !params.insert(key.param) {
                problems.push(format!("filter {:?} is listed twice", key.param));
            }
            for column in key.kind.columns() {
                if !is_column(column) {
                    problems.push(format!(
                        "filter {:?}: column {column:?} is not a lower-case snake_case identifier",
                        key.param
                    ));
                }
            }
            let search = matches!(key.kind, FilterKind::Search { .. });
            if search != (key.param == SEARCH_PARAM) {
                problems.push(format!(
                    "filter {:?}: a search, and only a search, is named {SEARCH_PARAM:?}",
                    key.param
                ));
            }
            if matches!(key.kind, FilterKind::Trash) != (key.param == TRASH_PARAM) {
                problems.push(format!(
                    "filter {:?}: a trash filter, and only a trash filter, is named \
                     {TRASH_PARAM:?}",
                    key.param
                ));
            }
            if search && key.kind.columns().is_empty() {
                problems.push(format!("filter {:?} searches no column", key.param));
            }
            // PostgreSQL has no lower(bigint): every search would be a 500.
            if search && key.kind.columns().contains(&ID_COLUMN) {
                problems.push(format!(
                    "filter {:?} searches {ID_COLUMN:?}, which is not text",
                    key.param
                ));
            }
        }
        problems
    }
}

/// The values of one filter of a request.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FilterValue {
    /// The ids of a [`FilterKind::Ids`] filter, each once, in ascending
    /// order; never empty.
    Ids(BTreeSet<i64>),
    /// The term of a [`FilterKind::Search`] filter; never empty.
    Search(SearchTerm),
    /// The role of a [`FilterKind::Role`] filter.
    Role(Role),
    /// The permission of a [`FilterKind::ExtraPermission`] filter.
    ExtraPermission(Permission),
    /// A [`FilterKind::IsNull`] filter that is set: its one value is `true`.
    IsNull,
    /// The instant that the rows of a [`FilterKind::BeforeDay`] or
    /// [`FilterKind::ThroughDay`] filter are earlier than: the Budapest
    /// midnight that starts the day, or the one that ends it.
    Before(DateTime<Utc>),
    /// The Budapest midnight that starts the day of a [`FilterKind::FromDay`]
    /// filter.
    From(DateTime<Utc>),
    /// The actor of a [`FilterKind::Actor`] filter.
    Actor(Actor),
    /// The action of a [`FilterKind::Action`] filter.
    Action(Action),
    /// The type of a [`FilterKind::TypeName`] filter.
    TypeName(String),
    /// The value of a [`FilterKind::Flag`] filter.
    Flag(bool),
    /// A [`FilterKind::Trash`] filter that is set: its one value is `true`.
    Trashed,
}

/// One filter of a request: which filter, and its checked values.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Filter {
    /// The spec's filter.
    pub key: FilterKey,
    /// Its values.
    pub value: FilterValue,
}

/// One term of the `ORDER BY` of a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OrderTerm {
    /// The column, from the spec.
    pub column: &'static str,
    /// How its values compare.
    pub collation: Collation,
    /// The direction.
    pub direction: Direction,
}

/// A checked list request: which page, how large, in which order, and
/// filtered how.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ListQuery {
    /// The page, counted from 1.
    pub page: u32,
    /// The page size, one of [`PAGE_SIZES`].
    pub per_page: u8,
    /// The sort field.
    pub sort: SortKey,
    /// The sort direction.
    pub direction: Direction,
    /// The filters, at most one per filter of the spec, in the spec's
    /// order; the rows must match all of them.
    pub filters: Vec<Filter>,
}

impl ListQuery {
    /// How many rows come before the page: `(page - 1) × perPage`. At most
    /// about 4.3 × 10¹¹, so it never overflows.
    #[must_use]
    pub fn offset(&self) -> u64 {
        (u64::from(self.page) - 1) * u64::from(self.per_page)
    }

    /// How many rows the page holds at most: `perPage`.
    #[must_use]
    pub fn limit(&self) -> u64 {
        u64::from(self.per_page)
    }

    /// Whether the request asks for the trash instead of the live rows
    /// ([`FilterKind::Trash`]).
    #[must_use]
    pub fn in_trash(&self) -> bool {
        self.filters
            .iter()
            .any(|filter| filter.value == FilterValue::Trashed)
    }

    /// The `ORDER BY` terms: the sort field in the requested direction, then
    /// [`TIE_BREAK`] unless the sort field is `id` itself.
    #[must_use]
    pub fn order(&self) -> Vec<OrderTerm> {
        let sort = OrderTerm {
            column: self.sort.column,
            collation: self.sort.collation,
            direction: self.direction,
        };
        if self.sort.column == ID_COLUMN {
            vec![sort]
        } else {
            vec![sort, TIE_BREAK]
        }
    }
}

/// Why a list request was refused: the first failing check (the module
/// documentation gives the order, which the variants follow, so the derived
/// `Ord` is that order).
///
/// The message is the English `description` of the admin error envelope
/// (ADR 0021 §4).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, thiserror::Error)]
pub enum ListQueryError {
    /// `page` is not a whole number from 1 to 4,294,967,295, or appears
    /// twice.
    #[error("page must appear at most once, as a whole number from 1 to 4294967295")]
    Page,
    /// `perPage` is not one of [`PAGE_SIZES`], or appears twice.
    #[error("perPage must appear at most once, as 10, 25, 50 or 100")]
    PerPage,
    /// `sort` names no sort field of the list, or appears twice.
    #[error("sort must appear at most once, naming a field this list can be sorted on")]
    Sort,
    /// `order` is neither `ASC` nor `DESC`, or appears twice.
    #[error("order must appear at most once, as ASC or DESC")]
    Order,
    /// A parameter that is neither a paging or sort parameter nor a filter
    /// of the list; it holds the parameter's name as the request sent it.
    #[error("the parameter {0:?} is not a filter of this list")]
    UnknownFilter(String),
    /// A filter's values are not what its kind takes; it holds the filter's
    /// name and why.
    #[error("the filter {0:?} {1}")]
    Filter(&'static str, FilterError),
}

/// Why a filter's values were refused.
///
/// The message is the end of an English sentence that starts with the
/// filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, thiserror::Error)]
pub enum FilterError {
    /// A [`FilterKind::Ids`] value is no id, or there are too many.
    // The limits come from their constants, so that the description
    // follows a change of either.
    #[error(
        "takes one to {max} record ids, each a whole number from 1 to {id}",
        max = MAX_FILTER_IDS,
        id = v1_params::MAX_ID
    )]
    Ids,
    /// A parameter of any kind but [`FilterKind::Ids`], or the one of
    /// [`only_parameter`], appears twice.
    #[error("must appear at most once")]
    Repeated,
    /// The term of a [`FilterKind::Search`] was refused.
    #[error(transparent)]
    Term(#[from] SearchTermError),
    /// A [`FilterKind::Role`] value names no role.
    #[error("takes one role: writer, secretary, supervisor or admin")]
    Role,
    /// A [`FilterKind::ExtraPermission`] value names no permission.
    #[error("takes one permission by its name, such as \"edit posts\"")]
    Permission,
    /// A [`FilterKind::IsNull`] or [`FilterKind::Trash`] value is not `true`.
    #[error("takes only the value true; leave it out for the list without the filter")]
    True,
    /// A [`FilterKind::BeforeDay`], [`FilterKind::FromDay`] or
    /// [`FilterKind::ThroughDay`] value is no calendar day, or a day that has
    /// no midnight in Europe/Budapest (at its end, for the last of the three),
    /// which only a few days of the twentieth century lack.
    #[error("takes one calendar day in the form YYYY-MM-DD, such as 2026-09-01")]
    Day,
    /// A [`FilterKind::Flag`] value is neither `true` nor `false`.
    #[error("takes true or false")]
    Flag,
    /// A [`FilterKind::Actor`] value is neither an id nor `system` or
    /// `import`.
    #[error("takes the id of one account, system or import")]
    Actor,
    /// A [`FilterKind::Action`] value names no action.
    #[error("takes one action of the activity log by its name, such as \"update\"")]
    Action,
    /// A [`FilterKind::TypeName`] value is no lower-case `snake_case` name.
    #[error("takes one type of record by its lower-case name, such as \"labels\"")]
    TypeName,
}

impl ListQueryError {
    /// The query parameter the refusal is about, as the request names it:
    /// the envelope's `field` (ADR 0021 §4).
    #[must_use]
    pub fn parameter(&self) -> &str {
        match self {
            Self::Page => PAGE_PARAM,
            Self::PerPage => PER_PAGE_PARAM,
            Self::Sort => SORT_PARAM,
            Self::Order => ORDER_PARAM,
            Self::UnknownFilter(name) => name,
            Self::Filter(name, _) => name,
        }
    }
}

/// Reads and checks the query string of a list request.
///
/// - `spec`: what the list accepts.
/// - `raw`: the query string as the request carried it, without the leading
///   `?` and still percent-encoded (axum's `RawQuery`), or `None` when the
///   request had none.
///
/// # Errors
///
/// The first [`ListQueryError`] in the order the module documentation gives.
pub fn parse(spec: &ListSpec, raw: Option<&str>) -> Result<ListQuery, ListQueryError> {
    let pairs: Vec<(Cow<'_, str>, Cow<'_, str>)> = raw
        .map(|raw| form_urlencoded::parse(raw.as_bytes()).collect())
        .unwrap_or_default();
    let values_of = |name: &str| -> Vec<&str> {
        pairs
            .iter()
            .filter(|(key, _)| key == name)
            .map(|(_, value)| value.as_ref())
            .collect()
    };

    let page = match values_of(PAGE_PARAM).as_slice() {
        [] => 1,
        [value] => whole_number(value)
            .and_then(|page| u32::try_from(page).ok())
            .filter(|page| *page >= 1)
            .ok_or(ListQueryError::Page)?,
        _ => return Err(ListQueryError::Page),
    };
    let per_page = match values_of(PER_PAGE_PARAM).as_slice() {
        [] => DEFAULT_PER_PAGE,
        [value] => whole_number(value)
            .and_then(|size| u8::try_from(size).ok())
            .filter(|size| PAGE_SIZES.contains(size))
            .ok_or(ListQueryError::PerPage)?,
        _ => return Err(ListQueryError::PerPage),
    };
    let sort_values = values_of(SORT_PARAM);
    let sort = match sort_values.as_slice() {
        [] => spec
            .sort_key(spec.default_sort)
            .ok_or(ListQueryError::Sort)?,
        [value] => spec.sort_key(value).ok_or(ListQueryError::Sort)?,
        _ => return Err(ListQueryError::Sort),
    };
    let direction = match values_of(ORDER_PARAM).as_slice() {
        // Without `sort`, the list's own default order; with it, ascending,
        // the first click on a column header.
        [] if sort_values.is_empty() => spec.default_direction,
        [] => Direction::Asc,
        [value] => Direction::from_name(value).ok_or(ListQueryError::Order)?,
        _ => return Err(ListQueryError::Order),
    };

    if let Some((name, _)) = pairs
        .iter()
        .find(|(name, _)| !RESERVED_PARAMS.contains(&name.as_ref()) && spec.filter(name).is_none())
    {
        return Err(ListQueryError::UnknownFilter(name.clone().into_owned()));
    }
    let mut filters = Vec::new();
    for key in spec.filters {
        let values = values_of(key.param);
        if values.is_empty() {
            continue;
        }
        let value = filter_value(key.kind, &values)
            .map_err(|error| ListQueryError::Filter(key.param, error))?;
        // An empty search term sets no filter.
        if let Some(value) = value {
            filters.push(Filter { key: *key, value });
        }
    }

    Ok(ListQuery {
        page,
        per_page,
        sort,
        direction,
        filters,
    })
}

/// Checks the query string of a fixed list: one whose few rows the code
/// defines, answered whole, such as the four roles. It takes no parameter.
///
/// - `raw`: the query string as the request carried it, as for [`parse`].
///
/// A parameter is refused rather than ignored, as [`parse`] refuses one it
/// does not know: a caller that pages or filters would otherwise take the
/// whole list for the rows it asked for.
///
/// # Errors
///
/// [`ListQueryError::UnknownFilter`] with the first parameter of the query.
pub fn refuse_parameters(raw: Option<&str>) -> Result<(), ListQueryError> {
    match raw.and_then(|raw| form_urlencoded::parse(raw.as_bytes()).next()) {
        Some((name, _)) => Err(ListQueryError::UnknownFilter(name.into_owned())),
        None => Ok(()),
    }
}

/// The value of the one parameter that a list takes when it is answered whole
/// but not fixed, such as the media library's folder, or `None` when the
/// query does not name it. Any other parameter is refused, for the reason
/// [`refuse_parameters`] gives.
///
/// - `raw`: the query string as the request carried it, as for [`parse`].
/// - `name`: the parameter. Its value is decoded and not checked.
///
/// # Errors
///
/// [`ListQueryError::UnknownFilter`] with the first other parameter, or
/// [`ListQueryError::Filter`] when the query names `name` twice.
pub fn only_parameter(
    raw: Option<&str>,
    name: &'static str,
) -> Result<Option<String>, ListQueryError> {
    let mut found = None;
    for (key, value) in form_urlencoded::parse(raw.unwrap_or_default().as_bytes()) {
        if key != name {
            return Err(ListQueryError::UnknownFilter(key.into_owned()));
        }
        if found.replace(value.into_owned()).is_some() {
            return Err(ListQueryError::Filter(name, FilterError::Repeated));
        }
    }
    Ok(found)
}

/// The checked value of a filter that the request names, or `None` when its
/// value sets no filter.
///
/// - `kind`: what the filter takes.
/// - `values`: the parameter's values, at least one, in request order.
fn filter_value(kind: FilterKind, values: &[&str]) -> Result<Option<FilterValue>, FilterError> {
    match kind {
        FilterKind::Ids { .. } => {
            let ids = ids(values).ok_or(FilterError::Ids)?;
            Ok(Some(FilterValue::Ids(ids)))
        }
        FilterKind::Search { .. } => {
            Ok(SearchTerm::parse(only_value(values)?)?.map(FilterValue::Search))
        }
        FilterKind::Role { .. } => Role::from_name(only_value(values)?)
            .map(|role| Some(FilterValue::Role(role)))
            .ok_or(FilterError::Role),
        FilterKind::ExtraPermission { .. } => Permission::from_name(only_value(values)?)
            .map(|permission| Some(FilterValue::ExtraPermission(permission)))
            .ok_or(FilterError::Permission),
        FilterKind::IsNull { .. } => match only_value(values)? {
            "true" => Ok(Some(FilterValue::IsNull)),
            _ => Err(FilterError::True),
        },
        FilterKind::BeforeDay { .. } => day_start(only_value(values)?)
            .map(|start| Some(FilterValue::Before(start)))
            .ok_or(FilterError::Day),
        FilterKind::FromDay { .. } => day_start(only_value(values)?)
            .map(|start| Some(FilterValue::From(start)))
            .ok_or(FilterError::Day),
        FilterKind::ThroughDay { .. } => day_end(only_value(values)?)
            .map(|end| Some(FilterValue::Before(end)))
            .ok_or(FilterError::Day),
        FilterKind::Actor => actor(only_value(values)?)
            .map(|actor| Some(FilterValue::Actor(actor)))
            .ok_or(FilterError::Actor),
        FilterKind::Action { .. } => only_value(values)?
            .parse()
            .map(|action| Some(FilterValue::Action(action)))
            .map_err(|_| FilterError::Action),
        FilterKind::TypeName { .. } => match only_value(values)? {
            name if is_identifier(name) => Ok(Some(FilterValue::TypeName(name.to_owned()))),
            _ => Err(FilterError::TypeName),
        },
        FilterKind::Flag { .. } => match only_value(values)? {
            "true" => Ok(Some(FilterValue::Flag(true))),
            "false" => Ok(Some(FilterValue::Flag(false))),
            _ => Err(FilterError::Flag),
        },
        FilterKind::Trash => match only_value(values)? {
            "true" => Ok(Some(FilterValue::Trashed)),
            _ => Err(FilterError::True),
        },
    }
}

/// The value of a parameter that may be given once.
///
/// - `values`: the parameter's values, at least one.
///
/// # Errors
///
/// [`FilterError::Repeated`] when there are more.
fn only_value<'a>(values: &[&'a str]) -> Result<&'a str, FilterError> {
    match values {
        [value] => Ok(value),
        _ => Err(FilterError::Repeated),
    }
}

/// The Budapest midnight that starts the calendar day `text`, or `None` when
/// it is no day in the form `YYYY-MM-DD`, or a day without a midnight.
fn day_start(text: &str) -> Option<DateTime<Utc>> {
    let day = date_text::parse_date(text).ok()?;
    budapest::date_to_midnight(day).ok()
}

/// The Budapest midnight that ends the calendar day `text`, the start of the
/// day after it, or `None` as for [`day_start`]. The next day's own midnight,
/// not 24 hours later: a day on which the clocks change is 23 or 25 hours
/// long.
fn day_end(text: &str) -> Option<DateTime<Utc>> {
    let next = date_text::parse_date(text).ok()?.succ_opt()?;
    budapest::date_to_midnight(next).ok()
}

/// The actor that a [`FilterKind::Actor`] value names: the stored kind of one
/// without an account, or an account's id; `None` for anything else.
fn actor(value: &str) -> Option<Actor> {
    [Actor::System, Actor::Import]
        .into_iter()
        .find(|actor| actor.kind() == value)
        .or_else(|| v1_params::id(value).ok().map(Actor::User))
}

/// The ids of an id-list filter's values: each a path-style id
/// (`v1_params::id`), at most [`MAX_FILTER_IDS`] values, repeats counted
/// once; `None` when any value is not an id or there are too many.
fn ids(values: &[&str]) -> Option<BTreeSet<i64>> {
    if values.len() > MAX_FILTER_IDS {
        return None;
    }
    values
        .iter()
        .map(|value| v1_params::id(value).ok())
        .collect()
}

/// The value of `raw` when it is ASCII digits only, leading zeros allowed;
/// `None` otherwise or when the value does not fit in a `u64`.
///
/// Rust's integer parsing accepts a leading `+`, so the digits are checked
/// first.
fn whole_number(raw: &str) -> Option<u64> {
    if raw.is_empty() || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let significant = raw.trim_start_matches('0');
    if significant.is_empty() {
        return Some(0);
    }
    significant.parse().ok()
}

/// Whether `name` is a column as a spec writes it: an identifier, or two as
/// `<table>.<column>` ([`is_identifier`]).
fn is_column(name: &str) -> bool {
    match name.split_once('.') {
        Some((table, column)) => is_identifier(table) && is_identifier(column),
        None => is_identifier(name),
    }
}

/// Whether `name` is a lower-case `snake_case` SQL identifier: a lower-case
/// ASCII letter or `_`, then lower-case ASCII letters, digits and `_`.
fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_lowercase() || first == '_')
        && chars.all(|rest| rest.is_ascii_lowercase() || rest.is_ascii_digit() || rest == '_')
}

#[cfg(test)]
mod tests {
    use proptest::{prelude::*, sample::subsequence};

    use super::*;

    /// A probe spec: two text fields, an id, an instant, a nullable one and a
    /// joined table's text, a default sort that is descending, two id-list
    /// filters, a search over both text columns and one filter of each other
    /// kind. Invented names: no resource slice owns them.
    const PROBE: ListSpec = ListSpec {
        sort_keys: &[
            SortKey::text("title", "title"),
            SortKey::text("authorName", "author_name"),
            SortKey::plain("id", "id"),
            SortKey::plain("createdAt", "created_at"),
            SortKey::null_smallest("seenAt", "seen_at"),
            SortKey::text("ownerName", "owners.name"),
        ],
        default_sort: "createdAt",
        default_direction: Direction::Desc,
        filters: &[
            FilterKey::ids("id", "id"),
            FilterKey::ids("authorId", "author_id"),
            FilterKey::search(&["title", "author_name"]),
            FilterKey::role("role", "author_id"),
            FilterKey::extra_permission("permission", "author_id"),
            FilterKey::is_null("unseen", "seen_at"),
            FilterKey::before_day("seenBefore", "seen_at"),
            FilterKey::flag("open", "is_open"),
            FilterKey::trash(),
            FilterKey::from_day("seenFrom", "seen_at"),
            FilterKey::through_day("seenThrough", "seen_at"),
            FilterKey::actor("actor"),
            FilterKey::action("action", "action"),
            FilterKey::type_name("type", "entity_type"),
        ],
    };

    /// `parse` over [`PROBE`].
    fn probe(raw: &str) -> Result<ListQuery, ListQueryError> {
        parse(&PROBE, Some(raw))
    }

    /// The probe's query with only the paging and the sort set.
    fn query(page: u32, per_page: u8, field: &str, direction: Direction) -> ListQuery {
        ListQuery {
            page,
            per_page,
            sort: PROBE.sort_key(field).expect("a probe field"),
            direction,
            filters: Vec::new(),
        }
    }

    #[test]
    fn the_probe_spec_meets_the_contract() {
        assert_eq!(PROBE.problems(), Vec::<String>::new());
    }

    #[test]
    fn the_spec_looks_up_fields_and_filters_exactly() {
        assert_eq!(
            PROBE.sort_key("authorName"),
            Some(SortKey::text("authorName", "author_name"))
        );
        assert_eq!(PROBE.filter("authorId"), Some(PROBE.filters[1]));
        // By the request's name, never by the column's, and case-sensitive.
        for name in ["author_name", "AuthorName", "authorname", ""] {
            assert_eq!(PROBE.sort_key(name), None, "{name:?}");
        }
        for name in ["author_id", "AUTHORID", "ids", ""] {
            assert_eq!(PROBE.filter(name), None, "{name:?}");
        }
    }

    #[test]
    fn a_request_without_a_query_gets_the_first_page_of_25_in_the_default_order() {
        let expected = query(1, 25, "createdAt", Direction::Desc);
        assert_eq!(parse(&PROBE, None), Ok(expected.clone()));
        assert_eq!(probe(""), Ok(expected.clone()));
        // A lone `&` is no parameter.
        assert_eq!(probe("&&"), Ok(expected));
        assert_eq!(DEFAULT_PER_PAGE, 25);
    }

    #[test]
    fn the_page_sizes_are_those_of_shr_02() {
        assert_eq!(PAGE_SIZES, [10, 25, 50, 100]);
        for size in PAGE_SIZES {
            assert_eq!(
                probe(&format!("perPage={size}")).map(|query| query.per_page),
                Ok(size)
            );
        }
        assert_eq!(probe("perPage=0025").map(|query| query.per_page), Ok(25));
        for refused in [
            "0", "1", "5", "20", "24", "26", "99", "101", "1000", "256", "-1", "+25", " 25", "25 ",
            "", "all", "All", "25.0", "2.5e1", "0x19",
        ] {
            assert_eq!(
                probe(&format!("perPage={refused}")),
                Err(ListQueryError::PerPage),
                "{refused:?}"
            );
        }
        // No value at all is an empty value.
        assert_eq!(probe("perPage"), Err(ListQueryError::PerPage));
    }

    #[test]
    fn pages_count_from_one_to_the_32_bit_limit() {
        for (raw, page) in [("1", 1), ("2", 2), ("007", 7), ("4294967295", u32::MAX)] {
            assert_eq!(
                probe(&format!("page={raw}")).map(|query| query.page),
                Ok(page),
                "{raw:?}"
            );
        }
        for refused in [
            "0",
            "000",
            "4294967296",
            "99999999999999999999999",
            "-1",
            "+1",
            "1.5",
            " 1",
            "",
            "egy",
            "\u{ff11}",
        ] {
            assert_eq!(
                probe(&format!("page={refused}")),
                Err(ListQueryError::Page),
                "{refused:?}"
            );
        }
    }

    #[test]
    fn the_offset_and_limit_follow_the_page() {
        let first = query(1, 25, "id", Direction::Asc);
        assert_eq!((first.offset(), first.limit()), (0, 25));
        let third = query(3, 10, "id", Direction::Asc);
        assert_eq!((third.offset(), third.limit()), (20, 10));
        let last = query(u32::MAX, 100, "id", Direction::Asc);
        assert_eq!(last.offset(), (u64::from(u32::MAX) - 1) * 100);
    }

    #[test]
    fn sort_names_a_field_of_the_allow_list_exactly() {
        assert_eq!(
            probe("sort=title&order=DESC"),
            Ok(query(1, 25, "title", Direction::Desc))
        );
        assert_eq!(
            probe("sort=authorName"),
            Ok(query(1, 25, "authorName", Direction::Asc))
        );
        for refused in [
            "Title",
            "title ",
            "author_name",
            "createdat",
            "password_hash",
            "",
            "id,title",
        ] {
            assert_eq!(
                probe(&format!("sort={refused}")),
                Err(ListQueryError::Sort),
                "{refused:?}"
            );
        }
    }

    #[test]
    fn order_is_asc_or_desc_and_defaults_by_whether_sort_was_given() {
        // Neither: the spec's default field and direction.
        assert_eq!(probe(""), Ok(query(1, 25, "createdAt", Direction::Desc)));
        // `order` alone turns the default field around.
        assert_eq!(
            probe("order=ASC"),
            Ok(query(1, 25, "createdAt", Direction::Asc))
        );
        // `sort` alone is ascending, even on the default field.
        assert_eq!(
            probe("sort=createdAt"),
            Ok(query(1, 25, "createdAt", Direction::Asc))
        );
        for refused in ["asc", "Desc", "DESCENDING", "", "1", " ASC"] {
            assert_eq!(
                probe(&format!("order={refused}")),
                Err(ListQueryError::Order),
                "{refused:?}"
            );
        }
        assert_eq!(Direction::from_name("ASC"), Some(Direction::Asc));
        assert_eq!(Direction::Desc.to_string(), "DESC");
    }

    #[test]
    fn a_paging_or_sort_parameter_given_twice_is_refused() {
        for (raw, error) in [
            ("page=1&page=1", ListQueryError::Page),
            ("page=1&page=2", ListQueryError::Page),
            ("perPage=25&perPage=25", ListQueryError::PerPage),
            ("sort=title&sort=id", ListQueryError::Sort),
            ("order=ASC&order=ASC", ListQueryError::Order),
        ] {
            assert_eq!(probe(raw), Err(error), "{raw}");
        }
    }

    #[test]
    fn an_unknown_parameter_is_refused_and_named() {
        for (raw, name) in [
            ("search=alma", "search"),
            ("Q=alma", "Q"),
            ("ID=1", "ID"),
            ("filter=%7B%7D", "filter"),
            ("_sort=title", "_sort"),
            ("per_page=25", "per_page"),
            ("=1", ""),
            ("a%20b=1", "a b"),
            // The first unknown one, in request order.
            ("x=1&y=2", "x"),
            ("page=2&y=2&x=1", "y"),
        ] {
            assert_eq!(
                probe(raw),
                Err(ListQueryError::UnknownFilter(name.to_owned())),
                "{raw}"
            );
        }
    }

    #[test]
    fn a_fixed_list_takes_no_parameter() {
        // A bare `?`, or separators alone, names no parameter.
        for raw in [None, Some(""), Some("&"), Some("&&")] {
            assert_eq!(refuse_parameters(raw), Ok(()), "{raw:?}");
        }
        for (raw, name) in [
            ("page=1", "page"),
            ("perPage=25&page=1", "perPage"),
            ("q=", "q"),
            ("&id=3", "id"),
            ("szerep%C3%B6r=1", "szerepör"),
            ("=1", ""),
        ] {
            assert_eq!(
                refuse_parameters(Some(raw)),
                Err(ListQueryError::UnknownFilter(name.to_owned())),
                "{raw}"
            );
        }
    }

    #[test]
    fn a_whole_list_takes_its_one_parameter_once() {
        for (raw, value) in [
            (None, None),
            (Some("&"), None),
            (Some("path="), Some("")),
            (Some("path=uploads%2Fa+b"), Some("uploads/a b")),
        ] {
            assert_eq!(
                only_parameter(raw, "path"),
                Ok(value.map(str::to_owned)),
                "{raw:?}"
            );
        }
        for raw in ["page=1", "path=a&page=1", "page=1&path=a"] {
            assert_eq!(
                only_parameter(Some(raw), "path"),
                Err(ListQueryError::UnknownFilter("page".to_owned())),
                "{raw}"
            );
        }
        assert_eq!(
            only_parameter(Some("path=a&path=a"), "path"),
            Err(ListQueryError::Filter("path", FilterError::Repeated))
        );
    }

    #[test]
    fn an_id_list_filter_reads_each_id_once() {
        let filtered = probe("id=7&id=3&id=7&authorId=0012").expect("accepted");
        assert_eq!(
            filtered.filters,
            [
                Filter {
                    key: PROBE.filters[0],
                    value: FilterValue::Ids(BTreeSet::from([3, 7])),
                },
                Filter {
                    key: PROBE.filters[1],
                    value: FilterValue::Ids(BTreeSet::from([12])),
                },
            ]
        );
        // The filters come in the spec's order, whatever the query's.
        assert_eq!(
            probe("authorId=1&id=2").expect("accepted").filters,
            probe("id=2&authorId=1").expect("accepted").filters
        );
        let hundred: Vec<String> = (1..=100).map(|id| format!("id={id}")).collect();
        let at_the_cap = probe(&hundred.join("&")).expect("100 ids");
        assert_eq!(
            at_the_cap.filters[0].value,
            FilterValue::Ids((1..=100).collect())
        );
        assert_eq!(MAX_FILTER_IDS, 100);
    }

    #[test]
    fn an_id_list_filter_refuses_what_is_no_id_and_more_than_100() {
        for value in [
            "0",
            "-1",
            "+1",
            "",
            "abc",
            "1.0",
            "9007199254740992",
            "1,2",
            " 1",
        ] {
            assert_eq!(
                probe(&format!("id={value}")),
                Err(ListQueryError::Filter("id", FilterError::Ids)),
                "{value:?}"
            );
        }
        assert_eq!(
            probe("id=1&id=x&id=2"),
            Err(ListQueryError::Filter("id", FilterError::Ids))
        );
        assert_eq!(
            probe("id=9007199254740991")
                .expect("the largest id")
                .filters[0]
                .value,
            FilterValue::Ids(BTreeSet::from([v1_params::MAX_ID]))
        );
        // 101 values are refused, even when they repeat one id.
        let too_many = vec!["id=1"; 101].join("&");
        assert_eq!(
            probe(&too_many),
            Err(ListQueryError::Filter("id", FilterError::Ids))
        );
    }

    /// The search term that `raw` filters the probe by, or `None`.
    fn searched(raw: &str) -> Result<Option<String>, ListQueryError> {
        probe(raw).map(|query| {
            query.filters.iter().find_map(|filter| match &filter.value {
                FilterValue::Search(term) => Some(term.as_str().to_owned()),
                _ => None,
            })
        })
    }

    #[test]
    fn the_search_term_is_decoded_and_trimmed_and_an_empty_one_is_no_filter() {
        // As `URLSearchParams` writes „ Ő & ű=1 %_ ”.
        assert_eq!(
            searched("q=+%C5%90+%26+%C5%B1%3D1+%25_+"),
            Ok(Some("Ő & ű=1 %_".to_owned()))
        );
        for empty in ["q=", "q", "q=++", "q=%C2%A0", ""] {
            assert_eq!(probe(empty).map(|query| query.filters), Ok(Vec::new()));
        }
        assert_eq!(
            PROBE.filters[2].kind.columns(),
            ["title", "author_name"],
            "the search covers both text columns"
        );
        assert_eq!(PROBE.filters[1].kind.columns(), ["author_id"]);
    }

    #[test]
    fn a_search_term_is_refused_when_it_is_too_long_holds_nul_or_is_repeated() {
        let refused = |error| Err(ListQueryError::Filter("q", error));
        let longest = "x".repeat(200);
        assert_eq!(searched(&format!("q={longest}")), Ok(Some(longest.clone())));
        assert_eq!(
            searched(&format!("q={longest}x")),
            refused(FilterError::Term(SearchTermError::TooLong))
        );
        assert_eq!(
            searched("q=a%00b"),
            refused(FilterError::Term(SearchTermError::InvalidCharacter))
        );
        for repeated in ["q=a&q=b", "q=a&q=a", "q=&q="] {
            assert_eq!(searched(repeated), refused(FilterError::Repeated));
        }
    }

    /// The filters that `raw` sets on the probe, by parameter.
    fn filtered(raw: &str) -> Result<Vec<(&'static str, FilterValue)>, ListQueryError> {
        probe(raw).map(|query| {
            query
                .filters
                .into_iter()
                .map(|filter| (filter.key.param, filter.value))
                .collect()
        })
    }

    #[test]
    fn a_role_and_a_permission_filter_take_one_exact_name() {
        for role in Role::ALL {
            assert_eq!(
                filtered(&format!("role={role}")),
                Ok(vec![("role", FilterValue::Role(role))])
            );
            // The refusal names every role that the filter takes.
            assert!(
                FilterError::Role.to_string().contains(role.name()),
                "{role}"
            );
        }
        for permission in Permission::ALL {
            // As `URLSearchParams` writes the space.
            let name = permission.name().replace(' ', "+");
            assert_eq!(
                filtered(&format!("permission={name}")),
                Ok(vec![(
                    "permission",
                    FilterValue::ExtraPermission(permission)
                )])
            );
        }
        for value in ["", "Writer", "1", "writer,admin", "edit+posts", "+admin"] {
            assert_eq!(
                filtered(&format!("role={value}")),
                Err(ListQueryError::Filter("role", FilterError::Role)),
                "{value:?}"
            );
        }
        for value in ["", "Edit+posts", "edit_posts", "edit++posts", "writer"] {
            assert_eq!(
                filtered(&format!("permission={value}")),
                Err(ListQueryError::Filter(
                    "permission",
                    FilterError::Permission
                )),
                "{value:?}"
            );
        }
    }

    #[test]
    fn an_is_null_filter_takes_only_true() {
        assert_eq!(
            filtered("unseen=true"),
            Ok(vec![("unseen", FilterValue::IsNull)])
        );
        // `false` would ask for the rows with a value, or for no filter: the
        // request must not leave that to a guess.
        for value in ["", "false", "True", "1", "true+"] {
            assert_eq!(
                filtered(&format!("unseen={value}")),
                Err(ListQueryError::Filter("unseen", FilterError::True)),
                "{value:?}"
            );
        }
    }

    #[test]
    fn a_trash_filter_takes_only_true_and_asks_for_the_trash() {
        assert_eq!(
            filtered("trashed=true"),
            Ok(vec![(TRASH_PARAM, FilterValue::Trashed)])
        );
        assert_eq!(FilterKind::Trash.columns(), ["deleted_at"]);
        for (raw, in_trash) in [
            ("trashed=true", true),
            ("q=x&trashed=true&id=3", true),
            ("", false),
            // The other filter whose one value is `true`.
            ("unseen=true", false),
        ] {
            assert_eq!(
                probe(raw).map(|query| query.in_trash()),
                Ok(in_trash),
                "{raw}"
            );
        }
        // `false` could ask for the live rows or for both kinds, and no list
        // shows both.
        for value in ["", "false", "True", "1", "only", "true+"] {
            assert_eq!(
                filtered(&format!("trashed={value}")),
                Err(ListQueryError::Filter(TRASH_PARAM, FilterError::True)),
                "{value:?}"
            );
        }
    }

    #[test]
    fn a_before_day_filter_reads_the_start_of_the_day_in_budapest() {
        for (day, start) in [
            // Winter time, summer time, and the two days of 2026 on which the
            // clocks change, which still start at the old offset.
            ("2026-01-15", "2026-01-14T23:00:00Z"),
            ("2026-07-15", "2026-07-14T22:00:00Z"),
            ("2026-03-29", "2026-03-28T23:00:00Z"),
            ("2026-10-25", "2026-10-24T22:00:00Z"),
        ] {
            assert_eq!(
                filtered(&format!("seenBefore={day}")),
                Ok(vec![(
                    "seenBefore",
                    FilterValue::Before(start.parse().expect("RFC 3339"))
                )]),
                "{day}"
            );
        }
        for value in [
            "",
            "2026-02-30",
            "2026-2-3",
            "2026.+02.+03.",
            "2026-02-03T00:00:00Z",
            "0000-01-01",
            "today",
        ] {
            assert_eq!(
                filtered(&format!("seenBefore={value}")),
                Err(ListQueryError::Filter("seenBefore", FilterError::Day)),
                "{value:?}"
            );
        }
    }

    #[test]
    fn a_range_of_days_holds_both_of_its_days_whole() {
        for (day, start, end) in [
            ("2026-01-15", "2026-01-14T23:00:00Z", "2026-01-15T23:00:00Z"),
            // The clocks change: 23 and 25 hours.
            ("2026-03-29", "2026-03-28T23:00:00Z", "2026-03-29T22:00:00Z"),
            ("2026-10-25", "2026-10-24T22:00:00Z", "2026-10-25T23:00:00Z"),
            ("2026-12-31", "2026-12-30T23:00:00Z", "2026-12-31T23:00:00Z"),
        ] {
            assert_eq!(
                filtered(&format!("seenThrough={day}&seenFrom={day}")),
                Ok(vec![
                    (
                        "seenFrom",
                        FilterValue::From(start.parse().expect("RFC 3339"))
                    ),
                    (
                        "seenThrough",
                        FilterValue::Before(end.parse().expect("RFC 3339"))
                    ),
                ]),
                "{day}"
            );
        }
        for name in ["seenFrom", "seenThrough"] {
            for value in ["", "2026-02-30", "2026-2-3", "2026-02-03T00:00:00Z"] {
                assert_eq!(
                    filtered(&format!("{name}={value}")),
                    Err(ListQueryError::Filter(name, FilterError::Day)),
                    "{name} {value:?}"
                );
            }
        }
    }

    #[test]
    fn an_actor_filter_takes_an_account_the_system_or_the_importer() {
        for (value, actor) in [
            ("7", Actor::User(7)),
            ("007", Actor::User(7)),
            ("system", Actor::System),
            ("import", Actor::Import),
        ] {
            assert_eq!(
                filtered(&format!("actor={value}")),
                Ok(vec![("actor", FilterValue::Actor(actor))])
            );
        }
        assert_eq!(FilterKind::Actor.columns(), ["actor_id", "actor_kind"]);
        // `user` is a kind, but names nobody.
        for value in ["", "user", "System", "0", "-1", "9007199254740992", "7,8"] {
            assert_eq!(
                filtered(&format!("actor={value}")),
                Err(ListQueryError::Filter("actor", FilterError::Actor)),
                "{value:?}"
            );
        }
    }

    #[test]
    fn an_action_and_a_type_filter_take_one_exact_name() {
        for action in Action::ALL {
            assert_eq!(
                filtered(&format!("action={}", action.as_str())),
                Ok(vec![("action", FilterValue::Action(*action))])
            );
        }
        for value in ["", "Update", "updated", "update+", "create,update"] {
            assert_eq!(
                filtered(&format!("action={value}")),
                Err(ListQueryError::Filter("action", FilterError::Action)),
                "{value:?}"
            );
        }
        // Also the type of no record at all: the list is then empty.
        for value in ["labels", "post_labels", "nothing"] {
            assert_eq!(
                filtered(&format!("type={value}")),
                Ok(vec![("type", FilterValue::TypeName(value.to_owned()))])
            );
        }
        for value in ["", "Labels", "labels+", "c%C3%ADmk%C3%A9k", "a-b", "%00"] {
            assert_eq!(
                filtered(&format!("type={value}")),
                Err(ListQueryError::Filter("type", FilterError::TypeName)),
                "{value:?}"
            );
        }
    }

    #[test]
    fn every_filter_but_an_id_list_is_given_once() {
        for (name, value) in [
            ("role", "writer"),
            ("permission", "edit+posts"),
            ("unseen", "true"),
            ("seenBefore", "2026-01-15"),
            ("open", "false"),
            ("trashed", "true"),
            ("seenFrom", "2026-01-15"),
            ("seenThrough", "2026-01-15"),
            ("actor", "system"),
            ("action", "update"),
            ("type", "labels"),
        ] {
            assert_eq!(
                filtered(&format!("{name}={value}&{name}={value}")),
                Err(ListQueryError::Filter(name, FilterError::Repeated)),
                "{name}"
            );
        }
    }

    #[test]
    fn a_flag_filter_takes_true_or_false_once() {
        for (value, flag) in [("true", true), ("false", false)] {
            assert_eq!(
                filtered(&format!("open={value}")),
                Ok(vec![("open", FilterValue::Flag(flag))])
            );
        }
        assert_eq!(
            PROBE.filter("open").map(|key| key.kind),
            Some(FilterKind::Flag { column: "is_open" })
        );
        // An empty value is no filter that is off: it is refused.
        for value in ["", "True", "0", "1", "null", "false+"] {
            assert_eq!(
                probe(&format!("open={value}")),
                Err(ListQueryError::Filter("open", FilterError::Flag)),
                "{value:?}"
            );
        }
        for repeated in ["open=true&open=false", "open=true&open=true"] {
            assert_eq!(
                probe(repeated),
                Err(ListQueryError::Filter("open", FilterError::Repeated))
            );
        }
    }

    #[test]
    fn the_first_failing_check_wins_whatever_the_query_order() {
        assert_eq!(
            probe("x=1&q=%00&order=up&sort=nope&perPage=7&page=0"),
            Err(ListQueryError::Page)
        );
        assert_eq!(
            probe("x=1&order=up&sort=nope&perPage=7"),
            Err(ListQueryError::PerPage)
        );
        assert_eq!(probe("x=1&order=up&sort=nope"), Err(ListQueryError::Sort));
        assert_eq!(probe("id=x&x=1&order=up"), Err(ListQueryError::Order));
        // An unknown name before a bad value, wherever it is.
        assert_eq!(
            probe("id=x&q=%00&x=1"),
            Err(ListQueryError::UnknownFilter("x".to_owned()))
        );
        // Then the filters in the spec's order.
        assert_eq!(
            probe("q=%00&authorId=x&id=x"),
            Err(ListQueryError::Filter("id", FilterError::Ids))
        );
        // The derived order is the check order.
        let mut errors = [
            ListQueryError::Filter("id", FilterError::Ids),
            ListQueryError::UnknownFilter("x".to_owned()),
            ListQueryError::Order,
            ListQueryError::Sort,
            ListQueryError::PerPage,
            ListQueryError::Page,
        ];
        errors.sort();
        assert_eq!(
            errors,
            [
                ListQueryError::Page,
                ListQueryError::PerPage,
                ListQueryError::Sort,
                ListQueryError::Order,
                ListQueryError::UnknownFilter("x".to_owned()),
                ListQueryError::Filter("id", FilterError::Ids),
            ]
        );
    }

    #[test]
    fn the_query_is_decoded_as_a_browser_encodes_it() {
        // `+` is a space and `%2B` a plus, so neither is a valid number.
        assert_eq!(probe("page=%2B1"), Err(ListQueryError::Page));
        assert_eq!(probe("page=+1"), Err(ListQueryError::Page));
        // A percent-encoded name is the decoded name.
        assert_eq!(probe("per%50age=10").map(|query| query.per_page), Ok(10));
        // Bytes that are not UTF-8 become U+FFFD, which names nothing.
        assert_eq!(probe("sort=%FF"), Err(ListQueryError::Sort));
    }

    #[test]
    fn every_refusal_names_its_parameter_and_says_what_is_accepted() {
        for (error, parameter, words) in [
            (ListQueryError::Page, "page", "1 to 4294967295"),
            (ListQueryError::PerPage, "perPage", "10, 25, 50 or 100"),
            (ListQueryError::Sort, "sort", "can be sorted on"),
            (ListQueryError::Order, "order", "ASC or DESC"),
            (
                ListQueryError::UnknownFilter("x".to_owned()),
                "x",
                "\"x\" is not a filter",
            ),
            (
                ListQueryError::Filter("id", FilterError::Ids),
                "id",
                "one to 100 record ids",
            ),
            (
                ListQueryError::Filter("q", FilterError::Repeated),
                "q",
                "the filter \"q\" must appear at most once",
            ),
            (
                ListQueryError::Filter("q", FilterError::Term(SearchTermError::TooLong)),
                "q",
                "the filter \"q\" is longer than 200 characters",
            ),
            (
                ListQueryError::Filter("role", FilterError::Role),
                "role",
                "the filter \"role\" takes one role",
            ),
            (
                ListQueryError::Filter("permission", FilterError::Permission),
                "permission",
                "such as \"edit posts\"",
            ),
            (
                ListQueryError::Filter("unseen", FilterError::True),
                "unseen",
                "only the value true",
            ),
            (
                ListQueryError::Filter("seenBefore", FilterError::Day),
                "seenBefore",
                "YYYY-MM-DD",
            ),
            (
                ListQueryError::Filter("open", FilterError::Flag),
                "open",
                "the filter \"open\" takes true or false",
            ),
            (
                ListQueryError::Filter("actor", FilterError::Actor),
                "actor",
                "the id of one account, system or import",
            ),
            (
                ListQueryError::Filter("action", FilterError::Action),
                "action",
                "such as \"update\"",
            ),
            (
                ListQueryError::Filter("type", FilterError::TypeName),
                "type",
                "such as \"labels\"",
            ),
        ] {
            assert_eq!(error.parameter(), parameter, "{error:?}");
            let message = error.to_string();
            assert!(message.contains(words), "{message}");
        }
        // The filter's limits are read from their constants.
        assert_eq!(
            ListQueryError::Filter("id", FilterError::Ids).to_string(),
            format!(
                "the filter \"id\" takes one to {MAX_FILTER_IDS} record ids, each a whole number \
                 from 1 to {}",
                v1_params::MAX_ID
            )
        );
    }

    #[test]
    fn the_order_ends_with_the_id_tie_break() {
        assert_eq!(
            query(1, 25, "title", Direction::Asc).order(),
            [
                OrderTerm {
                    column: "title",
                    collation: Collation::Hungarian,
                    direction: Direction::Asc,
                },
                TIE_BREAK,
            ]
        );
        // The tie-break is descending whatever the sort's direction (SHR-03).
        assert_eq!(
            query(1, 25, "createdAt", Direction::Desc).order(),
            [
                OrderTerm {
                    column: "created_at",
                    collation: Collation::Default,
                    direction: Direction::Desc,
                },
                TIE_BREAK,
            ]
        );
        assert_eq!(
            TIE_BREAK,
            OrderTerm {
                column: "id",
                collation: Collation::Default,
                direction: Direction::Desc,
            }
        );
        // A sort on the id is total by itself.
        for direction in Direction::ALL {
            assert_eq!(
                query(1, 25, "id", direction).order(),
                [OrderTerm {
                    column: "id",
                    collation: Collation::Default,
                    direction,
                }]
            );
        }
    }

    #[test]
    fn text_sorts_in_the_hungarian_alphabet() {
        assert_eq!(Collation::Hungarian.sql_name(), Some("hu_icu"));
        assert_eq!(Collation::Default.sql_name(), None);
        assert_eq!(
            SortKey::text("name", "name").collation,
            Collation::Hungarian
        );
        assert_eq!(SortKey::plain("id", "id").collation, Collation::Default);
        assert_eq!(Collation::NullSmallest.sql_name(), None);
        assert_eq!(
            SortKey::null_smallest("seenAt", "seen_at").collation,
            Collation::NullSmallest
        );
        assert_eq!(
            Collation::HungarianWithoutPrefix("Dr. ").sql_name(),
            Some("hu_icu")
        );
        assert_eq!(
            SortKey::text_without_prefix("name", "name", "Dr. ").collation,
            Collation::HungarianWithoutPrefix("Dr. ")
        );
    }

    #[test]
    fn only_the_prefix_collation_leaves_a_prefix_out() {
        let without_dr = Collation::HungarianWithoutPrefix("Dr. ");
        assert_eq!(without_dr.ignored_prefix(), Some("Dr. "));
        for whole in [
            Collation::Default,
            Collation::Hungarian,
            Collation::NullSmallest,
        ] {
            assert_eq!(whole.ignored_prefix(), None, "{whole:?}");
            assert_eq!(whole.sort_text("Dr. Kovács"), "Dr. Kovács", "{whole:?}");
        }
        // ADR 0020 §4: the exact prefix, case-sensitive, once.
        for (name, compared) in [
            ("Dr. Kovács Anna", "Kovács Anna"),
            ("dr. Kovács Anna", "dr. Kovács Anna"),
            ("DR. Kovács Anna", "DR. Kovács Anna"),
            ("Dr.Kovács Anna", "Dr.Kovács Anna"),
            ("Dr.  Kovács Anna", " Kovács Anna"),
            (" Dr. Kovács Anna", " Dr. Kovács Anna"),
            ("Dr. Dr. Kovács Anna", "Dr. Kovács Anna"),
            ("Kovács Dr. Anna", "Kovács Dr. Anna"),
            ("Dr. ", ""),
            ("Dr.", "Dr."),
            ("", ""),
        ] {
            assert_eq!(without_dr.sort_text(name), compared, "{name:?}");
        }
    }

    #[test]
    fn the_prefix_pattern_escapes_every_operator_and_nothing_else() {
        assert_eq!(prefix_pattern("Dr. "), r"^Dr\. ");
        assert_eq!(prefix_pattern(""), "^");
        assert_eq!(
            prefix_pattern(r"\^$.[]|()*+?{}"),
            r"^\\\^\$\.\[\]\|\(\)\*\+\?\{\}"
        );
        // Letters and digits never get a backslash, which would make an
        // escape of them (`\d`), and neither do other marks.
        assert_eq!(
            prefix_pattern("Prof. dr2 -:/#,'\""),
            r#"^Prof\. dr2 -:/#,'""#
        );
        assert_eq!(prefix_pattern("Ő. "), r"^Ő\. ");
    }

    /// The text that a pattern of [`prefix_pattern`] matches, read back: the
    /// pattern without its `^`, each escaped character taken as itself.
    fn unescaped(pattern: &str) -> String {
        let mut letters = pattern.strip_prefix('^').expect("anchored").chars();
        let mut text = String::new();
        while let Some(letter) = letters.next() {
            text.push(if letter == '\\' {
                letters.next().expect("an escaped character")
            } else {
                letter
            });
        }
        text
    }

    proptest! {
        #[test]
        fn a_prefix_pattern_matches_its_prefix_letter_for_letter(prefix in "\\PC{0,24}") {
            let pattern = prefix_pattern(&prefix);
            prop_assert_eq!(unescaped(&pattern), prefix.clone());
            // A backslash comes only before an operator, and every operator
            // has one, so nothing in the pattern is an operator but `^`.
            let escapes = prefix.chars().filter(|letter| REGEX_OPERATORS.contains(*letter)).count();
            prop_assert_eq!(pattern.len(), 1 + prefix.len() + escapes);
            let mut letters = pattern[1..].chars();
            while let Some(letter) = letters.next() {
                if letter == '\\' {
                    let escaped = letters.next().expect("an escaped character");
                    prop_assert!(REGEX_OPERATORS.contains(escaped), "{}", pattern);
                } else {
                    prop_assert!(!REGEX_OPERATORS.contains(letter), "{}", pattern);
                }
            }
        }

        #[test]
        fn the_prefix_collation_leaves_out_exactly_one_leading_prefix(
            prefix in proptest::sample::select(vec!["Dr. ", "Prof. ", "(a)*", "ő"]),
            rest in "\\PC{0,24}",
            other in "\\PC{0,24}",
        ) {
            let collation = Collation::HungarianWithoutPrefix(prefix);
            let prefixed = format!("{prefix}{rest}");
            prop_assert_eq!(collation.sort_text(&prefixed), rest.as_str());
            // A value without the prefix at its start is compared whole, and
            // what is compared is always the end of the value.
            if !other.starts_with(prefix) {
                prop_assert_eq!(collation.sort_text(&other), other.as_str());
            }
            prop_assert!(other.ends_with(collation.sort_text(&other)));
        }
    }

    #[test]
    fn the_spec_check_names_every_defect() {
        // Constants, because a `const fn` call in a `&[...]` is not promoted
        // to `'static`, which a spec's slices need.
        const ID: SortKey = SortKey::plain("id", "id");
        const NAME: SortKey = SortKey::text("name", "name");
        const EMPTY_FIELD: SortKey = SortKey::plain("", "x");
        const CAPITAL_COLUMN: SortKey = SortKey::text("name", "Name");
        const INJECTED_COLUMN: SortKey = SortKey::text("name", "name; DROP");
        const INJECTED_JOIN: SortKey = SortKey::text("name", "owners.name; DROP");
        const NO_TABLE: SortKey = SortKey::text("name", ".name");
        const THREE_PARTS: SortKey = SortKey::text("name", "public.owners.name");
        const JOINED_ID: SortKey = SortKey::plain("id", "owners.id");
        // PostgreSQL refuses a collation on the bigint id.
        const TEXT_ID: SortKey = SortKey::text("id", "id");
        const NULLABLE_ID: SortKey = SortKey::null_smallest("id", "id");
        const IDS: FilterKey = FilterKey::ids("id", "id");
        const NAMED_SORT: FilterKey = FilterKey::ids("sort", "id");
        const UNNAMED: FilterKey = FilterKey::ids("", "id");
        const DIGIT_COLUMN: FilterKey = FilterKey::ids("x", "1x");
        const SEARCH: FilterKey = FilterKey::search(&["name"]);
        const SEARCH_NOTHING: FilterKey = FilterKey::search(&[]);
        const SEARCH_ID: FilterKey = FilterKey::search(&["name", "id"]);
        const SEARCH_INJECTED: FilterKey = FilterKey::search(&["name", "name; DROP"]);
        const IDS_NAMED_Q: FilterKey = FilterKey::ids("q", "id");
        const SEARCH_NAMED_X: FilterKey = FilterKey {
            param: "x",
            kind: FilterKind::Search { columns: &["name"] },
        };
        let spec = |sort_keys: &'static [SortKey],
                    default_sort: &'static str,
                    filters: &'static [FilterKey]| ListSpec {
            sort_keys,
            default_sort,
            default_direction: Direction::Asc,
            filters,
        };
        for (defective, defect) in [
            (spec(&[], "id", &[]), "no sort key"),
            (spec(&[ID, ID], "id", &[]), "listed twice"),
            (spec(&[EMPTY_FIELD, ID], "id", &[]), "empty field"),
            (
                spec(&[CAPITAL_COLUMN, ID], "id", &[]),
                "not a lower-case snake_case identifier",
            ),
            (
                spec(&[INJECTED_COLUMN, ID], "id", &[]),
                "not a lower-case snake_case identifier",
            ),
            (
                spec(&[INJECTED_JOIN, ID], "id", &[]),
                "not a lower-case snake_case identifier",
            ),
            (
                spec(&[NO_TABLE, ID], "id", &[]),
                "not a lower-case snake_case identifier",
            ),
            (
                spec(&[THREE_PARTS, ID], "id", &[]),
                "not a lower-case snake_case identifier",
            ),
            (spec(&[NAME], "name", &[]), "no sort key on \"id\""),
            // A joined table's id does not make the order of the records
            // total.
            (spec(&[JOINED_ID], "id", &[]), "no sort key on \"id\""),
            (
                spec(&[NAME, TEXT_ID], "name", &[]),
                "the sort key on \"id\" must be SortKey::plain",
            ),
            (
                spec(&[NAME, NULLABLE_ID], "name", &[]),
                "the sort key on \"id\" must be SortKey::plain",
            ),
            (spec(&[ID], "name", &[]), "default sort"),
            (
                spec(&[ID], "id", &[IDS, IDS]),
                "filter \"id\" is listed twice",
            ),
            (spec(&[ID], "id", &[NAMED_SORT]), "paging or sort parameter"),
            (spec(&[ID], "id", &[UNNAMED]), "empty name"),
            (
                spec(&[ID], "id", &[DIGIT_COLUMN]),
                "not a lower-case snake_case identifier",
            ),
            (
                spec(&[ID], "id", &[SEARCH_INJECTED]),
                "column \"name; DROP\" is not a lower-case snake_case identifier",
            ),
            (spec(&[ID], "id", &[SEARCH_NOTHING]), "searches no column"),
            (spec(&[ID], "id", &[SEARCH_ID]), "which is not text"),
            (spec(&[ID], "id", &[IDS_NAMED_Q]), "only a search, is named"),
            (
                spec(&[ID], "id", &[SEARCH_NAMED_X]),
                "only a search, is named",
            ),
        ] {
            let problems = defective.problems();
            assert!(
                problems.iter().any(|problem| problem.contains(defect)),
                "{defect}: {problems:?}"
            );
        }
        assert_eq!(
            spec(&[ID], "id", &[IDS, SEARCH]).problems(),
            Vec::<String>::new()
        );
    }

    #[test]
    fn the_spec_check_names_the_defects_of_a_sort_without_a_prefix() {
        const ID: SortKey = SortKey::plain("id", "id");
        const PREFIXED_ID: SortKey = SortKey::text_without_prefix("id", "id", "Dr. ");
        const EMPTY_PREFIX: SortKey = SortKey::text_without_prefix("name", "name", "");
        const PREFIXED_NAME: SortKey = SortKey::text_without_prefix("name", "name", "Dr. ");
        let spec = |sort_keys: &'static [SortKey]| ListSpec {
            sort_keys,
            default_sort: "name",
            default_direction: Direction::Asc,
            filters: &[],
        };
        for (defective, defect) in [
            (
                spec(&[PREFIXED_NAME, PREFIXED_ID]),
                "the sort key on \"id\" must be SortKey::plain",
            ),
            (
                spec(&[EMPTY_PREFIX, ID]),
                "the prefix that its order leaves out is empty",
            ),
        ] {
            let problems = defective.problems();
            assert!(
                problems.iter().any(|problem| problem.contains(defect)),
                "{defect}: {problems:?}"
            );
        }
        assert_eq!(spec(&[PREFIXED_NAME, ID]).problems(), Vec::<String>::new());
    }

    #[test]
    fn the_spec_check_keeps_the_name_trashed_for_the_trash_filter() {
        const ID: SortKey = SortKey::plain("id", "id");
        const IS_NULL_NAMED_TRASHED: FilterKey = FilterKey::is_null("trashed", "deleted_at");
        const TRASH_NAMED_X: FilterKey = FilterKey {
            param: "x",
            kind: FilterKind::Trash,
        };
        const TRASH: FilterKey = FilterKey::trash();
        let problems = |filters: &'static [FilterKey]| {
            ListSpec {
                sort_keys: &[ID],
                default_sort: "id",
                default_direction: Direction::Asc,
                filters,
            }
            .problems()
        };
        for misnamed in [&[IS_NULL_NAMED_TRASHED], &[TRASH_NAMED_X]] {
            let found = problems(misnamed);
            assert!(
                found
                    .iter()
                    .any(|problem| problem.contains("only a trash filter, is named \"trashed\"")),
                "{misnamed:?}: {found:?}"
            );
        }
        assert_eq!(problems(&[TRASH]), Vec::<String>::new());
    }

    #[test]
    fn a_spec_without_its_default_sort_refuses_a_request_without_sort() {
        // `problems` catches this before any request; the parser still
        // answers it without panicking.
        const BROKEN: ListSpec = ListSpec {
            sort_keys: &[SortKey::plain("id", "id")],
            default_sort: "name",
            default_direction: Direction::Asc,
            filters: &[],
        };
        let broken = BROKEN;
        assert_eq!(parse(&broken, None), Err(ListQueryError::Sort));
    }

    /// A parameter of the probe's filter `index` with the value it stands for:
    /// a role, an extra permission, `unseen=true`, a day from 1984 on, when
    /// every day has a midnight, a flag, the trash, an actor, an action or a
    /// type.
    fn single_filter() -> impl Strategy<Value = (usize, String, FilterValue)> {
        let midnight = |date| budapest::date_to_midnight(date).expect("a midnight");
        prop_oneof![
            proptest::sample::select(Role::ALL.to_vec()).prop_map(|role| (
                3,
                format!("role={role}"),
                FilterValue::Role(role)
            )),
            proptest::sample::select(Permission::ALL.to_vec()).prop_map(|permission| (
                4,
                format!("permission={}", permission.name().replace(' ', "%20")),
                FilterValue::ExtraPermission(permission),
            )),
            Just((5, "unseen=true".to_owned(), FilterValue::IsNull)),
            (1984i32..=9999, 1u32..=12, 1u32..=28, 0usize..3).prop_map(
                move |(year, month, day, kind)| {
                    let date = chrono::NaiveDate::from_ymd_opt(year, month, day).expect("a day");
                    let next = date.succ_opt().expect("a day after it");
                    let (index, name, value) = [
                        (6, "seenBefore", FilterValue::Before(midnight(date))),
                        (9, "seenFrom", FilterValue::From(midnight(date))),
                        (10, "seenThrough", FilterValue::Before(midnight(next))),
                    ][kind]
                        .clone();
                    (
                        index,
                        format!("{name}={year:04}-{month:02}-{day:02}"),
                        value,
                    )
                }
            ),
            any::<bool>().prop_map(|flag| (7, format!("open={flag}"), FilterValue::Flag(flag))),
            Just((8, "trashed=true".to_owned(), FilterValue::Trashed)),
            prop_oneof![
                (1..=v1_params::MAX_ID).prop_map(|id| (id.to_string(), Actor::User(id))),
                Just(("system".to_owned(), Actor::System)),
                Just(("import".to_owned(), Actor::Import)),
            ]
            .prop_map(|(value, actor)| (
                11,
                format!("actor={value}"),
                FilterValue::Actor(actor)
            )),
            proptest::sample::select(Action::ALL.to_vec()).prop_map(|action| (
                12,
                format!("action={}", action.as_str()),
                FilterValue::Action(action)
            )),
            "[a-z_][a-z0-9_]{0,11}".prop_map(|name| (
                13,
                format!("type={name}"),
                FilterValue::TypeName(name)
            )),
        ]
    }

    /// A query string over [`PROBE`] that `parse` accepts, with the query it
    /// stands for: the parameters in a shuffled order, ids possibly
    /// repeated.
    fn valid_query() -> impl Strategy<Value = (String, ListQuery)> {
        (
            proptest::option::of(1u32..),
            proptest::option::of(proptest::sample::select(PAGE_SIZES.to_vec())),
            proptest::option::of(proptest::sample::select(PROBE.sort_keys.to_vec())),
            proptest::option::of(proptest::sample::select(Direction::ALL.to_vec())),
            proptest::collection::vec(1..=v1_params::MAX_ID, 0..=MAX_FILTER_IDS),
            // Few distinct values, so that repeats occur.
            proptest::collection::vec(1..=5i64, 0..=6),
            // Any text, so that some are empty or white space and set none.
            proptest::option::of("[ \\PC]{0,12}"),
            // Some of the filters that take one value, each at most once.
            proptest::collection::vec(single_filter(), 0..=11),
        )
            .prop_map(
                |(page, per_page, sort, direction, ids, author_ids, search, mut singles)| {
                    singles.sort_by_key(|(index, _, _)| *index);
                    singles.dedup_by_key(|(index, _, _)| *index);
                    let mut params = Vec::new();
                    if let Some(page) = page {
                        params.push(format!("page={page}"));
                    }
                    if let Some(per_page) = per_page {
                        params.push(format!("perPage={per_page}"));
                    }
                    if let Some(sort) = sort {
                        params.push(format!("sort={}", sort.field));
                    }
                    if let Some(direction) = direction {
                        params.push(format!("order={direction}"));
                    }
                    params.extend(ids.iter().map(|id| format!("id={id}")));
                    params.extend(author_ids.iter().map(|id| format!("authorId={id}")));
                    if let Some(search) = &search {
                        let value: String =
                            form_urlencoded::byte_serialize(search.as_bytes()).collect();
                        params.push(format!("q={value}"));
                    }
                    let mut filters = Vec::new();
                    if !ids.is_empty() {
                        filters.push(Filter {
                            key: PROBE.filters[0],
                            value: FilterValue::Ids(ids.iter().copied().collect()),
                        });
                    }
                    if !author_ids.is_empty() {
                        filters.push(Filter {
                            key: PROBE.filters[1],
                            value: FilterValue::Ids(author_ids.iter().copied().collect()),
                        });
                    }
                    let term = search.and_then(|search| SearchTerm::parse(&search).expect("short"));
                    if let Some(term) = term {
                        filters.push(Filter {
                            key: PROBE.filters[2],
                            value: FilterValue::Search(term),
                        });
                    }
                    for (index, param, value) in singles {
                        params.push(param);
                        filters.push(Filter {
                            key: PROBE.filters[index],
                            value,
                        });
                    }
                    let direction = direction.unwrap_or(if sort.is_none() {
                        PROBE.default_direction
                    } else {
                        Direction::Asc
                    });
                    let query = ListQuery {
                        page: page.unwrap_or(1),
                        per_page: per_page.unwrap_or(DEFAULT_PER_PAGE),
                        sort: sort.unwrap_or_else(|| {
                            PROBE.sort_key(PROBE.default_sort).expect("the default")
                        }),
                        direction,
                        filters,
                    };
                    (params, query)
                },
            )
            .prop_flat_map(|(params, query)| (Just(params).prop_shuffle(), Just(query)))
            .prop_map(|(params, query)| (params.join("&"), query))
    }

    /// A lower-case `snake_case` identifier other than `id`, `q`, `trashed`
    /// and the names of the paging and sort parameters, so that a generated
    /// spec stays valid.
    fn identifier() -> impl Strategy<Value = String> {
        "[a-z_][a-z0-9_]{0,11}".prop_filter("no name with a meaning of its own", |name| {
            ![ID_COLUMN, SEARCH_PARAM, TRASH_PARAM].contains(&name.as_str())
                && !RESERVED_PARAMS.contains(&name.as_str())
        })
    }

    /// A spec built from generated names: a plain key on `id`, a text key
    /// per column of `columns` (its field named like the column), an
    /// id-list filter per column of `filter_columns` (named like it), a
    /// search over `columns` when there are any, and the default sort picked
    /// by `default` among the keys. Its slices are
    /// leaked to get the `'static` slices a spec holds; a test process ends
    /// soon.
    ///
    /// - `columns`: the text columns.
    /// - `filter_columns`: the filtered columns.
    /// - `default`: picks the default sort, modulo the number of keys.
    /// - `direction`: the default direction.
    fn spec_of(
        columns: &BTreeSet<String>,
        filter_columns: &BTreeSet<String>,
        default: usize,
        direction: Direction,
    ) -> ListSpec {
        let leak = |name: &String| -> &'static str { String::leak(name.clone()) };
        let mut sort_keys = vec![SortKey::plain(ID_COLUMN, ID_COLUMN)];
        sort_keys.extend(columns.iter().map(|column| {
            let column = leak(column);
            SortKey::text(column, column)
        }));
        let mut filters: Vec<FilterKey> = filter_columns
            .iter()
            .map(|column| {
                let column = leak(column);
                FilterKey::ids(column, column)
            })
            .collect();
        if !columns.is_empty() {
            let searched: Vec<&'static str> = columns.iter().map(leak).collect();
            filters.push(FilterKey::search(Vec::leak(searched)));
        }
        let default_sort = sort_keys[default % sort_keys.len()].field;
        ListSpec {
            sort_keys: Vec::leak(sort_keys),
            default_sort,
            default_direction: direction,
            filters: Vec::leak(filters),
        }
    }

    /// A name that the probe lists (a sort field, a filter, or one of their
    /// columns), as it is or with some letters in the other case, or any
    /// name at all.
    fn listed_or_any_name() -> impl Strategy<Value = String> {
        let listed: Vec<&'static str> = PROBE
            .sort_keys
            .iter()
            .flat_map(|key| [key.field, key.column])
            .chain(PROBE.filters.iter().map(|key| key.param))
            .chain(
                PROBE
                    .filters
                    .iter()
                    .flat_map(|key| key.kind.columns())
                    .copied(),
            )
            .collect();
        prop_oneof![
            proptest::sample::select(listed.clone()).prop_map(str::to_owned),
            (
                proptest::sample::select(listed),
                proptest::collection::vec(any::<bool>(), 12),
            )
                .prop_map(|(name, flips)| {
                    name.chars()
                        .zip(flips.into_iter().chain(std::iter::repeat(false)))
                        .map(|(letter, flip)| match (flip, letter.is_ascii_lowercase()) {
                            (false, _) => letter,
                            (true, true) => letter.to_ascii_uppercase(),
                            (true, false) => letter.to_ascii_lowercase(),
                        })
                        .collect()
                }),
            "\\PC{0,12}",
        ]
    }

    /// A query string over the probe that is often refused: up to five
    /// parameters, each a name the probe knows or an unknown one with a
    /// value that may be wrong for it; or any text.
    fn refused_or_any_query() -> impl Strategy<Value = String> {
        let names = vec![
            "page",
            "perPage",
            "sort",
            "order",
            "id",
            "authorId",
            "q",
            "role",
            "permission",
            "unseen",
            "seenBefore",
            "open",
            "trashed",
            "seenFrom",
            "seenThrough",
            "actor",
            "action",
            "type",
            "x",
            "",
        ];
        let values = vec![
            "1",
            "0",
            "25",
            "30",
            "title",
            "nope",
            "ASC",
            "asc",
            "7",
            "x",
            "%00",
            "",
            "admin",
            "edit+posts",
            "true",
            "false",
            "2026-01-15",
            "system",
            "update",
            "labels",
        ];
        prop_oneof![
            proptest::collection::vec(
                (
                    proptest::sample::select(names),
                    proptest::sample::select(values),
                ),
                0..6,
            )
            .prop_map(|pairs| {
                pairs
                    .iter()
                    .map(|(name, value)| format!("{name}={value}"))
                    .collect::<Vec<_>>()
                    .join("&")
            }),
            "\\PC{0,40}",
        ]
    }

    proptest! {
        #[test]
        fn every_valid_query_reads_back_as_the_query_it_stands_for(
            (raw, expected) in valid_query(),
        ) {
            prop_assert_eq!(probe(&raw), Ok(expected));
        }

        #[test]
        fn any_query_string_is_answered_without_a_panic(raw in "\\PC{0,80}") {
            // Whatever comes back obeys the contract.
            if let Ok(query) = probe(&raw) {
                prop_assert!(query.page >= 1);
                prop_assert!(PAGE_SIZES.contains(&query.per_page));
                prop_assert!(PROBE.sort_keys.contains(&query.sort));
                for filter in &query.filters {
                    prop_assert!(PROBE.filters.contains(&filter.key));
                    match &filter.value {
                        FilterValue::Ids(ids) => {
                            prop_assert!(!ids.is_empty() && ids.len() <= MAX_FILTER_IDS);
                            prop_assert!(ids.iter().all(|id| (1..=v1_params::MAX_ID).contains(id)));
                        }
                        FilterValue::Search(term) => prop_assert!(!term.as_str().is_empty()),
                        FilterValue::TypeName(name) => prop_assert!(is_identifier(name)),
                        FilterValue::Role(_)
                        | FilterValue::ExtraPermission(_)
                        | FilterValue::IsNull
                        | FilterValue::Before(_)
                        | FilterValue::From(_)
                        | FilterValue::Actor(_)
                        | FilterValue::Action(_)
                        | FilterValue::Flag(_)
                        | FilterValue::Trashed => {}
                    }
                }
            }
        }

        #[test]
        fn one_wrong_parameter_is_the_one_refused(
            (raw, _) in valid_query(),
            wrong in prop_oneof![
                Just(("page=0", ListQueryError::Page)),
                Just(("perPage=30", ListQueryError::PerPage)),
                Just(("sort=secret", ListQueryError::Sort)),
                Just(("order=desc", ListQueryError::Order)),
                Just(("bogus=1", ListQueryError::UnknownFilter("bogus".to_owned()))),
            ],
        ) {
            // Replacing (or adding) the one parameter makes exactly its check
            // fail, wherever it stands.
            let name = wrong.0.split('=').next().unwrap_or_default();
            let kept: Vec<&str> = raw
                .split('&')
                .filter(|pair| !pair.is_empty() && pair.split('=').next() != Some(name))
                .collect();
            for at in [0, kept.len()] {
                let mut params = kept.clone();
                params.insert(at, wrong.0);
                prop_assert_eq!(probe(&params.join("&")), Err(wrong.1.clone()));
            }
        }

        #[test]
        fn a_non_digit_page_is_always_refused(raw in "[^0-9&=#%+]{1,12}") {
            prop_assert_eq!(probe(&format!("page={raw}")), Err(ListQueryError::Page));
        }

        #[test]
        fn the_order_is_total(field in proptest::sample::select(PROBE.sort_keys.to_vec()),
                              direction in proptest::sample::select(Direction::ALL.to_vec())) {
            let order = ListQuery {
                page: 1,
                per_page: 25,
                sort: field,
                direction,
                filters: Vec::new(),
            }
            .order();
            // It starts with the chosen field and ends on the id, once.
            prop_assert_eq!(order[0].column, field.column);
            prop_assert_eq!(order[0].direction, direction);
            prop_assert_eq!(order.last().map(|term| term.column), Some(ID_COLUMN));
            prop_assert_eq!(order.iter().filter(|term| term.column == ID_COLUMN).count(), 1);
        }

        #[test]
        fn the_offset_is_the_rows_of_the_pages_before(
            page in 1u32..,
            per_page in proptest::sample::select(PAGE_SIZES.to_vec()),
        ) {
            let query = ListQuery {
                page,
                per_page,
                sort: SortKey::plain("id", "id"),
                direction: Direction::Asc,
                filters: Vec::new(),
            };
            prop_assert_eq!(query.offset(), u64::from(page - 1) * u64::from(per_page));
            prop_assert_eq!(query.limit(), u64::from(per_page));
        }

        #[test]
        fn identifiers_are_lower_case_snake_case(name in "\\PC{0,12}") {
            let expected = name.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c == '_')
                && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
            prop_assert_eq!(is_identifier(&name), expected);
        }

        #[test]
        fn direction_names_are_exact(name in "\\PC{0,6}") {
            match Direction::from_name(&name) {
                Some(direction) => prop_assert_eq!(direction.name(), name.as_str()),
                None => prop_assert!(name != "ASC" && name != "DESC"),
            }
        }

        #[test]
        fn a_spec_of_valid_identifiers_meets_the_contract(
            columns in proptest::collection::btree_set(identifier(), 0..6),
            filter_columns in proptest::collection::btree_set(identifier(), 0..4),
            default in any::<usize>(),
            direction in proptest::sample::select(Direction::ALL.to_vec()),
        ) {
            let spec = spec_of(&columns, &filter_columns, default, direction);
            prop_assert_eq!(spec.problems(), Vec::<String>::new());
        }

        #[test]
        fn a_column_that_is_no_identifier_is_named_as_a_defect(
            columns in proptest::collection::btree_set(identifier(), 0..4),
            filter_columns in proptest::collection::btree_set(identifier(), 0..3),
            bad in "\\PC{0,12}".prop_filter("no column", |name| !is_column(name)),
            in_a_filter in any::<bool>(),
        ) {
            let bad: &'static str = String::leak(bad);
            // The bad column under a field or filter name of its own, which
            // no generated name can be (it has a capital letter).
            let mut spec = spec_of(&columns, &filter_columns, 0, Direction::Asc);
            if in_a_filter {
                let mut filters = spec.filters.to_vec();
                filters.push(FilterKey::ids("Bad", bad));
                spec.filters = Vec::leak(filters);
            } else {
                let mut sort_keys = spec.sort_keys.to_vec();
                sort_keys.push(SortKey::text("Bad", bad));
                spec.sort_keys = Vec::leak(sort_keys);
            }
            let problems = spec.problems();
            let named = format!("column {bad:?} is not a lower-case snake_case identifier");
            prop_assert!(
                problems.iter().any(|problem| problem.contains(&named)),
                "{:?}",
                problems
            );
            // That is the spec's only defect.
            prop_assert_eq!(problems.len(), 1, "{:?}", problems);
        }

        #[test]
        fn the_spec_finds_exactly_its_listed_names(name in listed_or_any_name()) {
            // By the request's name, compared exactly and case-sensitively:
            // a name in another case or a column's name finds nothing.
            let sort_key = PROBE.sort_key(&name);
            prop_assert_eq!(
                sort_key,
                PROBE.sort_keys.iter().copied().find(|key| key.field == name)
            );
            if let Some(key) = sort_key {
                prop_assert_eq!(key.field, name.as_str());
            }
            let filter = PROBE.filter(&name);
            prop_assert_eq!(
                filter,
                PROBE.filters.iter().copied().find(|key| key.param == name)
            );
            if let Some(key) = filter {
                prop_assert_eq!(key.param, name.as_str());
            }
        }

        #[test]
        fn an_unknown_filter_names_the_parameter_as_sent(name in "\\PC{0,24}") {
            let error = ListQueryError::UnknownFilter(name.clone());
            prop_assert_eq!(error.parameter(), name.as_str());
        }

        #[test]
        fn every_refusal_names_a_parameter_the_query_carries(raw in refused_or_any_query()) {
            // The envelope's `field` always points at something the client
            // sent: a check never refuses a parameter that is absent.
            if let Err(error) = probe(&raw) {
                let sent: Vec<String> = form_urlencoded::parse(raw.as_bytes())
                    .map(|(name, _)| name.into_owned())
                    .collect();
                prop_assert!(
                    sent.iter().any(|name| name == error.parameter()),
                    "{:?} in {:?}",
                    error,
                    sent
                );
            }
        }

        #[test]
        fn a_fixed_list_refuses_everything_but_bare_separators(raw in "&{0,3}|\\PC{0,24}") {
            prop_assert_eq!(
                refuse_parameters(Some(&raw)).is_ok(),
                raw.chars().all(|character| character == '&')
            );
        }

        #[test]
        fn the_one_parameter_reads_back_whatever_its_value(value in "\\PC{0,24}") {
            let raw = form_urlencoded::Serializer::new(String::new())
                .append_pair("path", &value)
                .finish();
            prop_assert_eq!(only_parameter(Some(&raw), "path"), Ok(Some(value)));
        }

        #[test]
        fn subsets_of_ids_read_back_sorted_and_once(
            ids in subsequence((1..=40i64).collect::<Vec<_>>(), 1..=40),
            repeats in 1usize..3,
        ) {
            let raw: Vec<String> = ids
                .iter()
                .rev()
                .cycle()
                .take(ids.len() * repeats)
                .map(|id| format!("id={id}"))
                .collect();
            let query = probe(&raw.join("&")).expect("accepted");
            prop_assert_eq!(
                &query.filters[0].value,
                &FilterValue::Ids(ids.iter().copied().collect())
            );
        }
    }
}
