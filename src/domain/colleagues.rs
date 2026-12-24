//! The pure rules of the colleagues, „munkatársak”, the school's staff
//! directory (parity COL-01, COL-02, COL-04, COL-06; ADR 0009, ADR 0011 §4,
//! ADR 0020).
//!
//! - The name order ([`NAME_ORDER_PREFIX`], [`NAME_SORT`], [`PUBLIC_ORDER`]),
//!   the five categories that the public page groups the colleagues under
//!   ([`ColleagueCategory`]), and the list contract of
//!   `GET /api/admin/colleagues` ([`LIST`]).
//! - The fields of a colleague save ([`ColleagueInput::check`]): a required
//!   name of at most 255 characters, the four free texts `jobs`, `subjects`,
//!   `roles` and `awards` of at most 2,048 characters each, the old admin's
//!   limits (parity COL-02), and a required category. The free texts keep
//!   their line breaks: the public page shows the jobs, the subjects and the
//!   roles with them, and splits the awards on them, one award per line
//!   (parity COL-04; public-api.md §6.10). An empty one is stored as NULL
//!   (SHR-09).
//! - The revision snapshot of a colleague ([`ColleagueRevision`], version 1),
//!   which every create and update writes, and the legacy import for every
//!   colleague that it brings (ADR 0011 §4).
//!
//! The image has no rule here: the upload's rules are in `super::media_rules`,
//! and an update may only name an image that the colleague has or had
//! (`models::owned_files::kept_image`). The image column joins the file-owner
//! registry ([`IMAGE_OWNER`], `super::owned_files::FILE_OWNERS`).
//!
//! The name order is the one rule that the colleagues add to the shared
//! list contract: backend2 sorted them in the Hungarian alphabet after it
//! removed a leading `Dr. `, so that the doctors stand among the other
//! names, and ADR 0020 §4 keeps that rule for the public list and for the
//! admin's. Only the exact, case-sensitive prefix is removed, once: a
//! `dr. ` stays, as in backend2. Both lists sort by one constant,
//! [`NAME_SORT`], which `models::list_page` writes into the SQL of both, so
//! they put the names in the same places. Only the tie between names that
//! are equal then is broken in opposite directions: by the id ascending in
//! public, descending in the admin.

use serde::{Deserialize, Serialize};

use super::{
    input::{self, FieldError, FieldRule},
    list_query::{Direction, FilterKey, ListSpec, OrderTerm, SortKey},
    media_rules::EntityImageFolder,
    owned_files::FileOwner,
    revision::RevisionSnapshot,
};

/// The name field of a colleague save, as the request DTO spells it
/// (`dtos::admin::colleagues::ColleagueRequest`), and the column it is
/// stored in.
pub const NAME_FIELD: &str = "name";

/// The jobs field of a colleague save, „Beosztás”, as the request DTO spells
/// it, and the column it is stored in.
pub const JOBS_FIELD: &str = "jobs";

/// The subjects field of a colleague save, as the request DTO spells it, and
/// the column it is stored in.
pub const SUBJECTS_FIELD: &str = "subjects";

/// The roles field of a colleague save, the colleague's other roles at the
/// school, as the request DTO spells it, and the column it is stored in.
pub const ROLES_FIELD: &str = "roles";

/// The category field of a colleague save, as the request DTO spells it,
/// and the column it is stored in, as its code
/// ([`ColleagueCategory::code`]).
pub const CATEGORY_FIELD: &str = "category";

/// The awards field of a colleague save, one award per line, as the request
/// DTO spells it, and the column it is stored in.
pub const AWARDS_FIELD: &str = "awards";

/// The image field of a colleague update, as the request DTO spells it
/// (`dtos::admin::colleagues::ColleagueEditRequest`), and the column it is
/// stored in: the bare file name in `colleagues_images/`.
pub const IMAGE_FIELD: &str = "image";

/// The colleagues' line of the file-owner registry
/// (`super::owned_files::FILE_OWNERS`): the image is the bare name of a file
/// in `colleagues_images/` (data-migration.md §6.5), as an author's is in
/// `authors_images/`.
pub const IMAGE_OWNER: FileOwner = FileOwner {
    entity: ColleagueRevision::ENTITY_TYPE,
    column: IMAGE_FIELD,
    folder: EntityImageFolder::ColleagueImages,
};

