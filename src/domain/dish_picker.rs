//! The pure rules of the dish picker, the type-ahead of a canteen day's dish
//! slot (ADR 0018 §4.3; parity CAN-03, DSH-03): what its query takes, the
//! order of its courses, how its answer is grouped, which dishes carry the
//! last day they were used, and the lock key of its inline create.
//!
//! Why the picker has rules of its own: a slot has a course (the single-day
//! form's three slots start as soup, main dish and dessert, and the week
//! editor's slots will switch theirs, ADR 0018 §4.2), and the picker serves
//! that course first without hiding the others, since a day may have two
//! dishes of one course. It is not a list of the shared list contract: it has
//! no pages and no sorts, and its answer is grouped.
//!
//! - **The query** ([`PickerQuery::parse`]): `q`, the search term of ADR 0020
//!   §3 (trimmed; empty is no filter; at most 200 characters, no U+0000), and
//!   `course`, the slot's course, which is required. Nothing else is taken.
//! - **The order of the courses** ([`course_order`]): the slot's course first,
//!   then the other two in the order of a meal.
//! - **The answer** ([`picker_groups`]): the dishes that the database chose
//!   and ordered, at most `super::search_term::TYPE_AHEAD_LIMIT`, grouped by
//!   course in [`course_order`], each group keeping the database's order
//!   (most used first, then by name in the Hungarian alphabet, then the
//!   newer first). The order inside a group needs the ICU `hu` collation,
//!   which only PostgreSQL has here (ADR 0020 §4), and the limit needs the
//!   whole order, so `models::dishes` sorts and cuts in SQL with
//!   [`course_order`]; this module groups what it answers.
//! - **The usage count** of a dish is the number of live canteen days whose
//!   menu holds it. A day in the trash is no menu that anybody sees, and the
//!   trash of a dish counts the live days too (DSH-04, `dish.has_live_days`),
//!   so the count says the same in both places. A dish that names a repeated
//!   name (after case and accent folding, within its course) also carries the
//!   latest of those days ([`PickerOption::last_used`]), so the duplicates
//!   can be told apart (DSH-03); others leave it out, since the count tells
//!   them apart already.
//! - **The inline create** („Új étel: <név>”) refuses a name and course that
//!   a live dish has after case and accent folding and offers that dish
//!   instead, while the „Ételek” form keeps duplicates (DSH-03; `super::dishes`
//!   says why). The comparison is PostgreSQL's fold of ADR 0020 §3, the one
//!   the search uses (`models::search::folded`), so that the picker and the
//!   refusal never disagree. No unique index can decide it: the 55 legacy
//!   duplicate groups and the „Ételek” create must stay allowed, and
//!   `unaccent` may not stand in an index expression. So the creates of one
//!   course wait for each other under a transaction-level advisory lock
//!   ([`inline_create_lock_key`]), and each compares after the lock.
//! - **When „Új étel” is offered.** The answer marks each dish whose name is
//!   the term after the same fold ([`PickerOption::exact`]), and the admin
//!   offers „Új étel” unless such a dish is listed in the slot's course: also
//!   beside dishes that only contain the term and beside a dish of another
//!   course with that name (research: DECISIONS R66 (D306), "Offer it unless
//!   the exact name exists in the course"; ADR 0018 §4.3's editorial note).
//!   The admin never folds a name itself, so the offer and the refusal use
//!   one fold. A dish of the course with that name that the answer's limit
//!   leaves out is still found by the create, whose refusal offers it.
//!
//! The terms are ADR 0021 §6's: a dish is an „étel”, its course a „fogás”.

use chrono::{DateTime, Utc};
use url::form_urlencoded;

use super::{
    dishes::DishCourse,
    search_term::{SearchTerm, SearchTermError},
};

/// The query parameter of the search term, as in every admin search
/// (ADR 0020 §3).
pub const TERM_PARAM: &str = "q";

/// The query parameter of the slot's course, spelt as the wire spells a
/// course (`soup`, `main_dish`, `dessert`).
pub const COURSE_PARAM: &str = "course";

