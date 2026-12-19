//! The one format of backend3's configured keys: base64 of random bytes, at
//! least 64 of them for the session secret and the TOTP key and at least 32
//! for the content MAC key (ADR 0023 §11, ADR 0006 §1 and §6, ADR 0013 §6).
//!
//! Three keys come in through the configuration in this format: the admin
//! session's JWT secret (`auth.jwt.secret`, `JWT_SECRET` in production), the
//! TOTP encryption key (`settings.admin_auth.totp_encryption_key`,
//! `TOTP_ENCRYPTION_KEY`) and the content MAC key
//! (`settings.content_integrity.key`, `CONTENT_MAC_KEY`, and its previous
//! key during a rotation). All are decoded here, with the rules that Loco's
//! JWT applies to its secret, so a key that boots is a key Loco can sign
//! with, and all are refused with the same messages when they are not; only
//! the least length differs, so it is an argument of [`decode_key`].
//!
//! No message here contains the value or a character of it: a refused value
//! may be a wrongly pasted secret, and the messages reach the operator's
//! terminal and the pod log.
//!
//! Everything here is pure (ADR 0008 rule 1): the configured value is an
//! argument.

use base64::{DecodeError, Engine as _, engine::general_purpose::STANDARD};

/// The minimum decoded length of the session secret and the TOTP key
/// (ADR 0023 §11).
pub const CONFIGURED_KEY_MIN_LEN: usize = 64;

/// Why a configured key was refused. No message contains the value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KeyError {
    /// The value is the empty string.
    #[error("is empty")]
    Empty,
    /// The value is not standard base64 with `=` padding.
    #[error(
        "is not valid base64 ({reason}); use the standard alphabet with `=` padding, on one line"
    )]
    NotBase64 {
        /// What the decoder found, without the offending character.
        reason: String,
    },
    /// The value decodes to fewer bytes than its kind of key needs.
    #[error("decodes to {len} bytes; it must be base64 of at least {min} random bytes")]
    TooShort {
        /// The decoded length.
        len: usize,
        /// The least length of this kind of key.
        min: usize,
    },
}

/// Decodes the session secret or the TOTP key: [`decode_key`] with
/// [`CONFIGURED_KEY_MIN_LEN`].
///
/// - `encoded`: the configured value, as the configuration holds it.
///
/// # Errors
///
/// As for [`decode_key`].
pub fn decode_configured_key(encoded: &str) -> Result<Vec<u8>, KeyError> {
    decode_key(encoded, CONFIGURED_KEY_MIN_LEN)
}

/// Decodes a configured key and checks its length.
///
/// - `encoded`: the configured value, as the configuration holds it. It is
///   decoded with the engine that Loco's JWT uses for `JWT_SECRET`
///   (loco-rs 1.4.0 `src/auth/jwt.rs`: `STANDARD`, canonical padding, no
///   trailing bits; base64 0.23 here and 0.22 in Loco, which decode alike).
///   Nothing is trimmed: a trailing newline or a line break is refused,
///   because Loco would refuse it too, at the first sign-in instead of at
///   boot. The content MAC key, which Loco never reads, follows the same
///   rule, so every configured key is written alike.
/// - `min`: the least decoded length of this kind of key:
///   [`CONFIGURED_KEY_MIN_LEN`], or 32 for the content MAC key
///   (`crate::domain::rich_text::integrity::MIN_KEY_LEN`).
///
/// # Errors
///
/// [`KeyError::Empty`], [`KeyError::NotBase64`] (whitespace and line breaks
/// included) or [`KeyError::TooShort`] for fewer than `min` decoded bytes.
pub fn decode_key(encoded: &str, min: usize) -> Result<Vec<u8>, KeyError> {
    if encoded.is_empty() {
        return Err(KeyError::Empty);
    }
    let decoded = STANDARD
        .decode(encoded)
        .map_err(|error| KeyError::NotBase64 {
            reason: decode_error_reason(&error),
        })?;
    if decoded.len() < min {
        return Err(KeyError::TooShort {
            len: decoded.len(),
            min,
        });
    }
    Ok(decoded)
}

