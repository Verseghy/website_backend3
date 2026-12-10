//! The recovery codes of two-factor sign-in, „Helyreállító kódok”
//! (ADR 0006 §6; parity NEW-09): ten single-use codes of ten characters,
//! shown once when two-factor is turned on and whenever the account asks for
//! a new set, and stored only as Argon2id hashes.
//!
//! A code stands in for the authenticator app's code once: at the sign-in's
//! code step, when the phone is lost, and when two-factor is turned off
//! (ADR 0006 §4, §6). So it is made to be written on paper and typed back:
//!
//! - **The alphabet** is Douglas Crockford's base32 in lower case
//!   ([`ALPHABET`]): the digits and the letters but `i`, `l`, `o` and `u`.
//!   32 characters, so one random byte gives one character through its low
//!   five bits, with no bias ([`RecoveryCode::from_random`]), and a code of
//!   ten has 50 random bits. Guessing one of the ten codes of a set takes
//!   some 2^46 tries on average, and every try goes through the sign-in
//!   throttle (ADR 0023 §3) after the right password.
//! - **What is typed** is read as Crockford reads it ([`typed_recovery_code`]):
//!   white space and hyphens anywhere are dropped, so the admin may show a
//!   code as `abcde-fghjk`; upper and lower case are the same; and the
//!   look-alike letters that the alphabet leaves out stand for the digits
//!   they resemble, `o` for `0`, `i` and `l` for `1`, so a code read back from
//!   paper in any of these ways still matches. What is left must be ten
//!   characters of the alphabet. A code that is not even that is refused
//!   before the sign-in throttle counts anything, like a six-digit code that
//!   is not six digits (`super::totp_enrolment::typed_code`).
//! - **What is hashed and shown** is the canonical form, [`RecoveryCode::as_str`]:
//!   ten lower-case characters of the alphabet, no separator.
//!
//! The random bytes are arguments (ADR 0008 rule 1): the caller reads them
//! from the operating system, ten for each code. A set never holds one code
//! twice ([`recovery_code_set`]): two codes are the same only if 50 random
//! bits repeat, and the caller then draws the whole set again.

use std::fmt;

/// How many codes a set has (ADR 0006 §6).
pub const RECOVERY_CODE_COUNT: usize = 10;

/// How many characters a code has (ADR 0006 §6), without separators.
pub const RECOVERY_CODE_LEN: usize = 10;

/// The request member that carries a typed recovery code, the name the
/// refusals give as their `field`.
pub const RECOVERY_CODE_FIELD: &str = "recovery_code";

/// Crockford's base32 alphabet in lower case: the digits, then the letters
/// but `i`, `l`, `o` and `u`.
pub const ALPHABET: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";

/// One recovery code in its canonical form: [`RECOVERY_CODE_LEN`] characters
/// of [`ALPHABET`].
///
/// It is a credential, so it has no `Display`, and its `Debug` hides it. Only
/// [`RecoveryCode::as_str`] gives it out: to the hash, and to the one answer
/// that shows a new set.
#[derive(Clone, PartialEq, Eq)]
pub struct RecoveryCode(String);

impl RecoveryCode {
    /// The code of `random`: each byte gives one character, the one of
    /// [`ALPHABET`] at the byte's low five bits.
    ///
    /// - `random`: bytes from the operating system's random source, fresh for
    ///   every code. A uniform byte has uniform low bits, so every character
    ///   is equally likely.
    #[must_use]
    pub fn from_random(random: [u8; RECOVERY_CODE_LEN]) -> Self {
        Self(
            random
                .iter()
                .map(|byte| char::from(ALPHABET[usize::from(byte & 0x1f)]))
                .collect(),
        )
    }

    /// The canonical form: what is hashed, compared and shown.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for RecoveryCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("RecoveryCode(<redacted>)")
    }
}

/// A new set of [`RECOVERY_CODE_COUNT`] codes, one for each array of random
/// bytes, in their order, or `None` when two of them are the same code.
///
/// - `random`: bytes from the operating system's random source, fresh for
///   every set.
///
/// The page shows each set as ten codes that each work once, and the admin
/// refuses an answer whose codes are not ten distinct ones, so a set with a
/// code twice is never stored: the caller draws new bytes instead. That
/// needs 50 random bits to repeat, so it practically never happens.
#[must_use]
pub fn recovery_code_set(
    random: [[u8; RECOVERY_CODE_LEN]; RECOVERY_CODE_COUNT],
) -> Option<[RecoveryCode; RECOVERY_CODE_COUNT]> {
    let set = random.map(RecoveryCode::from_random);
    let distinct = set
        .iter()
        .enumerate()
        .all(|(index, code)| !set[..index].contains(code));
    distinct.then_some(set)
}

/// Why a typed recovery code was refused before it was compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryCodeFormatError {
    /// Nothing but white space and hyphens was typed: the field is required.
    Empty,
    /// What is left is not [`RECOVERY_CODE_LEN`] characters of the alphabet,
    /// read as the module documentation says.
    Malformed,
}

