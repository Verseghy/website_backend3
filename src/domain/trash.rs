//! The pure parts of the global trash, the „Lomtár” screen across all types
//! (parity NEW-05; ADR 0011 §6, §8), and of the resources' bulk steps
//! (ADR 0056): what the global trash's list accepts, and how many records one
//! bulk step takes.
//!
//! The rows come from `models::global_trash`, and the routes and the
//! registry that each resource with a trash joins are in
//! `controllers::admin::trash`.

use super::list_query::{Direction, FilterKey, ListSpec, SortKey};

/// What the global trash accepts (the shared admin list contract,
/// [`super::list_query`]): paging, the latest deletion first by default, and
/// the filters by type and id with which the activity log links a trashed
/// record's entry. An id names a record only together with its type. `id` is
/// a sort key because the contract asks every spec for it.
///
/// The columns are those that every type's rows have in
/// `models::global_trash`.
pub const LIST: ListSpec = ListSpec {
    sort_keys: &[
        SortKey::plain("deleted_at", "deleted_at"),
        SortKey::plain("id", "id"),
    ],
    default_sort: "deleted_at",
    default_direction: Direction::Desc,
    filters: &[
        FilterKey::type_name("resource", "resource"),
        FilterKey::ids("id", "id"),
    ],
};

/// The most records that one bulk delete, restore or purge takes: the largest
/// page of a list, since a screen acts on the selected rows of one page.
pub const MAX_STEP_RECORDS: usize = 100;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::list_query::{PAGE_SIZES, parse};

    #[test]
    fn the_spec_keeps_the_contract_and_starts_with_the_latest_deletion() {
        assert_eq!(LIST.problems(), Vec::<String>::new());
        let query = parse(&LIST, None).expect("the default request");
        let order: Vec<_> = query
            .order()
            .iter()
            .map(|term| (term.column, term.direction))
            .collect();
        assert_eq!(
            order,
            [("deleted_at", Direction::Desc), ("id", Direction::Desc)]
        );
    }

    #[test]
    fn a_bulk_step_takes_the_largest_page() {
        let largest = PAGE_SIZES.into_iter().map(usize::from).max();
        assert_eq!(largest, Some(MAX_STEP_RECORDS));
    }
}
