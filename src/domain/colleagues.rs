//! The pure rules of the colleagues, „munkatársak”, the school's staff
//! directory (parity COL-01, COL-06; ADR 0009, ADR 0020).
//!
//! So far the name order ([`NAME_ORDER_PREFIX`]), the five categories that
//! the public page groups the colleagues under ([`ColleagueCategory`]), and
//! the list contract of `GET /api/admin/colleagues` ([`LIST`]). The fields
//! of a colleague save and the revision snapshot come with the colleague
//! writes.
//!
//! The name order is the one rule that the colleagues add to the shared
//! list contract: backend2 sorted them in the Hungarian alphabet after it
//! removed a leading `Dr. `, so that the doctors stand among the other
//! names, and ADR 0020 §4 keeps that rule for the public list and for the
//! admin's. Only the exact, case-sensitive prefix is removed, once: a
//! `dr. ` stays, as in backend2. Both lists take the prefix from one
//! constant, [`NAME_ORDER_PREFIX`].

use super::list_query::{Direction, FilterKey, ListSpec, SortKey};

/// The prefix that the name order leaves out of a colleague's name before it
/// compares it, exactly as written: `Dr. ` with its capital D, its dot and
/// one space (ADR 0020 §4; research: SYNTHESIS §2.7). The one constant of
/// the rule, for the admin list ([`LIST`]) and the public one.
pub const NAME_ORDER_PREFIX: &str = "Dr. ";

/// The heading of the public „Munkatársak” page that a colleague is listed
/// under, the values of the `category` column (data-migration.md §6.5).
///
/// The column stores backend1's codes, 0 to 4 ([`ColleagueCategory::code`]),
/// which the table's CHECK (`colleagues_category_known`) keeps to that range
/// (ADR 0009, "Column types": a `smallint` with a CHECK, mapped to a Rust
/// enum). The order of the variants is the order of the codes, which is the
/// order of the headings on the public page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ColleagueCategory {
    /// Code 0, „Vezetőség”: the school's management.
    Management,
    /// Code 1, „Tanárok”: the teachers.
    Teachers,
    /// Code 2, „Óraadók”: the teachers who give a few lessons a week only.
    Lecturers,
    /// Code 3, „Nevelő, oktató munkát közvetlenül segítők”: the staff who
    /// support the teaching directly.
    Administration,
    /// Code 4, „Karbantartók, portások, takarítók”: maintenance, porters and
    /// cleaners.
    Maintenance,
}

impl ColleagueCategory {
    /// Every category, in the order of their codes.
    pub const ALL: [Self; 5] = [
        Self::Management,
        Self::Teachers,
        Self::Lecturers,
        Self::Administration,
        Self::Maintenance,
    ];

    /// The category's code, as the `category` column stores it and as
    /// backend1 and backend2 numbered it.
    #[must_use]
    pub const fn code(self) -> i16 {
        match self {
            Self::Management => 0,
            Self::Teachers => 1,
            Self::Lecturers => 2,
            Self::Administration => 3,
            Self::Maintenance => 4,
        }
    }

    /// The category of a stored code ([`ColleagueCategory::code`]).
    ///
    /// - `code`: a stored `category`.
    ///
    /// `None` for any other number, which the table's CHECK
    /// (`colleagues_category_known`) keeps out of the column.
    #[must_use]
    pub fn from_code(code: i16) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|category| category.code() == code)
    }
}

