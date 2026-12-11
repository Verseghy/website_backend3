//! Tests of `backend3::models::credentials`, the random source of the reset
//! links' tokens and the temporary passwords (ADR 0006 §5).
//!
//! The operating system's random source cannot be replaced by a fake, so the
//! tests hold what every draw must show: the credential has the form that
//! `domain::credentials` gives random bytes, and draws differ. With 256 and
//! 80 random bits, two equal draws among a few dozen would mean that the
//! source is not read. The domain's own tests cover the mapping from bytes
//! to a credential.

use std::collections::BTreeSet;

use backend3::{
    domain::{
        credentials::{
            RESET_PAGE, TEMPORARY_PASSWORD_ALPHABET, TEMPORARY_PASSWORD_LENGTH, reset_token_sha256,
        },
        origin::AdminOrigin,
    },
    models::credentials::{new_reset_token, new_temporary_password},
};

/// How many credentials of each kind a test draws.
const DRAWS: usize = 64;

/// The token that a reset link carries in its fragment.
///
/// - `link`: the whole link, as `ResetToken::link` writes it.
fn token_of(link: &str) -> &str {
    link.split_once("#token=").expect("a token fragment").1
}

#[test]
fn every_reset_token_is_url_safe_base64_of_256_bits_and_draws_differ() {
    let origin = AdminOrigin::parse("https://admin.example.test").expect("an origin");
    let mut seen = BTreeSet::new();
    for _ in 0..DRAWS {
        let token = new_reset_token().expect("random bytes");
        let link = token.link(&origin);
        assert!(
            link.starts_with(&format!("https://admin.example.test{RESET_PAGE}#token=")),
            "{link}"
        );
        let text = token_of(&link);
        // 32 bytes are 43 characters of base64 without padding.
        assert_eq!(text.len(), 43, "{text}");
        assert!(
            text.bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'),
            "{text}"
        );
        // What is stored is the hash of exactly that text.
        assert_eq!(token.sha256(), reset_token_sha256(text));
        assert!(seen.insert(text.to_owned()), "a token came twice: {text}");
    }
}

#[test]
fn every_temporary_password_has_the_alphabet_and_length_and_draws_differ() {
    let mut seen = BTreeSet::new();
    for _ in 0..DRAWS {
        let password = new_temporary_password().expect("random bytes");
        let text = password.as_str();
        assert_eq!(text.len(), TEMPORARY_PASSWORD_LENGTH, "{text}");
        assert!(
            text.bytes()
                .all(|byte| TEMPORARY_PASSWORD_ALPHABET.contains(&byte)),
            "{text}"
        );
        assert!(
            seen.insert(text.to_owned()),
            "a password came twice: {text}"
        );
    }
}

#[test]
fn neither_debug_form_shows_the_credential() {
    let password = new_temporary_password().expect("random bytes");
    assert!(!format!("{password:?}").contains(password.as_str()));
    let origin = AdminOrigin::parse("https://admin.example.test").expect("an origin");
    let token = new_reset_token().expect("random bytes");
    let link = token.link(&origin);
    assert!(!format!("{token:?}").contains(token_of(&link)));
}
