//! The pure rules of authors, „szerzők” (parity AUT-01; ADR 0009, ADR 0020).
//!
//! So far the list contract of `GET /api/admin/authors` ([`LIST`]): the
//! fields a list of authors may be sorted on and the filters it takes. The
//! fields of an author save and the revision snapshot come with the author
//! writes.

use super::list_query::{Direction, FilterKey, ListSpec, SortKey};

/// What the admin list of authors accepts (the shared list contract of
/// `super::list_query`).
///
/// - Sort fields: `name`, `description` and `image`, the three stored columns
///   the list shows (AUT-01, SHR-03), text in the Hungarian alphabet
///   (ADR 0020 §4), and `id`, which ra-core sorts on when a screen sets no
///   sort of its own. Authors without a description or an image come last in
///   an ascending sort on it and first in a descending one, PostgreSQL's
///   order for NULL. A sort on the image goes by its stored file name, which
///   is random, so its use is to bring the authors without one together.
/// - Default order: by name, A to Zs (AUT-01, "ordered by name"; ADR 0020
///   §4), then by id descending (SHR-03).
/// - Filters: `id`, the author a post form refers to, read through ra-core's
///   `getMany` for the author picker; and the search box, `q`, over the name
///   and the description (AUT-01, "search by name and description"; SHR-04).
///
/// The field names are those of the author DTO
/// (`dtos::admin::authors::AuthorResponse`), because ra-core sorts on a
/// record's fields, and each is also the column's name.
pub const LIST: ListSpec = ListSpec {
    sort_keys: &[
        SortKey::text("name", "name"),
        SortKey::text("description", "description"),
        SortKey::text("image", "image"),
        SortKey::plain("id", "id"),
    ],
    default_sort: "name",
    default_direction: Direction::Asc,
    filters: &[
        FilterKey::ids("id", "id"),
        FilterKey::search(&["name", "description"]),
    ],
};

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::domain::list_query::{Collation, ListQueryError, OrderTerm, TIE_BREAK, parse};

    #[test]
    fn the_author_list_meets_the_list_contract() {
        assert_eq!(LIST.problems(), Vec::<String>::new());
    }

    #[test]
    fn authors_are_listed_by_name_in_the_hungarian_alphabet_then_by_id_descending() {
        let query = parse(&LIST, None).expect("the default");
        assert_eq!((query.page, query.per_page), (1, 25));
        assert_eq!(
            query.order(),
            [
                OrderTerm {
                    column: "name",
                    collation: Collation::Hungarian,
                    direction: Direction::Asc,
                },
                TIE_BREAK,
            ]
        );
    }

    #[test]
    fn the_shown_columns_and_the_id_are_the_sortable_fields() {
        for (field, collation) in [
            ("name", Collation::Hungarian),
            ("description", Collation::Hungarian),
            ("image", Collation::Hungarian),
            ("id", Collation::Default),
        ] {
            let query = parse(&LIST, Some(&format!("sort={field}&order=DESC"))).expect(field);
            assert_eq!(query.sort.column, field);
            assert_eq!(query.sort.collation, collation);
            assert_eq!(query.direction, Direction::Desc);
        }
        for field in ["created_at", "deleted_at", "Name"] {
            assert_eq!(
                parse(&LIST, Some(&format!("sort={field}"))),
                Err(ListQueryError::Sort),
                "{field}"
            );
        }
    }

    #[test]
    fn the_picker_reads_authors_by_id_and_the_search_box_by_name_and_description() {
        let query = parse(&LIST, Some("id=4&id=2")).expect("the picker's getMany");
        assert_eq!(query.filters.len(), 1);
        assert_eq!(query.filters[0].key.kind.columns(), ["id"]);
        let searched = parse(&LIST, Some("q=szakkor")).expect("the search box");
        assert_eq!(searched.filters.len(), 1);
        assert_eq!(
            searched.filters[0].key.kind.columns(),
            ["name", "description"]
        );
        // The trash filter comes with the trash (ADR 0011 §8).
        for param in ["name", "description", "deleted"] {
            assert_eq!(
                parse(&LIST, Some(&format!("{param}=x"))),
                Err(ListQueryError::UnknownFilter(param.to_owned())),
                "{param}"
            );
        }
    }

    proptest! {
        #[test]
        fn every_sort_of_the_author_list_ends_on_the_id(
            field in proptest::sample::select(vec!["name", "description", "image", "id"]),
            descending in any::<bool>(),
        ) {
            let order = if descending { "DESC" } else { "ASC" };
            let query = parse(&LIST, Some(&format!("sort={field}&order={order}")))
                .expect("accepted");
            prop_assert_eq!(query.order().last().map(|term| term.column), Some("id"));
        }
    }
}
