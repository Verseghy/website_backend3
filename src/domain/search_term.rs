//! The term of a search: what an editor typed into a list's search box or a
//! type-ahead, checked and trimmed (parity SHR-04; ADR 0020 §3).
//!
//! Why this module exists: every search matches through one SQL helper,
//! `models::search`, which must always get a non-empty, trimmed term.
//! [`SearchTerm`] is that promise as a type: [`SearchTerm::parse`] is the
//! only way to make one, so no query can be built from raw text.
//!
//! The rules are ADR 0020 §3's, the same for the admin and the public search
//! (public-api.md §2.5):
//!
//! - the term is trimmed of Unicode white space ([`str::trim`]), not with
//!   `super::input::trim`, which trims the fields of an admin write as the
//!   admin's forms do;
//! - a term that is then empty is no term: an admin list is not filtered
//!   (the public search, which needs a term, refuses it,
//!   `super::v1_params::search`);
//! - it has at most [`MAX_CHARS`] characters and no U+0000, which no
//!   PostgreSQL `text` value holds.
//!
//! Nothing else is done to it here. Case, accents and the wildcards `%` and
//! `_` are PostgreSQL's work, in that order, because folding can produce a
//! wildcard (`models::search` says how).

use super::input::{NUL, char_count};

/// The most characters (Unicode scalar values) a trimmed term has.
pub const MAX_CHARS: usize = 200;

/// The most results a type-ahead returns: a picker that searches while the
/// editor types (ADR 0020 §3). `models::search::type_ahead` applies it.
pub const TYPE_AHEAD_LIMIT: u64 = 20;

/// Why a term was refused.
///
/// The message is the end of an English sentence that starts with the
/// parameter, for the envelope's `description` (ADR 0021 §4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, thiserror::Error)]
pub enum SearchTermError {
    /// The term holds U+0000: `search.invalid_term`.
    #[error("holds the character U+0000, which no text contains")]
    InvalidCharacter,
    /// The trimmed term is longer than [`MAX_CHARS`] characters:
    /// `search.term_too_long`.
    #[error("is longer than {max} characters once trimmed", max = MAX_CHARS)]
    TooLong,
}

/// A checked search term: trimmed, 1 to [`MAX_CHARS`] characters, without
/// U+0000, and otherwise as typed.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SearchTerm(String);

impl SearchTerm {
    /// The term of `raw`, or `None` when it is empty or only white space.
    ///
    /// - `raw`: the text as the request sent it, decoded.
    ///
    /// # Errors
    ///
    /// [`SearchTermError::InvalidCharacter`] when the term holds U+0000,
    /// then [`SearchTermError::TooLong`] when it is longer than
    /// [`MAX_CHARS`] characters: the characters before the length, as
    /// `super::input` checks a field.
    pub fn parse(raw: &str) -> Result<Option<Self>, SearchTermError> {
        let term = raw.trim();
        if term.is_empty() {
            return Ok(None);
        }
        if term.contains(NUL) {
            return Err(SearchTermError::InvalidCharacter);
        }
        if char_count(term) > MAX_CHARS {
            return Err(SearchTermError::TooLong);
        }
        Ok(Some(Self(term.to_owned())))
    }

    /// The term's text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// The text of the term of `raw`.
    fn parsed(raw: &str) -> Result<Option<String>, SearchTermError> {
        SearchTerm::parse(raw).map(|term| term.map(|term| term.as_str().to_owned()))
    }

    #[test]
    fn a_term_is_trimmed_and_otherwise_as_typed() {
        for (raw, term) in [
            ("ünnep", "ünnep"),
            ("  Őszi  KIRÁNDULÁS\t\n", "Őszi  KIRÁNDULÁS"),
            // Unicode white space: no-break space, next line, ideographic.
            ("\u{a0}\u{85}x\u{3000}", "x"),
            // Wildcards and the escape character are left to the SQL.
            ("50%", "50%"),
            (r"a_b\", r"a_b\"),
        ] {
            assert_eq!(parsed(raw), Ok(Some(term.to_owned())), "{raw:?}");
        }
    }

    #[test]
    fn an_empty_term_is_no_term() {
        for raw in ["", " ", "\t\r\n", "\u{a0}\u{2003}\u{85}"] {
            assert_eq!(parsed(raw), Ok(None), "{raw:?}");
        }
    }

    #[test]
    fn a_term_has_at_most_200_characters_once_trimmed() {
        assert_eq!(MAX_CHARS, 200);
        // Characters, not bytes or UTF-16 units: an „ő” is 2 bytes, an emoji
        // 4 bytes and 2 units.
        for character in ["x", "ő", "🎉"] {
            let longest = character.repeat(200);
            assert_eq!(parsed(&format!("  {longest} ")), Ok(Some(longest.clone())));
            assert_eq!(
                parsed(&format!("{longest}{character}")),
                Err(SearchTermError::TooLong)
            );
        }
        // White space beyond the limit is trimmed, not counted.
        assert_eq!(parsed(&" ".repeat(201)), Ok(None));
    }

    #[test]
    fn a_term_with_nul_is_refused_before_its_length() {
        let long = format!("\0{}", "x".repeat(200));
        for raw in ["\0", "a\0b", " \0 ", long.as_str()] {
            assert_eq!(
                parsed(raw),
                Err(SearchTermError::InvalidCharacter),
                "{raw:?}"
            );
        }
    }

    #[test]
    fn the_refusals_say_what_is_wrong() {
        assert_eq!(
            SearchTermError::TooLong.to_string(),
            "is longer than 200 characters once trimmed"
        );
        assert!(
            SearchTermError::InvalidCharacter
                .to_string()
                .contains("U+0000")
        );
    }

    proptest! {
        #[test]
        fn every_term_is_trimmed_non_empty_short_and_without_nul(
            raw in "[\\s\\PC\0]{0,20}|[ xő]{190,210}",
        ) {
            match SearchTerm::parse(&raw) {
                Ok(Some(term)) => {
                    let term = term.as_str();
                    prop_assert_eq!(term, raw.trim());
                    prop_assert!(!term.is_empty());
                    prop_assert!(!term.contains('\0') && term.chars().count() <= 200);
                    // A term is its own term.
                    prop_assert_eq!(parsed(term), Ok(Some(term.to_owned())));
                }
                Ok(None) => prop_assert!(raw.chars().all(char::is_whitespace)),
                Err(SearchTermError::InvalidCharacter) => prop_assert!(raw.contains('\0')),
                Err(SearchTermError::TooLong) => {
                    prop_assert!(raw.trim().chars().count() > 200);
                }
            }
        }
    }
}
