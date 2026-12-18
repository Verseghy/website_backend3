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

use std::num::NonZeroU32;

use super::tables::ExemptedRow;
use crate::domain::{
    authors::{
        AuthorRevision, DESCRIPTION_FIELD, DESCRIPTION_MAX_CHARS, NAME_FIELD, NAME_MAX_CHARS,
    },
    input::{self, FieldError},
};

/// The legacy table of the authors.
pub const LEGACY_TABLE: &str = "posts_authors";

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

impl LegacyAuthor {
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
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::domain::{
        authors::AuthorInput,
        import_mysql::{tables::Exemption, values::RowKey},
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
}