/// What the admin list of colleagues accepts (the shared list contract of
/// `super::list_query`).
///
/// - Sort fields: `name`, in the Hungarian alphabet without a leading
///   [`NAME_ORDER_PREFIX`] (ADR 0020 §4), so `Dr. Kovács Anna` sorts among
///   the K names; `jobs` and `image`, the other text columns the list shows,
///   in the Hungarian alphabet; `category`, by its code, the order of the
///   public page's headings; and `id`, which ra-core sorts on when a screen
///   sets no sort of its own. Colleagues without jobs or an image come last
///   in an ascending sort on it and first in a descending one, PostgreSQL's
///   order for NULL. A sort on the image goes by its stored file name, so
///   its use is to bring the colleagues without one together.
/// - Default order: by name, A to Zs, then by id descending (SHR-03). Two
///   colleagues whose names are equal once the prefix is left out therefore
///   come in the opposite order to the public list, which breaks ties by id
///   ascending, as the maintainer accepted (ADR 0020 §4; research: DECISIONS
///   R37 (D157)).
/// - Filters: `id`, for ra-core's `getMany`; and the search box, `q`, over
///   the name and the jobs, the columns backend1's search box covered
///   (ADR 0020 §3, parity COL-01; SHR-04). A search for `Dr` finds the
///   doctors: the search reads the name as stored, prefix included.
///
/// The field names are those of the colleague DTO
/// (`dtos::admin::colleagues::ColleagueResponse`), because ra-core sorts on
/// a record's fields, and each is also the column's name.
pub const LIST: ListSpec = ListSpec {
    sort_keys: &[
        SortKey::text_without_prefix("name", "name", NAME_ORDER_PREFIX),
        SortKey::text("jobs", "jobs"),
        SortKey::text("image", "image"),
        SortKey::plain("category", "category"),
        SortKey::plain("id", "id"),
    ],
    default_sort: "name",
    default_direction: Direction::Asc,
    filters: &[
        FilterKey::ids("id", "id"),
        FilterKey::search(&["name", "jobs"]),
    ],
};

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::domain::list_query::{Collation, ListQueryError, OrderTerm, TIE_BREAK, parse};

    #[test]
    fn the_name_order_leaves_out_the_exact_dr_prefix_of_adr_0020() {
        assert_eq!(NAME_ORDER_PREFIX, "Dr. ");
        let name = Collation::HungarianWithoutPrefix(NAME_ORDER_PREFIX);
        assert_eq!(name.sort_text("Dr. Kovács Anna"), "Kovács Anna");
        assert_eq!(name.sort_text("dr. Kovács Anna"), "dr. Kovács Anna");
    }

    #[test]
    fn the_categories_are_backend1_s_codes_in_the_order_of_the_headings() {
        assert_eq!(
            ColleagueCategory::ALL.map(ColleagueCategory::code),
            [0, 1, 2, 3, 4]
        );
        for category in ColleagueCategory::ALL {
            assert_eq!(
                ColleagueCategory::from_code(category.code()),
                Some(category)
            );
        }
        assert!(ColleagueCategory::ALL.is_sorted());
        for code in [-1, 5, 255, i16::MIN, i16::MAX] {
            assert_eq!(ColleagueCategory::from_code(code), None, "{code}");
        }
    }

    #[test]
    fn the_colleague_list_meets_the_list_contract() {
        assert_eq!(LIST.problems(), Vec::<String>::new());
    }

    #[test]
    fn colleagues_are_listed_by_name_without_dr_then_by_id_descending() {
        let query = parse(&LIST, None).expect("the default");
        assert_eq!((query.page, query.per_page), (1, 25));
        assert_eq!(
            query.order(),
            [
                OrderTerm {
                    column: "name",
                    collation: Collation::HungarianWithoutPrefix("Dr. "),
                    direction: Direction::Asc,
                },
                TIE_BREAK,
            ]
        );
    }

    #[test]
    fn the_shown_columns_and_the_id_are_the_sortable_fields() {
        for (field, collation) in [
            ("name", Collation::HungarianWithoutPrefix(NAME_ORDER_PREFIX)),
            ("jobs", Collation::Hungarian),
            ("image", Collation::Hungarian),
            ("category", Collation::Default),
            ("id", Collation::Default),
        ] {
            let query = parse(&LIST, Some(&format!("sort={field}&order=DESC"))).expect(field);
            assert_eq!(query.sort.column, field);
            assert_eq!(query.sort.collation, collation);
            assert_eq!(query.direction, Direction::Desc);
        }
        // The columns that the list does not show, and the audit columns.
        for field in ["subjects", "roles", "awards", "created_at", "Name"] {
            assert_eq!(
                parse(&LIST, Some(&format!("sort={field}"))),
                Err(ListQueryError::Sort),
                "{field}"
            );
        }
    }

    #[test]
    fn the_list_reads_colleagues_by_id_and_searches_the_name_and_the_jobs() {
        let query = parse(&LIST, Some("id=4&id=2")).expect("getMany");
        assert_eq!(query.filters.len(), 1);
        assert_eq!(query.filters[0].key.kind.columns(), ["id"]);
        let searched = parse(&LIST, Some("q=igazgato")).expect("the search box");
        assert_eq!(searched.filters.len(), 1);
        assert_eq!(searched.filters[0].key.kind.columns(), ["name", "jobs"]);
        // The trash filter comes with the trash (ADR 0011 §8), and the list
        // has no category filter: the public page groups by it, the admin
        // sorts by it.
        for param in ["name", "category", "trashed"] {
            assert_eq!(
                parse(&LIST, Some(&format!("{param}=x"))),
                Err(ListQueryError::UnknownFilter(param.to_owned())),
                "{param}"
            );
        }
    }

    proptest! {
        #[test]
        fn every_sort_of_the_colleague_list_ends_on_the_id(
            field in proptest::sample::select(vec!["name", "jobs", "image", "category", "id"]),
            descending in any::<bool>(),
        ) {
            let order = if descending { "DESC" } else { "ASC" };
            let query = parse(&LIST, Some(&format!("sort={field}&order={order}")))
                .expect("accepted");
            prop_assert_eq!(query.order().last().map(|term| term.column), Some("id"));
        }

        #[test]
        fn a_code_is_a_category_exactly_when_it_is_0_to_4(code in any::<i16>()) {
            let category = ColleagueCategory::from_code(code);
            prop_assert_eq!(category.is_some(), (0..=4).contains(&code));
            if let Some(category) = category {
                prop_assert_eq!(category.code(), code);
            }
        }
    }
}
