//! The credentials that an `edit users` holder issues for another account
//! (ADR 0006 §5): the one-time reset link and the temporary password. Nobody
//! types a password for another person, so the server makes each credential,
//! from random bytes that the caller passes in (ADR 0008 rule 1).
//!
//! A reset link is the page [`RESET_PAGE`] with a [`ResetToken`] in the URL
//! fragment. Browsers never send the fragment, so the token stays out of the
//! access logs of the server and the router. Only the token's SHA-256 is
//! stored ([`reset_token_sha256`]). A plain hash is enough: the token has 256
//! random bits, so nobody finds it by guessing, as they could a password.
//!
//! A temporary password ([`TemporaryPassword`]) is
//! [`TEMPORARY_PASSWORD_LENGTH`] characters of [`TEMPORARY_PASSWORD_ALPHABET`],
//! an alphabet without look-alike characters, because a person reads it from
//! a screen or a note and types it once. It is stored like any password, as
//! the account's Argon2id hash, and the sign-in that it opens leads only to
//! the forced password change (ADR 0006 §4, §5). The `create_account` task
//! (`crate::tasks::create_account`, parity AUTH-09) makes the temporary
//! password of the account that it creates here too, through the same random
//! source (`crate::models::credentials`).

use std::{fmt, num::NonZeroU64};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, TimeDelta, Utc};
use sha2::{Digest as _, Sha256};

use super::origin::AdminOrigin;

/// How many random bytes make a reset token (ADR 0006 §5).
pub const RESET_TOKEN_BYTES: usize = 32;

/// The admin page that redeems a reset link, below the admin origin.
pub const RESET_PAGE: &str = "/admin/jelszo-visszaallitas";

/// The token of a new reset link: 43 characters of URL-safe base64 without
/// padding, which a URL fragment carries unescaped.
///
/// It is the credential itself, so it has no `Display`, and its `Debug` hides
/// it. Only [`ResetToken::link`] gives it out.
#[derive(Clone, PartialEq, Eq)]
pub struct ResetToken(String);

impl ResetToken {
    /// The token of `random`.
    ///
    /// - `random`: bytes from the operating system's random source, fresh for
    ///   every link.
    #[must_use]
    pub fn from_random(random: [u8; RESET_TOKEN_BYTES]) -> Self {
        Self(URL_SAFE_NO_PAD.encode(random))
    }

    /// What is stored of the token: [`reset_token_sha256`].
    #[must_use]
    pub fn sha256(&self) -> [u8; 32] {
        reset_token_sha256(&self.0)
    }

    /// The whole link, as it is handed to the person.
    ///
    /// - `origin`: the origin that the admin UI is served from.
    #[must_use]
    pub fn link(&self, origin: &AdminOrigin) -> String {
        format!("{origin}{RESET_PAGE}#token={}", self.0)
    }
}

impl fmt::Debug for ResetToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ResetToken(<redacted>)")
    }
}

/// The SHA-256 of a reset token, under which its link is stored and found.
///
/// - `token`: the token as the link carries it. Its text is hashed, not the
///   bytes it encodes, so any text can be looked up without decoding it, and
///   only the issued spelling is found.
#[must_use]
pub fn reset_token_sha256(token: &str) -> [u8; 32] {
    Sha256::digest(token).into()
}

/// How many characters a temporary password has (ADR 0006 §5).
pub const TEMPORARY_PASSWORD_LENGTH: usize = 16;

/// The characters of a temporary password: the digits and the capital
/// letters, without `0`, `O`, `1` and `I`, which look alike.
///
/// One case only, so that no letter has a twin of the other case (`c` and
/// `C`, `s` and `S`), and nobody reading it aloud has to say which; the
/// lower-case look-alikes (`l`, `o`) are left out with their case. The 32
/// characters give each of the [`TEMPORARY_PASSWORD_LENGTH`] characters 5
/// random bits, 80 bits in all, for a password that is hashed with Argon2id,
/// counted by the sign-in throttle (ADR 0023 §3) and works for
/// `admin_auth.temp_password_ttl_secs` only.
pub const TEMPORARY_PASSWORD_ALPHABET: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";

// Every random byte picks a character with its remainder, which is uniform
// only while the alphabet's size divides 256.
const _: () = assert!(256 % TEMPORARY_PASSWORD_ALPHABET.len() == 0);