/// The first key of the advisory lock of an inline create: the ASCII bytes of
/// `dish` read as a big-endian `int4`. PostgreSQL's two-key advisory locks
/// form a key space apart from the one-`bigint` locks of the tasks
/// (`super::task_lock_key`) and of Loco's queue set-up, and each other
/// two-key lock has a first key of its own
/// (`super::media_trash::UNLISTED_PURGE_LOCK`, `super::sitemap::WRITE_LOCK`),
/// so this key names the picker's locks alone.
pub const INLINE_CREATE_LOCK_CLASS: i32 = i32::from_be_bytes(*b"dish");

/// Why a picker query was refused. Each names its parameter
/// ([`PickerQueryError::parameter`]), the envelope's `field`.
///
/// The message is the end of an English sentence that starts with the
/// parameter, for the envelope's `description` (ADR 0021 §4).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PickerQueryError {
    /// The query names a parameter that the picker does not take, such as
    /// `page`.
    #[error("is unknown: the dish picker takes only q and course")]
    UnknownParameter(String),
    /// `q` or `course` appears more than once.
    #[error("must appear at most once")]
    Repeated(&'static str),
    /// The term was refused.
    #[error(transparent)]
    Term(SearchTermError),
    /// `course` is missing or names no course.
    #[error("takes the slot's course: soup, main_dish or dessert")]
    Course,
}

impl PickerQueryError {
    /// The query parameter that the refusal is about, as the request names
    /// it.
    #[must_use]
    pub fn parameter(&self) -> &str {
        match self {
            Self::UnknownParameter(name) => name,
            Self::Repeated(name) => name,
            Self::Term(_) => TERM_PARAM,
            Self::Course => COURSE_PARAM,
        }
    }
}

/// A checked picker query: the term, if the editor typed one, and the slot's
/// course.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickerQuery {
    /// The term; `None` before the editor has typed one.
    term: Option<SearchTerm>,
    /// The slot's course.
    course: DishCourse,
}

impl PickerQuery {
    /// Reads and checks the query string of a picker request.
    ///
    /// - `raw`: the query string as the request carried it, without the
    ///   leading `?` and still percent-encoded (axum's `RawQuery`), or `None`
    ///   when the request had none.
    ///
    /// The term follows `SearchTerm::parse`: an empty or white-space-only one
    /// filters nothing, so the picker opens with the most used dishes of the
    /// slot's course.
    ///
    /// # Errors
    ///
    /// In this order: [`PickerQueryError::UnknownParameter`] for the first
    /// parameter that is neither `q` nor `course`;
    /// [`PickerQueryError::Repeated`] for `q`, then `course`, given twice;
    /// [`PickerQueryError::Term`] for a refused term; and
    /// [`PickerQueryError::Course`] for a missing course or one that is none
    /// of the three.
    pub fn parse(raw: Option<&str>) -> Result<Self, PickerQueryError> {
        let pairs: Vec<(String, String)> = raw
            .map(|raw| {
                form_urlencoded::parse(raw.as_bytes())
                    .into_owned()
                    .collect()
            })
            .unwrap_or_default();
        if let Some((name, _)) = pairs
            .iter()
            .find(|(name, _)| name != TERM_PARAM && name != COURSE_PARAM)
        {
            return Err(PickerQueryError::UnknownParameter(name.clone()));
        }
        let only = |param: &'static str| -> Result<Option<&str>, PickerQueryError> {
            let mut values = pairs
                .iter()
                .filter(|(name, _)| name == param)
                .map(|(_, value)| value.as_str());
            let first = values.next();
            match values.next() {
                Some(_) => Err(PickerQueryError::Repeated(param)),
                None => Ok(first),
            }
        };
        let term = only(TERM_PARAM)?;
        let course = only(COURSE_PARAM)?;
        let term = match term {
            Some(term) => SearchTerm::parse(term).map_err(PickerQueryError::Term)?,
            None => None,
        };
        let course = course
            .and_then(|course| {
                DishCourse::ALL
                    .into_iter()
                    .find(|known| known.as_str() == course)
            })
            .ok_or(PickerQueryError::Course)?;
        Ok(Self { term, course })
    }

    /// The term, or `None` when the editor has typed none.
    #[must_use]
    pub const fn term(&self) -> Option<&SearchTerm> {
        self.term.as_ref()
    }

    /// The slot's course.
    #[must_use]
    pub const fn course(&self) -> DishCourse {
        self.course
    }
}