/// The most characters a colleague's name has, once trimmed: the limit of
/// the old admin (parity COL-02; ADR 0009, "Column types": the length limit
/// lives in domain validation, not in the schema).
pub const NAME_MAX_CHARS: usize = 255;

/// The most characters each of a colleague's free texts has, once trimmed:
/// the jobs, the subjects, the roles and the awards, the limit of the old
/// admin for each (parity COL-02).
pub const TEXT_MAX_CHARS: usize = 2048;

/// The prefix that the name order leaves out of a colleague's name before it
/// compares it, exactly as written: `Dr. ` with its capital D, its dot and
/// one space (ADR 0020 §4; research: SYNTHESIS §2.7). The one constant of
/// the rule, for the admin list ([`LIST`]) and the public one, which both read
/// it through [`NAME_SORT`].
pub const NAME_ORDER_PREFIX: &str = "Dr. ";

/// How the names of colleagues compare, in the admin list ([`LIST`]) and in
/// the public one ([`PUBLIC_ORDER`]): in the Hungarian alphabet, with one
/// leading [`NAME_ORDER_PREFIX`] left out (ADR 0020 §4). One constant for
/// both, so that a name cannot stand in two places.
pub const NAME_SORT: SortKey =
    SortKey::text_without_prefix(NAME_FIELD, NAME_FIELD, NAME_ORDER_PREFIX);

/// The name order of the public list of colleagues, `GET /api/v1/colleagues`
/// (public-api.md §7.13): [`NAME_SORT`], A to Zs. Equal names go by the id,
/// ascending, which `models::colleagues::Model::live_in_public_order` adds;
/// the admin list breaks that tie by the id descending (research: DECISIONS
/// R37 (D157)).
pub const PUBLIC_ORDER: OrderTerm = OrderTerm {
    column: NAME_SORT.column,
    collation: NAME_SORT.collation,
    direction: Direction::Asc,
};

/// The heading of the public „Munkatársak” page that a colleague is listed
/// under, the values of the `category` column (data-migration.md §6.5).
///
/// The column stores backend1's codes, 0 to 4 ([`ColleagueCategory::code`]),
/// which the table's CHECK (`colleagues_category_known`) keeps to that range
/// (ADR 0009, "Column types": a `smallint` with a CHECK, mapped to a Rust
/// enum). The order of the variants is the order of the codes, which is the
/// order of the headings on the public page.
///
/// A revision snapshot ([`ColleagueRevision`]) holds the category by its
/// name, `management` to `maintenance`, the name that the admin API sends
/// (`dtos::admin::colleagues::ColleagueCategory`), so that „Visszaállítás
/// erre a változatra” sets the form's input to what the record route would
/// send, and the history names it in Hungarian (recipe 14 step 4 of the
/// project skill).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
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

/// The text fields and the category of a colleague save, checked and
/// trimmed: what a create writes, and nothing else, and an update only the
/// image besides (parity SHR-10). The image is not one of them: an update
/// names it by its address, which the model checks against the colleague's
/// own images (`models::owned_files::kept_image`), and a new file comes with
/// its upload.
///
/// The only way to build one is [`ColleagueInput::check`], so a value that
/// reaches the model has passed every rule; its fields are private for that
/// reason.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ColleagueInput {
    /// The trimmed name, 1 to [`NAME_MAX_CHARS`] characters, without U+0000.
    name: String,
    /// The trimmed jobs, 1 to [`TEXT_MAX_CHARS`] characters, without U+0000;
    /// `None` for none, never `Some("")`.
    jobs: Option<String>,
    /// The trimmed subjects, as `jobs`.
    subjects: Option<String>,
    /// The trimmed roles, as `jobs`.
    roles: Option<String>,
    /// The heading of the public page that the colleague is listed under.
    category: ColleagueCategory,
    /// The trimmed awards, one per line, as `jobs`.
    awards: Option<String>,
}

