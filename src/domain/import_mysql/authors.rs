//! The pure part of the authors step (docs/design/data-migration.md §6.4):
//! from a row of the legacy `posts_authors` to a row of `authors`.
//!
//! `id`, `name`, `description` and `image` are copied verbatim (§5.3), and
//! the step adds `snapshot_at` as `created_at` and `updated_at`, because
//! `posts_authors` has no timestamps (§5.2). One value changes: a description
//! that is empty or only white space becomes NULL, the one form of "no
//! description" that backend3 stores (parity SHR-09).
//!
//! The copied texts still have to meet the author rules of
//! [`crate::domain::authors`], which every admin save meets, with the two
//! differences that the specification makes for an imported row: nothing is
//! trimmed, and a text over its length limit is imported and reported, not
//! refused (§4.3, §5.3: `Exemption::LengthLimit`). The next save in the admin
//! asks for a shorter one.
//!
//! The image is no rule of the row: whether its file exists is V7, which the
//! table writer checks ([`super::files`]).
//!
//! **The generic author** ([`GENERIC_AUTHOR_NAME`]) is the one row that need
//! not come from the legacy table. When D2 gives it to a post
//! ([`super::published_posts`], §8.1), it is the author of exactly that name
//! if the source has one ([`generic_author`]); otherwise the step adds one
//! ([`LegacyAuthor::generic`]), without a description and a photo, under the
//! id that the table's sequence gives first (§5.1). It is never added
//! without a post that needs it.
//!
//! The name is compared byte for byte. An author whose name differs in case,
//! in an accent or in white space is another author: it stays as it is, and
//! the generic one is added beside it. No rule of the target forbids that,
//! because an author's name is not unique (ADR 0009), and the report lists
//! the added row. An author in the trash cannot be in the way either: the
//! legacy table has no trash, and `authors` is empty before the import.

use std::{collections::BTreeSet, num::NonZeroU32};

use chrono::{DateTime, Utc};

use super::{
    digests::{DigestColumn, DigestValue, DigestedTable, ExpectedCell, RowDetail},
    tables::ExemptedRow,
};
use crate::domain::{
    authors::{
        AuthorRevision, DESCRIPTION_FIELD, DESCRIPTION_MAX_CHARS, NAME_FIELD, NAME_MAX_CHARS,
    },
    input::{self, FieldError},
};

/// The legacy table of the authors.
pub const LEGACY_TABLE: &str = "posts_authors";

/// The name of the generic author, which D2 gives a published post whose
/// author nobody knows (data-migration.md §8.1): the editorial staff.
pub const GENERIC_AUTHOR_NAME: &str = "Szerkesztőség";

/// How V4 compares `authors` ([`LegacyAuthor::expected_cells`]). The rows are
/// listed in the report: the website shows an author, name, introduction and
/// photo, beside each published post. An author without one is the exception:
/// for that row the digest confirms a name to somebody who has the private
/// report and already guesses it (data-migration.md §11.3 weighs this).
pub const DIGESTS: DigestedTable = DigestedTable {
    table: "authors",
    key: &["id"],
    columns: &[
        DigestColumn::source("id"),
        DigestColumn::source(NAME_FIELD),
        DigestColumn::transform(DESCRIPTION_FIELD),
        DigestColumn::source("image"),
        DigestColumn::transform("created_at"),
        DigestColumn::transform("updated_at"),
        DigestColumn::transform("created_by"),
        DigestColumn::transform("updated_by"),
        DigestColumn::transform("deleted_at"),
        DigestColumn::transform("deleted_by"),
    ],
    detail: RowDetail::Listed,
};

/// A row of the legacy `posts_authors`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyAuthor {
    /// The author's id, which it keeps.
    pub id: NonZeroU32,
    /// The name, as stored.
    pub name: String,
    /// The short description, as stored.
    pub description: Option<String>,
    /// The bare file name of the photo in `authors_images/`, as stored.
    pub image: Option<String>,
}

