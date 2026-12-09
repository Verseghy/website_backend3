//! The pure rules of authors, „szerzők” (parity AUT-01 to AUT-03; ADR 0009,
//! ADR 0011 §4, ADR 0020).
//!
//! - The list contract of `GET /api/admin/authors` ([`LIST`]): the fields a
//!   list of authors may be sorted on and the filters it takes.
//! - The fields of an author save ([`AuthorInput::check`]): a required name
//!   and an optional short description, checked with the shared input rules
//!   of `super::input`. The description is the first optional text field: an
//!   empty one is stored as NULL, never as `''` (SHR-09). The limits are the
//!   legacy ones (AUT-02).
//! - The revision snapshot of an author ([`AuthorRevision`], version 1), which
//!   every create and update writes, and the legacy import for every author
//!   it brings (ADR 0011 §4; `super::import_mysql::authors`).
//!
//! The image has no rule here: the upload's are `super::media_rules`', and an
//! update may only name an image that the author has or had
//! (`models::owned_files::kept_image`).

use serde::{Deserialize, Serialize};

use super::{
    input::{self, FieldError},
    list_query::{Direction, FilterKey, ListSpec, SortKey},
    media_rules::EntityImageFolder,
    owned_files::FileOwner,
    revision::RevisionSnapshot,
};

/// The name field of an author save, as the request DTO spells it
/// (`dtos::admin::authors::AuthorRequest`), and the column it is stored in.
pub const NAME_FIELD: &str = "name";

/// The description field of an author save, as the request DTO spells it,
/// and the column it is stored in.
pub const DESCRIPTION_FIELD: &str = "description";

/// The image field of an author update, as the request DTO spells it
/// (`dtos::admin::authors::AuthorEditRequest`), and the column it is stored
/// in.
pub const IMAGE_FIELD: &str = "image";

/// The authors' line of the file-owner registry
/// (`super::owned_files::FILE_OWNERS`): the image is the bare name of a file
/// in `authors_images/`.
pub const IMAGE_OWNER: FileOwner = FileOwner {
    entity: AuthorRevision::ENTITY_TYPE,
    column: IMAGE_FIELD,
    folder: EntityImageFolder::AuthorImages,
};

/// The most characters an author's name has, once trimmed: the limit of the
/// old admin (parity AUT-02; ADR 0009, "Column types": the length limit lives
/// in domain validation, not in the schema).
pub const NAME_MAX_CHARS: usize = 255;

/// The most characters an author's description has, once trimmed: the limit
/// of the old admin (parity AUT-02).
pub const DESCRIPTION_MAX_CHARS: usize = 1024;

/// The text fields of an author save, checked and trimmed. A create writes
/// nothing else, and an update only the image besides (parity SHR-10).
///
/// The only way to build one is [`AuthorInput::check`], so a value that
/// reaches the model has passed every rule; its fields are private for that
/// reason.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthorInput {
    /// The trimmed name, 1 to [`NAME_MAX_CHARS`] characters, without U+0000.
    name: String,
    /// The trimmed description, 1 to [`DESCRIPTION_MAX_CHARS`] characters,
    /// without U+0000; `None` for no description, never `Some("")`.
    description: Option<String>,
}

impl AuthorInput {
    /// Checks the fields of an author save, in the order the author form
    /// shows them, and returns the values to store.
    ///
    /// - `name`: the name as the request sent it.
    /// - `description`: the description as the request sent it; `None` when
    ///   it sent `null` or left the member out.
    ///
    /// Both are trimmed, and keep their inner white space and line breaks. A
    /// description that is empty once trimmed is none (SHR-09).
    ///
    /// # Errors
    ///
    /// The [`FieldError`] of the first field that breaks a rule: the name
    /// (`super::input::required_text`, [`NAME_MAX_CHARS`]), then the
    /// description (`super::input::optional_text`,
    /// [`DESCRIPTION_MAX_CHARS`]).
    pub fn check(name: &str, description: Option<&str>) -> Result<Self, FieldError> {
        Ok(Self {
            name: input::required_text(NAME_FIELD, name, NAME_MAX_CHARS)?,
            description: input::optional_text(
                DESCRIPTION_FIELD,
                description,
                DESCRIPTION_MAX_CHARS,
            )?,
        })
    }