impl ColleagueInput {
    /// Checks the fields of a colleague save, in the order the colleague
    /// form shows them, which is the old admin's, and returns the values to
    /// store.
    ///
    /// - `name`: the name as the request sent it.
    /// - `jobs`, `subjects`, `roles`: the free texts as the request sent
    ///   them; `None` when it sent `null` or left the member out.
    /// - `category`: the category as the request sent it; `None` when it
    ///   sent `null`, which is refused: every colleague is listed under one
    ///   heading of the public page (parity COL-02).
    /// - `awards`: the awards as the request sent them, one per line; `None`
    ///   as for `jobs`.
    ///
    /// Every text is trimmed at its ends and keeps its inner white space and
    /// line breaks, so the awards stay one per line (parity COL-04). A free
    /// text that is empty once trimmed is none (SHR-09).
    ///
    /// # Errors
    ///
    /// The [`FieldError`] of the first field that breaks a rule: the name
    /// (`super::input::required_text`, [`NAME_MAX_CHARS`]), the jobs, the
    /// subjects and the roles (`super::input::optional_text`,
    /// [`TEXT_MAX_CHARS`]), the category ([`FieldRule::Required`] for
    /// `None`), then the awards (`super::input::optional_text`,
    /// [`TEXT_MAX_CHARS`]).
    pub fn check(
        name: &str,
        jobs: Option<&str>,
        subjects: Option<&str>,
        roles: Option<&str>,
        category: Option<ColleagueCategory>,
        awards: Option<&str>,
    ) -> Result<Self, FieldError> {
        Ok(Self {
            name: input::required_text(NAME_FIELD, name, NAME_MAX_CHARS)?,
            jobs: input::optional_text(JOBS_FIELD, jobs, TEXT_MAX_CHARS)?,
            subjects: input::optional_text(SUBJECTS_FIELD, subjects, TEXT_MAX_CHARS)?,
            roles: input::optional_text(ROLES_FIELD, roles, TEXT_MAX_CHARS)?,
            category: category
                .ok_or_else(|| FieldError::new(CATEGORY_FIELD, FieldRule::Required))?,
            awards: input::optional_text(AWARDS_FIELD, awards, TEXT_MAX_CHARS)?,
        })
    }

    /// The checked name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The checked jobs, `None` (stored as NULL) for none.
    #[must_use]
    pub fn jobs(&self) -> Option<&str> {
        self.jobs.as_deref()
    }

    /// The checked subjects, `None` (stored as NULL) for none.
    #[must_use]
    pub fn subjects(&self) -> Option<&str> {
        self.subjects.as_deref()
    }

    /// The checked roles, `None` (stored as NULL) for none.
    #[must_use]
    pub fn roles(&self) -> Option<&str> {
        self.roles.as_deref()
    }

    /// The checked category.
    #[must_use]
    pub const fn category(&self) -> ColleagueCategory {
        self.category
    }

    /// The checked awards, one per line, `None` (stored as NULL) for none.
    #[must_use]
    pub fn awards(&self) -> Option<&str> {
        self.awards.as_deref()
    }
}

/// The revision snapshot of a colleague (ADR 0011 §4), version 1: the fields
/// as stored after the save, the category by its name
/// ([`ColleagueCategory`] says why).
///
/// The image is the column of a colleague's owned file ([`IMAGE_OWNER`] in
/// `super::owned_files::FILE_OWNERS`; ADR 0011 §6): a purge will find the
/// files of a colleague's earlier images only in its revisions, and the
/// first revision of a colleague that the legacy import brings holds the
/// colleague's image (data-migration.md §6.5).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ColleagueRevision {
    /// The colleague's name, a `Dr. ` included.
    pub name: String,
    /// The colleague's jobs, or `None` for none.
    pub jobs: Option<String>,
    /// The subjects the colleague teaches, or `None` for none.
    pub subjects: Option<String>,
    /// The colleague's other roles at the school, or `None` for none.
    pub roles: Option<String>,
    /// The heading of the public page that the colleague is listed under.
    pub category: ColleagueCategory,
    /// The colleague's awards, one per line, or `None` for none.
    pub awards: Option<String>,
    /// The colleague's image as the column stores it, the bare file name in
    /// `colleagues_images/`, or `None` for none.
    pub image: Option<String>,
}

