//! The pure rules of the canteen's dishes, „ételek” (parity DSH-01 to
//! DSH-04; ADR 0009, ADR 0011 §3, §4, §6, ADR 0018 §4, ADR 0020, ADR 0021
//! §5, §6).
//!
//! - The courses of a dish ([`DishCourse`]): soup („Leves”), main dish
//!   („Főétel”) and dessert („Desszert”), stored as the `smallint` 0, 1 and
//!   2 of backend1's `canteen_menus.type` ([`DishCourse::code`]; ADR 0009,
//!   "Column types") and spelt `soup`, `main_dish` and `dessert` on the wire
//!   and in the revisions ([`DishCourse::as_str`]).
//! - The list contract of `GET /api/admin/dishes` ([`LIST`]): the fields a
//!   list of dishes may be sorted on and the filters it takes. Dishes come
//!   by name in the Hungarian alphabet, then by id descending (DSH-01;
//!   ADR 0020 §4, SHR-03).
//! - The fields of a dish save ([`DishInput::check`]): a name of 1 to
//!   [`NAME_MAX_CHARS`] characters, trimmed and checked with the shared input
//!   rules of `super::input` (SHR-09, SHR-13), and a course, which the
//!   request must name (DSH-02). Every limit and CHECK of the `dishes`
//!   table is checked here, so a value that the database would refuse is a
//!   field error first, never a server error. Names are not unique (DSH-03):
//!   two dishes may have the same name, even in one course, and the dish
//!   picker tells them apart by their usage counts and, for a repeated
//!   name, the last day each was used (ADR 0018 §4.3, `super::dish_picker`).
//!   ADR 0018 §4.3 also refuses a dish whose name and course, compared after
//!   case and accent folding, a dish has already, but only where the picker
//!   creates one inline („Új étel”, `models::dishes::Model::create_in_picker`):
//!   the „Ételek” create keeps duplicates, as DSH-03 and backend1 do.
//! - The revision snapshot of a dish ([`DishRevision`], version 1), which
//!   every create and update writes (ADR 0011 §4) and the legacy import's
//!   `import` revisions will use too.
//! - How the refusal of a dish's delete or purge names the canteen days
//!   that use it ([`day_label`], [`listed_days`]; ADR 0011 §3, §6, ADR 0018
//!   §4.1): by their dates, the latest first, written as the admin writes a
//!   date (ADR 0021 §5).
//!
//! The terms are ADR 0021 §6's: a dish is an „étel”, never a „menü”, and
//! its course a „fogás”. The dish picker's own rules are `super::dish_picker`'s.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use super::{
    input::{self, FieldError, FieldRule},
    list_query::{Direction, FilterKey, ListSpec, SortKey},
    revision::RevisionSnapshot,
    trash::Dependents,
};

/// The name field of a dish save, as the request DTO spells it
/// (`dtos::admin::dishes::DishRequest`), and the column it is stored in.
pub const NAME_FIELD: &str = "name";

/// The course field of a dish save, as the request DTO spells it, and the
/// column it is stored in.
pub const COURSE_FIELD: &str = "course";

/// The most characters a dish's name has, once trimmed: backend1's rule
/// (`max:64`; parity DSH-02, ADR 0018 §4.1). The longest legacy name has 58
/// characters (ADR 0009, "Context"; data-migration.md §6.6).
pub const NAME_MAX_CHARS: usize = 64;

/// The course of a dish, „fogás” (ADR 0018 §4.1, ADR 0021 §6): the values
/// of the `course` column.
///
/// Its serde form is the wire's and the revisions' spelling
/// ([`DishCourse::as_str`]), so a revision holds the value that the dish
/// form's input takes (recipe 14 step 4 of the project skill).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DishCourse {
    /// Soup, „Leves”: stored as 0.
    Soup,
    /// Main dish, „Főétel”: stored as 1.
    MainDish,
    /// Dessert, „Desszert”: stored as 2.
    Dessert,
}

impl DishCourse {
    /// Every course, in the order of a meal, which is also the order of
    /// their codes and the order in which the form offers them.
    pub const ALL: [Self; 3] = [Self::Soup, Self::MainDish, Self::Dessert];