/// The character of [`ALPHABET`] that the typed character `typed` stands
/// for, or `None` when it stands for none: the character itself in lower
/// case, and `0` for `o` and `1` for `i` and `l` in either case.
///
/// - `typed`: one character of what was typed, separators already dropped.
fn canonical_char(typed: char) -> Option<char> {
    let canonical = match typed.to_ascii_lowercase() {
        'o' => '0',
        'i' | 'l' => '1',
        other => other,
    };
    u8::try_from(canonical)
        .ok()
        .filter(|byte| ALPHABET.contains(byte))
        .map(char::from)
}

/// The recovery code that a person typed, in its canonical form, as the
/// module documentation describes.
///
/// - `typed`: the request member as sent.
///
/// # Errors
///
/// [`RecoveryCodeFormatError::Empty`] when nothing but white space and
/// hyphens was typed, and [`RecoveryCodeFormatError::Malformed`] when what is
/// left is not exactly [`RECOVERY_CODE_LEN`] characters that stand for
/// characters of [`ALPHABET`].
pub fn typed_recovery_code(typed: &str) -> Result<RecoveryCode, RecoveryCodeFormatError> {
    let mut code = String::with_capacity(RECOVERY_CODE_LEN);
    let mut typed_any = false;
    for typed_char in typed.chars() {
        if typed_char.is_whitespace() || typed_char == '-' {
            continue;
        }
        typed_any = true;
        // Past the length the code is refused anyway; stop collecting, so a
        // long member costs no allocation.
        if code.len() > RECOVERY_CODE_LEN {
            continue;
        }
        match canonical_char(typed_char) {
            Some(canonical) => code.push(canonical),
            None => return Err(RecoveryCodeFormatError::Malformed),
        }
    }
    if !typed_any {
        Err(RecoveryCodeFormatError::Empty)
    } else if code.len() == RECOVERY_CODE_LEN {
        Ok(RecoveryCode(code))
    } else {
        Err(RecoveryCodeFormatError::Malformed)
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn the_alphabet_is_crockford_base32_in_lower_case() {
        assert_eq!(ALPHABET.len(), 32);
        let mut sorted = ALPHABET.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), 32, "no character twice");
        for left_out in *b"ilou" {
            assert!(!ALPHABET.contains(&left_out), "{}", char::from(left_out));
        }
        assert!(
            ALPHABET
                .iter()
                .all(|c| c.is_ascii_digit() || c.is_ascii_lowercase())
        );
    }

    #[test]
    fn each_byte_picks_the_character_of_its_low_five_bits() {
        let code = RecoveryCode::from_random([0, 1, 9, 10, 17, 18, 30, 31, 32, 255]);
        assert_eq!(code.as_str(), "019ahjyz0z");
        // Every character can come out, from every value of the high bits.
        for value in 0..=u8::MAX {
            let code = RecoveryCode::from_random([value; RECOVERY_CODE_LEN]);
            let expected = char::from(ALPHABET[usize::from(value % 32)]);
            assert!(code.as_str().chars().all(|c| c == expected), "{value}");
        }
    }

    #[test]
    fn a_set_has_one_code_for_each_array_in_order() {
        let mut random = [[0; RECOVERY_CODE_LEN]; RECOVERY_CODE_COUNT];
        for (index, bytes) in random.iter_mut().enumerate() {
            *bytes = [u8::try_from(index).expect("small"); RECOVERY_CODE_LEN];
        }
        let set = recovery_code_set(random).expect("ten distinct codes");
        assert_eq!(set.len(), RECOVERY_CODE_COUNT);
        assert_eq!(set[0].as_str(), "0000000000");
        assert_eq!(set[9].as_str(), "9999999999");
    }

    #[test]
    fn a_set_with_a_code_twice_is_refused() {
        let mut random = [[0; RECOVERY_CODE_LEN]; RECOVERY_CODE_COUNT];
        for (index, bytes) in random.iter_mut().enumerate() {
            *bytes = [u8::try_from(index).expect("small"); RECOVERY_CODE_LEN];
        }
        // The last code equals the first; 32 reads the same as 0 (the alphabet
        // takes the low five bits).
        random[9] = [32; RECOVERY_CODE_LEN];
        assert_eq!(recovery_code_set(random), None);
        random[9] = random[4];
        assert_eq!(recovery_code_set(random), None);
    }

    #[test]
    fn debug_hides_the_code() {
        let code = RecoveryCode::from_random([3; RECOVERY_CODE_LEN]);
        assert_eq!(format!("{code:?}"), "RecoveryCode(<redacted>)");
    }

    #[test]
    fn a_typed_code_is_read_as_crockford_reads_it() {
        for typed in [
            "abcde12345",
            "ABCDE12345",
            "abcde-12345",
            " abcde 12345 ",
            "a-b-c-d-e-1-2-3-4-5",
            "\tabcde\n12345",
            // Look-alikes that the alphabet leaves out.
            "abcde-i2345",
            "abcde-L2345",
        ] {
            assert_eq!(
                typed_recovery_code(typed).map(|code| code.as_str().to_owned()),
                Ok("abcde12345".to_owned()),
                "{typed:?}"
            );
        }
        assert_eq!(
            typed_recovery_code("0O0o0").map(|code| code.as_str().to_owned()),
            Err(RecoveryCodeFormatError::Malformed),
            "five characters only"
        );
        assert_eq!(
            typed_recovery_code("o0o0o-OoOo0").map(|code| code.as_str().to_owned()),
            Ok("0000000000".to_owned())
        );
    }

    #[test]
    fn nothing_but_separators_is_empty() {
        for typed in ["", " ", "-", " - - ", "\t\n"] {
            assert_eq!(
                typed_recovery_code(typed),
                Err(RecoveryCodeFormatError::Empty),
                "{typed:?}"
            );
        }
    }

    #[test]
    fn anything_else_is_malformed() {
        for typed in [
            "abcde1234",
            "abcde123456",
            "abcde1234u",
            "abcde1234_",
            "abcde1234é",
            "abcde1234\u{0}",
            "１２３４５abcde",
            "123456",
        ] {
            assert_eq!(
                typed_recovery_code(typed),
                Err(RecoveryCodeFormatError::Malformed),
                "{typed:?}"
            );
        }
        let long = "a".repeat(4 * 1024 * 1024);
        assert_eq!(
            typed_recovery_code(&long),
            Err(RecoveryCodeFormatError::Malformed)
        );
    }

    /// A typed spelling of `code`: each character in either case, a
    /// look-alike where it has one, and separators in between.
    fn spelling(code: &str, choices: &[(bool, bool, u8)]) -> String {
        let mut typed = String::new();
        for (character, &(upper, look_alike, separator)) in code.chars().zip(choices) {
            let shown = match (character, look_alike) {
                ('0', true) => 'o',
                ('1', true) => 'l',
                (other, _) => other,
            };
            typed.push(if upper {
                shown.to_ascii_uppercase()
            } else {
                shown
            });
            match separator % 4 {
                0 => typed.push('-'),
                1 => typed.push(' '),
                _ => {}
            }
        }
        typed
    }

    proptest! {
        #[test]
        fn a_set_is_refused_exactly_when_two_codes_are_equal(
            random in any::<[[u8; RECOVERY_CODE_LEN]; RECOVERY_CODE_COUNT]>(),
            copy in any::<Option<(usize, usize)>>(),
        ) {
            let mut random = random;
            // Now and then a set with one code copied over another.
            if let Some((from, to)) = copy {
                random[to % RECOVERY_CODE_COUNT] = random[from % RECOVERY_CODE_COUNT];
            }
            let codes = random.map(RecoveryCode::from_random);
            let mut canonical: Vec<&str> = codes.iter().map(RecoveryCode::as_str).collect();
            canonical.sort_unstable();
            canonical.dedup();
            match recovery_code_set(random) {
                Some(set) => {
                    prop_assert_eq!(canonical.len(), RECOVERY_CODE_COUNT);
                    prop_assert_eq!(set, codes);
                }
                None => prop_assert!(canonical.len() < RECOVERY_CODE_COUNT),
            }
        }

        #[test]
        fn a_new_code_has_ten_characters_of_the_alphabet(random in any::<[u8; RECOVERY_CODE_LEN]>()) {
            let code = RecoveryCode::from_random(random);
            prop_assert_eq!(code.as_str().len(), RECOVERY_CODE_LEN);
            prop_assert!(code.as_str().bytes().all(|c| ALPHABET.contains(&c)));
        }

        #[test]
        fn a_new_code_is_read_back_from_every_spelling(
            random in any::<[u8; RECOVERY_CODE_LEN]>(),
            choices in proptest::collection::vec(any::<(bool, bool, u8)>(), RECOVERY_CODE_LEN),
        ) {
            let code = RecoveryCode::from_random(random);
            prop_assert_eq!(typed_recovery_code(code.as_str()), Ok(code.clone()));
            let typed = spelling(code.as_str(), &choices);
            prop_assert_eq!(typed_recovery_code(&typed), Ok(code));
        }

        #[test]
        fn a_read_code_is_canonical_or_refused(typed in "\\PC{0,24}") {
            match typed_recovery_code(&typed) {
                Ok(code) => {
                    prop_assert_eq!(code.as_str().len(), RECOVERY_CODE_LEN);
                    prop_assert!(code.as_str().bytes().all(|c| ALPHABET.contains(&c)));
                    // Reading the canonical form again changes nothing.
                    prop_assert_eq!(typed_recovery_code(code.as_str()), Ok(code));
                }
                Err(RecoveryCodeFormatError::Empty) => {
                    prop_assert!(typed.chars().all(|c| c.is_whitespace() || c == '-'));
                }
                Err(RecoveryCodeFormatError::Malformed) => {
                    prop_assert!(typed.chars().any(|c| !c.is_whitespace() && c != '-'));
                }
            }
        }
    }
}
