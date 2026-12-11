//! The pure rules of the school calendar's events, „események” (parity
//! EVT-01; ADR 0009, ADR 0010, ADR 0020).
//!
//! So far the list contract of `GET /api/admin/events` ([`LIST`]): the
//! fields a list of events may be sorted on and the filters it takes. The
//! fields of an event save (the title and colour limits, the end not before
//! the start of EVT-02) and the revision snapshot come with the event
//! writes.
//!
//! An event's start and end are stored as instants and go on the wire as
//! Europe/Budapest wall times (ADR 0010; `dtos::shared::EventWallTime`).
//! The list sorts them by the stored instant, never by the wall time: in the
//! repeated autumn hour the two orders differ (02:45 summer time comes before
//! 02:15 winter time), and only the instant is the order in which the events
//! happen.

use super::list_query::{Direction, FilterKey, ListSpec, SortKey};

/// What the admin list of events accepts (the shared list contract of
/// `super::list_query`).
///
/// - Sort fields: `title` and `description`, text in the Hungarian alphabet
///   (ADR 0020 §4); `starts_at` and `ends_at`, by the stored instant; and
///   `id`, which ra-core sorts on when a screen sets no sort of its own. A
///   list shows an event's title, description, start and end (EVT-01), so
///   each has a sortable header (SHR-03); the colour is not shown, so it is
///   not sortable. Events without a description come last in an ascending
///   sort on it and first in a descending one, PostgreSQL's order for NULL.
/// - Default order: by start, the latest first (EVT-01, "ordered by start,
///   descending"), then by id descending (SHR-03), so of two events that
///   start at the same instant the one created later comes first.
/// - Filters: `id`, for ra-core's `getMany`; and the search box, `q`, over
///   the title and the description, the text columns that the list shows
///   (EVT-01, "search"; ADR 0020 §3; SHR-04).
///
/// The field names are those of the event DTO
/// (`dtos::admin::events::EventResponse`), because ra-core sorts on a
/// record's fields, and each is also the column's name.
pub const LIST: ListSpec = ListSpec {
    sort_keys: &[
        SortKey::text("title", "title"),
        SortKey::text("description", "description"),
        SortKey::plain("starts_at", "starts_at"),
        SortKey::plain("ends_at", "ends_at"),
        SortKey::plain("id", "id"),
    ],
    default_sort: "starts_at",
    default_direction: Direction::Desc,
    filters: &[
        FilterKey::ids("id", "id"),
        FilterKey::search(&["title", "description"]),
    ],
};

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use proptest::prelude::*;

    use super::*;
    use crate::domain::list_query::{
        Collation, FilterValue, ListQueryError, OrderTerm, TIE_BREAK, parse,
    };

    /// Every field of [`LIST`] that a header may sort on.
    const SORTABLE: [&str; 5] = ["title", "description", "starts_at", "ends_at", "id"];

    #[test]
    fn the_event_list_meets_the_list_contract() {
        assert_eq!(LIST.problems(), Vec::<String>::new());
    }

    #[test]
    fn events_are_listed_by_start_latest_first_then_by_id_descending() {
        let query = parse(&LIST, None).expect("the default");
        assert_eq!((query.page, query.per_page), (1, 25));
        assert_eq!(
            query.order(),
            [
                OrderTerm {
                    column: "starts_at",
                    collation: Collation::Default,
                    direction: Direction::Desc,
                },
                TIE_BREAK,
            ]
        );
        // A header click on the start without a direction is ascending, as
        // ra-core never sends one: the tie-break stays descending (D157).
        let ascending = parse(&LIST, Some("sort=starts_at")).expect("by start");
        assert_eq!(ascending.direction, Direction::Asc);
        assert_eq!(ascending.order().last(), Some(&TIE_BREAK));
    }

    #[test]
    fn the_shown_columns_and_the_id_are_the_sortable_fields() {
        for (field, collation) in [
            ("title", Collation::Hungarian),
            ("description", Collation::Hungarian),
            ("starts_at", Collation::Default),
            ("ends_at", Collation::Default),
            ("id", Collation::Default),
        ] {
            let query = parse(&LIST, Some(&format!("sort={field}&order=ASC"))).expect(field);
            assert_eq!(query.sort.column, field);
            assert_eq!(query.sort.collation, collation);
            assert_eq!(query.direction, Direction::Asc);
        }
        // The colour is not shown, the audit columns neither, and ra-core's
        // camel case is not the DTO's name.
        for field in [
            "color",
            "created_at",
            "deleted_at",
            "startsAt",
            "start",
            "Title",
        ] {
            assert_eq!(
                parse(&LIST, Some(&format!("sort={field}"))),
                Err(ListQueryError::Sort),
                "{field}"
            );
        }
    }

    #[test]
    fn the_list_reads_events_by_id_and_searches_the_title_and_the_description() {
        let query = parse(&LIST, Some("id=4&id=2")).expect("getMany");
        assert_eq!(query.filters.len(), 1);
        assert_eq!(query.filters[0].key.kind.columns(), ["id"]);
        assert_eq!(
            query.filters[0].value,
            FilterValue::Ids(BTreeSet::from([2, 4]))
        );
        let searched = parse(&LIST, Some("q=tanevnyito")).expect("the search box");
        assert_eq!(searched.filters.len(), 1);
        assert_eq!(
            searched.filters[0].key.kind.columns(),
            ["title", "description"]
        );
        // The trash filter comes with the trash (ADR 0011 §8); the list has
        // no filter by colour or by month: the public calendar has the
        // months.
        for param in ["title", "color", "starts_at", "month", "trashed"] {
            assert_eq!(
                parse(&LIST, Some(&format!("{param}=x"))),
                Err(ListQueryError::UnknownFilter(param.to_owned())),
                "{param}"
            );
        }
    }

    proptest! {
        #[test]
        fn every_sort_of_the_event_list_ends_on_the_id_descending(
            field in proptest::sample::select(SORTABLE.to_vec()),
            descending in any::<bool>(),
        ) {
            let order = if descending { "DESC" } else { "ASC" };
            let query = parse(&LIST, Some(&format!("sort={field}&order={order}")))
                .expect("accepted");
            let terms = query.order();
            prop_assert_eq!(terms[0].column, field);
            prop_assert_eq!(
                terms[0].direction,
                if descending { Direction::Desc } else { Direction::Asc }
            );
            // A sort on the id needs no tie-break; every other one ends on
            // the id descending, whatever its own direction (SHR-03, D157).
            if field == "id" {
                prop_assert_eq!(terms.len(), 1);
            } else {
                prop_assert_eq!(terms.last(), Some(&TIE_BREAK));
            }
        }

        #[test]
        fn a_sort_on_any_other_field_is_refused(field in "[a-zA-Z_]{1,12}") {
            prop_assume!(!SORTABLE.contains(&field.as_str()));
            prop_assert_eq!(
                parse(&LIST, Some(&format!("sort={field}"))),
                Err(ListQueryError::Sort)
            );
        }
    }
}