/// What the authors step wrote, for the posts that D2 gives an author
/// (`super::published_posts::ChosenAuthors::resolve`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportedAuthors {
    /// The ids of the legacy authors in `authors`: every one that no rule
    /// refused. An entry can name these. A generic author that the step added
    /// is not among them, because `posts_authors` does not have it.
    pub legacy: BTreeSet<i64>,
    /// The ids of the rows that a dry run left out, because a rule of the
    /// target refuses them.
    pub refused: BTreeSet<i64>,
    /// The id of the generic author, which the source has or the step added,
    /// or `None` when no post needs it.
    pub generic: Option<i64>,
}

/// The author of the source that is the generic one: the author called exactly
/// [`GENERIC_AUTHOR_NAME`], the one with the lowest id if there are several
/// (which of several is meant is awaiting the maintainer). `None` when there
/// is none, so that the import has to add it.
///
/// - `authors`: every author of the source.
#[must_use]
pub fn generic_author(authors: &[LegacyAuthor]) -> Option<NonZeroU32> {
    authors
        .iter()
        .filter(|author| author.name == GENERIC_AUTHOR_NAME)
        .map(|author| author.id)
        .min()
}

impl LegacyAuthor {
    /// The generic author that the import adds: the name alone, with no
    /// description and no photo (data-migration.md §6.4). It takes the form of
    /// a legacy row, so that the row, its revision and what V4 expects of it
    /// are made as every other author's are.
    ///
    /// - `id`: the id that the table's sequence gives first (§5.1).
    #[must_use]
    pub fn generic(id: NonZeroU32) -> Self {
        Self {
            id,
            name: GENERIC_AUTHOR_NAME.to_owned(),
            description: None,
            image: None,
        }
    }

    /// Checks the author against the rules of an author save, as the module
    /// documentation says, and returns the rules it is exempted from.
    ///
    /// # Errors
    ///
    /// The [`FieldError`] of the first field that breaks a rule the import
    /// keeps: a name that is empty or only white space.
    pub fn check(&self) -> Result<Vec<ExemptedRow>, FieldError> {
        // No limit here: the length is the one rule that is only reported.
        input::required_text(NAME_FIELD, &self.name, usize::MAX)?;
        let description = self.description.as_deref();
        input::optional_text(DESCRIPTION_FIELD, description, usize::MAX)?;
        let name = ExemptedRow::over_length(self.id, NAME_FIELD, &self.name, NAME_MAX_CHARS);
        let description = description.and_then(|text| {
            ExemptedRow::over_length(self.id, DESCRIPTION_FIELD, text, DESCRIPTION_MAX_CHARS)
        });
        Ok(name.into_iter().chain(description).collect())
    }

    /// The imported state of the author, which the row and its `import`
    /// revision hold (data-migration.md §5.4).
    #[must_use]
    pub fn revision_snapshot(&self) -> AuthorRevision {
        AuthorRevision {
            name: self.name.clone(),
            description: self
                .description
                .clone()
                .filter(|text| !input::trim(text).is_empty()),
            image: self.image.clone(),
        }
    }

