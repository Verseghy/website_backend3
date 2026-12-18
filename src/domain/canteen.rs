//! The pure rules of the canteen's days, „menzanapok” (parity CAN-01,
//! CAN-02; ADR 0009, ADR 0010, ADR 0018 §4, ADR 0020, ADR 0021 §6).
//!
//! So far the list of `GET /api/admin/canteen-days`:
//!
//! - its contract ([`LIST`]): the fields a list of canteen days may be
//!   sorted on and the filters it takes. The days come by date, the latest
//!   first (CAN-01), then by id descending (SHR-03).
//! - the dishes of each listed day ([`listed_dishes`]), labelled and ordered
//!   by course, „fogás”, as the list shows them (ADR 0018 §4.6; CAN-01: "The
//!   list groups dishes by course"): soup, main dish, dessert, and within one
//!   course in the order of the day's slots, as the public week orders them
//!   (ADR 0018 §4.1: by course, then position).
//!
//! A day is stored as the instant of its Europe/Budapest midnight (ADR 0010
//! point 2) and goes on the wire as the calendar day `YYYY-MM-DD`
//! (`dtos::shared::CalendarDate`); the list sorts by the stored instant,
//! which for midnights is the order of the days. The rules of a save (the
//! date required and taken by one live day only, 2 or 3 dishes, CAN-02), the
//! revision snapshot with its `dish_ids` (ADR 0011 §4) and the ISO-week
//! arithmetic of the week editor (ADR 0018 §4.7) come with their own slices.

use super::{
    dishes::DishCourse,
    list_query::{Direction, FilterKey, ListSpec, SortKey},
};

/// What the admin list of canteen days accepts (the shared list contract of
/// `super::list_query`).
///
/// - Sort fields: `date`, by the stored midnight, which orders the days as
///   the calendar does; and `id`, which ra-core sorts on when a screen sets
///   no sort of its own. The list shows a day's date, its weekday and its
///   dishes (ADR 0018 §4.6), but only the date is a stored column of the
///   day (SHR-03: "Header sorting on stored columns"): the weekday follows
///   from the date, and the dishes are another table's rows, which backend1
///   did not sort either.
/// - Default order: by date, the latest first (CAN-01, "ordered by date,
///   descending"), then by id descending (SHR-03). No two live days share a
///   date (the index `canteen_days_live_date`), so the tie-break decides only
///   between trashed days, once the trash lists them.
/// - Filters: `id`, for ra-core's `getMany`. No search: a canteen day has
///   no text column (SHR-04 searches "the entity's text columns"; recipe 11
///   step 1 of the project skill), and backend1's search box matched only
///   the text of the date (research: SYNTHESIS §2.15).
///
/// The field names are those of the canteen day DTO
/// (`dtos::admin::canteen_days::CanteenDayResponse`), because ra-core sorts
/// on a record's fields, and each is also the column's name.
pub const LIST: ListSpec = ListSpec {
    sort_keys: &[SortKey::plain("date", "date"), SortKey::plain("id", "id")],
    default_sort: "date",
    default_direction: Direction::Desc,
    filters: &[FilterKey::ids("id", "id")],
};

/// One dish of a canteen day, as the list shows it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DayDish {
    /// The dish's id.
    pub id: i64,
    /// The dish's name, as stored.
    pub name: String,
    /// The dish's course.
    pub course: DishCourse,
}

/// Why the stored dishes of a day cannot be listed: a defect in the stored
/// data or in the query that read them, never the client's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoredDishesError {
    /// The day's ids, names and courses were read as lists of different
    /// lengths: the three lists of one day's dishes always have one entry
    /// per dish.
    LengthMismatch {
        /// How many ids were read.
        ids: usize,
        /// How many names were read.
        names: usize,
        /// How many course codes were read.
        courses: usize,
    },
    /// A dish's stored course is none of the three codes, which the CHECK
    /// `dishes_course_known` keeps out of the column.
    UnknownCourse {
        /// The dish's id.
        dish_id: i64,
        /// The stored code.
        code: i16,
    },
}

