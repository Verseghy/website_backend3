//! The pure parts of turning two-factor sign-in on and off on the own account
//! page, „Kétlépcsős azonosítás” (ADR 0006 §6; parity AUTH-07, NEW-09).
//!
//! An enrolment shows its new secret once, in the two forms that ADR 0006 §6
//! names: an `otpauth://` URI, which the admin draws as a QR code for an
//! authenticator app to scan, and the same secret as base32 text, for an app
//! that takes it typed in. Both are built here from the secret, the issuer
//! and the account's e-mail address, in the key URI format that the common
//! authenticator apps read:
//!
//! - [`base32`]: RFC 4648 §6 base32 of the secret's bytes, upper case and
//!   without padding (20 bytes give exactly 32 characters, so no padding is
//!   ever left out);
//! - [`otpauth_uri`]: `otpauth://totp/<issuer>:<account>?secret=...` with
//!   the issuer once more as a parameter and the algorithm, digits and period
//!   of [`super::totp`] written out, so that an app that does not assume the
//!   defaults computes the same codes;
//! - [`issuer`]: the issuer is the host of the admin origin, without a port,
//!   so that the entries of the production admin, of staging and of a
//!   developer's machine have different names in one app.
//!
//! A typed code is read by [`typed_code`] before anything checks it: the
//! apps show a code as `123 456`, so white space anywhere is dropped, and
//! what is left must be the six ASCII digits that
//! [`super::totp::verify`] compares. A code that is not even that is refused
//! before the sign-in throttle counts anything, like a password that breaks
//! the password rule (ADR 0006 §6). A script's sign-in may send a code beside
//! its password (ADR 0006 §3), which [`optional_typed_code`] reads the same
//! way: there a missing or blank code is no code, not a refusal.

use super::{
    origin::AdminOrigin,
    totp::{DIGITS, STEP_SECS, TotpSecret},
};

/// The request member that carries a typed code, the name the refusals give
/// as their `field`.
pub const CODE_FIELD: &str = "code";

/// The base32 alphabet of RFC 4648 §6 (Table 3).
const BASE32_ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// How many bits one base32 character carries.
const BASE32_BITS: u32 = 5;

/// The RFC 4648 §6 base32 text of `bytes`, upper case, without the `=`
/// padding: the form of the `secret` parameter of an `otpauth://` URI, and
/// the text a person types into an authenticator app.
///
/// - `bytes`: the bytes to encode; for an enrolment, the secret's 20 bytes,
///   which give 32 characters.
#[must_use]
pub fn base32(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(5) * 8);
    // At most 4 bits wait from the last byte, and 8 more come in, so the
    // buffer never holds more than 12 bits.
    let mut buffer: u16 = 0;
    let mut bits: u32 = 0;
    let mut push = |value: u16| {
        text.push(char::from(BASE32_ALPHABET[usize::from(value & 0x1f)]));
    };
    for &byte in bytes {
        buffer = (buffer << 8) | u16::from(byte);
        bits += 8;
        while bits >= BASE32_BITS {
            bits -= BASE32_BITS;
            push(buffer >> bits);
        }
        buffer &= (1 << bits) - 1;
    }
    if bits > 0 {
        // The last bits, filled with zeros on the right (RFC 4648 §6).
        push(buffer << (BASE32_BITS - bits));
    }
    text
}

/// `text` with every byte outside RFC 3986's unreserved characters (letters,
/// digits, `-`, `.`, `_` and `~`) written as `%XX`, upper case, so that it
/// stands as one part of a URI's path or one query parameter's value.
///
/// - `text`: the text to encode, as UTF-8.
///
/// A `:` is encoded too: in the label of an `otpauth://` URI, the one literal
/// colon separates the issuer from the account.
fn percent_encode(text: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut encoded = String::with_capacity(text.len());
    for &byte in text.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(char::from(byte));
        } else {
            encoded.push('%');
            encoded.push(char::from(HEX[usize::from(byte >> 4)]));
            encoded.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
    }
    encoded
}

/// The `otpauth://` URI of a new enrolment, which the admin shows as a QR
/// code (ADR 0006 §6):
/// `otpauth://totp/<issuer>:<account>?secret=<base32>&issuer=<issuer>&algorithm=SHA1&digits=6&period=30`.
///
/// - `issuer`: who issues the codes, from [`issuer`]; the app shows it as
///   the entry's name.
/// - `account`: the account's e-mail address, which the app shows beside
///   the issuer so that a person with several accounts tells them apart.
/// - `secret`: the new secret.
///
/// The issuer and the account are percent-encoded ([`percent_encode`]), so
/// neither can end the label or add a parameter. The algorithm, the digits
/// and the period are those of [`super::totp`], written out for the apps
/// that do not assume the defaults.
#[must_use]
pub fn otpauth_uri(issuer: &str, account: &str, secret: &TotpSecret) -> String {
    let issuer = percent_encode(issuer);
    format!(
        "otpauth://totp/{issuer}:{account}?secret={secret}&issuer={issuer}&algorithm=SHA1\
         &digits={DIGITS}&period={STEP_SECS}",
        account = percent_encode(account),
        secret = base32(secret.as_bytes()),
    )
}