/// Describes a decoding error without the offending character, which may
/// belong to a wrongly pasted secret.
///
/// - `error`: the decoder's error.
fn decode_error_reason(error: &DecodeError) -> String {
    match error {
        DecodeError::InvalidByte(offset, _) | DecodeError::InvalidLastSymbol { offset, .. } => {
            format!("an unexpected character at position {offset}")
        }
        DecodeError::InvalidLength(len) => format!("{len} characters is not a base64 length"),
        DecodeError::InvalidPadding => "missing or wrong `=` padding".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn a_key_of_64_bytes_or_more_decodes_to_its_bytes() {
        let bytes: Vec<u8> = (0..=63).collect();
        assert_eq!(decode_configured_key(&STANDARD.encode(&bytes)), Ok(bytes));
        let long = vec![0xa5_u8; 200];
        assert_eq!(decode_configured_key(&STANDARD.encode(&long)), Ok(long));
    }

    #[test]
    fn every_refusal_says_what_is_wrong() {
        let cases = [
            (String::new(), "is empty"),
            (STANDARD.encode([1_u8; 63]), "decodes to 63 bytes"),
            ("QUJDR".to_owned(), "5 characters is not a base64 length"),
            (
                "not base64, a pasted password".to_owned(),
                "an unexpected character at position 3",
            ),
            (
                format!("{}\n", STANDARD.encode([7_u8; 64])),
                "an unexpected character at position 88",
            ),
            // `STANDARD` requires canonical padding.
            (
                STANDARD.encode([7_u8; 64]).trim_end_matches('=').to_owned(),
                "missing or wrong `=` padding",
            ),
            // The URL-safe alphabet is not what Loco decodes.
            (
                STANDARD.encode([0xfb_u8; 66]).replace('+', "-"),
                "an unexpected character at position 0",
            ),
        ];
        for (value, problem) in cases {
            let message = decode_configured_key(&value)
                .expect_err("refused")
                .to_string();
            assert!(message.contains(problem), "{value:?}: {message}");
        }
    }

    #[test]
    fn no_message_quotes_the_value() {
        for value in ["Pasted-Secret-With-Dashes", "Pasted Secret", "x\u{7}y"] {
            let message = decode_configured_key(value)
                .expect_err("refused")
                .to_string();
            assert!(!message.contains(value), "{message}");
            assert!(
                !message.contains('-') && !message.contains('\u{7}'),
                "{message}"
            );
        }
    }

    #[test]
    fn the_least_length_is_the_kind_s_own() {
        // The content MAC key's 32 bytes (ADR 0023 §11).
        let bytes = vec![0x3c_u8; 32];
        assert_eq!(decode_key(&STANDARD.encode(&bytes), 32), Ok(bytes));
        let short = decode_key(&STANDARD.encode([0x3c_u8; 31]), 32).expect_err("refused");
        assert_eq!(short, KeyError::TooShort { len: 31, min: 32 });
        assert_eq!(
            short.to_string(),
            "decodes to 31 bytes; it must be base64 of at least 32 random bytes"
        );
        // The other two keys keep their 64.
        assert_eq!(
            decode_configured_key(&STANDARD.encode([0x3c_u8; 32])),
            Err(KeyError::TooShort { len: 32, min: 64 })
        );
    }

    #[test]
    fn trailing_bits_are_refused_as_loco_refuses_them() {
        // "QR==" decodes to 0x41 with non-zero trailing bits in canonical
        // base64 ("QQ==" is the canonical form): base64 0.23's STANDARD here
        // and 0.22's in Loco both refuse it.
        let mut value = STANDARD.encode([0x41_u8; 64]);
        assert!(value.ends_with("QQ=="), "{value}");
        value.replace_range(value.len() - 3..value.len() - 2, "R");
        let message = decode_configured_key(&value)
            .expect_err("refused")
            .to_string();
        assert!(message.contains("at position 85"), "{message}");
    }

    proptest! {
        #[test]
        fn decoding_round_trips_exactly_from_64_bytes_on(
            bytes in proptest::collection::vec(any::<u8>(), 0..=160),
        ) {
            let decoded = decode_configured_key(&STANDARD.encode(&bytes));
            if bytes.is_empty() {
                prop_assert_eq!(decoded, Err(KeyError::Empty));
            } else if bytes.len() < CONFIGURED_KEY_MIN_LEN {
                prop_assert_eq!(
                    decoded,
                    Err(KeyError::TooShort { len: bytes.len(), min: CONFIGURED_KEY_MIN_LEN })
                );
            } else {
                prop_assert_eq!(decoded, Ok(bytes));
            }
        }

        #[test]
        fn any_least_length_refuses_exactly_the_shorter_keys(
            bytes in proptest::collection::vec(any::<u8>(), 1..=96),
            min in 1_usize..=96,
        ) {
            let decoded = decode_key(&STANDARD.encode(&bytes), min);
            if bytes.len() < min {
                prop_assert_eq!(decoded, Err(KeyError::TooShort { len: bytes.len(), min }));
            } else {
                prop_assert_eq!(decoded, Ok(bytes));
            }
        }

        #[test]
        fn arbitrary_text_never_panics_and_never_appears_in_the_message(
            value in "\\PC{12,80}",
        ) {
            if let Err(error) = decode_configured_key(&value) {
                prop_assert!(!error.to_string().contains(&value), "{}", error);
            }
        }
    }
}
