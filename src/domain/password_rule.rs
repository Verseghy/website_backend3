//! The password rule of ADR 0006 §6: the one rule of every path that sets a
//! password (the own password change, and later the reset link and the
//! change of a temporary password).
//!
//! A new password has [`MIN_PASSWORD_CHARS`] to [`MAX_PASSWORD_CHARS`]
//! characters, and that is all: there are no composition rules, and nothing
//! expires. A character is a Unicode scalar value after NFC normalisation, so
//! `á` counts once however it was typed. The password is only counted that
//! way: it is hashed and verified as typed, as the sign-ins do.
//!
//! The minimum is also what a legacy password is measured against
//! ([`super::password_hash::legacy_password_must_change`]).
//!
//! A forced password change has one rule more: the new password is not the
//! current one again ([`is_same_password`], ADR 0061 §1).

use unicode_normalization::UnicodeNormalization as _;

/// The fewest characters a password may have (ADR 0006 §6), counted by
/// [`password_length`].
pub const MIN_PASSWORD_CHARS: usize = 12;

/// The most characters a new password may have (ADR 0006 §6: "to bound
/// hashing cost"), counted by [`password_length`].
pub const MAX_PASSWORD_CHARS: usize = 128;

/// The most Unicode scalar values that one character of NFC text stands for:
/// the longest canonical decomposition of a character, that of U+1F82 for
/// example. The test `no_character_decomposes_into_more_than_four` checks it
/// over all of Unicode.
const MAX_DECOMPOSITION: usize = 4;

/// How many scalar values of a typed password are read at most: one more than
/// the longest allowed password can have.
///
/// [`MAX_PASSWORD_CHARS`] characters after NFC stand for at most 512 scalar
/// values, so a 513th makes a password too long, whatever it holds. A request
/// body of megabytes therefore costs nothing here. Stopping at the 129th
/// character after NFC would not do, because the normaliser reads a run of
/// combining marks to its end before it yields one.
const MAX_SCALARS_READ: usize = MAX_PASSWORD_CHARS * MAX_DECOMPOSITION + 1;

/// Why [`check_new_password`] refused a password.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum PasswordRuleError {
    /// Fewer than [`MIN_PASSWORD_CHARS`] characters.
    #[error("the new password has fewer than {MIN_PASSWORD_CHARS} characters")]
    TooShort,
    /// More than [`MAX_PASSWORD_CHARS`] characters.
    #[error("the new password has more than {MAX_PASSWORD_CHARS} characters")]
    TooLong,
}

/// The length of `password` as ADR 0006 §6 counts it: the number of Unicode
/// scalar values after NFC normalisation.
///
/// - `password`: the password as typed.
///
/// NFC composes a letter and its combining accents where Unicode has one
/// code point for them, so `á` typed as `a` and U+0301 counts once, as the
/// precomposed U+00E1 does. Bytes are never counted: `á` is two bytes in
/// UTF-8 and still one character.
#[must_use]
pub fn password_length(password: &str) -> usize {
    password.nfc().count()
}

/// Checks a new password against the rule.
///
/// - `password`: the new password as typed.
///
/// It reads no more than the first 513 scalar values, however long the
/// password is (`MAX_SCALARS_READ` says why).
///
/// # Errors
///
/// [`PasswordRuleError::TooShort`] below [`MIN_PASSWORD_CHARS`] characters
/// and [`PasswordRuleError::TooLong`] above [`MAX_PASSWORD_CHARS`].
pub fn check_new_password(password: &str) -> Result<(), PasswordRuleError> {
    match password.chars().take(MAX_SCALARS_READ).nfc().count() {
        length if length < MIN_PASSWORD_CHARS => Err(PasswordRuleError::TooShort),
        length if length > MAX_PASSWORD_CHARS => Err(PasswordRuleError::TooLong),
        _ => Ok(()),
    }
}

