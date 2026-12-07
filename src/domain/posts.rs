//! The pure rules of posts, „bejegyzések” (parity POS-L01 to POS-L03;
//! ADR 0018 §1, ADR 0020).
//!
//! So far the list contract of `GET /api/admin/posts` ([`LIST`]): the fields
//! a list of posts may be sorted on and the filters it takes. The rules of a
//! post save and the revision snapshot come with the post writes.

use super::list_query::{Direction, FilterKey, ListSpec, SortKey};

/// What the admin list of posts accepts (the shared list contract of
/// `super::list_query`).
///
/// - Sort fields: the seven columns the list shows (POS-L01, SHR-03), text in
///   the Hungarian alphabet (ADR 0020 §4), and `id`, which ra-core sorts on
///   when a screen sets no sort of its own. Drafts without an author or an
///   image come last in an ascending sort on it, PostgreSQL's order for NULL.
///   A sort on the image goes by its stored file name, which is random, so
///   its use is to bring the drafts without one together.
/// - Default order: the latest date first, then the highest id (POS-L03,
///   SHR-03). A draft without a date counts as older than every dated post,
///   as in backend1, whose MySQL sorted NULL so: such drafts end the list
///   instead of heading it.
/// - Filters: `id`, for ra-core's `getMany`; the search box, `q`, over the
///   title and the author's name (POS-L01, SHR-04); and `published`, whose
///   `false` is the „Piszkozat” filter (POS-L02).
///
/// The field names are those of the post DTO
/// (`dtos::admin::posts::PostResponse`), because ra-core sorts on a record's
/// fields. The author's name is a column of `authors`, which
/// `models::posts` joins.
pub const LIST: ListSpec = ListSpec {
    sort_keys: &[
        SortKey::text("title", "title"),
        SortKey::text("color", "color"),
        SortKey::text("index_image", "index_image"),
        SortKey::text("author_name", "authors.name"),
        SortKey::plain("featured", "featured"),
        SortKey::null_smallest("date", "date"),
        SortKey::plain("published", "published"),
        SortKey::plain("id", "id"),
    ],
    default_sort: "date",
    default_direction: Direction::Desc,
    filters: &[
        FilterKey::ids("id", "id"),
        FilterKey::search(&["title", "authors.name"]),
        FilterKey::flag("published", "published"),
    ],
};

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::domain::list_query::{
        Collation, FilterError, FilterValue, ListQueryError, OrderTerm, TIE_BREAK, parse,
    };

    #[test]
    fn the_post_list_meets_the_list_contract() {
        assert_eq!(LIST.problems(), Vec::<String>::new());
    }

    #[test]
    fn posts_are_listed_by_date_then_by_id_both_descending() {
        let query = parse(&LIST, None).expect("the default");
        assert_eq!((query.page, query.per_page), (1, 25));
        assert_eq!(
            query.order(),
            [
                OrderTerm {
                    column: "date",
                    collation: Collation::NullSmallest,
                    direction: Direction::Desc,
                },
                TIE_BREAK,
            ]
        );
    }

    #[test]
    fn the_shown_columns_and_the_id_are_the_sortable_fields() {
        for (field, column, collation) in [
            ("title", "title", Collation::Hungarian),
            ("color", "color", Collation::Hungarian),
            ("index_image", "index_image", Collation::Hungarian),
            ("author_name", "authors.name", Collation::Hungarian),
            ("featured", "featured", Collation::Default),
            ("date", "date", Collation::NullSmallest),
            ("published", "published", Collation::Default),
            ("id", "id", Collation::Default),
        ] {
            let query = parse(&LIST, Some(&format!("sort={field}"))).expect(field);
            assert_eq!(
                (query.sort.column, query.sort.collation),
                (column, collation)
            );
        }
        for field in ["content", "preview_token", "authors.name", "Title"] {
            assert_eq!(
                parse(&LIST, Some(&format!("sort={field}"))),
                Err(ListQueryError::Sort),
                "{field}"
            );
        }
    }

    #[test]
    fn the_filters_are_the_ids_the_search_box_and_the_state() {
        let searched = parse(&LIST, Some("q=szakkor")).expect("the search box");
        assert_eq!(
            searched.filters[0].key.kind.columns(),
            ["title", "authors.name"]
        );
        let drafts = parse(&LIST, Some("published=false")).expect("the draft filter");
        assert_eq!(drafts.filters.len(), 1);
        assert_eq!(drafts.filters[0].key.kind.columns(), ["published"]);
        assert_eq!(drafts.filters[0].value, FilterValue::Flag(false));
        assert_eq!(
            parse(&LIST, Some("published=draft")),
            Err(ListQueryError::Filter("published", FilterError::Flag))
        );
        // The trash filter comes with the trash (ADR 0011 §8).
        for param in ["draft", "title", "deleted"] {
            assert_eq!(
                parse(&LIST, Some(&format!("{param}=true"))),
                Err(ListQueryError::UnknownFilter(param.to_owned())),
                "{param}"
            );
        }
    }

    proptest! {
        #[test]
        fn every_sort_of_the_post_list_ends_on_the_id(
            key in proptest::sample::select(LIST.sort_keys.to_vec()),
            direction in proptest::sample::select(Direction::ALL.to_vec()),
        ) {
            let query = parse(&LIST, Some(&format!("sort={}&order={direction}", key.field)))
                .expect("accepted");
            prop_assert_eq!(query.order().last().map(|term| term.column), Some("id"));
        }
    }
}