/// The issuer of the codes: the host of the admin origin, without its scheme
/// and port.
///
/// - `origin`: `settings.admin_auth.origin`, which is
///   `https://backend3.microshift.verseghy-gimnazium.net` in production and
///   `http://localhost:5150` locally (ADR 0014, ADR 0044).
///
/// The origin is written as a browser serialises it ([`AdminOrigin`]):
/// `<scheme>://<host>[:<port>]`, with an IPv6 address in brackets, so the
/// host is what follows `://` up to the port's colon, after a `]` for such
/// an address.
#[must_use]
pub fn issuer(origin: &AdminOrigin) -> String {
    let text = origin.as_str();
    let authority = text
        .split_once("://")
        .map_or(text, |(_, authority)| authority);
    let host = match authority.split_once(']') {
        // `[::1]:5150`: the bracketed address, brackets included.
        Some((address, _)) if authority.starts_with('[') => &authority[..=address.len()],
        _ => authority
            .split_once(':')
            .map_or(authority, |(host, _)| host),
    };
    host.to_owned()
}

/// Why a typed code was refused before it was compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeFormatError {
    /// Nothing but white space was typed: the field is required.
    Empty,
    /// What was typed is not six ASCII digits once the white space is gone.
    NotSixDigits,
}

/// The code that a person typed, as [`super::totp::verify`] compares it:
/// without white space, which the apps show between the two halves.
///
/// - `typed`: the request member as sent.
///
/// # Errors
///
/// [`CodeFormatError::Empty`] when nothing but white space was typed, and
/// [`CodeFormatError::NotSixDigits`] when what is left is not exactly
/// [`DIGITS`] ASCII digits.
pub fn typed_code(typed: &str) -> Result<String, CodeFormatError> {
    let code: String = typed.chars().filter(|c| !c.is_whitespace()).collect();
    if code.is_empty() {
        Err(CodeFormatError::Empty)
    } else if code.len() == DIGITS && code.bytes().all(|byte| byte.is_ascii_digit()) {
        Ok(code)
    } else {
        Err(CodeFormatError::NotSixDigits)
    }
}