/// Whether the new password is the current one again, which a forced password
/// change refuses (ADR 0061 §1).
///
/// - `current`: the current password as typed.
/// - `new`: the new password as typed, which met [`check_new_password`].
///
/// The two are compared after NFC normalisation, as the rule counts them, so
/// that `á` is the same letter however it was typed. A sign-in takes a
/// password only as typed, so every password that it would take for the
/// current one is the same here, and so are the other spellings of its text.
///
/// It reads no more than the first 513 scalar values of `current`, as
/// [`check_new_password`] does. They decide it: those of a longer `current`
/// already are more than 128 characters, and `new` has at most 128.
#[must_use]
pub fn is_same_password(current: &str, new: &str) -> bool {
    let current = current.chars().take(MAX_SCALARS_READ);
    current.nfc().eq(new.nfc())
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn a_password_is_as_long_as_its_characters_after_nfc() {
        for (password, length) in [
            ("", 0),
            ("abc", 3),
            // Eleven and twelve characters, the edge of the rule.
            ("jelszo12345", 11),
            ("jelszo123456", 12),
            // Precomposed: 12 characters, 24 bytes.
            ("áááááááááááá", 12),
            // Decomposed (`a` and U+0301): 24 scalar values, 12 after NFC.
            (
                "a\u{301}a\u{301}a\u{301}a\u{301}a\u{301}a\u{301}a\u{301}a\u{301}a\u{301}a\u{301}a\u{301}a\u{301}",
                12,
            ),
            ("árvíztűrő tükörfúrógép", 22),
            // Spaces and symbols count like letters.
            ("            ", 12),
            ("🔑🔑", 2),
        ] {
            assert_eq!(password_length(password), length, "{password:?}");
        }
        // Bytes would count the precomposed form twice.
        assert_eq!("áááááááááááá".len(), 24);
    }

    #[test]
    fn a_new_password_has_12_to_128_characters_and_no_other_rule() {
        let short = Err(PasswordRuleError::TooShort);
        let long = Err(PasswordRuleError::TooLong);
        for (unit, count, expected) in [
            ("a", 0, short),
            ("a", 11, short),
            // One repeated letter is enough: there are no composition rules.
            ("a", 12, Ok(())),
            (" ", 12, Ok(())),
            // Two bytes each, and then two scalar values each before NFC.
            ("á", 11, short),
            ("á", 12, Ok(())),
            ("á", 128, Ok(())),
            ("á", 129, long),
            ("a\u{301}", 11, short),
            ("a\u{301}", 12, Ok(())),
            ("a\u{301}", 128, Ok(())),
            ("a\u{301}", 129, long),
            ("a", 128, Ok(())),
            ("a", 129, long),
            ("a", 1_000_000, long),
            // Four scalar values each, one after NFC: the longest password of
            // all that is still allowed has 512.
            ("\u{3b1}\u{313}\u{300}\u{345}", 128, Ok(())),
            ("\u{3b1}\u{313}\u{300}\u{345}", 129, long),
            // One run of combining marks, which do not compose.
            ("\u{301}", 128, Ok(())),
            ("\u{301}", 129, long),
            ("\u{301}", 1_000_000, long),
        ] {
            let password = unit.repeat(count);
            assert_eq!(
                check_new_password(&password),
                expected,
                "{count} x {unit:?}"
            );
        }
    }

    #[test]
    fn a_password_is_the_same_however_its_accents_were_typed() {
        let longest = "\u{1f82}".repeat(MAX_PASSWORD_CHARS);
        let longest_decomposed: String = longest.nfd().collect();
        for (current, new, same) in [
            ("helyes jelszó 2026", "helyes jelszó 2026", true),
            ("helyes jelszó 2026", "helyes jelszo\u{301} 2026", true),
            ("helyes jelszo\u{301} 2026", "helyes jelszó 2026", true),
            // 512 scalar values against 128.
            (&longest_decomposed, &longest, true),
            // Everything else that a sign-in tells apart: case, accents,
            // spaces, also at the end, and a letter that only looks alike.
            ("helyes jelszó 2026", "Helyes jelszó 2026", false),
            ("helyes jelszó 2026", "helyes jelszo 2026", false),
            ("helyes jelszó 2026", "helyes jelszó 2026 ", false),
            ("helyes jelszó 2026", "helyes jelszó 202", false),
            ("helyes jelszó 2026", "h\u{435}lyes jelszó 2026", false),
            // Only compatibility equivalent: NFC keeps the ligature.
            ("\u{fb01}lléres jelszó", "filléres jelszó", false),
            ("", "helyes jelszó 2026", false),
        ] {
            assert_eq!(check_new_password(new), Ok(()), "{new:?}");
            assert_eq!(is_same_password(current, new), same, "{current:?}, {new:?}");
        }
    }

    #[test]
    fn a_current_password_of_megabytes_is_not_the_new_one() {
        // One run of combining marks, which the normaliser would read to its
        // end.
        let new = "\u{301}".repeat(MAX_PASSWORD_CHARS);
        assert!(is_same_password(&new, &new));
        for count in [MAX_PASSWORD_CHARS + 1, MAX_SCALARS_READ, 1_000_000] {
            assert!(!is_same_password(&"\u{301}".repeat(count), &new), "{count}");
        }
    }

    #[test]
    fn no_character_decomposes_into_more_than_four() {
        let longest = ('\0'..=char::MAX)
            .map(|character| std::iter::once(character).nfd().count())
            .max();
        assert_eq!(longest, Some(MAX_DECOMPOSITION));
        assert_eq!("\u{1f82}".nfd().count(), MAX_DECOMPOSITION);
    }

    #[test]
    fn the_errors_name_their_limit() {
        assert_eq!(
            PasswordRuleError::TooShort.to_string(),
            "the new password has fewer than 12 characters"
        );
        assert_eq!(
            PasswordRuleError::TooLong.to_string(),
            "the new password has more than 128 characters"
        );
    }

    /// Text over Hungarian letters, with or without accents, digits and a
    /// space: the passwords whose accents may arrive composed or not.
    fn hungarian_text() -> impl Strategy<Value = String> {
        "[a-zA-Z0-9 áéíóöőúüűÁÉÍÓÖŐÚÜŰ]{0,140}"
    }

    proptest! {
        #[test]
        fn the_length_of_ascii_text_is_its_byte_count(password in "[ -~]{0,64}") {
            prop_assert_eq!(password_length(&password), password.len());
        }

        #[test]
        fn neither_length_nor_rule_depends_on_how_the_accents_were_typed(
            password in hungarian_text(),
        ) {
            // NFD splits every accented letter into its base letter and a
            // combining accent; NFC joins them again, so the decomposed
            // spelling counts as the precomposed one does.
            let decomposed: String = password.nfd().collect();
            prop_assert_eq!(password_length(&decomposed), password_length(&password));
            prop_assert_eq!(password_length(&password), password.chars().count());
            prop_assert_eq!(check_new_password(&decomposed), check_new_password(&password));
        }

        #[test]
        fn the_length_is_that_of_the_normalised_text(password in any::<String>()) {
            let normalised: String = password.nfc().collect();
            prop_assert_eq!(password_length(&password), normalised.chars().count());
            // Normalising again changes nothing (NFC is idempotent).
            prop_assert_eq!(password_length(&normalised), password_length(&password));
        }

        #[test]
        fn the_rule_is_the_length_alone(
            // Arbitrary characters, and runs of U+1F82, which has four scalar
            // values before NFC, so every outcome occurs on both sides of the
            // 513 scalar values that the rule reads.
            characters in proptest::collection::vec(any::<char>(), 0..200),
            composed in 0_usize..200,
        ) {
            let mut password: String = characters.into_iter().collect();
            password.extend("\u{1f82}".repeat(composed).nfd());
            let length = password_length(&password);
            let expected = if length < 12 {
                Err(PasswordRuleError::TooShort)
            } else if length > 128 {
                Err(PasswordRuleError::TooLong)
            } else {
                Ok(())
            };
            prop_assert_eq!(check_new_password(&password), expected);
        }

        #[test]
        fn a_password_is_the_same_exactly_when_the_normalised_texts_are_equal(
            current in "[aáőű \u{301}]{0,14}",
            new in "[aáőű \u{301}]{12,14}",
        ) {
            // Random texts are rarely equal, so each spelling of one first.
            for spelling in [new.clone(), new.nfc().collect(), new.nfd().collect::<String>()] {
                prop_assert!(is_same_password(&spelling, &new));
                prop_assert!(is_same_password(&new, &spelling));
            }
            let equal = current.nfc().collect::<String>() == new.nfc().collect::<String>();
            prop_assert_eq!(is_same_password(&current, &new), equal);
        }

        #[test]
        fn another_password_is_never_the_same_however_long_it_is(
            new in hungarian_text(),
            // Past the 513 scalar values that are read of the current one.
            suffix in "[a-zA-Z0-9 ]{1,600}",
        ) {
            prop_assume!(check_new_password(&new).is_ok());
            prop_assert!(is_same_password(&new, &new));
            let longer = format!("{new}{suffix}");
            prop_assert!(!is_same_password(&longer, &new));
        }
    }
}
