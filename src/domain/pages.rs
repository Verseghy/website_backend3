//! The pure rules of the information pages, „oldalak” (parity PAGE-01;
//! ADR 0018 §2, ADR 0020).
//!
//! So far the list contract of `GET /api/admin/pages` ([`LIST`]): the fields
//! a list of pages may be sorted on and the filters it takes. The slug that a
//! title gives is `super::slug`'s. The rules of a page save and the revision
//! snapshot come with the page writes.

use super::list_query::{Direction, FilterKey, ListSpec, SortKey};

/// What the admin list of pages accepts (the shared list contract of
/// `super::list_query`).
///
/// - Sort fields: the four columns the list shows (ADR 0018 §2.5, SHR-03),
///   text in the Hungarian alphabet (ADR 0020 §4), and `id`.
/// - Default order: the newest page first, by id, as backend1 listed them
///   (SHR-03).
/// - Filters: `id`, for ra-core's `getMany`; the search box, `q`, over the
///   title, the internal note and the slug (ADR 0020 §3, SHR-04); and
///   `published`, the state, whose `false` lists the hidden pages. „Nincs
///   menüpontja” comes with the menu items.
///
/// The field names are those of the page DTO
/// (`dtos::admin::pages::PageResponse`), because ra-core sorts on a record's
/// fields.
pub const LIST: ListSpec = ListSpec {
    sort_keys: &[
        SortKey::text("title", "title"),
        SortKey::text("slug", "slug"),
        SortKey::plain("published", "published"),
        SortKey::plain("updated_at", "updated_at"),
        SortKey::plain("id", "id"),
    ],
    default_sort: "id",
    default_direction: Direction::Desc,
    filters: &[
        FilterKey::ids("id", "id"),
        FilterKey::search(&["title", "internal_note", "slug"]),
        FilterKey::flag("published", "published"),
    ],
};

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::domain::list_query::{
        Collation, FilterError, FilterValue, ListQueryError, OrderTerm, parse,
    };

    #[test]
    fn the_page_list_meets_the_list_contract() {
        assert_eq!(LIST.problems(), Vec::<String>::new());
    }

    #[test]
    fn pages_are_listed_by_id_the_newest_first() {
        let query = parse(&LIST, None).expect("the default");
        assert_eq!((query.page, query.per_page), (1, 25));
        assert_eq!(
            query.order(),
            [OrderTerm {
                column: "id",
                collation: Collation::Default,
                direction: Direction::Desc,
            }]
        );
    }

    #[test]
    fn the_shown_columns_and_the_id_are_the_sortable_fields() {
        for (field, collation) in [
            ("title", Collation::Hungarian),
            ("slug", Collation::Hungarian),
            ("published", Collation::Default),
            ("updated_at", Collation::Default),
            ("id", Collation::Default),
        ] {
            let query = parse(&LIST, Some(&format!("sort={field}"))).expect(field);
            assert_eq!(
                (query.sort.column, query.sort.collation),
                (field, collation)
            );
        }
        for field in ["content", "internal_note", "created_at", "Title"] {
            assert_eq!(
                parse(&LIST, Some(&format!("sort={field}"))),
                Err(ListQueryError::Sort),
                "{field}"
            );
        }
    }

    #[test]
    fn the_filters_are_the_ids_the_search_box_and_the_state() {
        let searched = parse(&LIST, Some("q=menza")).expect("the search box");
        assert_eq!(
            searched.filters[0].key.kind.columns(),
            ["title", "internal_note", "slug"]
        );
        let hidden = parse(&LIST, Some("published=false")).expect("the state filter");
        assert_eq!(hidden.filters.len(), 1);
        assert_eq!(hidden.filters[0].key.kind.columns(), ["published"]);
        assert_eq!(hidden.filters[0].value, FilterValue::Flag(false));
        assert_eq!(
            parse(&LIST, Some("published=hidden")),
            Err(ListQueryError::Filter("published", FilterError::Flag))
        );
        // The trash filter comes with the trash (ADR 0011 §8).
        for param in ["hidden", "slug", "deleted"] {
            assert_eq!(
                parse(&LIST, Some(&format!("{param}=true"))),
                Err(ListQueryError::UnknownFilter(param.to_owned())),
                "{param}"
            );
        }
    }

    proptest! {
        #[test]
        fn every_sort_of_the_page_list_ends_on_the_id(
            key in proptest::sample::select(LIST.sort_keys.to_vec()),
            direction in proptest::sample::select(Direction::ALL.to_vec()),
        ) {
            let query = parse(&LIST, Some(&format!("sort={}&order={direction}", key.field)))
                .expect("accepted");
            prop_assert_eq!(query.order().last().map(|term| term.column), Some("id"));
        }
    }
}
