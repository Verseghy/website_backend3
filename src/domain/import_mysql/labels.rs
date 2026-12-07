//! The pure part of the labels step (docs/design/data-migration.md §6.2):
//! from a row of the legacy `posts_labels` to a row of `labels`.
//!
//! `id`, `name` and `color` are copied verbatim (§5.3), and the step adds
//! `snapshot_at` as `created_at` and `updated_at`, because `posts_labels` has
//! no timestamps (§5.2). A copied value still has to meet the label rules of
//! [`crate::domain::labels`], which every admin save meets, with the two
//! differences that the specification makes for an imported row:
//!
//! - nothing is trimmed, so the colour must be `#rrggbb` as it stands;
//! - a name over the length limit is imported and reported, not refused
//!   (§4.3, §5.3: [`Exemption::LengthLimit`]). The next save in the admin
//!   asks for a shorter one.
//!
//! Two live labels whose names are equal apart from case are the database's
//! to refuse (`labels_live_lower_name_key`). D8, which merges the legacy
//! duplicates and also ignores accents, comes with its own rule (§8.1).

use std::num::NonZeroU32;

use super::{
    tables::{ExemptedRow, Exemption},
    values::RowKey,
};
use crate::domain::{
    input::{self, FieldError, FieldRule},
    labels::{COLOR_FIELD, LabelRevision, NAME_FIELD, NAME_MAX_CHARS},
};

/// The legacy table of the labels.
pub const LEGACY_TABLE: &str = "posts_labels";

/// A row of the legacy `posts_labels`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyLabel {
    /// The label's id, which it keeps.
    pub id: NonZeroU32,
    /// The name, as stored.
    pub name: String,
    /// The colour, as stored.
    pub color: String,
}

impl LegacyLabel {
    /// Checks the label against the rules of a label save, as the module
    /// documentation says, and returns the rule it is exempted from, if any.
    ///
    /// # Errors
    ///
    /// The [`FieldError`] of the first field that breaks a rule the import
    /// keeps: a name that is empty or only white space, then a colour that
    /// is not `#rrggbb`.
    pub fn check(&self) -> Result<Option<ExemptedRow>, FieldError> {
        // No limit here: the length is the one rule that is only reported.
        let name = input::required_text(NAME_FIELD, &self.name, usize::MAX)?;
        if !input::is_color(&self.color) {
            return Err(FieldError::new(COLOR_FIELD, FieldRule::InvalidColor));
        }
        let chars = input::char_count(&name);
        Ok((chars > NAME_MAX_CHARS).then(|| ExemptedRow {
            key: RowKey::id(self.id.get().into()),
            field: NAME_FIELD,
            exemption: Exemption::LengthLimit {
                chars,
                max: NAME_MAX_CHARS,
            },
        }))
    }

    /// The snapshot of the label's `import` revision: the imported state,
    /// which is the legacy one (data-migration.md §5.4).
    #[must_use]
    pub fn revision_snapshot(&self) -> LabelRevision {
        LabelRevision {
            name: self.name.clone(),
            color: self.color.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::domain::labels::LabelInput;

    fn label(name: &str, color: &str) -> LegacyLabel {
        LegacyLabel {
            id: NonZeroU32::new(7).expect("an id"),
            name: name.to_owned(),
            color: color.to_owned(),
        }
    }

    #[test]
    fn a_label_is_imported_verbatim() {
        let legacy = label(" Iskolai  élet ", "#1e88E5");
        assert_eq!(legacy.check(), Ok(None));
        assert_eq!(
            legacy.revision_snapshot(),
            LabelRevision {
                name: " Iskolai  élet ".to_owned(),
                color: "#1e88E5".to_owned(),
            }
        );
    }

    #[test]
    fn a_name_over_the_limit_is_exempted_and_counted() {
        assert_eq!(label(&"Ő".repeat(64), "#000000").check(), Ok(None));
        // Counted once trimmed, as a save counts it: 66 characters as stored.
        let padded = format!(" {} ", "Ő".repeat(64));
        assert_eq!(label(&padded, "#000000").check(), Ok(None));
        assert_eq!(
            label(&"Ő".repeat(65), "#000000").check(),
            Ok(Some(ExemptedRow {
                key: RowKey::id(7),
                field: "name",
                exemption: Exemption::LengthLimit { chars: 65, max: 64 },
            }))
        );
    }

    #[test]
    fn a_blank_name_and_a_colour_that_is_not_rrggbb_are_refused() {
        for name in ["", " \u{a0}\n"] {
            assert_eq!(
                label(name, "#000000").check(),
                Err(FieldError::new("name", FieldRule::Required)),
                "{name:?}"
            );
        }
        // The colour is not trimmed first: the column holds it verbatim.
        for color in ["", "red", "#fff", "#12345g", " #123456", "#123456\n"] {
            assert_eq!(
                label("Hírek", color).check(),
                Err(FieldError::new("color", FieldRule::InvalidColor)),
                "{color:?}"
            );
        }
    }

    proptest! {
        /// Whatever an admin save accepts unchanged, the import accepts
        /// without an exemption; and whatever the import accepts, a save
        /// accepts too, but for the length of an exempted name.
        #[test]
        fn the_import_keeps_the_rules_of_a_label_save(
            name in "[ a-zőű]{0,70}",
            color in prop_oneof!["#[0-9a-fA-F]{6}", "[# 0-9a-g]{0,8}"],
        ) {
            let saved = LabelInput::check(&name, &color);
            match label(&name, &color).check() {
                Ok(None) => prop_assert!(saved.is_ok()),
                Ok(Some(_)) => prop_assert_eq!(
                    saved,
                    Err(FieldError::new("name", FieldRule::TooLong { max: 64 }))
                ),
                Err(refused) => prop_assert!(
                    saved.is_err() || (refused.field == "color" && color.trim() != color),
                    "{:?}", refused
                ),
            }
        }
    }
}