    /// The checked name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The checked description, `None` (stored as NULL) for none.
    #[must_use]
    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }
}

/// The revision snapshot of an author (ADR 0011 §4), version 1: the fields as
/// stored after the save.
///
/// The image is an owned file's column (`super::owned_files::FILE_OWNERS`),
/// and a purge finds the files of an author's earlier images only in its
/// revisions (ADR 0011 §6). The first revision of an author that the legacy
/// import brings holds the author's image, and the import looks for its file
/// there (data-migration.md §10, V7).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AuthorRevision {
    /// The author's name.
    pub name: String,
    /// The author's short description, or `None` for none.
    pub description: Option<String>,
    /// The author's image as the column stores it, the bare file name in
    /// `authors_images/`, or `None` for none.
    pub image: Option<String>,
}

impl RevisionSnapshot for AuthorRevision {
    const ENTITY_TYPE: &'static str = "authors";
    const SCHEMA_VERSION: i32 = 1;
    const FIELDS: &'static [&'static str] = &[NAME_FIELD, DESCRIPTION_FIELD, IMAGE_FIELD];
}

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
///   `getMany` for the author picker; the search box, `q`, over the name
///   and the description (AUT-01, "search by name and description"; SHR-04);
///   and `trashed`, the „Lomtár” filter (ADR 0011 §8).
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
        FilterKey::trash(),
    ],
};

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::{Value, json};

    use super::*;
    use crate::domain::{
        input::{FieldRule, char_count, trim},
        list_query::{Collation, ListQueryError, OrderTerm, TIE_BREAK, parse},
        owned_files::{FILE_OWNERS, snapshot_owners},
        revision::{check_snapshot_type, read_snapshot, snapshot_object},
    };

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
    fn the_ids_the_search_box_and_the_trash_filter_the_authors_and_nothing_else() {
        let query = parse(&LIST, Some("id=4&id=2")).expect("the picker's getMany");
        assert_eq!(query.filters.len(), 1);
        assert_eq!(query.filters[0].key.kind.columns(), ["id"]);
        let searched = parse(&LIST, Some("q=szakkor")).expect("the search box");
        assert_eq!(searched.filters.len(), 1);
        assert_eq!(
            searched.filters[0].key.kind.columns(),
            ["name", "description"]
        );
        assert!(!query.in_trash() && !searched.in_trash());
        let trashed = parse(&LIST, Some("trashed=true&q=szakkor")).expect("the trash filter");
        assert!(trashed.in_trash());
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

    /// The refusal of `field` for `rule`.
    fn refused(field: &'static str, rule: FieldRule) -> Result<AuthorInput, FieldError> {
        Err(FieldError::new(field, rule))
    }

    #[test]
    fn an_author_is_stored_trimmed_and_otherwise_as_written() {
        let input = AuthorInput::check("\u{feff} Alma  szakkör \n", Some("\tElső sor\n\nMásodik "))
            .expect("valid");
        assert_eq!(input.name(), "Alma  szakkör");
        assert_eq!(input.description(), Some("Első sor\n\nMásodik"));
    }

    #[test]
    fn an_empty_description_is_none() {
        // SHR-09: "no description" has one stored form, NULL.
        for empty in [
            None,
            Some(""),
            Some("  \t"),
            Some("\r\n"),
            Some("\u{a0}\u{feff}"),
        ] {
            let input = AuthorInput::check("Alma szakkör", empty).expect("valid");
            assert_eq!(input.description(), None, "{empty:?}");
        }
    }

    #[test]
    fn the_name_takes_1_to_255_characters_and_the_description_up_to_1024() {
        // Two bytes each: the limits count characters.
        let (name, description) = ("Ő".repeat(255), "ű".repeat(1024));
        let longest = AuthorInput::check(&name, Some(&format!(" {description} "))).expect("valid");
        assert_eq!(longest.name(), name);
        assert_eq!(longest.description(), Some(description.as_str()));
        assert!(AuthorInput::check("x", Some("y")).is_ok());

        assert_eq!(
            AuthorInput::check(&format!("{name}x"), None),
            refused(NAME_FIELD, FieldRule::TooLong { max: 255 })
        );
        assert_eq!(
            AuthorInput::check("x", Some(&format!("{description}x"))),
            refused(DESCRIPTION_FIELD, FieldRule::TooLong { max: 1024 })
        );
        for empty in ["", "   ", "\u{a0}\n", "\u{feff}"] {
            assert_eq!(
                AuthorInput::check(empty, None),
                refused(NAME_FIELD, FieldRule::Required),
                "{empty:?}"
            );
        }
    }

    #[test]
    fn u0000_is_refused_in_both_fields_the_name_first() {
        assert_eq!(
            AuthorInput::check("Al\0ma", Some("Di\0ákok")),
            refused(NAME_FIELD, FieldRule::InvalidCharacter)
        );
        assert_eq!(
            AuthorInput::check("Alma", Some("Di\0ákok")),
            refused(DESCRIPTION_FIELD, FieldRule::InvalidCharacter)
        );
    }

    #[test]
    fn the_revision_snapshot_is_version_one_of_the_name_the_description_and_the_image() {
        check_snapshot_type::<AuthorRevision>().expect("a valid snapshot type");
        assert_eq!(AuthorRevision::ENTITY_TYPE, "authors");
        assert_eq!(AuthorRevision::SCHEMA_VERSION, 1);
        let revision = AuthorRevision {
            name: "Alma szakkör".to_owned(),
            description: None,
            image: Some("0f1e.png".to_owned()),
        };
        // No value is `null`, never a missing member.
        assert_eq!(
            Value::Object(snapshot_object(&revision).expect("the allow-list")),
            json!({"name": "Alma szakkör", "description": null, "image": "0f1e.png"})
        );
    }

    #[test]
    fn the_snapshot_holds_every_owned_file_column_of_the_authors() {
        // A purge reads the files of earlier images from the revisions
        // (ADR 0011 §6), and refuses a snapshot type without the column.
        let owners = snapshot_owners(
            FILE_OWNERS,
            AuthorRevision::ENTITY_TYPE,
            AuthorRevision::FIELDS,
        )
        .expect("every column");
        assert_eq!(
            owners.iter().map(|owner| owner.column).collect::<Vec<_>>(),
            ["image"]
        );
    }

    proptest! {
        #[test]
        fn an_accepted_author_is_trimmed_and_within_every_limit(
            name in any::<String>(),
            description in any::<Option<String>>(),
        ) {
            if let Ok(input) = AuthorInput::check(&name, description.as_deref()) {
                prop_assert_eq!(input.name(), trim(&name));
                prop_assert!((1..=NAME_MAX_CHARS).contains(&char_count(input.name())));
                let expected = description.as_deref().map(trim).filter(|text| !text.is_empty());
                prop_assert_eq!(input.description(), expected);
                prop_assert!(
                    input.description().is_none_or(|text| char_count(text) <= DESCRIPTION_MAX_CHARS)
                );
                // A stored author checks again to itself.
                prop_assert_eq!(
                    AuthorInput::check(input.name(), input.description()),
                    Ok(input.clone())
                );
            }
        }

        #[test]
        fn a_description_is_refused_exactly_above_its_limit(length in 1_usize..2048) {
            prop_assert_eq!(
                AuthorInput::check("Alma", Some(&"ű".repeat(length))).is_ok(),
                length <= DESCRIPTION_MAX_CHARS
            );
        }

        #[test]
        fn a_revision_of_any_author_reads_back_as_itself(
            name in any::<String>(),
            description in any::<Option<String>>(),
            image in any::<Option<String>>(),
        ) {
            let revision = AuthorRevision { name, description, image };
            let stored = snapshot_object(&revision).expect("the allow-list");
            prop_assert_eq!(
                read_snapshot::<AuthorRevision>(1, Value::Object(stored)),
                Ok(revision)
            );
        }
    }
}