/// The courses in the order in which the picker groups its dishes: the
/// slot's course first, then the other two in the order of a meal (soup,
/// main dish, dessert).
///
/// - `slot`: the slot's course.
#[must_use]
pub fn course_order(slot: DishCourse) -> [DishCourse; 3] {
    let mut order = DishCourse::ALL;
    // A stable sort on "is not the slot's" keeps the meal order of the rest.
    order.sort_by_key(|course| *course != slot);
    order
}

/// The key of the transaction-level advisory lock that an inline create of a
/// dish of `course` takes before it looks for a dish of the same name: the
/// two `int4` of `pg_advisory_xact_lock(int4, int4)`.
///
/// - `course`: the new dish's course.
///
/// The creates of one course wait for each other, and those of different
/// courses do not, since a name is compared within its course only. The lock
/// ends with the transaction, so a pooled connection never keeps it.
#[must_use]
pub fn inline_create_lock_key(course: DishCourse) -> (i32, i32) {
    (INLINE_CREATE_LOCK_CLASS, i32::from(course.code()))
}

/// One live dish as the database offers it to the picker, in the picker's
/// order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickerRow {
    /// The dish's id.
    pub id: i64,
    /// Its name, as stored.
    pub name: String,
    /// Its course.
    pub course: DishCourse,
    /// The number of live canteen days whose menu holds it.
    pub days: i64,
    /// The latest of those days, as the stored Budapest midnight; `None` when
    /// no live day holds it.
    pub last_used: Option<DateTime<Utc>>,
    /// How many live dishes of its course have its name after case and
    /// accent folding, itself included: 1 for a name of its own.
    pub same_name: i64,
    /// Whether its name is the term after case and accent folding, as
    /// PostgreSQL compares them (`models::search::same_folded`); `false`
    /// while no term is typed.
    pub exact: bool,
}

/// One dish of the picker's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickerOption {
    /// The dish's id.
    pub id: i64,
    /// Its name, as stored.
    pub name: String,
    /// The number of live canteen days whose menu holds it („12 napon”).
    pub days: i64,
    /// The latest of those days, only where another live dish of the course
    /// has the same name after folding (and a live day holds this one), so
    /// that the duplicates can be told apart; `None` otherwise.
    pub last_used: Option<DateTime<Utc>>,
    /// Whether its name is the term after case and accent folding
    /// ([`PickerRow::exact`]): the picker then offers no „Új étel” for the
    /// term in this dish's course, whose inline create the server would
    /// refuse (research: DECISIONS R66 (D306)).
    pub exact: bool,
}

/// The dishes of one course in the picker's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickerGroup {
    /// The course.
    pub course: DishCourse,
    /// Its dishes, at least one, in the database's order.
    pub options: Vec<PickerOption>,
}