    /// What V4 expects the author's row to hold, in the order of
    /// [`DIGESTS`].
    ///
    /// - `snapshot_at`: the run's argument, which stands for the timestamps
    ///   that the legacy table does not have.
    #[must_use]
    pub fn expected_cells(&self, snapshot_at: DateTime<Utc>) -> Vec<ExpectedCell> {
        let imported = self.revision_snapshot();
        let mut cells = vec![
            DigestValue::Integer(self.id.get().into()).into(),
            DigestValue::text(&self.name).into(),
            DigestValue::optional_text(imported.description.as_deref()).into(),
            DigestValue::optional_text(self.image.as_deref()).into(),
            ExpectedCell::snapshot_at(snapshot_at),
            ExpectedCell::snapshot_at(snapshot_at),
        ];
        cells.extend(ExpectedCell::unset_audit());
        cells
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::domain::{
        authors::AuthorInput,
        import_mysql::{digests::testing::row_by_column, tables::Exemption, values::RowKey},
        input::FieldRule,
    };

    fn author(name: &str, description: Option<&str>, image: Option<&str>) -> LegacyAuthor {
        LegacyAuthor {
            id: NonZeroU32::new(7).expect("an id"),
            name: name.to_owned(),
            description: description.map(ToOwned::to_owned),
            image: image.map(ToOwned::to_owned),
        }
    }

    #[test]
    fn an_author_is_imported_verbatim() {
        let legacy = author(
            " Alma  szakkör ",
            Some("Első sor\r\n &amp; második "),
            Some("0F1e.JPG"),
        );
        assert_eq!(legacy.check(), Ok(Vec::new()));
        assert_eq!(
            legacy.revision_snapshot(),
            AuthorRevision {
                name: " Alma  szakkör ".to_owned(),
                description: Some("Első sor\r\n &amp; második ".to_owned()),
                image: Some("0F1e.JPG".to_owned()),
            }
        );
    }

    #[test]
    fn the_generic_author_is_the_one_of_exactly_that_name() {
        let named = |number: u32, name: &str| LegacyAuthor {
            id: NonZeroU32::new(number).expect("an id"),
            ..author(name, None, None)
        };
        // Another case, white space, a missing accent and a decomposed one
        // are other names.
        let others = [
            named(1, "szerkesztőség"),
            named(2, "Szerkesztőség "),
            named(3, "Szerkesztöség"),
            named(4, "Szerkeszto\u{30b}ség"),
        ];
        assert_eq!(generic_author(&others), None);
        assert_eq!(generic_author(&[]), None);
        let mut authors = others.to_vec();
        authors.extend([named(30, "Szerkesztőség"), named(12, "Szerkesztőség")]);
        assert_eq!(generic_author(&authors), NonZeroU32::new(12));
    }

    #[test]
    fn the_added_generic_author_has_a_name_only_and_meets_the_rules_of_a_save() {
        let id = NonZeroU32::new(58).expect("an id");
        let added = LegacyAuthor::generic(id);
        assert_eq!(added.check(), Ok(Vec::new()));
        assert_eq!(
            added.revision_snapshot(),
            AuthorRevision {
                name: "Szerkesztőség".to_owned(),
                description: None,
                image: None,
            }
        );
        // The author that it adds is the one that it would find.
        assert_eq!(generic_author(&[added]), Some(id));
    }

    #[test]
    fn an_empty_description_becomes_null_and_the_image_stays_as_it_is() {
        for description in [None, Some(""), Some(" \r\n"), Some("\u{a0}\u{feff}")] {
            let legacy = author("Alma", description, None);
            assert_eq!(legacy.check(), Ok(Vec::new()));
            let imported = legacy.revision_snapshot();
            assert_eq!(imported.description, None, "{description:?}");
            assert_eq!(imported.image, None);
        }
        // An empty image names no file, which V7 reports.
        let imported = author("Alma", None, Some("")).revision_snapshot();
        assert_eq!(imported.image.as_deref(), Some(""));
    }

    #[test]
    fn texts_over_their_limits_are_exempted_and_counted() {
        let exempted = |field, chars, max| ExemptedRow {
            key: RowKey::id(7),
            field,
            exemption: Exemption::LengthLimit { chars, max },
        };
        let (name, description) = ("Ő".repeat(255), "ű".repeat(1024));
        assert_eq!(
            author(&name, Some(&description), None).check(),
            Ok(Vec::new())
        );
        assert_eq!(
            author(&format!("{name}x"), Some(&format!("{description}xy")), None).check(),
            Ok(vec![
                exempted("name", 256, 255),
                exempted("description", 1026, 1024),
            ])
        );
    }

    #[test]
    fn a_blank_name_is_refused() {
        for name in ["", " \u{a0}\n"] {
            assert_eq!(
                author(name, Some("Diákok"), None).check(),
                Err(FieldError::new("name", FieldRule::Required)),
                "{name:?}"
            );
        }
    }

    proptest! {
        /// The generic author is the one with the lowest id among those whose
        /// name is the constant byte for byte, wherever they stand in the
        /// list, and nobody where no name is.
        #[test]
        fn the_generic_author_has_the_lowest_id_of_exactly_that_name(
            names in proptest::collection::btree_map(
                1_u32..200,
                prop_oneof![
                    Just(GENERIC_AUTHOR_NAME.to_owned()),
                    "[Ss]zerkeszt[őöo]s[ée]g ?",
                    any::<String>(),
                ],
                0..12,
            ),
            descending in any::<bool>(),
        ) {
            let mut authors: Vec<LegacyAuthor> = names
                .iter()
                .map(|(number, name)| LegacyAuthor {
                    id: NonZeroU32::new(*number).expect("an id"),
                    ..author(name, None, None)
                })
                .collect();
            if descending {
                authors.reverse();
            }
            // The map is in id order, so its first match has the lowest id.
            let expected = names
                .iter()
                .find(|(_, name)| name.as_bytes() == GENERIC_AUTHOR_NAME.as_bytes())
                .and_then(|(number, _)| NonZeroU32::new(*number));
            prop_assert_eq!(generic_author(&authors), expected);
        }

        /// The import refuses what an admin save refuses, but for the length
        /// of an exempted text; and what it stores is a description that a
        /// save could store, or none, but for the trimming.
        #[test]
        fn the_import_keeps_the_rules_of_an_author_save(
            name in "[ a-zőű]{0,3}|[a-zőű]{250,260}",
            description in proptest::option::of("[ \\n]{0,3}|[ a-zőű]{0,5}|[a-zőű]{1020,1030}"),
        ) {
            let legacy = author(&name, description.as_deref(), None);
            let saved = AuthorInput::check(&name, description.as_deref());
            match legacy.check() {
                Ok(exempted) => match exempted.first() {
                    None => {
                        let saved = saved.expect("a save accepts it too");
                        let imported = legacy.revision_snapshot();
                        prop_assert_eq!(&imported.name, &name);
                        prop_assert_eq!(
                            imported.description.as_deref().map(input::trim),
                            saved.description()
                        );
                    }
                    Some(first) => prop_assert_eq!(saved.map_err(|error| error.field), Err(first.field)),
                },
                Err(refused) => prop_assert_eq!(saved, Err(refused)),
            }
        }
    }

    #[test]
    fn v4_expects_the_author_as_stored_with_a_blank_introduction_as_null() {
        let at = "2026-10-23T17:01:02Z".parse().expect("an instant");
        for (stored, expected) in [
            (Some("Első sor\r\n"), DigestValue::text("Első sor\r\n")),
            (Some(" \r\n"), DigestValue::Null),
            (None, DigestValue::Null),
        ] {
            let legacy = author(" Alma  szakkör ", stored, Some("0F1e.JPG"));
            assert_eq!(
                row_by_column(&DIGESTS, legacy.expected_cells(at)),
                [
                    ("id", DigestValue::Integer(7).into()),
                    ("name", DigestValue::text(" Alma  szakkör ").into()),
                    ("description", expected.into()),
                    ("image", DigestValue::text("0F1e.JPG").into()),
                    ("created_at", ExpectedCell::snapshot_at(at)),
                    ("updated_at", ExpectedCell::snapshot_at(at)),
                ]
            );
        }
    }

    proptest! {
        // Whatever the texts are, V4 expects what the revision records, and
        // the name and the image are the stored bytes.
        #[test]
        fn v4_expects_what_the_revision_records(
            name in any::<String>(),
            description in proptest::option::of(any::<String>()),
            image in proptest::option::of(any::<String>()),
        ) {
            let legacy = author(&name, description.as_deref(), image.as_deref());
            let row = row_by_column(&DIGESTS, legacy.expected_cells(DateTime::default()));
            let imported = legacy.revision_snapshot();
            prop_assert_eq!(&row[1].1, &DigestValue::Text(name).into());
            prop_assert_eq!(
                &row[2].1,
                &DigestValue::optional_text(imported.description.as_deref()).into()
            );
            prop_assert_eq!(&row[3].1, &DigestValue::optional_text(image.as_deref()).into());
        }
    }
}