impl RevisionSnapshot for ColleagueRevision {
    const ENTITY_TYPE: &'static str = "colleagues";
    const SCHEMA_VERSION: i32 = 1;
    const FIELDS: &'static [&'static str] = &[
        NAME_FIELD,
        JOBS_FIELD,
        SUBJECTS_FIELD,
        ROLES_FIELD,
        CATEGORY_FIELD,
        AWARDS_FIELD,
        IMAGE_FIELD,
    ];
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
/// - Filters: `id`, for ra-core's `getMany`; the search box, `q`, over the
///   name and the jobs, the columns backend1's search box covered
///   (ADR 0020 §3, parity COL-01; SHR-04), so a search for `Dr` finds the
///   doctors: the search reads the name as stored, prefix included; and
///   `trashed`, the colleagues in the trash instead of the live ones
///   (ADR 0011 §8), with the same sorts and search.
///
/// The field names are those of the colleague DTO
/// (`dtos::admin::colleagues::ColleagueResponse`), because ra-core sorts on
/// a record's fields, and each is also the column's name.
pub const LIST: ListSpec = ListSpec {
    sort_keys: &[
        NAME_SORT,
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
        FilterKey::trash(),
    ],
};

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::{Value, json};

    use super::*;
    use crate::domain::{
        input::{char_count, trim},
        list_query::{Collation, ListQueryError, OrderTerm, TIE_BREAK, parse},
        owned_files::{FILE_OWNERS, snapshot_owners},
        revision::{check_snapshot_type, read_snapshot, snapshot_object},
    };

    #[test]
    fn the_name_order_leaves_out_the_exact_dr_prefix_of_adr_0020() {
        assert_eq!(NAME_ORDER_PREFIX, "Dr. ");
        let name = Collation::HungarianWithoutPrefix(NAME_ORDER_PREFIX);
        assert_eq!(name.sort_text("Dr. Kovács Anna"), "Kovács Anna");
        assert_eq!(name.sort_text("dr. Kovács Anna"), "dr. Kovács Anna");
    }

    #[test]
    fn the_public_list_compares_the_names_as_the_admin_list_does() {
        // public-api.md §7.13, ADR 0020 §4: one expression for both lists.
        // Only the tie-break after it differs, and the model adds the public
        // one.
        let admin = parse(&LIST, None).expect("the default").order();
        assert_eq!(admin, [PUBLIC_ORDER, TIE_BREAK]);
        assert_eq!(
            PUBLIC_ORDER,
            OrderTerm {
                column: "name",
                collation: Collation::HungarianWithoutPrefix("Dr. "),
                direction: Direction::Asc,
            }
        );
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
    fn the_list_reads_colleagues_by_id_searches_them_and_lists_the_trash() {
        let query = parse(&LIST, Some("id=4&id=2")).expect("getMany");
        assert_eq!(query.filters.len(), 1);
        assert_eq!(query.filters[0].key.kind.columns(), ["id"]);
        let searched = parse(&LIST, Some("q=igazgato")).expect("the search box");
        assert_eq!(searched.filters.len(), 1);
        assert_eq!(searched.filters[0].key.kind.columns(), ["name", "jobs"]);
        assert!(!query.in_trash() && !searched.in_trash());
        // The trash filter (ADR 0011 §8) takes the search and the sorts of
        // the live list, the name order without „Dr. ” included.
        let trashed =
            parse(&LIST, Some("trashed=true&q=igazgato&sort=category")).expect("the trash filter");
        assert!(trashed.in_trash());
        assert_eq!(trashed.sort.column, "category");
        for value in ["false", "", "1"] {
            assert!(
                parse(&LIST, Some(&format!("trashed={value}"))).is_err(),
                "trashed={value}"
            );
        }
        // The list has no category filter: the public page groups by it, the
        // admin sorts by it.
        for param in ["name", "category", "deleted", "deleted_at"] {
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

    /// The refusal of `field` for `rule`.
    fn refused(field: &'static str, rule: FieldRule) -> Result<ColleagueInput, FieldError> {
        Err(FieldError::new(field, rule))
    }

    /// A save of `name` with the category of a teacher and no free text.
    fn named(name: &str) -> Result<ColleagueInput, FieldError> {
        ColleagueInput::check(
            name,
            None,
            None,
            None,
            Some(ColleagueCategory::Teachers),
            None,
        )
    }

    /// A save with `text` in the free text `field` and a valid name and
    /// category.
    fn with_text(field: &str, text: Option<&str>) -> Result<ColleagueInput, FieldError> {
        let at = |name: &str| if field == name { text } else { None };
        ColleagueInput::check(
            "Alma Próba",
            at(JOBS_FIELD),
            at(SUBJECTS_FIELD),
            at(ROLES_FIELD),
            Some(ColleagueCategory::Teachers),
            at(AWARDS_FIELD),
        )
    }

    /// The free text `field` of `input`.
    fn text_of<'a>(input: &'a ColleagueInput, field: &str) -> Option<&'a str> {
        match field {
            JOBS_FIELD => input.jobs(),
            SUBJECTS_FIELD => input.subjects(),
            ROLES_FIELD => input.roles(),
            AWARDS_FIELD => input.awards(),
            _ => panic!("no free text {field}"),
        }
    }

    /// The four free texts, in the order of the form.
    const TEXT_FIELDS: [&str; 4] = [JOBS_FIELD, SUBJECTS_FIELD, ROLES_FIELD, AWARDS_FIELD];

    #[test]
    fn a_colleague_is_stored_trimmed_with_its_line_breaks() {
        // COL-04: the awards stay one per line; the inner white space of
        // every text is kept.
        let input = ColleagueInput::check(
            "\u{feff} Dr. Alma  Próba \n",
            Some(" Igazgató\nOsztályfőnök \t"),
            Some("Matematika,  fizika"),
            Some("\r\nDiákönkormányzat"),
            Some(ColleagueCategory::Management),
            Some("\nElső díj\nMásodik díj\r\n\nHarmadik díj\n\n"),
        )
        .expect("valid");
        assert_eq!(input.name(), "Dr. Alma  Próba");
        assert_eq!(input.jobs(), Some("Igazgató\nOsztályfőnök"));
        assert_eq!(input.subjects(), Some("Matematika,  fizika"));
        assert_eq!(input.roles(), Some("Diákönkormányzat"));
        assert_eq!(input.category(), ColleagueCategory::Management);
        assert_eq!(
            input.awards(),
            Some("Első díj\nMásodik díj\r\n\nHarmadik díj")
        );
    }

    #[test]
    fn an_empty_free_text_is_none() {
        // SHR-09: "no value" has one stored form, NULL.
        for field in TEXT_FIELDS {
            for empty in [
                None,
                Some(""),
                Some("  \t"),
                Some("\r\n"),
                Some("\u{a0}\u{feff}"),
            ] {
                let input = with_text(field, empty).expect("valid");
                assert_eq!(text_of(&input, field), None, "{field} {empty:?}");
            }
        }
    }

    #[test]
    fn the_name_takes_1_to_255_characters_and_each_free_text_up_to_2048() {
        // Two bytes each: the limits count characters.
        let name = "Ő".repeat(NAME_MAX_CHARS);
        assert_eq!(named(&format!(" {name} ")).expect("valid").name(), name);
        assert!(named("x").is_ok());
        assert_eq!(
            named(&format!("{name}x")),
            refused(NAME_FIELD, FieldRule::TooLong { max: 255 })
        );
        for empty in ["", "   ", "\u{a0}\n", "\u{feff}"] {
            assert_eq!(
                named(empty),
                refused(NAME_FIELD, FieldRule::Required),
                "{empty:?}"
            );
        }
        let text = "ű".repeat(TEXT_MAX_CHARS);
        for field in TEXT_FIELDS {
            let longest = with_text(field, Some(&format!("\n{text} "))).expect(field);
            assert_eq!(text_of(&longest, field), Some(text.as_str()), "{field}");
            assert_eq!(
                with_text(field, Some(&format!("{text}x"))),
                refused(field, FieldRule::TooLong { max: 2048 }),
                "{field}"
            );
        }
    }

    #[test]
    fn the_category_is_required() {
        // COL-02: every colleague is listed under one heading.
        assert_eq!(
            ColleagueInput::check("Alma Próba", None, None, None, None, None),
            refused(CATEGORY_FIELD, FieldRule::Required)
        );
        for category in ColleagueCategory::ALL {
            let input = ColleagueInput::check("Alma", None, None, None, Some(category), None)
                .expect("valid");
            assert_eq!(input.category(), category);
        }
    }

    #[test]
    fn u0000_is_refused_in_every_text_field() {
        assert_eq!(
            named("Al\0ma"),
            refused(NAME_FIELD, FieldRule::InvalidCharacter)
        );
        for field in TEXT_FIELDS {
            let refusal = with_text(field, Some("Első\0díj")).expect_err(field);
            assert_eq!(refusal.field, field);
            assert_eq!(refusal.rule, FieldRule::InvalidCharacter, "{field}");
        }
    }

    #[test]
    fn the_fields_are_checked_in_the_order_of_the_form() {
        // The envelope names one field: the first that the form shows.
        let long = "ű".repeat(TEXT_MAX_CHARS + 1);
        let long = Some(long.as_str());
        for (name, jobs, subjects, roles, category, awards, field) in [
            ("", long, long, long, None, long, NAME_FIELD),
            ("Alma", long, long, long, None, long, JOBS_FIELD),
            ("Alma", None, long, long, None, long, SUBJECTS_FIELD),
            ("Alma", None, None, long, None, long, ROLES_FIELD),
            ("Alma", None, None, None, None, long, CATEGORY_FIELD),
            (
                "Alma",
                None,
                None,
                None,
                Some(ColleagueCategory::Teachers),
                long,
                AWARDS_FIELD,
            ),
        ] {
            let refusal = ColleagueInput::check(name, jobs, subjects, roles, category, awards)
                .expect_err(field);
            assert_eq!(refusal.field, field);
        }
    }

    #[test]
    fn a_category_is_named_in_a_snapshot_as_the_admin_api_names_it() {
        // ADR 0005: the wire's names, which the revert sets into the form.
        let names: Vec<Value> = ColleagueCategory::ALL
            .into_iter()
            .map(|category| serde_json::to_value(category).expect("serialisable"))
            .collect();
        assert_eq!(
            names,
            [
                json!("management"),
                json!("teachers"),
                json!("lecturers"),
                json!("administration"),
                json!("maintenance"),
            ]
        );
        for (category, name) in ColleagueCategory::ALL.into_iter().zip(&names) {
            assert_eq!(
                serde_json::from_value::<ColleagueCategory>(name.clone()).expect("readable"),
                category
            );
        }
        // The stored code is no name.
        assert!(serde_json::from_value::<ColleagueCategory>(json!(1)).is_err());
        assert!(serde_json::from_value::<ColleagueCategory>(json!("Teachers")).is_err());
    }

    #[test]
    fn the_revision_snapshot_is_version_one_of_every_field_and_the_image() {
        check_snapshot_type::<ColleagueRevision>().expect("a valid snapshot type");
        assert_eq!(ColleagueRevision::ENTITY_TYPE, "colleagues");
        assert_eq!(ColleagueRevision::SCHEMA_VERSION, 1);
        let revision = ColleagueRevision {
            name: "Dr. Alma Próba".to_owned(),
            jobs: Some("Igazgató".to_owned()),
            subjects: None,
            roles: None,
            category: ColleagueCategory::Management,
            awards: Some("Első díj\nMásodik díj".to_owned()),
            image: Some("0f1e.png".to_owned()),
        };
        // No value is `null`, never a missing member.
        assert_eq!(
            Value::Object(snapshot_object(&revision).expect("the allow-list")),
            json!({
                "name": "Dr. Alma Próba",
                "jobs": "Igazgató",
                "subjects": null,
                "roles": null,
                "category": "management",
                "awards": "Első díj\nMásodik díj",
                "image": "0f1e.png",
            })
        );
    }

    #[test]
    fn the_colleagues_own_the_files_of_their_image_column_and_their_snapshot_holds_it() {
        // The worker checks a file of `colleagues_images/` against this line
        // only, and a purge reads the column's files from every revision
        // (ADR 0011 §6), so it refuses a snapshot type without the column.
        assert_eq!(
            IMAGE_OWNER,
            FileOwner {
                entity: "colleagues",
                column: "image",
                folder: EntityImageFolder::ColleagueImages,
            }
        );
        assert!(FILE_OWNERS.contains(&IMAGE_OWNER));
        let owners = snapshot_owners(
            FILE_OWNERS,
            ColleagueRevision::ENTITY_TYPE,
            ColleagueRevision::FIELDS,
        )
        .expect("every column");
        assert_eq!(owners, [IMAGE_OWNER]);
    }

    /// Any category.
    fn any_category() -> impl Strategy<Value = ColleagueCategory> {
        proptest::sample::select(ColleagueCategory::ALL.to_vec())
    }

    proptest! {
        #[test]
        fn an_accepted_colleague_is_trimmed_and_within_every_limit(
            name in any::<String>(),
            texts in proptest::array::uniform4(any::<Option<String>>()),
            category in proptest::option::of(any_category()),
        ) {
            let [jobs, subjects, roles, awards] = &texts;
            let checked = ColleagueInput::check(
                &name,
                jobs.as_deref(),
                subjects.as_deref(),
                roles.as_deref(),
                category,
                awards.as_deref(),
            );
            if let Ok(input) = checked {
                prop_assert_eq!(input.name(), trim(&name));
                prop_assert!((1..=NAME_MAX_CHARS).contains(&char_count(input.name())));
                prop_assert_eq!(Some(input.category()), category);
                for (field, raw) in TEXT_FIELDS.into_iter().zip(&texts) {
                    let expected = raw.as_deref().map(trim).filter(|text| !text.is_empty());
                    prop_assert_eq!(text_of(&input, field), expected);
                    prop_assert!(
                        text_of(&input, field).is_none_or(|text| char_count(text) <= TEXT_MAX_CHARS)
                    );
                }
                // A stored colleague checks again to itself.
                prop_assert_eq!(
                    ColleagueInput::check(
                        input.name(),
                        input.jobs(),
                        input.subjects(),
                        input.roles(),
                        Some(input.category()),
                        input.awards(),
                    ),
                    Ok(input.clone())
                );
            }
        }

        #[test]
        fn a_free_text_is_refused_exactly_above_its_limit(
            field in proptest::sample::select(TEXT_FIELDS.to_vec()),
            length in 1_usize..4096,
        ) {
            prop_assert_eq!(
                with_text(field, Some(&"ű".repeat(length))).is_ok(),
                length <= TEXT_MAX_CHARS
            );
        }

        #[test]
        fn line_breaks_inside_the_awards_are_kept(
            lines in proptest::collection::vec("[a-zA-ZáéíóöőúüűÁÉ ]{0,20}", 1..8),
            ending in proptest::sample::select(vec!["\n", "\r\n"]),
        ) {
            // COL-04: the public page splits the awards on their line breaks.
            let awards = lines.join(ending);
            let input = with_text(AWARDS_FIELD, Some(&awards)).expect("valid");
            let expected = trim(&awards);
            prop_assert_eq!(input.awards(), (!expected.is_empty()).then_some(expected));
        }

        #[test]
        fn a_revision_of_any_colleague_reads_back_as_itself(
            name in any::<String>(),
            texts in proptest::array::uniform4(any::<Option<String>>()),
            category in any_category(),
            image in any::<Option<String>>(),
        ) {
            let [jobs, subjects, roles, awards] = texts;
            let revision = ColleagueRevision { name, jobs, subjects, roles, category, awards, image };
            let stored = snapshot_object(&revision).expect("the allow-list");
            prop_assert_eq!(
                read_snapshot::<ColleagueRevision>(1, Value::Object(stored)),
                Ok(revision)
            );
        }
    }
}
