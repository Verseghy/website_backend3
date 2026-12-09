//! The pure parts of the global trash, the „Lomtár” screen across all types
//! (parity NEW-05; ADR 0011 §6, §8), and of the resources' bulk steps
//! (ADR 0056): what the global trash's list accepts, how many records one
//! bulk step takes, and how a refused step names the rows in its way
//! ([`Dependents`]).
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

/// How many of the rows in the way of a trash step its refusal names. An
/// author can have hundreds of posts, and the admin shows the refusal in a
/// notice, so it gets the first few names and the number of all. ADR 0011
/// §3 and §6 have the refusal name the rows and set no limit; the
/// maintainer confirmed the number of all with five names ("Yes, the number
/// and five titles", research: DECISIONS R49 (D212)), and the editor finds
/// the rest in the list.
pub const MAX_NAMED_DEPENDENTS: u64 = 5;

/// The rows that keep a record from being deleted or purged, which the
/// refusal names (ADR 0011 §3, §6): an author's posts, for example.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependents {
    /// How many rows there are, the unnamed ones included.
    pub total: i64,
    /// The names of the first ones, at most [`MAX_NAMED_DEPENDENTS`].
    pub names: Vec<String>,
}

impl Dependents {
    /// The names as the placeholder of a Hungarian message shows them:
    /// `„Első hír”, „Második hír”`, with `, …` at the end when there are more
    /// rows than names.
    ///
    /// Joined here and not in the admin's `hu.ts`, because an envelope's
    /// `params` are strings and numbers, never a list (ADR 0021 §4). A name
    /// stays as it is stored, quotation marks included, as in every other
    /// notice: the editor searches for it, and the search tells „ from ».
    #[must_use]
    pub fn named(&self) -> String {
        let mut parts: Vec<String> = self.names.iter().map(|name| format!("„{name}”")).collect();
        if usize::try_from(self.total).is_ok_and(|total| total > self.names.len()) {
            parts.push("…".to_owned());
        }
        parts.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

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

    #[test]
    fn a_refusal_names_the_first_rows_and_says_when_there_are_more() {
        for (total, names, expected) in [
            (1, vec!["Őszi hír"], "„Őszi hír”"),
            (2, vec!["Őszi hír", "Téli hír"], "„Őszi hír”, „Téli hír”"),
            (3, vec!["Őszi hír", "Téli hír"], "„Őszi hír”, „Téli hír”, …"),
        ] {
            let names = names.into_iter().map(str::to_owned).collect();
            assert_eq!(Dependents { total, names }.named(), expected);
        }
    }

    proptest! {
        #[test]
        fn every_name_is_shown_in_its_order_and_the_rest_only_as_dots(
            names in proptest::collection::vec("[^„”]{0,20}", 1..=5),
            more in 0_i64..1000,
        ) {
            let total = i64::try_from(names.len()).expect("a few") + more;
            let shown = Dependents { total, names: names.clone() }.named();
            let quoted: Vec<&str> = shown
                .split('„')
                .skip(1)
                .filter_map(|part| part.split_once('”').map(|(name, _)| name))
                .collect();
            prop_assert_eq!(quoted, names);
            prop_assert_eq!(shown.ends_with("”, …"), more > 0);
        }
    }
}
