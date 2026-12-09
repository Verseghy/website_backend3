//! The credentials that an `edit users` holder issues for another account
//! (ADR 0006 §5): so far the one-time reset link. Nobody types a password for
//! another person, so the server makes each credential, from random bytes that
//! the caller passes in (ADR 0008 rule 1).
//!
//! A reset link is the page [`RESET_PAGE`] with a [`ResetToken`] in the URL
//! fragment. Browsers never send the fragment, so the token stays out of the
//! access logs of the server and the router. Only the token's SHA-256 is
//! stored ([`reset_token_sha256`]). A plain hash is enough: the token has 256
//! random bits, so nobody finds it by guessing, as they could a password.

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