    /// The course as the wire and the revisions spell it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Soup => "soup",
            Self::MainDish => "main_dish",
            Self::Dessert => "dessert",
        }
    }

    /// The course's code, the value of the `course` column: 0 soup, 1 main
    /// dish, 2 dessert, as backend1 stored it and the public API sends it
    /// (`CanteenMenu.type`, public-api.md §6.6).
    #[must_use]
    pub const fn code(self) -> i16 {
        match self {
            Self::Soup => 0,
            Self::MainDish => 1,
            Self::Dessert => 2,
        }
    }

    /// The course whose code is `code` ([`DishCourse::code`]).
    ///
    /// - `code`: a stored `course`.
    ///
    /// `None` for any other number, which the table's CHECK
    /// (`dishes_course_known`) keeps out of the column.
    #[must_use]
    pub fn from_code(code: i16) -> Option<Self> {
        Self::ALL.into_iter().find(|course| course.code() == code)
    }
}

/// The fields of a dish save, checked and trimmed: what a create or an
/// update writes, and nothing else (parity SHR-10).
///
/// The only way to build one is [`DishInput::check`], so a value that
/// reaches the model has passed every rule; its fields are private for that
/// reason.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DishInput {
    /// The trimmed name, 1 to [`NAME_MAX_CHARS`] characters, without U+0000.
    name: String,
    /// The course.
    course: DishCourse,
}

impl DishInput {
    /// Checks the two fields of a dish save, in the order the dish form
    /// shows them (the name, then the course), and returns the values to
    /// store.
    ///
    /// - `name`: the name as the request sent it.
    /// - `course`: the course as the request sent it; `None` when it named
    ///   none (`null`). The admin's dish form never sends that, since it
    ///   starts a new dish as a soup, as backend1's form did; a client that
    ///   does gets the refusal at the course, which tells it what to fix.
    ///
    /// The name is trimmed (SHR-09) and otherwise kept as written, its case
    /// and inner white space included. A name that another dish has is
    /// accepted (DSH-03).
    ///
    /// # Errors
    ///
    /// The [`FieldError`] of the first field that breaks a rule: the name
    /// when it is empty or only white space, holds U+0000, or is longer than
    /// [`NAME_MAX_CHARS`] characters (`super::input::required_text`); then
    /// the course, [`FieldRule::Required`], when it is `None`.
    pub fn check(name: &str, course: Option<DishCourse>) -> Result<Self, FieldError> {
        let name = input::required_text(NAME_FIELD, name, NAME_MAX_CHARS)?;
        let course = course.ok_or_else(|| FieldError::new(COURSE_FIELD, FieldRule::Required))?;
        Ok(Self { name, course })
    }

    /// The checked name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The checked course.
    #[must_use]
    pub const fn course(&self) -> DishCourse {
        self.course
    }
}

/// The revision snapshot of a dish (ADR 0011 §4): its two editable fields
/// as stored after the save.
///
/// Version 1. A dish has no relation of its own (the canteen days carry
/// their dishes' ids in their snapshots), and its audit columns are the
/// revision's own `created_at` and `created_by`, so they stay out. The
/// course is spelt as on the wire (`main_dish`), the value that the dish
/// form's input takes, so a revert loads it unchanged. The model builds the
/// snapshot from the stored row (`models::dishes::Model::revision_snapshot`),
/// never from the request, so a revision is always the record as the
/// database holds it. The legacy import will write its `import` revisions
/// with this type too.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DishRevision {
    /// The dish's name.
    pub name: String,
    /// The dish's course.
    pub course: DishCourse,
}

impl RevisionSnapshot for DishRevision {
    const ENTITY_TYPE: &'static str = "dishes";
    const SCHEMA_VERSION: i32 = 1;
    const FIELDS: &'static [&'static str] = &[NAME_FIELD, COURSE_FIELD];
}