impl core::fmt::Display for StoredDishesError {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::LengthMismatch {
                ids,
                names,
                courses,
            } => write!(
                formatter,
                "the dishes of a day were read as {ids} ids, {names} names and {courses} courses"
            ),
            Self::UnknownCourse { dish_id, code } => {
                write!(formatter, "dish {dish_id} has the unknown course {code}")
            }
        }
    }
}

impl core::error::Error for StoredDishesError {}

/// The dishes of one canteen day as the list shows them: by course (soup,
/// main dish, dessert), and within one course in the order of the day's
/// slots.
///
/// - `ids`: the ids of the day's dishes, in the order of the day's slots
///   (`canteen_day_dishes.position`, ADR 0018 §4.1).
/// - `names`: their names, in the same order.
/// - `course_codes`: their stored courses (`dishes.course`, 0 to 2), in the
///   same order.
///
/// Two dishes of one course keep their slot order (ADR 0018 §4.1: "two
/// dishes of the same course on one day are allowed"), because the sort is
/// stable. Every dish of the day is listed, whether or not it is in the
/// trash: the day stores it. The dish trash, which comes with its own slice,
/// will refuse to trash a dish that a live day uses (ADR 0011 §3).
///
/// # Errors
///
/// [`StoredDishesError::LengthMismatch`] when the three lists differ in
/// length, and [`StoredDishesError::UnknownCourse`] for a course code that
/// is none of the three, naming the first such dish in slot order.
pub fn listed_dishes(
    ids: Vec<i64>,
    names: Vec<String>,
    course_codes: Vec<i16>,
) -> Result<Vec<DayDish>, StoredDishesError> {
    if ids.len() != names.len() || ids.len() != course_codes.len() {
        return Err(StoredDishesError::LengthMismatch {
            ids: ids.len(),
            names: names.len(),
            courses: course_codes.len(),
        });
    }
    let mut dishes = ids
        .into_iter()
        .zip(names)
        .zip(course_codes)
        .map(|((id, name), code)| {
            DishCourse::from_code(code)
                .map(|course| DayDish { id, name, course })
                .ok_or(StoredDishesError::UnknownCourse { dish_id: id, code })
        })
        .collect::<Result<Vec<_>, _>>()?;
    // `sort_by_key` is stable: dishes of one course keep their slot order.
    dishes.sort_by_key(|dish| dish.course);
    Ok(dishes)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use proptest::prelude::*;

    use super::*;
    use crate::domain::list_query::{
        Collation, FilterValue, ListQueryError, OrderTerm, TIE_BREAK, parse,
    };

    /// Every field of [`LIST`] that a header may sort on.
    const SORTABLE: [&str; 2] = ["date", "id"];

    #[test]
    fn the_canteen_day_list_meets_the_list_contract() {
        assert_eq!(LIST.problems(), Vec::<String>::new());
    }

    #[test]
    fn canteen_days_are_listed_by_date_latest_first_then_by_id_descending() {
        let query = parse(&LIST, None).expect("the default");
        assert_eq!((query.page, query.per_page), (1, 25));
        assert_eq!(
            query.order(),
            [
                OrderTerm {
                    column: "date",
                    collation: Collation::Default,
                    direction: Direction::Desc,
                },
                TIE_BREAK,
            ]
        );
        // A header click on the date without a direction is ascending, as
        // ra-core never sends one: the tie-break stays descending (D157).
        let ascending = parse(&LIST, Some("sort=date")).expect("by date");
        assert_eq!(ascending.direction, Direction::Asc);
        assert_eq!(ascending.order().last(), Some(&TIE_BREAK));
    }

    #[test]
    fn only_the_date_and_the_id_are_sortable() {
        for field in SORTABLE {
            let query = parse(&LIST, Some(&format!("sort={field}&order=ASC"))).expect(field);
            assert_eq!(query.sort.column, field);
            assert_eq!(query.sort.collation, Collation::Default);
        }
        // The weekday and the dishes are no stored columns of a day, the
        // audit columns are not shown, and the camel case is not the DTO's.
        for field in [
            "weekday",
            "dishes",
            "dish_ids",
            "created_at",
            "deleted_at",
            "Date",
        ] {
            assert_eq!(
                parse(&LIST, Some(&format!("sort={field}"))),
                Err(ListQueryError::Sort),
                "{field}"
            );
        }
    }

    #[test]
    fn the_list_reads_days_by_id_and_has_no_search() {
        let query = parse(&LIST, Some("id=4&id=2")).expect("getMany");
        assert_eq!(query.filters.len(), 1);
        assert_eq!(query.filters[0].key.kind.columns(), ["id"]);
        assert_eq!(
            query.filters[0].value,
            FilterValue::Ids(BTreeSet::from([2, 4]))
        );
        // No text column, so no search box; the trash filter comes with the
        // trash (ADR 0011 §8), and the week has its own editor.
        for param in ["q", "date", "dish_id", "week", "trashed"] {
            assert_eq!(
                parse(&LIST, Some(&format!("{param}=x"))),
                Err(ListQueryError::UnknownFilter(param.to_owned())),
                "{param}"
            );
        }
    }

    /// A dish of the tests.
    fn dish(id: i64, name: &str, course: DishCourse) -> DayDish {
        DayDish {
            id,
            name: name.to_owned(),
            course,
        }
    }

    #[test]
    fn a_days_dishes_come_by_course_and_one_course_keeps_its_slot_order() {
        // Slots: a dessert, a main dish, a soup.
        assert_eq!(
            listed_dishes(
                vec![3, 2, 1],
                vec![
                    "Palacsinta".into(),
                    "Rántott sajt".into(),
                    "Gulyásleves".into()
                ],
                vec![2, 1, 0],
            ),
            Ok(vec![
                dish(1, "Gulyásleves", DishCourse::Soup),
                dish(2, "Rántott sajt", DishCourse::MainDish),
                dish(3, "Palacsinta", DishCourse::Dessert),
            ])
        );
        // Two main dishes (ADR 0018 §4.1) stay in their slots' order,
        // whatever their ids and names.
        assert_eq!(
            listed_dishes(
                vec![9, 4, 7],
                vec![
                    "Túrós csusza".into(),
                    "Paradicsomleves".into(),
                    "Bableves".into()
                ],
                vec![1, 0, 1],
            ),
            Ok(vec![
                dish(4, "Paradicsomleves", DishCourse::Soup),
                dish(9, "Túrós csusza", DishCourse::MainDish),
                dish(7, "Bableves", DishCourse::MainDish),
            ])
        );
        // A day without links lists none.
        assert_eq!(listed_dishes(vec![], vec![], vec![]), Ok(vec![]));
    }

    #[test]
    fn a_stored_course_outside_the_three_is_a_defect() {
        assert_eq!(
            listed_dishes(vec![1, 2], vec!["Leves".into(), "Más".into()], vec![0, 3]),
            Err(StoredDishesError::UnknownCourse {
                dish_id: 2,
                code: 3
            })
        );
        assert_eq!(
            listed_dishes(vec![5], vec!["Más".into()], vec![-1]),
            Err(StoredDishesError::UnknownCourse {
                dish_id: 5,
                code: -1
            })
        );
        assert_eq!(
            StoredDishesError::UnknownCourse {
                dish_id: 5,
                code: -1
            }
            .to_string(),
            "dish 5 has the unknown course -1"
        );
    }

    #[test]
    fn lists_of_different_lengths_are_a_defect() {
        let refused = StoredDishesError::LengthMismatch {
            ids: 2,
            names: 1,
            courses: 2,
        };
        assert_eq!(
            listed_dishes(vec![1, 2], vec!["Leves".into()], vec![0, 1]),
            Err(refused.clone())
        );
        assert_eq!(
            refused.to_string(),
            "the dishes of a day were read as 2 ids, 1 names and 2 courses"
        );
        assert!(matches!(
            listed_dishes(vec![1], vec!["Leves".into()], vec![]),
            Err(StoredDishesError::LengthMismatch { courses: 0, .. })
        ));
    }

    /// A day's stored dishes: up to three slots, each with an id, a name and
    /// a course code that is one of the three.
    fn stored_day() -> impl Strategy<Value = Vec<(i64, String, i16)>> {
        proptest::collection::vec((1..1_000i64, "\\PC{0,8}", 0..=2i16), 0..=3)
    }

    proptest! {
        #[test]
        fn every_sort_of_the_canteen_day_list_ends_on_the_id_descending(
            field in proptest::sample::select(SORTABLE.to_vec()),
            descending in any::<bool>(),
        ) {
            let order = if descending { "DESC" } else { "ASC" };
            let query = parse(&LIST, Some(&format!("sort={field}&order={order}")))
                .expect("accepted");
            let terms = query.order();
            prop_assert_eq!(terms[0].column, field);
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

        #[test]
        fn the_listed_dishes_are_the_stored_ones_by_course_in_slot_order(
            stored in stored_day(),
        ) {
            let ids = stored.iter().map(|(id, _, _)| *id).collect();
            let names = stored.iter().map(|(_, name, _)| name.clone()).collect();
            let codes = stored.iter().map(|(_, _, code)| *code).collect();
            let listed = listed_dishes(ids, names, codes).expect("known courses");
            // The same dishes, each with its own name and course.
            prop_assert_eq!(listed.len(), stored.len());
            let as_stored = |dish: &DayDish| (dish.id, dish.name.clone(), dish.course.code());
            let mut listed_sorted: Vec<_> = listed.iter().map(as_stored).collect();
            let mut stored_sorted = stored.clone();
            listed_sorted.sort();
            stored_sorted.sort();
            prop_assert_eq!(listed_sorted, stored_sorted);
            // By course; within a course, in slot order.
            for course in DishCourse::ALL {
                let in_slots: Vec<_> = stored
                    .iter()
                    .filter(|(_, _, code)| *code == course.code())
                    .map(|(id, name, _)| (*id, name.clone()))
                    .collect();
                let in_list: Vec<_> = listed
                    .iter()
                    .filter(|dish| dish.course == course)
                    .map(|dish| (dish.id, dish.name.clone()))
                    .collect();
                prop_assert_eq!(in_list, in_slots);
            }
            prop_assert!(listed.windows(2).all(|pair| pair[0].course <= pair[1].course));
        }

        #[test]
        fn any_other_stored_course_is_refused_with_its_dish(
            stored in stored_day().prop_filter("a dish", |day| !day.is_empty()),
            slot in any::<prop::sample::Index>(),
            code in any::<i16>().prop_filter("no course", |code| !(0..=2).contains(code)),
        ) {
            let slot = slot.index(stored.len());
            let mut codes: Vec<i16> = stored.iter().map(|(_, _, code)| *code).collect();
            codes[slot] = code;
            let ids: Vec<i64> = stored.iter().map(|(id, _, _)| *id).collect();
            let names = stored.iter().map(|(_, name, _)| name.clone()).collect();
            prop_assert_eq!(
                listed_dishes(ids.clone(), names, codes),
                Err(StoredDishesError::UnknownCourse { dish_id: ids[slot], code })
            );
        }

        #[test]
        fn lists_of_unequal_lengths_are_refused(
            ids in proptest::collection::vec(1..100i64, 0..4),
            names in proptest::collection::vec("[a-z]{0,4}", 0..4),
            codes in proptest::collection::vec(0..=2i16, 0..4),
        ) {
            prop_assume!(ids.len() != names.len() || ids.len() != codes.len());
            let lengths = (ids.len(), names.len(), codes.len());
            prop_assert_eq!(
                listed_dishes(ids, names, codes),
                Err(StoredDishesError::LengthMismatch {
                    ids: lengths.0,
                    names: lengths.1,
                    courses: lengths.2,
                })
            );
        }
    }
}
