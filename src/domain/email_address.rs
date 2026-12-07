//! Which typed e-mail addresses an account could have (ADR 0006 §7).
//!
//! `users.email` is a PostgreSQL `text` column, and `text` cannot hold the
//! character U+0000. A query that binds a string containing it does not just
//! find no row: PostgreSQL refuses the whole statement (SQLSTATE 22021,
//! "invalid byte sequence for encoding UTF8"). A lookup by a typed address
//! therefore asks [`can_be_an_accounts`] first and treats any other address
//! as one that no account has, so sign-in answers it exactly like an unknown
//! address instead of with a server error. U+0000 is the only character that
//! `text` refuses, because a Rust `&str` is always valid UTF-8.
//!
//! An address above [`MAX_CHARS`] characters is no account's either. The
//! request body may carry one of 4 MiB, and PostgreSQL would fold all of it
//! for every lookup. The limit only bounds that work and is far above any
//! real address: RFC 5321 allows 254 bytes, and the legacy column that the
//! import copies holds 255 characters. The rule for the addresses an account
//! may be given belongs to account creation, and must stay within it.

/// The most characters that the address of an account can have (the module
/// documentation says why there is a limit).
///
/// Characters, not bytes: `lower()` can change how many bytes a letter
/// takes, but maps each character to one, so every spelling of an address is
/// on the same side of the limit.
pub const MAX_CHARS: usize = 1_000;

/// Whether `address` could be the `users.email` of some account: it has at
/// most [`MAX_CHARS`] characters and contains no U+0000, which PostgreSQL
/// `text` cannot store.
///
/// - `address`: the address as typed, before any case folding.
#[must_use]
pub fn can_be_an_accounts(address: &str) -> bool {
    address.chars().nth(MAX_CHARS).is_none() && !address.contains('\0')
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn an_address_with_u0000_or_too_many_characters_is_no_accounts() {
        // `ű` has two bytes: the limit counts characters.
        let longest = "ű".repeat(MAX_CHARS);
        let too_long = format!("{longest}x");
        for (address, expected) in [
            ("szerkeszto@example.test", true),
            ("Ékezetes.Cím@example.test", true),
            ("", true),
            (" \t\u{7f}\u{1}@example.test", true),
            ("a\0b@example.test", false),
            ("\0", false),
            ("szerkeszto@example.test\0", false),
            (&longest, true),
            (&too_long, false),
        ] {
            assert_eq!(can_be_an_accounts(address), expected, "{address:?}");
        }
    }

    proptest! {
        #[test]
        fn a_u0000_anywhere_is_the_only_refusal_within_the_limit(
            address in "[^\u{0}]*",
            at in any::<prop::sample::Index>(),
        ) {
            prop_assert!(can_be_an_accounts(&address));
            // Insert U+0000 at any character boundary, ends included.
            let boundaries: Vec<usize> = address
                .char_indices()
                .map(|(index, _)| index)
                .chain([address.len()])
                .collect();
            let mut with_nul = address.clone();
            with_nul.insert(boundaries[at.index(boundaries.len())], '\0');
            prop_assert!(!can_be_an_accounts(&with_nul));
        }
    }
}