/// What the admin list of dishes accepts (the shared list contract of
/// `super::list_query`).
///
/// - Sort fields: `name`, text in the Hungarian alphabet (ADR 0020 §4);
///   `course`, by its code, so soups come first and desserts last; and
///   `id`, which ra-core sorts on when a screen sets no sort of its own. A
///   list shows a dish's name and course.
/// - Default order: by name, A to Zs (DSH-01, "ordered by name"; ADR 0020
///   §4), then by id descending (SHR-03), so two dishes of one name keep a
///   fixed order, the newer first.
/// - Filters: `id`, the dishes that a record refers to, read through
///   ra-core's `getMany`; the search box, `q`, over the name (SHR-04,
///   backend1's search box over the name); and `trashed=true`, the list's
///   „Lomtár”, the dishes in the trash in the same order (ADR 0011 §8,
///   recipe 13 of the project skill).
///
/// The field names are those of the dish DTO
/// (`dtos::admin::dishes::DishResponse`), because ra-core sorts on a
/// record's fields, and each is also the column's name.
pub const LIST: ListSpec = ListSpec {
    sort_keys: &[
        SortKey::text("name", "name"),
        SortKey::plain("course", "course"),
        SortKey::plain("id", "id"),
    ],
    default_sort: "name",
    default_direction: Direction::Asc,
    filters: &[
        FilterKey::ids("id", "id"),
        FilterKey::search(&["name"]),
        FilterKey::trash(),
    ],
};

/// A canteen day as the refusal of a dish's delete or purge names it: its
/// date as the admin writes one, `2026. 10. 24.` (ADR 0021 §5), which is
/// also what the admin's `formatDay` writes for the same day.
///
/// - `date`: the day's calendar day in Budapest, the stored midnight's
///   (`domain::budapest::midnight_to_date`).
///
/// A day has no name of its own, so its date stands for it; the year has
/// four digits, as in the `YYYY-MM-DD` form that the API sends.
#[must_use]
pub fn day_label(date: NaiveDate) -> String {
    date.format("%Y. %m. %d.").to_string()
}