/// The code that a script's sign-in sends beside its password, if it sends
/// one (ADR 0006 §3), read as [`typed_code`] reads a code.
///
/// - `typed`: the request member as sent, or `None` when the request left it
///   out or sent `null`.
///
/// A member that is left out, `null`, empty or only white space is no code at
/// all, as an optional text of the admin API is no value (SHR-09,
/// `super::input`): only an account with two-factor sign-in on needs a code,
/// so the member is optional, and "required" would be the wrong refusal for
/// it. The caller checks a code only for such an account; for any other it
/// checks nothing, so a script may send one every time. The sign-in refuses
/// a code that is not six digits before it looks anything up. The
/// maintainer kept these readings as built (research: DECISIONS R54 (D240)).
///
/// # Errors
///
/// [`CodeFormatError::NotSixDigits`] when something other than white space
/// was typed and what is left is not exactly [`DIGITS`] ASCII digits; never
/// [`CodeFormatError::Empty`].
pub fn optional_typed_code(typed: Option<&str>) -> Result<Option<String>, CodeFormatError> {
    match typed.map(typed_code) {
        None | Some(Err(CodeFormatError::Empty)) => Ok(None),
        Some(Ok(code)) => Ok(Some(code)),
        Some(Err(error)) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use url::Url;

    use super::*;
    use crate::domain::totp::{SECRET_LEN, code_for_step, step_at};

    /// The secret of the RFC 4226 and RFC 6238 SHA-1 vectors.
    const RFC_SECRET: [u8; SECRET_LEN] = *b"12345678901234567890";

    /// Decodes unpadded RFC 4648 base32, for the round trip below; `None` on
    /// a character outside the alphabet or a length that no input gives.
    fn decode(text: &str) -> Option<Vec<u8>> {
        if matches!(text.len() % 8, 1 | 3 | 6) {
            return None;
        }
        let mut bytes = Vec::new();
        let (mut buffer, mut bits) = (0_u32, 0_u32);
        for character in text.bytes() {
            let value = BASE32_ALPHABET.iter().position(|&c| c == character)?;
            buffer = (buffer << 5) | u32::try_from(value).ok()?;
            bits += 5;
            if bits >= 8 {
                bits -= 8;
                bytes.push(u8::try_from((buffer >> bits) & 0xff).ok()?);
            }
            buffer &= (1 << bits) - 1;
        }
        // The fill bits of the last character are zeros (RFC 4648 §6).
        (buffer == 0).then_some(bytes)
    }

    fn origin(text: &str) -> AdminOrigin {
        AdminOrigin::parse(text).expect("a browser-serialised origin")
    }

    #[test]
    fn base32_matches_rfc_4648_section_10_without_padding() {
        for (input, expected) in [
            ("", ""),
            ("f", "MY"),
            ("fo", "MZXQ"),
            ("foo", "MZXW6"),
            ("foob", "MZXW6YQ"),
            ("fooba", "MZXW6YTB"),
            ("foobar", "MZXW6YTBOI"),
        ] {
            assert_eq!(base32(input.as_bytes()), expected, "{input}");
        }
        // The secret of the RFC 6238 vectors, as the apps' own tests write it.
        assert_eq!(base32(&RFC_SECRET), "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
    }

    #[test]
    fn the_uri_names_the_issuer_the_account_and_every_parameter() {
        let secret = TotpSecret::from_bytes(RFC_SECRET);
        assert_eq!(
            otpauth_uri("backend3.example.org", "szerkeszto@example.test", &secret),
            "otpauth://totp/backend3.example.org:szerkeszto%40example.test\
             ?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=backend3.example.org\
             &algorithm=SHA1&digits=6&period=30"
        );
        // Neither part can end the label or add a parameter.
        let uri = otpauth_uri("a:b&c", "x?y#z/ő", &secret);
        assert!(
            uri.starts_with("otpauth://totp/a%3Ab%26c:x%3Fy%23z%2F%C5%91?secret="),
            "{uri}"
        );
        assert!(uri.contains("&issuer=a%3Ab%26c&"), "{uri}");
    }

    #[test]
    fn the_issuer_is_the_host_of_the_admin_origin() {
        for (configured, expected) in [
            (
                "https://backend3.microshift.verseghy-gimnazium.net",
                "backend3.microshift.verseghy-gimnazium.net",
            ),
            ("http://localhost:5150", "localhost"),
            ("http://127.0.0.1:8080", "127.0.0.1"),
            ("http://[::1]:5150", "[::1]"),
            ("https://[2001:db8::1]", "[2001:db8::1]"),
            ("https://xn--bcher-kva.example", "xn--bcher-kva.example"),
        ] {
            assert_eq!(issuer(&origin(configured)), expected, "{configured}");
        }
    }

    #[test]
    fn a_typed_code_loses_its_white_space_and_must_be_six_digits() {
        for (typed, expected) in [
            ("123456", Ok("123456")),
            ("123 456", Ok("123456")),
            (" 0 1 2\t3 4 5\n", Ok("012345")),
            ("", Err(CodeFormatError::Empty)),
            (" \t ", Err(CodeFormatError::Empty)),
            ("12345", Err(CodeFormatError::NotSixDigits)),
            ("1234567", Err(CodeFormatError::NotSixDigits)),
            ("12345a", Err(CodeFormatError::NotSixDigits)),
            ("123-456", Err(CodeFormatError::NotSixDigits)),
            // Arabic-Indic digits are digits, but not ASCII ones.
            ("١٢٣٤٥٦", Err(CodeFormatError::NotSixDigits)),
        ] {
            let expected = expected.map(str::to_owned);
            assert_eq!(typed_code(typed), expected, "{typed:?}");
        }
    }

    #[test]
    fn a_script_s_code_is_optional_and_otherwise_read_as_a_typed_code() {
        for (typed, expected) in [
            (None, Ok(None)),
            (Some(""), Ok(None)),
            (Some(" \t\n"), Ok(None)),
            (Some("123456"), Ok(Some("123456"))),
            (Some(" 123 456 "), Ok(Some("123456"))),
            (Some("12345"), Err(CodeFormatError::NotSixDigits)),
            (Some("1234567"), Err(CodeFormatError::NotSixDigits)),
            (Some("12a456"), Err(CodeFormatError::NotSixDigits)),
            (Some("١٢٣٤٥٦"), Err(CodeFormatError::NotSixDigits)),
        ] {
            let expected = expected.map(|code| code.map(str::to_owned));
            assert_eq!(optional_typed_code(typed), expected, "{typed:?}");
        }
    }

    fn any_secret() -> impl Strategy<Value = TotpSecret> {
        any::<[u8; SECRET_LEN]>().prop_map(TotpSecret::from_bytes)
    }

    proptest! {
        #[test]
        fn base32_round_trips_in_the_alphabet(bytes in proptest::collection::vec(any::<u8>(), 0..64)) {
            let text = base32(&bytes);
            prop_assert_eq!(text.len(), (bytes.len() * 8).div_ceil(5));
            prop_assert!(text.bytes().all(|byte| BASE32_ALPHABET.contains(&byte)), "{}", text);
            prop_assert_eq!(decode(&text), Some(bytes));
        }

        #[test]
        fn an_app_reads_back_what_the_uri_holds(
            secret in any_secret(),
            issuer in "\\PC{1,40}",
            account in "\\PC{1,80}",
            now in 90_i64..4_000_000_000,
        ) {
            let uri = otpauth_uri(&issuer, &account, &secret);
            let parsed = Url::parse(&uri).expect("a URI");
            prop_assert_eq!(parsed.scheme(), "otpauth");
            prop_assert_eq!(parsed.host_str(), Some("totp"));
            // One literal colon: the separator of the label.
            let label = parsed.path().trim_start_matches('/');
            let (encoded_issuer, encoded_account) = label.split_once(':').expect("a separator");
            prop_assert!(!encoded_account.contains(':'));
            let decode_part = |part: &str| {
                url::form_urlencoded::parse(format!("x={part}").as_bytes())
                    .next()
                    .map(|(_, value)| value.into_owned())
            };
            prop_assert_eq!(decode_part(encoded_issuer), Some(issuer.clone()));
            prop_assert_eq!(decode_part(encoded_account), Some(account));
            let parameters: Vec<(String, String)> = parsed
                .query_pairs()
                .map(|(name, value)| (name.into_owned(), value.into_owned()))
                .collect();
            let names: Vec<&str> = parameters.iter().map(|(name, _)| name.as_str()).collect();
            prop_assert_eq!(names, ["secret", "issuer", "algorithm", "digits", "period"]);
            prop_assert_eq!(&parameters[1].1, &issuer);
            prop_assert_eq!(&parameters[2].1, "SHA1");
            prop_assert_eq!(&parameters[3].1, "6");
            prop_assert_eq!(&parameters[4].1, "30");
            // The app's code from the decoded secret is the server's.
            let bytes = decode(&parameters[0].1).expect("base32");
            let read_back = TotpSecret::from_bytes(bytes.try_into().expect("20 bytes"));
            let step = u64::try_from(step_at(now)).expect("positive");
            prop_assert_eq!(code_for_step(&read_back, step), code_for_step(&secret, step));
        }

        #[test]
        fn the_issuer_is_a_host_without_a_port(
            host in "[a-z][a-z0-9-]{0,20}(\\.[a-z][a-z0-9-]{0,20}){0,3}",
            port in proptest::option::of(1_u16..),
            https in any::<bool>(),
        ) {
            let scheme = if https { "https" } else { "http" };
            let configured = match port {
                Some(port) => format!("{scheme}://{host}:{port}"),
                None => format!("{scheme}://{host}"),
            };
            if let Ok(origin) = AdminOrigin::parse(&configured) {
                prop_assert_eq!(issuer(&origin), host);
            }
        }

        #[test]
        fn a_typed_code_is_accepted_exactly_when_its_digits_are_six(
            typed in "[0-9 \\t]{0,12}|\\PC{0,12}",
        ) {
            let kept: String = typed.chars().filter(|c| !c.is_whitespace()).collect();
            let six_digits = kept.len() == DIGITS && kept.bytes().all(|byte| byte.is_ascii_digit());
            match typed_code(&typed) {
                Ok(code) => {
                    prop_assert!(six_digits);
                    prop_assert_eq!(code, kept);
                }
                Err(CodeFormatError::Empty) => prop_assert!(kept.is_empty()),
                Err(CodeFormatError::NotSixDigits) => {
                    prop_assert!(!kept.is_empty() && !six_digits);
                }
            }
        }

        #[test]
        fn a_script_s_code_is_no_code_exactly_when_nothing_but_white_space_came(
            typed in proptest::option::of("[0-9 \\t]{0,12}|\\PC{0,12}"),
        ) {
            let read = optional_typed_code(typed.as_deref());
            match typed.as_deref().map(typed_code) {
                // Missing, or blank: no code, never the refusal of an empty one.
                None | Some(Err(CodeFormatError::Empty)) => prop_assert_eq!(read, Ok(None)),
                // Otherwise exactly what a typed code gives.
                Some(other) => prop_assert_eq!(read, other.map(Some)),
            }
        }
    }
}