/// Groups the dishes that the database chose for the picker by course.
///
/// - `slot`: the slot's course, whose group comes first.
/// - `rows`: the dishes, in the database's order.
///
/// The groups come in [`course_order`] of `slot`, a course without a dish has
/// none, and each group keeps the order of `rows`. A dish keeps its last day
/// only when its name is repeated in its course
/// ([`PickerRow::same_name`] above 1), and keeps whether its name is the
/// term ([`PickerRow::exact`]).
#[must_use]
pub fn picker_groups(slot: DishCourse, rows: Vec<PickerRow>) -> Vec<PickerGroup> {
    let mut groups: Vec<PickerGroup> = course_order(slot)
        .into_iter()
        .map(|course| PickerGroup {
            course,
            options: Vec::new(),
        })
        .collect();
    for row in rows {
        let option = PickerOption {
            id: row.id,
            name: row.name,
            days: row.days,
            last_used: row.last_used.filter(|_| row.same_name > 1),
            exact: row.exact,
        };
        if let Some(group) = groups.iter_mut().find(|group| group.course == row.course) {
            group.options.push(option);
        }
    }
    groups.retain(|group| !group.options.is_empty());
    groups
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use proptest::prelude::*;

    use super::*;

    /// Any course.
    fn course() -> impl Strategy<Value = DishCourse> {
        proptest::sample::select(DishCourse::ALL.to_vec())
    }

    /// The checked query of `raw`, as the term's text and the course.
    fn parsed(raw: &str) -> Result<(Option<String>, DishCourse), PickerQueryError> {
        PickerQuery::parse(Some(raw)).map(|query| {
            (
                query.term().map(|term| term.as_str().to_owned()),
                query.course(),
            )
        })
    }

    /// A row of dish `id` of `course`, used on `days` days, the last one
    /// `last_used` seconds after the epoch, with `same_name` dishes of its
    /// name, whose name is not the term.
    fn row(
        id: i64,
        course: DishCourse,
        days: i64,
        last_used: Option<i64>,
        same_name: i64,
    ) -> PickerRow {
        PickerRow {
            id,
            name: format!("Étel {id}"),
            course,
            days,
            last_used: last_used
                .map(|seconds| DateTime::from_timestamp(seconds, 0).expect("in range")),
            same_name,
            exact: false,
        }
    }

    #[test]
    fn a_query_takes_the_term_and_the_slots_course() {
        assert_eq!(
            parsed("q=gul%C3%A1s&course=soup"),
            Ok((Some("gulás".to_owned()), DishCourse::Soup))
        );
        // In any order, the term trimmed and otherwise as typed: the
        // wildcards are the SQL's to escape (ADR 0020 §3).
        assert_eq!(
            parsed("course=main_dish&q=+50%25+_x+"),
            Ok((Some("50% _x".to_owned()), DishCourse::MainDish))
        );
        // No term, an empty one and white space only filter nothing.
        for raw in [
            "course=dessert",
            "q=&course=dessert",
            "q=+%09&course=dessert",
        ] {
            assert_eq!(parsed(raw), Ok((None, DishCourse::Dessert)), "{raw}");
        }
    }

    #[test]
    fn the_course_is_required_and_one_of_the_three() {
        assert_eq!(PickerQuery::parse(None), Err(PickerQueryError::Course));
        for raw in [
            "",
            "q=leves",
            "course=",
            "course=0",
            "course=Soup",
            "course=leves",
            "course=main-dish",
            "course=soup%20",
        ] {
            assert_eq!(parsed(raw), Err(PickerQueryError::Course), "{raw}");
        }
    }

    #[test]
    fn other_parameters_and_repeated_ones_are_refused_before_the_values() {
        for (raw, name) in [
            ("page=1&course=soup", "page"),
            ("course=soup&perPage=25", "perPage"),
            ("course=soup&sort=name", "sort"),
            ("course=soup&trashed=true", "trashed"),
            ("Q=x&course=soup", "Q"),
            // An unknown name comes first, even beside a refused course.
            ("course=nope&id=7", "id"),
        ] {
            assert_eq!(
                parsed(raw),
                Err(PickerQueryError::UnknownParameter(name.to_owned())),
                "{raw}"
            );
        }
        assert_eq!(
            parsed("q=a&q=b&course=soup"),
            Err(PickerQueryError::Repeated(TERM_PARAM))
        );
        assert_eq!(
            parsed("q=a&course=soup&course=soup"),
            Err(PickerQueryError::Repeated(COURSE_PARAM))
        );
        // The term is checked before the course.
        assert_eq!(
            parsed("q=a%00b"),
            Err(PickerQueryError::Term(SearchTermError::InvalidCharacter))
        );
    }

    #[test]
    fn a_term_is_refused_as_every_admin_search_refuses_one() {
        let long = "á".repeat(201);
        assert_eq!(
            parsed(&format!("q={long}&course=soup")),
            Err(PickerQueryError::Term(SearchTermError::TooLong))
        );
        let fits = "á".repeat(200);
        assert_eq!(
            parsed(&format!("q={fits}&course=soup")),
            Ok((Some(fits), DishCourse::Soup))
        );
    }

    #[test]
    fn every_refusal_names_its_parameter() {
        for (error, parameter) in [
            (
                PickerQueryError::UnknownParameter("page".to_owned()),
                "page",
            ),
            (PickerQueryError::Repeated(TERM_PARAM), "q"),
            (PickerQueryError::Repeated(COURSE_PARAM), "course"),
            (PickerQueryError::Term(SearchTermError::TooLong), "q"),
            (PickerQueryError::Course, "course"),
        ] {
            assert_eq!(error.parameter(), parameter, "{error:?}");
        }
        assert_eq!(
            PickerQueryError::Term(SearchTermError::TooLong).to_string(),
            SearchTermError::TooLong.to_string()
        );
    }

    #[test]
    fn the_slots_course_comes_first_and_the_rest_in_the_order_of_a_meal() {
        use DishCourse::{Dessert, MainDish, Soup};
        assert_eq!(course_order(Soup), [Soup, MainDish, Dessert]);
        assert_eq!(course_order(MainDish), [MainDish, Soup, Dessert]);
        assert_eq!(course_order(Dessert), [Dessert, Soup, MainDish]);
    }

    #[test]
    fn each_course_has_a_lock_key_of_its_own_in_the_pickers_class() {
        assert_eq!(INLINE_CREATE_LOCK_CLASS, 0x6469_7368);
        let keys: BTreeSet<(i32, i32)> = DishCourse::ALL
            .into_iter()
            .map(inline_create_lock_key)
            .collect();
        assert_eq!(
            keys,
            BTreeSet::from([
                (INLINE_CREATE_LOCK_CLASS, 0),
                (INLINE_CREATE_LOCK_CLASS, 1),
                (INLINE_CREATE_LOCK_CLASS, 2),
            ])
        );
    }

    #[test]
    fn the_dishes_are_grouped_by_course_with_the_slots_first() {
        use DishCourse::{Dessert, MainDish, Soup};
        let rows = vec![
            row(1, MainDish, 12, Some(1_000), 1),
            row(2, MainDish, 3, None, 1),
            row(3, Dessert, 7, Some(2_000), 1),
            row(4, MainDish, 0, None, 1),
        ];
        let groups = picker_groups(Soup, rows);
        // No soup matched: its group is left out, and the others follow the
        // order of a meal, each in the database's order.
        assert_eq!(
            groups
                .iter()
                .map(|group| (group.course, group.options.iter().map(|o| o.id).collect()))
                .collect::<Vec<(DishCourse, Vec<i64>)>>(),
            [(MainDish, vec![1, 2, 4]), (Dessert, vec![3])]
        );
        assert_eq!(
            picker_groups(Dessert, Vec::new()),
            Vec::<PickerGroup>::new()
        );
    }

    #[test]
    fn only_a_repeated_name_carries_its_last_day() {
        let rows = vec![
            // A name of its own: the count tells it apart.
            row(1, DishCourse::Soup, 12, Some(1_000), 1),
            // Two of one name: each shows its last day, if a day holds it.
            row(2, DishCourse::Soup, 4, Some(2_000), 2),
            row(3, DishCourse::Soup, 0, None, 2),
        ];
        let options = &picker_groups(DishCourse::Soup, rows)[0].options;
        assert_eq!(
            options
                .iter()
                .map(|option| (
                    option.id,
                    option.days,
                    option.last_used.map(|at| at.timestamp())
                ))
                .collect::<Vec<_>>(),
            [(1, 12, None), (2, 4, Some(2_000)), (3, 0, None)]
        );
        assert_eq!(options[0].name, "Étel 1");
    }

    #[test]
    fn each_dish_keeps_whether_its_name_is_the_term() {
        // Research: DECISIONS R66 (D306): the admin reads the mark of the
        // slot's course to decide on „Új étel”, so it stays with its dish,
        // in any course.
        let exact = |row: PickerRow| PickerRow { exact: true, ..row };
        let rows = vec![
            exact(row(1, DishCourse::MainDish, 2, None, 1)),
            row(2, DishCourse::MainDish, 1, None, 1),
            exact(row(3, DishCourse::Soup, 0, None, 1)),
        ];
        let marks: Vec<Vec<(i64, bool)>> = picker_groups(DishCourse::Soup, rows)
            .iter()
            .map(|group| {
                group
                    .options
                    .iter()
                    .map(|option| (option.id, option.exact))
                    .collect()
            })
            .collect();
        assert_eq!(marks, [vec![(3, true)], vec![(1, true), (2, false)]]);
    }

    proptest! {
        #[test]
        fn any_term_and_course_read_back(term in "[^\u{0}]{0,200}", slot in course(), term_first: bool) {
            let encoded: String = form_urlencoded::byte_serialize(term.as_bytes()).collect();
            let pairs = [format!("q={encoded}"), format!("course={}", slot.as_str())];
            let raw = if term_first { pairs.join("&") } else { [pairs[1].clone(), pairs[0].clone()].join("&") };
            let query = PickerQuery::parse(Some(&raw)).expect("valid");
            prop_assert_eq!(query.course(), slot);
            let expected = SearchTerm::parse(&term).expect("valid term");
            prop_assert_eq!(query.term(), expected.as_ref());
        }

        #[test]
        fn a_parameter_of_another_name_is_always_refused(name in "[a-zA-Z_]{1,12}", slot in course()) {
            prop_assume!(name != TERM_PARAM && name != COURSE_PARAM);
            let raw = format!("course={}&{name}=1", slot.as_str());
            prop_assert_eq!(
                PickerQuery::parse(Some(&raw)),
                Err(PickerQueryError::UnknownParameter(name))
            );
        }

        #[test]
        fn the_course_order_is_the_three_courses_with_the_slots_first(slot in course()) {
            let order = course_order(slot);
            prop_assert_eq!(order[0], slot);
            let rest: Vec<DishCourse> = DishCourse::ALL.into_iter().filter(|course| *course != slot).collect();
            prop_assert_eq!(&order[1..], rest.as_slice());
        }

        #[test]
        fn grouping_keeps_every_dish_once_in_its_courses_group_in_order(
            slot in course(),
            dishes in proptest::collection::vec(
                (
                    course(),
                    0_i64..100,
                    proptest::option::of(0_i64..2_000_000_000),
                    1_i64..4,
                    any::<bool>(),
                ),
                0..30,
            ),
        ) {
            let rows: Vec<PickerRow> = dishes
                .iter()
                .enumerate()
                .map(|(index, (course, days, last, same, exact))| PickerRow {
                    exact: *exact,
                    ..row(i64::try_from(index).expect("small"), *course, *days, *last, *same)
                })
                .collect();
            let groups = picker_groups(slot, rows.clone());
            // The groups: courses that have a dish, in the slot's order.
            let present: BTreeSet<DishCourse> = rows.iter().map(|row| row.course).collect();
            let expected: Vec<DishCourse> = course_order(slot)
                .into_iter()
                .filter(|course| present.contains(course))
                .collect();
            prop_assert_eq!(groups.iter().map(|group| group.course).collect::<Vec<_>>(), expected);
            if let Some(first) = groups.first() {
                prop_assert!(first.course == slot || !present.contains(&slot));
            }
            // Every dish once, in its course's group, in the rows' order.
            for group in &groups {
                prop_assert!(!group.options.is_empty());
                let ids: Vec<i64> = group.options.iter().map(|option| option.id).collect();
                let wanted: Vec<i64> = rows.iter().filter(|row| row.course == group.course).map(|row| row.id).collect();
                prop_assert_eq!(ids, wanted);
            }
            let total: usize = groups.iter().map(|group| group.options.len()).sum();
            prop_assert_eq!(total, rows.len());
            // The last day only for a repeated name.
            for option in groups.iter().flat_map(|group| &group.options) {
                let source = &rows[usize::try_from(option.id).expect("an index")];
                prop_assert_eq!(option.days, source.days);
                prop_assert_eq!(option.exact, source.exact);
                prop_assert_eq!(
                    option.last_used,
                    if source.same_name > 1 { source.last_used } else { None }
                );
            }
        }
    }
}