/// The days that keep a dish from the trash or from its permanent delete,
/// as the placeholder `days` of the Hungarian message shows them:
/// `2026. 12. 14., 2026. 09. 01.`, with `, …` at the end when more days use
/// the dish than the refusal names (ADR 0011 §3, §6, ADR 0018 §4.1).
///
/// - `days`: the days' [`day_label`]s, the latest first, at most
///   `domain::trash::MAX_NAMED_DEPENDENTS`, and how many days there are.
///
/// Unlike `Dependents::named`, the dates go without quotation marks: they
/// are no names that an editor searches for, and a date ends on a full
/// stop of its own.
#[must_use]
pub fn listed_days(days: &Dependents) -> String {
    let mut parts: Vec<&str> = days.names.iter().map(String::as_str).collect();
    if usize::try_from(days.total).is_ok_and(|total| total > days.names.len()) {
        parts.push("…");
    }
    parts.join(", ")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use proptest::prelude::*;
    use serde_json::{Value, json};

    use super::*;
    use crate::domain::{
        input::{FieldRule, char_count, trim},
        list_query::{
            Collation, FilterValue, ListQuery, ListQueryError, OrderTerm, TIE_BREAK, parse,
        },
        revision::{check_snapshot_type, read_snapshot, snapshot_object},
    };

    /// Any course.
    fn course() -> impl Strategy<Value = DishCourse> {
        proptest::sample::select(DishCourse::ALL.to_vec())
    }

    /// The refusal of `field` for `rule`.
    fn refused(field: &'static str, rule: FieldRule) -> Result<DishInput, FieldError> {
        Err(FieldError::new(field, rule))
    }

    #[test]
    fn the_courses_are_the_legacy_codes_in_the_order_of_a_meal() {
        // ADR 0009, ADR 0018 §4.1, data-migration.md §6.6: 0 soup, 1 main
        // dish, 2 dessert.
        assert_eq!(
            DishCourse::ALL.map(|course| (course.code(), course.as_str())),
            [(0, "soup"), (1, "main_dish"), (2, "dessert")]
        );
        for course in DishCourse::ALL {
            assert_eq!(DishCourse::from_code(course.code()), Some(course));
        }
        for code in [-1, 3, 4, i16::MIN, i16::MAX] {
            assert_eq!(DishCourse::from_code(code), None, "{code}");
        }
        // The order of the variants is the order of the codes.
        let mut sorted = DishCourse::ALL;
        sorted.sort_unstable();
        assert_eq!(sorted, DishCourse::ALL);
    }

    #[test]
    fn a_course_is_serialised_as_the_wire_spells_it() {
        for course in DishCourse::ALL {
            let value = serde_json::to_value(course).expect("serializes");
            assert_eq!(value, json!(course.as_str()));
            assert_eq!(
                serde_json::from_value::<DishCourse>(value).expect("reads back"),
                course
            );
        }
        // The codes, backend1's English and other spellings are not courses.
        for other in [json!(0), json!("Soup"), json!("main-dish"), json!("leves")] {
            assert!(
                serde_json::from_value::<DishCourse>(other.clone()).is_err(),
                "{other}"
            );
        }
    }

    #[test]
    fn the_dish_list_meets_the_list_contract() {
        assert_eq!(LIST.problems(), Vec::<String>::new());
    }

    #[test]
    fn dishes_are_listed_by_name_in_the_hungarian_alphabet_then_by_id_descending() {
        let query = parse(&LIST, None).expect("the default");
        assert_eq!(query.page, 1);
        assert_eq!(query.per_page, 25);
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
    fn name_course_and_id_are_the_sortable_fields() {
        for (field, collation) in [
            ("name", Collation::Hungarian),
            ("course", Collation::Default),
            ("id", Collation::Default),
        ] {
            let query = parse(&LIST, Some(&format!("sort={field}&order=DESC"))).expect(field);
            assert_eq!(query.sort.column, field);
            assert_eq!(query.sort.collation, collation);
            assert_eq!(query.direction, Direction::Desc);
        }
        // The audit columns are not shown, so they are not sortable.
        for field in ["created_at", "updated_at", "deleted_at", "type", "menu"] {
            assert_eq!(
                parse(&LIST, Some(&format!("sort={field}"))),
                Err(ListQueryError::Sort),
                "{field}"
            );
        }
    }

    #[test]
    fn the_ids_the_search_box_and_the_trash_filter_the_dishes_and_nothing_else() {
        let query = parse(&LIST, Some("id=4&id=2")).expect("getMany");
        assert_eq!(query.filters.len(), 1);
        assert_eq!(query.filters[0].key.kind.columns(), ["id"]);
        assert_eq!(
            query.filters[0].value,
            FilterValue::Ids(BTreeSet::from([2, 4]))
        );
        let searched = parse(&LIST, Some("q=gulyas")).expect("the search box");
        assert_eq!(searched.filters.len(), 1);
        assert_eq!(searched.filters[0].key.kind.columns(), ["name"]);
        assert!(!query.in_trash() && !searched.in_trash());
        // The trash filter (ADR 0011 §8) takes the search and the sorts of
        // the live list.
        let trashed =
            parse(&LIST, Some("trashed=true&q=gulyas&sort=course")).expect("the trash filter");
        assert!(trashed.in_trash());
        assert_eq!(trashed.sort.column, "course");
        // The search, and the trash, which names no column.
        assert_eq!(trashed.filters.len(), 2);
        assert!(
            trashed
                .filters
                .iter()
                .any(|filter| filter.key.kind.columns() == ["name"])
        );
        for value in ["false", "", "1"] {
            assert!(
                parse(&LIST, Some(&format!("trashed={value}"))).is_err(),
                "trashed={value}"
            );
        }
        // No course filter, and no filter on the audit columns.
        for param in ["course", "name", "deleted", "deleted_at"] {
            assert_eq!(
                parse(&LIST, Some(&format!("{param}=x"))),
                Err(ListQueryError::UnknownFilter(param.to_owned())),
                "{param}"
            );
        }
    }

    #[test]
    fn a_day_is_named_by_its_date_as_the_admin_writes_one() {
        for ((year, month, day), expected) in [
            ((2026, 10, 24), "2026. 10. 24."),
            ((2026, 9, 1), "2026. 09. 01."),
            ((2027, 1, 4), "2027. 01. 04."),
            ((999, 12, 31), "0999. 12. 31."),
        ] {
            let date = NaiveDate::from_ymd_opt(year, month, day).expect("a date");
            assert_eq!(day_label(date), expected);
        }
    }

    #[test]
    fn a_refusal_lists_the_days_and_says_when_there_are_more() {
        let days = |total: i64, names: &[&str]| Dependents {
            total,
            names: names.iter().map(|&name| name.to_owned()).collect(),
        };
        for (listed, expected) in [
            (days(1, &["2026. 12. 14."]), "2026. 12. 14."),
            (
                days(2, &["2026. 12. 14.", "2026. 09. 01."]),
                "2026. 12. 14., 2026. 09. 01.",
            ),
            (
                days(7, &["2026. 12. 14.", "2026. 09. 01."]),
                "2026. 12. 14., 2026. 09. 01., …",
            ),
        ] {
            assert_eq!(listed_days(&listed), expected, "{listed:?}");
        }
    }

    proptest! {
        #[test]
        fn every_sort_of_the_dish_list_ends_on_the_id(
            field in proptest::sample::select(vec!["name", "course", "id"]),
            descending in any::<bool>(),
            page in 1u32..1000,
        ) {
            let order = if descending { "DESC" } else { "ASC" };
            let query: ListQuery = parse(
                &LIST,
                Some(&format!("sort={field}&order={order}&page={page}")),
            )
            .expect("accepted");
            prop_assert_eq!(query.page, page);
            prop_assert_eq!(query.order().last().map(|term| term.column), Some("id"));
        }
    }

    #[test]
    fn a_dish_is_stored_trimmed_and_otherwise_as_written() {
        let input = DishInput::check("  Gulyás  leves \n", Some(DishCourse::Soup)).expect("valid");
        assert_eq!(input.name(), "Gulyás  leves");
        assert_eq!(input.course(), DishCourse::Soup);
        // A byte-order mark pasted with the name goes, as the admin trims it.
        let pasted =
            DishInput::check("\u{feff}Rántott sajt", Some(DishCourse::MainDish)).expect("valid");
        assert_eq!(pasted.name(), "Rántott sajt");
        assert_eq!(pasted.course(), DishCourse::MainDish);
    }

    #[test]
    fn the_name_takes_one_to_sixty_four_characters() {
        let longest = "Ő".repeat(NAME_MAX_CHARS);
        assert_eq!(
            DishInput::check(&longest, Some(DishCourse::Dessert))
                .map(|input| input.name().to_owned()),
            Ok(longest.clone())
        );
        assert_eq!(
            DishInput::check(&format!("{longest}x"), Some(DishCourse::Dessert)),
            refused(NAME_FIELD, FieldRule::TooLong { max: 64 })
        );
        assert_eq!(
            DishInput::check("x", Some(DishCourse::Dessert)).map(|input| input.name().to_owned()),
            Ok("x".to_owned())
        );
        for empty in ["", "   ", "\u{a0}\n", "\u{feff}"] {
            assert_eq!(
                DishInput::check(empty, Some(DishCourse::Soup)),
                refused(NAME_FIELD, FieldRule::Required),
                "{empty:?}"
            );
        }
        assert_eq!(
            DishInput::check("Gu\0lyás", Some(DishCourse::Soup)),
            refused(NAME_FIELD, FieldRule::InvalidCharacter)
        );
    }

    #[test]
    fn the_course_is_required_and_kept_as_sent() {
        assert_eq!(
            DishInput::check("Gulyásleves", None),
            refused(COURSE_FIELD, FieldRule::Required)
        );
        for course in DishCourse::ALL {
            assert_eq!(
                DishInput::check("Gulyásleves", Some(course)).map(|input| input.course()),
                Ok(course)
            );
        }
    }

    #[test]
    fn the_name_is_checked_before_the_course() {
        // The form shows the name first; the envelope names one field.
        assert_eq!(
            DishInput::check("", None),
            refused(NAME_FIELD, FieldRule::Required)
        );
        assert_eq!(
            DishInput::check(&"x".repeat(65), None),
            refused(NAME_FIELD, FieldRule::TooLong { max: 64 })
        );
        for course in DishCourse::ALL {
            assert_eq!(
                DishInput::check(" ", Some(course)),
                refused(NAME_FIELD, FieldRule::Required)
            );
        }
    }

    #[test]
    fn the_revision_snapshot_is_version_one_of_the_name_and_the_course() {
        check_snapshot_type::<DishRevision>().expect("a valid snapshot type");
        assert_eq!(DishRevision::ENTITY_TYPE, "dishes");
        assert_eq!(DishRevision::SCHEMA_VERSION, 1);
        assert!(DishRevision::UPCASTS.is_empty());
        assert_eq!(DishRevision::REFERENCES, []);
        assert_eq!(DishRevision::RICH_TEXT_FIELDS, &[] as &[&str]);
        let revision = DishRevision {
            name: "Rántott sajt".to_owned(),
            course: DishCourse::MainDish,
        };
        let stored = snapshot_object(&revision).expect("the allow-list");
        assert_eq!(
            Value::Object(stored.clone()),
            json!({"name": "Rántott sajt", "course": "main_dish"})
        );
        assert_eq!(
            read_snapshot::<DishRevision>(1, Value::Object(stored)),
            Ok(revision)
        );
    }

    proptest! {
        #[test]
        fn an_accepted_dish_is_trimmed_and_within_every_column_limit(
            name in any::<String>(),
            course in proptest::option::of(course()),
        ) {
            if let Ok(input) = DishInput::check(&name, course) {
                prop_assert_eq!(input.name(), trim(&name));
                prop_assert!(!input.name().is_empty());
                prop_assert!(char_count(input.name()) <= NAME_MAX_CHARS);
                prop_assert!(!input.name().contains('\0'));
                prop_assert_eq!(Some(input.course()), course);
                // The CHECK of the `course` column holds.
                prop_assert!((0..=2).contains(&input.course().code()));
                // A stored dish checks again to itself.
                prop_assert_eq!(
                    DishInput::check(input.name(), Some(input.course())),
                    Ok(input.clone())
                );
            }
        }

        #[test]
        fn names_up_to_the_limit_with_a_course_are_accepted_and_longer_ones_refused(
            name in "[a-zA-ZáéíóöőúüűÁÉÍÓÖŐÚÜŰ0-9]{1,64}",
            extra in "[a-zőű]{1,20}",
            course in course(),
        ) {
            prop_assert_eq!(
                DishInput::check(&name, Some(course)).map(|input| input.name().to_owned()),
                Ok(name.clone())
            );
            prop_assert_eq!(
                DishInput::check(&name, None),
                refused(COURSE_FIELD, FieldRule::Required)
            );
            let longer = format!("{}{extra}", "a".repeat(NAME_MAX_CHARS));
            prop_assert_eq!(
                DishInput::check(&longer, Some(course)),
                refused(NAME_FIELD, FieldRule::TooLong { max: NAME_MAX_CHARS })
            );
        }

        #[test]
        fn a_course_reads_back_from_its_code_and_no_other_code_is_a_course(
            code in any::<i16>(),
        ) {
            match DishCourse::from_code(code) {
                Some(course) => prop_assert_eq!(course.code(), code),
                None => prop_assert!(!(0..=2).contains(&code)),
            }
        }

        #[test]
        fn a_revision_of_any_dish_reads_back_as_itself(
            name in any::<String>(),
            course in course(),
        ) {
            let revision = DishRevision { name, course };
            let stored = snapshot_object(&revision).expect("the allow-list");
            prop_assert_eq!(
                read_snapshot::<DishRevision>(1, Value::Object(stored)),
                Ok(revision)
            );
        }

        #[test]
        fn a_day_label_reads_back_as_its_date(
            days in 0_u64..3_000_000,
        ) {
            let date = NaiveDate::from_ymd_opt(1, 1, 1).expect("a date")
                + chrono::Days::new(days);
            let label = day_label(date);
            // The ISO date, with a full stop and a space for each hyphen and
            // a full stop at the end, which the admin's `formatDay` writes.
            prop_assert_eq!(
                &label,
                &format!("{}.", date.format("%Y-%m-%d").to_string().replace('-', ". "))
            );
            prop_assert_eq!(
                NaiveDate::parse_from_str(&label, "%Y. %m. %d."),
                Ok(date)
            );
        }

        #[test]
        fn every_day_is_listed_in_its_order_and_the_rest_only_as_dots(
            dates in proptest::collection::vec(0_u64..3_000_000, 1..=5),
            more in 0_i64..1000,
        ) {
            let start = NaiveDate::from_ymd_opt(1, 1, 1).expect("a date");
            let names: Vec<String> = dates
                .iter()
                .map(|&days| day_label(start + chrono::Days::new(days)))
                .collect();
            let total = i64::try_from(names.len()).expect("a few") + more;
            let listed = listed_days(&Dependents { total, names: names.clone() });
            let mut parts: Vec<&str> = listed.split(", ").collect();
            if more > 0 {
                prop_assert_eq!(parts.pop(), Some("…"));
            }
            prop_assert_eq!(parts, names.iter().map(String::as_str).collect::<Vec<_>>());
        }
    }
}