/// A new temporary password, as it is handed to the person.
///
/// It is the credential itself, so it has no `Display`, and its `Debug` hides
/// it. [`TemporaryPassword::as_str`] gives it out, for its hash and for the
/// one answer that shows it.
#[derive(Clone, PartialEq, Eq)]
pub struct TemporaryPassword(String);

impl TemporaryPassword {
    /// The password of `random`: each byte picks one character of
    /// [`TEMPORARY_PASSWORD_ALPHABET`] with its remainder by the alphabet's
    /// size.
    ///
    /// - `random`: bytes from the operating system's random source, fresh for
    ///   every password. The alphabet's size divides 256, so every character
    ///   is equally likely and no byte is wasted.
    #[must_use]
    pub fn from_random(random: [u8; TEMPORARY_PASSWORD_LENGTH]) -> Self {
        let alphabet = TEMPORARY_PASSWORD_ALPHABET;
        let password = random
            .iter()
            .map(|byte| char::from(alphabet[usize::from(*byte) % alphabet.len()]))
            .collect();
        Self(password)
    }

    /// The password as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for TemporaryPassword {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("TemporaryPassword(<redacted>)")
    }
}

/// When a credential that is issued at `now` expires.
///
/// - `now`: the app clock's instant of the issue.
/// - `lifetime_secs`: the credential's lifetime of `settings.admin_auth`,
///   which has no upper limit. One that ends after chrono's last instant ends
///   there, which PostgreSQL can store.
#[must_use]
pub fn expires_at(now: DateTime<Utc>, lifetime_secs: NonZeroU64) -> DateTime<Utc> {
    i64::try_from(lifetime_secs.get())
        .ok()
        .and_then(TimeDelta::try_seconds)
        .and_then(|lifetime| now.checked_add_signed(lifetime))
        .unwrap_or(DateTime::<Utc>::MAX_UTC)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::domain::password_rule::check_new_password;

    fn origin() -> AdminOrigin {
        AdminOrigin::parse("https://admin.example.test").expect("an origin")
    }

    fn secs(secs: u64) -> NonZeroU64 {
        NonZeroU64::new(secs).expect("positive")
    }

    #[test]
    fn the_link_carries_the_token_in_the_fragment() {
        // 0xfb and 0xff give the two characters in which the URL-safe alphabet
        // differs from the standard one.
        let mut random = [0xff; RESET_TOKEN_BYTES];
        random[0] = 0xfb;
        let token = format!("-{}8", "_".repeat(41));
        assert_eq!(
            ResetToken::from_random(random).link(&origin()),
            format!("https://admin.example.test/admin/jelszo-visszaallitas#token={token}")
        );
    }

    #[test]
    fn the_stored_hash_is_the_sha256_of_the_text() {
        // FIPS 180-2, appendix B.1.
        let abc = reset_token_sha256("abc");
        assert_eq!(abc[..4], [0xba, 0x78, 0x16, 0xbf]);
        assert_eq!(abc[28..], [0xf2, 0x00, 0x15, 0xad]);
    }

    #[test]
    fn debug_hides_the_token() {
        let token = ResetToken::from_random([7; RESET_TOKEN_BYTES]);
        assert_eq!(format!("{token:?}"), "ResetToken(<redacted>)");
    }

    #[test]
    fn a_temporary_password_takes_one_character_per_byte() {
        // Each byte picks the character at its remainder by 32: 0 and 32 the
        // first, 31 and 255 the last.
        let random = [0, 1, 2, 7, 8, 9, 15, 16, 22, 23, 30, 31, 32, 63, 224, 255];
        let password = TemporaryPassword::from_random(random);
        assert_eq!(password.as_str(), "2349ABHJQRYZ2Z2Z");
    }

    #[test]
    fn the_alphabet_has_no_look_alikes_and_no_character_twice() {
        let alphabet = std::str::from_utf8(TEMPORARY_PASSWORD_ALPHABET).expect("ASCII");
        for look_alike in ['0', 'O', '1', 'I', 'l', 'o'] {
            assert!(!alphabet.contains(look_alike), "{look_alike}");
        }
        assert!(
            alphabet
                .bytes()
                .all(|byte| byte.is_ascii_digit() || byte.is_ascii_uppercase())
        );
        let mut sorted = TEMPORARY_PASSWORD_ALPHABET.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), TEMPORARY_PASSWORD_ALPHABET.len());
    }

    #[test]
    fn every_byte_value_picks_each_character_equally_often() {
        // 256 byte values over 32 characters: 8 each, so no character is
        // likelier than another.
        let mut counts = std::collections::BTreeMap::<char, usize>::new();
        for byte in 0..=u8::MAX {
            let password = TemporaryPassword::from_random([byte; TEMPORARY_PASSWORD_LENGTH]);
            let first = password.as_str().chars().next().expect("a character");
            *counts.entry(first).or_default() += 1;
        }
        assert_eq!(counts.len(), TEMPORARY_PASSWORD_ALPHABET.len());
        assert!(counts.values().all(|count| *count == 8), "{counts:?}");
    }

    #[test]
    fn debug_hides_the_temporary_password() {
        let password = TemporaryPassword::from_random([7; TEMPORARY_PASSWORD_LENGTH]);
        assert_eq!(format!("{password:?}"), "TemporaryPassword(<redacted>)");
    }

    #[test]
    fn a_credential_expires_its_lifetime_after_the_issue() {
        let now: DateTime<Utc> = "2026-12-09T10:00:00.5Z".parse().expect("RFC 3339");
        let next_day: DateTime<Utc> = "2026-12-10T10:00:00.5Z".parse().expect("RFC 3339");
        assert_eq!(expires_at(now, secs(86_400)), next_day);
        for endless in [u64::MAX, i64::MAX as u64, 1 << 43] {
            assert_eq!(expires_at(now, secs(endless)), DateTime::<Utc>::MAX_UTC);
        }
    }

    proptest! {
        #[test]
        fn every_token_is_43_url_safe_characters_and_hashes_like_its_text(
            random: [u8; RESET_TOKEN_BYTES],
        ) {
            let token = ResetToken::from_random(random);
            let link = token.link(&origin());
            let (page, text) = link.split_once("#token=").expect("a fragment");
            prop_assert_eq!(page, format!("{}{RESET_PAGE}", origin()));
            prop_assert_eq!(text.len(), 43);
            prop_assert!(
                text.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
            );
            prop_assert_eq!(URL_SAFE_NO_PAD.decode(text).expect("base64"), random);
            prop_assert_eq!(token.sha256(), reset_token_sha256(text));
        }

        #[test]
        fn different_texts_have_different_hashes(left in ".{0,60}", right in ".{0,60}") {
            prop_assert_eq!(
                reset_token_sha256(&left) == reset_token_sha256(&right),
                left == right
            );
        }

        #[test]
        fn every_temporary_password_has_sixteen_characters_that_the_rule_takes(
            random: [u8; TEMPORARY_PASSWORD_LENGTH],
        ) {
            let password = TemporaryPassword::from_random(random);
            let text = password.as_str();
            prop_assert_eq!(text.len(), TEMPORARY_PASSWORD_LENGTH);
            prop_assert!(text.bytes().all(|byte| TEMPORARY_PASSWORD_ALPHABET.contains(&byte)));
            // One rule for every password (ADR 0006 §6): the person never
            // gets one that a password change would refuse.
            prop_assert_eq!(check_new_password(text), Ok(()));
            // Each character tells its byte's remainder back, so no two
            // remainders give the same password.
            let positions: Vec<u8> = text
                .bytes()
                .map(|byte| {
                    let at = TEMPORARY_PASSWORD_ALPHABET.iter().position(|c| *c == byte);
                    u8::try_from(at.expect("in the alphabet")).expect("below 32")
                })
                .collect();
            prop_assert_eq!(positions, random.map(|byte| byte % 32).to_vec());
        }

        #[test]
        fn different_remainders_give_different_temporary_passwords(
            left: [u8; TEMPORARY_PASSWORD_LENGTH],
            right: [u8; TEMPORARY_PASSWORD_LENGTH],
        ) {
            prop_assert_eq!(
                TemporaryPassword::from_random(left) == TemporaryPassword::from_random(right),
                left.map(|byte| byte % 32) == right.map(|byte| byte % 32)
            );
        }

        #[test]
        fn no_credential_expires_as_it_is_issued(
            now in 0..4_000_000_000_i64,
            lifetime in 1..=u64::MAX,
        ) {
            let now = DateTime::from_timestamp(now, 0).expect("in chrono's range");
            let end = expires_at(now, secs(lifetime));
            prop_assert!(end > now);
            prop_assert!(
                end == DateTime::<Utc>::MAX_UTC
                    || u64::try_from((end - now).num_seconds()) == Ok(lifetime)
            );
        }
    }
}
