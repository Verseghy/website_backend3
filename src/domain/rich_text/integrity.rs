//! The integrity tag of a stored rich-text body, `content_mac` (ADR 0013 §6,
//! editor.md §8.1).
//!
//! Both public sites insert a post's or a page's body as trusted HTML, so a
//! body may be served verbatim only when backend3 itself wrote it: the
//! sanitiser's output, stored by the content write service
//! (`crate::models::content`). Anything else that reaches a body column (a
//! direct SQL change, a restored backup of another environment, a row that
//! an older policy wrote) is sanitised again before it leaves backend3
//! (`serve_content`, editor.md §8.2). The tag tells the two apart: the
//! write service stores it beside the body, and [`verify`] checks it.
//!
//! **The tag** is `k<key id>:` followed by the lowercase hex
//! HMAC-SHA256, under the ring's current key, of
//! `policy ‖ 0x00 ‖ entity ‖ 0x00 ‖ id ‖ 0x00 ‖ content`: the policy the
//! body was sanitised under ([`POLICY_VERSION`] for every write), the table
//! ([`ContentEntity`]), the row id in decimal and the body's UTF-8 bytes.
//! Binding the policy, the table and the row means that a valid tag copied
//! onto another row, another table or another policy does not verify there.
//! The content comes last, so it may hold any byte; the policy, the table
//! and the id hold no zero byte (a body is served verbatim only under
//! [`POLICY_VERSION`] itself, below), so the input is never ambiguous.
//!
//! **The key ring** ([`ContentIntegrity`]) is passed in, built at boot from
//! `settings.content_integrity`; nothing here reads the environment
//! (ADR 0008 rule 1). Its first key is current and signs; every key
//! verifies, so that during a rotation the rows the previous key tagged are
//! still served verbatim until `content_normalize` re-tags them (editor.md
//! §8.3). A key is base64 of at least [`MIN_KEY_LEN`] random bytes
//! (ADR 0023 §11).
//!
//! **The key id** is not configured: it is the first [`KEY_ID_HEX_DIGITS`]
//! lowercase hex digits of the HMAC-SHA256 of [`KEY_ID_INFO`] under the key
//! itself ([`MacKey::id`]). So a rotation sets the new key as current and
//! the old one as previous, and each keeps the id its tags carry, with no
//! number to assign or to keep in step. The id is a fingerprint of the key
//! that reveals nothing of it, and the info string holds no zero byte, so
//! no tag input can equal it. A ring refuses two keys with the same id
//! ([`RingError::SameKeyId`]), which also refuses the same key twice.
//!
//! **Verification is constant-time** in the expected MAC: the tag's MAC is
//! compared with `Mac::verify_slice` of the `hmac` crate. The key id and the
//! tag's form are not secret and are checked first.
//!
//! **What verifies** ([`verify`], the read rule of editor.md §8.2): a body
//! whose tag verifies with a key of the ring and whose `content_policy` is
//! [`POLICY_VERSION`] is served verbatim ([`Verdict::serves_verbatim`]);
//! every other body takes the fallback, and every body that is not tagged
//! with the current key under the current policy is one that
//! `content_normalize` selects ([`Verdict::needs_retag`]). A NULL body has
//! nothing to verify ([`Verdict::NoBody`]).
//!
//! The local environments share one public throwaway key,
//! [`PUBLISHED_LOCAL_KEY`], whose decoded text says so (ADR 0034 §2 item 3);
//! production refuses it at boot (ADR 0034 §3,
//! `Settings::refuse_published_keys`).
//!
//! Key bytes are not zeroed when they are dropped, as for the TOTP key
//! (`super::super::totp_secret`): Loco keeps the configured text in its
//! `Config` for the life of the process.

use std::fmt;

use hmac::{Hmac, KeyInit as _, Mac as _};
use sha2::Sha256;

use super::POLICY_VERSION;
use crate::domain::configured_key::{KeyError, decode_key};

/// The least decoded length of a content MAC key (ADR 0023 §11).
pub const MIN_KEY_LEN: usize = 32;

/// The message whose MAC under a key gives that key's id. Changing it
/// changes every key's id, so no stored tag would verify any more.
pub const KEY_ID_INFO: &[u8] = b"backend3 content-mac key id v1";

/// How many lowercase hex digits a key id has: 32 bits, so two keys of one
/// ring share an id with a chance of one in four billion, which
/// [`ContentIntegrity::new`] refuses.
pub const KEY_ID_HEX_DIGITS: usize = 8;

/// How many lowercase hex digits the MAC of a tag has: HMAC-SHA256 gives 32
/// bytes.
pub const MAC_HEX_DIGITS: usize = 64;

/// The length of every tag: `k`, the key id, `:` and the MAC.
pub const TAG_LEN: usize = 1 + KEY_ID_HEX_DIGITS + 1 + MAC_HEX_DIGITS;

/// What [`PUBLISHED_LOCAL_KEY`] decodes to: a sentence that says the key is
/// public and throwaway, so whoever decodes it cannot mistake it for a
/// secret. At 106 bytes it meets [`MIN_KEY_LEN`].
pub const PUBLISHED_LOCAL_KEY_TEXT: &[u8] = b"backend3 content MAC key: public and throwaway, \
for development, test and e2e only; production refuses it.";

/// The content MAC key of `config/development.yaml`, `config/test.yaml` and
/// `config/e2e.yaml`: the base64 of [`PUBLISHED_LOCAL_KEY_TEXT`].
///
/// It is public, like the compose database's `loco`/`loco`, and protects
/// nothing; a fixed value keeps local runs and tests reproducible, which
/// ADR 0034 §2 item 3 allows for a fixed throwaway key whose own text says
/// that it is public and throwaway. Production refuses it at boot, as the
/// current key and as the previous one ([`MacKey::is_published_local_key`],
/// run by `Settings::refuse_published_keys` in `src/settings.rs`; ADR 0034
/// §3).
pub const PUBLISHED_LOCAL_KEY: &str = "YmFja2VuZDMgY29udGVudCBNQUMga2V5OiBwdWJsaWMgYW5kIHRocm93YXdheSwgZm9yIGRldmVsb3BtZW50LCB0ZXN0IGFuZCBlMmUgb25seTsgcHJvZHVjdGlvbiByZWZ1c2VzIGl0Lg==";

/// HMAC-SHA256.
type HmacSha256 = Hmac<Sha256>;

/// The lowercase hex digits, indexed by their value.
const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

/// The table a body is stored in, which its tag binds: a post's tag does
/// not verify on a page with the same id and bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContentEntity {
    /// `posts.content`.
    Posts,
    /// `pages.content`.
    Pages,
}

impl ContentEntity {
    /// Every table with a rich-text body.
    pub const ALL: [Self; 2] = [Self::Posts, Self::Pages];

    /// The table's name, as the tag binds it and as the revisions and the
    /// activity log name the entity.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Posts => "posts",
            Self::Pages => "pages",
        }
    }
}

/// One key of the ring: the decoded key and its id ([`MacKey::id`]).
///
/// `Debug` shows the id only, never a byte of the key, and equality looks
/// at every byte, so its time does not depend on where two keys differ.
#[derive(Clone)]
pub struct MacKey {
    /// The key's id: the first [`KEY_ID_HEX_DIGITS`] hex digits of the MAC
    /// of [`KEY_ID_INFO`] under the key.
    id: String,
    /// The decoded key, at least [`MIN_KEY_LEN`] bytes.
    bytes: Vec<u8>,
    /// HMAC-SHA256 keyed with `bytes`, before any input: each tag starts
    /// from a copy, so the key schedule runs once.
    mac: HmacSha256,
}

impl MacKey {
    /// A key from its decoded bytes.
    ///
    /// - `bytes`: at least [`MIN_KEY_LEN`] random bytes.
    ///
    /// # Errors
    ///
    /// [`KeyError::TooShort`] for fewer than [`MIN_KEY_LEN`] bytes.
    ///
    /// # Panics
    ///
    /// Never: HMAC takes a key of any length (RFC 2104 §2 hashes a longer
    /// one), so the `hmac` crate's keyed constructor cannot fail.
    pub fn new(bytes: Vec<u8>) -> Result<Self, KeyError> {
        if bytes.len() < MIN_KEY_LEN {
            return Err(KeyError::TooShort {
                len: bytes.len(),
                min: MIN_KEY_LEN,
            });
        }
        let mac = HmacSha256::new_from_slice(&bytes).expect("HMAC takes a key of any length");
        let mut fingerprint = mac.clone();
        fingerprint.update(KEY_ID_INFO);
        let digest = fingerprint.finalize().into_bytes();
        let id = hex(&digest[..KEY_ID_HEX_DIGITS / 2]);
        Ok(Self { id, bytes, mac })
    }

    /// Decodes a configured key.
    ///
    /// - `encoded`: the configured value, which production reads from
    ///   `CONTENT_MAC_KEY` (or `CONTENT_MAC_PREVIOUS_KEY`). It is decoded as
    ///   every configured key is (`crate::domain::configured_key`): standard
    ///   base64 with `=` padding, nothing trimmed.
    ///
    /// # Errors
    ///
    /// [`KeyError::Empty`], [`KeyError::NotBase64`] (whitespace and line
    /// breaks included) or [`KeyError::TooShort`] for fewer than
    /// [`MIN_KEY_LEN`] decoded bytes. No message contains the value.
    pub fn from_base64(encoded: &str) -> Result<Self, KeyError> {
        Self::new(decode_key(encoded, MIN_KEY_LEN)?)
    }

    /// The key's id, which every tag it makes carries after `k`:
    /// [`KEY_ID_HEX_DIGITS`] lowercase hex digits.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Whether this is [`PUBLISHED_LOCAL_KEY`], the public throwaway key of
    /// the local environments, which production refuses (ADR 0034 §3).
    ///
    /// The decoded bytes are compared, not the configured strings, so the
    /// answer does not depend on how the same bytes were written. A key that
    /// differs from the published bytes in any byte, or is a prefix of them,
    /// is another key.
    #[must_use]
    pub fn is_published_local_key(&self) -> bool {
        same_bytes(&self.bytes, PUBLISHED_LOCAL_KEY_TEXT)
    }

    /// The MAC of one body under this key, before it is finalised.
    ///
    /// - `policy`, `entity`, `id`, `content`: what the tag binds (the module
    ///   documentation).
    fn mac_of(&self, policy: &str, entity: ContentEntity, id: i64, content: &str) -> HmacSha256 {
        let mut mac = self.mac.clone();
        mac.update(policy.as_bytes());
        mac.update(&[0]);
        mac.update(entity.as_str().as_bytes());
        mac.update(&[0]);
        mac.update(id.to_string().as_bytes());
        mac.update(&[0]);
        mac.update(content.as_bytes());
        mac
    }
}

impl fmt::Debug for MacKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "MacKey(id {}, <redacted>)", self.id)
    }
}

impl PartialEq for MacKey {
    fn eq(&self, other: &Self) -> bool {
        // No request path compares keys: the typed settings derive equality
        // for their tests, and the boot checks compare a configured key with
        // the published one and the ring's ids. The fold still avoids an
        // early exit.
        same_bytes(&self.bytes, &other.bytes)
    }
}

impl Eq for MacKey {}

/// Whether two byte strings are equal, looking at every byte of the
/// shorter one whatever it finds.
///
/// - `left`, `right`: the two byte strings.
fn same_bytes(left: &[u8], right: &[u8]) -> bool {
    let difference = left
        .iter()
        .zip(right)
        .fold(0_u8, |acc, (l, r)| acc | (l ^ r));
    left.len() == right.len() && difference == 0
}

/// Why a key ring was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RingError {
    /// The ring has no key, so nothing could sign.
    #[error("the content MAC key ring has no key; it needs the current key")]
    Empty,
    /// Two keys share an id: the same key given twice, or, with a chance of
    /// one in four billion, two keys whose ids collide. Tags could not say
    /// which key made them.
    #[error(
        "two keys of the content MAC key ring have the id {id}: the same key twice, or two keys \
         whose ids collide; give the previous key only during a rotation, and a new random key \
         as the current one"
    )]
    SameKeyId {
        /// The shared id, which reveals nothing of the keys.
        id: String,
    },
}

/// The key ring that tags and verifies stored bodies (editor.md §8.1):
/// `ContentIntegrity::new(keys)`, its first key current.
///
/// Built once at boot from `settings.content_integrity` and handed to the
/// content write service (`crate::models::content::ContentSanitising`),
/// which every writer and reader of a body takes it from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentIntegrity {
    /// The keys, the current one first; their ids differ.
    keys: Vec<MacKey>,
}

/// What [`ContentIntegrity::check_tag`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagCheck {
    /// The tag verifies with the current key.
    CurrentKey,
    /// The tag verifies with an older key of the ring, the previous key of a
    /// rotation.
    OlderKey,
    /// The tag does not have the form `k<key id>:<MAC>` of [`TAG_LEN`]
    /// lowercase characters.
    Malformed,
    /// The tag names a key that the ring does not hold.
    UnknownKey,
    /// The tag names a key of the ring, but its MAC is not the one of these
    /// bytes, this row, this table and this policy.
    Mismatch,
}

impl ContentIntegrity {
    /// A ring of `keys`, the first one current.
    ///
    /// - `keys`: the current key, then the previous one during a rotation
    ///   (editor.md §8.3). Each key verifies; only the first signs.
    ///
    /// # Errors
    ///
    /// [`RingError::Empty`] without a key, and [`RingError::SameKeyId`] when
    /// two keys have the same id.
    pub fn new(keys: Vec<MacKey>) -> Result<Self, RingError> {
        if keys.is_empty() {
            return Err(RingError::Empty);
        }
        for (index, key) in keys.iter().enumerate() {
            if keys[..index].iter().any(|earlier| earlier.id == key.id) {
                return Err(RingError::SameKeyId { id: key.id.clone() });
            }
        }
        Ok(Self { keys })
    }

    /// The key that signs.
    ///
    /// # Panics
    ///
    /// Never: [`Self::new`] refuses a ring without a key.
    #[must_use]
    pub fn current(&self) -> &MacKey {
        self.keys.first().expect("a ring has a key")
    }

    /// The ids of the ring's keys, the current one first.
    pub fn key_ids(&self) -> impl Iterator<Item = &str> {
        self.keys.iter().map(MacKey::id)
    }

    /// The tag of a body that the content write service stores now: under
    /// the current key and [`POLICY_VERSION`], the policy of every write.
    ///
    /// - `entity`: the table the body is written to.
    /// - `id`: the row's id, the record that the same `UPDATE` writes.
    /// - `content`: the body as it is stored, the sanitiser's output.
    ///
    /// The result is [`TAG_LEN`] ASCII characters long.
    #[must_use]
    pub fn tag(&self, entity: ContentEntity, id: i64, content: &str) -> String {
        tag_with(self.current(), POLICY_VERSION, entity, id, content)
    }

    /// Checks `tag` against a stored body.
    ///
    /// - `policy`: the row's `content_policy`, as stored.
    /// - `entity`: the table the row is in.
    /// - `id`: the row's id.
    /// - `content`: the row's body, as stored.
    /// - `tag`: the row's `content_mac`, as stored.
    ///
    /// The form and the key id are checked first, then the MAC, in constant
    /// time with respect to the expected value (`Mac::verify_slice`).
    #[must_use]
    pub fn check_tag(
        &self,
        policy: &str,
        entity: ContentEntity,
        id: i64,
        content: &str,
        tag: &str,
    ) -> TagCheck {
        let Some((key_id, mac)) = parse_tag(tag) else {
            return TagCheck::Malformed;
        };
        let Some(index) = self.keys.iter().position(|key| key.id == key_id) else {
            return TagCheck::UnknownKey;
        };
        let key = &self.keys[index];
        if key
            .mac_of(policy, entity, id, content)
            .verify_slice(&mac)
            .is_err()
        {
            return TagCheck::Mismatch;
        }
        if index == 0 {
            TagCheck::CurrentKey
        } else {
            TagCheck::OlderKey
        }
    }
}

/// The tag of a body under `key` and `policy`.
///
/// - `key`: the key that signs.
/// - `policy`, `entity`, `id`, `content`: what the tag binds.
fn tag_with(key: &MacKey, policy: &str, entity: ContentEntity, id: i64, content: &str) -> String {
    let digest = key
        .mac_of(policy, entity, id, content)
        .finalize()
        .into_bytes();
    let mut tag = String::with_capacity(TAG_LEN);
    tag.push('k');
    tag.push_str(&key.id);
    tag.push(':');
    tag.push_str(&hex(&digest));
    tag
}

/// Reads a tag's key id and MAC, or `None` for a tag of another form: other
/// than `k`, [`KEY_ID_HEX_DIGITS`] lowercase hex digits, `:` and
/// [`MAC_HEX_DIGITS`] lowercase hex digits. Only the write service makes
/// tags, always in this form, so no other spelling is read.
///
/// - `tag`: the stored `content_mac`.
fn parse_tag(tag: &str) -> Option<(&str, [u8; MAC_HEX_DIGITS / 2])> {
    if tag.len() != TAG_LEN {
        return None;
    }
    let rest = tag.strip_prefix('k')?;
    let (key_id, mac) = rest.split_once(':')?;
    if key_id.len() != KEY_ID_HEX_DIGITS || !key_id.bytes().all(is_lower_hex) {
        return None;
    }
    let mut bytes = [0_u8; MAC_HEX_DIGITS / 2];
    let digits = mac.as_bytes();
    if digits.len() != MAC_HEX_DIGITS {
        return None;
    }
    let (pairs, _) = digits.as_chunks::<2>();
    for (byte, [high, low]) in bytes.iter_mut().zip(pairs) {
        *byte = (hex_value(*high)? << 4) | hex_value(*low)?;
    }
    Some((key_id, bytes))
}

/// Whether `byte` is a lowercase hex digit.
///
/// - `byte`: the character.
const fn is_lower_hex(byte: u8) -> bool {
    matches!(byte, b'0'..=b'9' | b'a'..=b'f')
}

/// The value of a lowercase hex digit, or `None` for another character.
///
/// - `byte`: the character.
const fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

/// `bytes` in lowercase hex. The read path writes its cache key with it too
/// (`super::serve::cache_key`).
///
/// - `bytes`: what to write.
pub(super) fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(char::from(HEX_DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(HEX_DIGITS[usize::from(byte & 0x0f)]));
    }
    text
}

/// A stored body with what its tag binds: the columns of one row of `posts`
/// or `pages` that [`verify`] reads. The models build it from a row
/// (`posts::Model::stored_body`, `pages::Model::stored_body`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoredBody<'a> {
    /// The table the row is in.
    pub entity: ContentEntity,
    /// The row's id.
    pub id: i64,
    /// `content`; `None` for NULL (a post without a body).
    pub content: Option<&'a str>,
    /// `content_policy`; `None` for NULL.
    pub policy: Option<&'a str>,
    /// `content_mac`; `None` for NULL.
    pub mac: Option<&'a str>,
}

/// Why a stored body is not served verbatim.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Unverified {
    /// `content_mac` is NULL: the body was never written by the write
    /// service, or the tag was cleared.
    MissingTag,
    /// `content_policy` is NULL while a tag is there.
    MissingPolicy,
    /// The tag is not of the form the write service writes.
    MalformedTag,
    /// The tag names a key that the ring does not hold: another
    /// environment's key, or a key removed after a rotation.
    UnknownKey,
    /// The tag does not verify for this body, row, table and policy: the
    /// body was changed outside the write service, or the tag was copied
    /// from another row, table or policy.
    Mismatch,
    /// The tag verifies, but under an older policy than [`POLICY_VERSION`].
    OlderPolicy,
}

impl Unverified {
    /// Every reason.
    pub const ALL: [Self; 6] = [
        Self::MissingTag,
        Self::MissingPolicy,
        Self::MalformedTag,
        Self::UnknownKey,
        Self::Mismatch,
        Self::OlderPolicy,
    ];

    /// The reason's name in a log line, a set the code bounds.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MissingTag => "missing_tag",
            Self::MissingPolicy => "missing_policy",
            Self::MalformedTag => "malformed_tag",
            Self::UnknownKey => "unknown_key",
            Self::Mismatch => "mismatch",
            Self::OlderPolicy => "older_policy",
        }
    }
}

/// What [`verify`] found for a stored body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Verdict {
    /// The body is NULL: there is nothing to serve but `""` (public-api.md
    /// DEC-5a) and nothing to tag.
    NoBody,
    /// The tag verifies with the current key and the policy is
    /// [`POLICY_VERSION`]: the stored bytes are served verbatim.
    Current,
    /// The tag verifies with an older key of the ring and the policy is
    /// [`POLICY_VERSION`]: served verbatim, and re-tagged with the current
    /// key by `content_normalize` (editor.md §8.3).
    OlderKey,
    /// Anything else: the body takes the fallback (editor.md §8.2).
    Unverified(Unverified),
}

impl Verdict {
    /// Whether the stored bytes may leave backend3 as they are (editor.md
    /// §8.2): the tag verifies with a key of the ring and the policy is
    /// current. Always `false` for [`Verdict::NoBody`], whose answer is
    /// `""`.
    #[must_use]
    pub const fn serves_verbatim(self) -> bool {
        matches!(self, Self::Current | Self::OlderKey)
    }

    /// Whether `content_normalize` selects the row for its tag or its
    /// policy (editor.md §8.3): the tag does not verify with the current key,
    /// or the policy is not the current one. A NULL body is never selected.
    #[must_use]
    pub const fn needs_retag(self) -> bool {
        matches!(self, Self::OlderKey | Self::Unverified(_))
    }
}

/// Checks a stored body's tag: the read rule of editor.md §8.2, which
/// `serve_content` and `content_normalize` share.
///
/// - `row`: the stored body with its policy, its tag and what the tag binds.
/// - `ring`: the deployment's key ring.
///
/// The tag is checked against the policy as stored, so a tag copied from a
/// row of another policy does not verify. A tag that verifies under an older
/// policy is [`Unverified::OlderPolicy`]: authentic, but sanitised under
/// rules that are no longer the current ones. So a body is served verbatim
/// only under [`POLICY_VERSION`] itself.
#[must_use]
pub fn verify(row: &StoredBody<'_>, ring: &ContentIntegrity) -> Verdict {
    let Some(content) = row.content else {
        return Verdict::NoBody;
    };
    let Some(mac) = row.mac else {
        return Verdict::Unverified(Unverified::MissingTag);
    };
    let Some(policy) = row.policy else {
        return Verdict::Unverified(Unverified::MissingPolicy);
    };
    let checked = ring.check_tag(policy, row.entity, row.id, content, mac);
    let verified = match checked {
        TagCheck::Malformed => return Verdict::Unverified(Unverified::MalformedTag),
        TagCheck::UnknownKey => return Verdict::Unverified(Unverified::UnknownKey),
        TagCheck::Mismatch => return Verdict::Unverified(Unverified::Mismatch),
        TagCheck::CurrentKey => Verdict::Current,
        TagCheck::OlderKey => Verdict::OlderKey,
    };
    if policy == POLICY_VERSION {
        verified
    } else {
        Verdict::Unverified(Unverified::OlderPolicy)
    }
}

#[cfg(test)]
mod tests {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use proptest::prelude::*;

    use super::*;

    /// A key of `len` bytes, each `byte`: a fixed input of the tests alone.
    fn key_of(byte: u8, len: usize) -> MacKey {
        MacKey::new(vec![byte; len]).expect("long enough")
    }

    /// A ring of one key of 32 bytes `byte`.
    fn ring_of(byte: u8) -> ContentIntegrity {
        ContentIntegrity::new(vec![key_of(byte, 32)]).expect("one key")
    }

    /// A stored post body of row `id` with `policy` and `mac`.
    fn post<'a>(id: i64, content: &'a str, policy: &'a str, mac: &'a str) -> StoredBody<'a> {
        StoredBody {
            entity: ContentEntity::Posts,
            id,
            content: Some(content),
            policy: Some(policy),
            mac: Some(mac),
        }
    }

    /// RFC 4231 test case 2: HMAC-SHA256 of "what do ya want for nothing?"
    /// under the key "Jefe". The key is too short for a ring, so the vector
    /// is checked on the crate's MAC itself, which the ring keys use.
    #[test]
    fn the_mac_is_rfc_4231_hmac_sha256() {
        let mut mac = HmacSha256::new_from_slice(b"Jefe").expect("any length");
        mac.update(b"what do ya want for nothing?");
        assert_eq!(
            hex(&mac.finalize().into_bytes()),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn a_tag_is_the_key_id_and_the_hex_mac_of_the_bound_values() {
        let key = key_of(0x0b, 32);
        let ring = ContentIntegrity::new(vec![key.clone()]).expect("one key");
        let tag = ring.tag(ContentEntity::Posts, 42, "<p>Szöveg</p>");
        assert_eq!(tag.len(), TAG_LEN);
        // Computed independently: the message as editor.md §8.1 writes it.
        let mut mac = HmacSha256::new_from_slice(&[0x0b; 32]).expect("any length");
        mac.update(POLICY_VERSION.as_bytes());
        mac.update(b"\0posts\x0042\0<p>Sz\xc3\xb6veg</p>");
        let expected = format!("k{}:{}", key.id(), hex(&mac.finalize().into_bytes()));
        assert_eq!(tag, expected);
        // The id is the MAC of the info string under the key.
        let mut fingerprint = HmacSha256::new_from_slice(&[0x0b; 32]).expect("any length");
        fingerprint.update(KEY_ID_INFO);
        let digest = fingerprint.finalize().into_bytes();
        assert_eq!(key.id(), hex(&digest[..4]));
        assert_eq!(key.id().len(), KEY_ID_HEX_DIGITS);
    }

    #[test]
    fn the_tag_verifies_on_its_own_row_only() {
        let ring = ring_of(1);
        let body = "<p>Első</p>";
        let tag = ring.tag(ContentEntity::Posts, 7, body);
        // (a) its own row, the current policy.
        assert_eq!(
            verify(&post(7, body, POLICY_VERSION, &tag), &ring),
            Verdict::Current
        );
        // (b) the bytes changed outside the write service.
        assert_eq!(
            verify(&post(7, "<p>Második</p>", POLICY_VERSION, &tag), &ring),
            Verdict::Unverified(Unverified::Mismatch)
        );
        // (c) another row, another table, another policy.
        assert_eq!(
            verify(&post(8, body, POLICY_VERSION, &tag), &ring),
            Verdict::Unverified(Unverified::Mismatch)
        );
        let page = StoredBody {
            entity: ContentEntity::Pages,
            ..post(7, body, POLICY_VERSION, &tag)
        };
        assert_eq!(
            verify(&page, &ring),
            Verdict::Unverified(Unverified::Mismatch)
        );
        assert_eq!(
            verify(&post(7, body, "content-v1", &tag), &ring),
            Verdict::Unverified(Unverified::Mismatch)
        );
        // (d) a key that the ring does not hold.
        assert_eq!(
            verify(&post(7, body, POLICY_VERSION, &tag), &ring_of(2)),
            Verdict::Unverified(Unverified::UnknownKey)
        );
    }

    #[test]
    fn an_authentic_tag_of_an_older_policy_is_not_served_verbatim() {
        let ring = ring_of(3);
        let tag = tag_with(
            ring.current(),
            "content-v1",
            ContentEntity::Pages,
            5,
            "<p>x</p>",
        );
        let row = StoredBody {
            entity: ContentEntity::Pages,
            id: 5,
            content: Some("<p>x</p>"),
            policy: Some("content-v1"),
            mac: Some(&tag),
        };
        assert_eq!(
            ring.check_tag("content-v1", ContentEntity::Pages, 5, "<p>x</p>", &tag),
            TagCheck::CurrentKey
        );
        let verdict = verify(&row, &ring);
        assert_eq!(verdict, Verdict::Unverified(Unverified::OlderPolicy));
        assert!(!verdict.serves_verbatim());
        assert!(verdict.needs_retag());
    }

    #[test]
    fn the_previous_key_verifies_until_it_leaves_the_ring() {
        let old = key_of(4, 40);
        let new = key_of(5, 48);
        let before = ContentIntegrity::new(vec![old.clone()]).expect("one key");
        let tag = before.tag(ContentEntity::Posts, 3, "<p>régi</p>");
        let row = post(3, "<p>régi</p>", POLICY_VERSION, &tag);
        assert_eq!(verify(&row, &before), Verdict::Current);

        // The rotation: the new key current, the old one previous.
        let during = ContentIntegrity::new(vec![new.clone(), old]).expect("two keys");
        let verdict = verify(&row, &during);
        assert_eq!(verdict, Verdict::OlderKey);
        assert!(verdict.serves_verbatim());
        assert!(verdict.needs_retag());
        // A new write signs with the new key.
        let retagged = during.tag(ContentEntity::Posts, 3, "<p>régi</p>");
        assert!(
            retagged.starts_with(&format!("k{}:", new.id())),
            "{retagged}"
        );
        assert_eq!(
            verify(&post(3, "<p>régi</p>", POLICY_VERSION, &retagged), &during),
            Verdict::Current
        );

        // The old key removed: its tags no longer verify.
        let after = ContentIntegrity::new(vec![new]).expect("one key");
        assert_eq!(
            verify(&row, &after),
            Verdict::Unverified(Unverified::UnknownKey)
        );
    }

    #[test]
    fn a_body_without_a_tag_or_a_policy_is_not_verified() {
        let ring = ring_of(6);
        let tag = ring.tag(ContentEntity::Posts, 1, "<p>a</p>");
        let missing_tag = StoredBody {
            mac: None,
            ..post(1, "<p>a</p>", POLICY_VERSION, &tag)
        };
        assert_eq!(
            verify(&missing_tag, &ring),
            Verdict::Unverified(Unverified::MissingTag)
        );
        let missing_policy = StoredBody {
            policy: None,
            ..post(1, "<p>a</p>", POLICY_VERSION, &tag)
        };
        assert_eq!(
            verify(&missing_policy, &ring),
            Verdict::Unverified(Unverified::MissingPolicy)
        );
        // A NULL body has nothing to verify, whatever the other columns hold.
        let no_body = StoredBody {
            content: None,
            ..post(1, "<p>a</p>", POLICY_VERSION, &tag)
        };
        assert_eq!(verify(&no_body, &ring), Verdict::NoBody);
        assert!(!Verdict::NoBody.serves_verbatim());
        assert!(!Verdict::NoBody.needs_retag());
        assert!(Verdict::Current.serves_verbatim());
        assert!(!Verdict::Current.needs_retag());
        for reason in Unverified::ALL {
            assert!(!Verdict::Unverified(reason).serves_verbatim(), "{reason:?}");
            assert!(Verdict::Unverified(reason).needs_retag(), "{reason:?}");
        }
    }

    #[test]
    fn only_the_written_form_of_a_tag_is_read() {
        let ring = ring_of(7);
        let tag = ring.tag(ContentEntity::Posts, 9, "<p>b</p>");
        let check = |candidate: &str| {
            ring.check_tag(
                POLICY_VERSION,
                ContentEntity::Posts,
                9,
                "<p>b</p>",
                candidate,
            )
        };
        assert_eq!(check(&tag), TagCheck::CurrentKey);
        let id = ring.current().id().to_owned();
        let mac = &tag[KEY_ID_HEX_DIGITS + 2..];
        for malformed in [
            String::new(),
            "k1:00".to_owned(),
            tag.to_uppercase(),
            format!("K{id}:{mac}"),
            format!("k{id}-{mac}"),
            format!("k{id}:{}", mac.to_uppercase()),
            format!("k{id}:{mac}0"),
            format!("k{id}:{}", &mac[1..]),
            format!("k{}:{mac}0", &id[1..]),
            format!("k{id}:{}g", &mac[1..]),
            format!("k{id}:{}é", &mac[2..]),
            format!(" {tag}"),
        ] {
            assert_eq!(check(&malformed), TagCheck::Malformed, "{malformed:?}");
        }
        // The right form with an id that the ring does not hold.
        assert_eq!(
            check(&format!("k00000000:{mac}")),
            if id == "00000000" {
                TagCheck::CurrentKey
            } else {
                TagCheck::UnknownKey
            }
        );
        // The right id with one MAC digit changed.
        let mut changed = tag.clone().into_bytes();
        let last = changed.len() - 1;
        changed[last] = if changed[last] == b'0' { b'1' } else { b'0' };
        let changed = String::from_utf8(changed).expect("ASCII");
        assert_eq!(check(&changed), TagCheck::Mismatch);
    }

    #[test]
    fn a_key_needs_32_bytes_of_standard_base64() {
        assert_eq!(
            MacKey::new(vec![1; 31]).map(|key| key.id().to_owned()),
            Err(KeyError::TooShort { len: 31, min: 32 })
        );
        let key = MacKey::from_base64(&STANDARD.encode([9_u8; 32])).expect("32 bytes");
        assert_eq!(key, key_of(9, 32));
        for (value, problem) in [
            (String::new(), "is empty"),
            (
                STANDARD.encode([9_u8; 31]),
                "decodes to 31 bytes; it must be base64 of at least 32 random bytes",
            ),
            (
                format!("{}\n", STANDARD.encode([9_u8; 32])),
                "is not valid base64",
            ),
            ("not a key".to_owned(), "is not valid base64"),
        ] {
            let message = MacKey::from_base64(&value)
                .expect_err("refused")
                .to_string();
            assert!(message.starts_with(problem), "{value:?}: {message}");
        }
    }

    #[test]
    fn the_published_key_is_the_local_environments_and_says_so() {
        let text = std::str::from_utf8(PUBLISHED_LOCAL_KEY_TEXT).expect("readable");
        assert!(text.contains("public and throwaway"), "{text}");
        assert!(PUBLISHED_LOCAL_KEY_TEXT.len() >= MIN_KEY_LEN);
        assert_eq!(
            STANDARD.encode(PUBLISHED_LOCAL_KEY_TEXT),
            PUBLISHED_LOCAL_KEY
        );
        let published = MacKey::from_base64(PUBLISHED_LOCAL_KEY).expect("valid");
        assert!(published.is_published_local_key());
        // A prefix, or one byte changed, is another key.
        let prefix = MacKey::new(PUBLISHED_LOCAL_KEY_TEXT[..MIN_KEY_LEN].to_vec()).expect("valid");
        assert!(!prefix.is_published_local_key());
        let mut near = PUBLISHED_LOCAL_KEY_TEXT.to_vec();
        if let Some(last) = near.last_mut() {
            *last ^= 1;
        }
        assert!(!MacKey::new(near).expect("valid").is_published_local_key());
        assert!(!key_of(0x42, 64).is_published_local_key());
    }

    #[test]
    fn debug_shows_the_id_and_never_the_key() {
        let key = MacKey::from_base64(PUBLISHED_LOCAL_KEY).expect("valid");
        let ring = ContentIntegrity::new(vec![key.clone()]).expect("one key");
        let printed = format!("{key:?} {ring:?}");
        assert!(
            printed.contains(&format!("MacKey(id {}, <redacted>)", key.id())),
            "{printed}"
        );
        assert!(!printed.contains(PUBLISHED_LOCAL_KEY), "{printed}");
        assert!(!printed.contains("public and throwaway"), "{printed}");
        assert!(!printed.contains("bytes"), "{printed}");
    }

    #[test]
    fn a_ring_needs_a_key_and_distinct_ids() {
        assert_eq!(ContentIntegrity::new(Vec::new()), Err(RingError::Empty));
        let key = key_of(0x11, 32);
        let same = ContentIntegrity::new(vec![key.clone(), key.clone()]).expect_err("twice");
        assert_eq!(
            same,
            RingError::SameKeyId {
                id: key.id().to_owned()
            }
        );
        assert!(same.to_string().contains(key.id()), "{same}");
        let other = key_of(0x12, 32);
        let ring = ContentIntegrity::new(vec![other.clone(), key.clone()]).expect("two keys");
        assert_eq!(ring.current(), &other);
        assert_eq!(ring.key_ids().collect::<Vec<_>>(), [other.id(), key.id()]);
    }

    #[test]
    fn the_entities_are_the_two_body_tables() {
        assert_eq!(
            ContentEntity::ALL.map(ContentEntity::as_str),
            ["posts", "pages"]
        );
        let names: Vec<&str> = Unverified::ALL
            .iter()
            .map(|reason| reason.as_str())
            .collect();
        assert_eq!(
            names,
            [
                "missing_tag",
                "missing_policy",
                "malformed_tag",
                "unknown_key",
                "mismatch",
                "older_policy"
            ]
        );
    }

    /// Any table.
    fn any_entity() -> impl Strategy<Value = ContentEntity> {
        prop_oneof![Just(ContentEntity::Posts), Just(ContentEntity::Pages)]
    }

    /// Any key of 32 to 80 bytes.
    fn any_key() -> impl Strategy<Value = MacKey> {
        proptest::collection::vec(any::<u8>(), MIN_KEY_LEN..=80)
            .prop_map(|bytes| MacKey::new(bytes).expect("long enough"))
    }

    proptest! {
        #[test]
        fn a_written_tag_verifies_on_its_own_row(
            key in any_key(),
            entity in any_entity(),
            id in any::<i64>(),
            content in "\\PC{0,200}",
        ) {
            let ring = ContentIntegrity::new(vec![key]).expect("one key");
            let tag = ring.tag(entity, id, &content);
            prop_assert_eq!(tag.len(), TAG_LEN);
            let row = StoredBody {
                entity,
                id,
                content: Some(&content),
                policy: Some(POLICY_VERSION),
                mac: Some(&tag),
            };
            prop_assert_eq!(verify(&row, &ring), Verdict::Current);
        }

        #[test]
        fn a_tag_copied_to_another_row_table_or_policy_fails(
            key in any_key(),
            entity in any_entity(),
            id in any::<i64>(),
            other_id in any::<i64>(),
            content in "\\PC{0,100}",
            policy in "[a-z0-9-]{1,12}",
        ) {
            let ring = ContentIntegrity::new(vec![key]).expect("one key");
            let tag = ring.tag(entity, id, &content);
            let row = StoredBody {
                entity,
                id,
                content: Some(&content),
                policy: Some(POLICY_VERSION),
                mac: Some(&tag),
            };
            if other_id != id {
                let moved = StoredBody { id: other_id, ..row };
                prop_assert_eq!(verify(&moved, &ring), Verdict::Unverified(Unverified::Mismatch));
            }
            let other_entity = if entity == ContentEntity::Posts {
                ContentEntity::Pages
            } else {
                ContentEntity::Posts
            };
            let moved = StoredBody { entity: other_entity, ..row };
            prop_assert_eq!(verify(&moved, &ring), Verdict::Unverified(Unverified::Mismatch));
            if policy != POLICY_VERSION {
                let moved = StoredBody { policy: Some(&policy), ..row };
                prop_assert_eq!(verify(&moved, &ring), Verdict::Unverified(Unverified::Mismatch));
            }
        }

        #[test]
        fn changed_bytes_fail(
            key in any_key(),
            id in any::<i64>(),
            content in "\\PC{0,100}",
            changed in "\\PC{0,100}",
        ) {
            prop_assume!(content != changed);
            let ring = ContentIntegrity::new(vec![key]).expect("one key");
            let tag = ring.tag(ContentEntity::Posts, id, &content);
            prop_assert_eq!(
                verify(&post(id, &changed, POLICY_VERSION, &tag), &ring),
                Verdict::Unverified(Unverified::Mismatch)
            );
        }

        #[test]
        fn an_unknown_key_id_fails_and_the_previous_key_verifies(
            old in any_key(),
            new in any_key(),
            stranger in any_key(),
            id in any::<i64>(),
            content in "\\PC{0,100}",
        ) {
            prop_assume!(old.id() != new.id() && stranger.id() != old.id());
            let before = ContentIntegrity::new(vec![old.clone()]).expect("one key");
            let tag = before.tag(ContentEntity::Pages, id, &content);
            let row = StoredBody {
                entity: ContentEntity::Pages,
                id,
                content: Some(&content),
                policy: Some(POLICY_VERSION),
                mac: Some(&tag),
            };
            let during = ContentIntegrity::new(vec![new, old]).expect("two keys");
            prop_assert_eq!(verify(&row, &during), Verdict::OlderKey);
            let elsewhere = ContentIntegrity::new(vec![stranger]).expect("one key");
            prop_assert_eq!(
                verify(&row, &elsewhere),
                Verdict::Unverified(Unverified::UnknownKey)
            );
        }

        #[test]
        fn any_stored_text_is_read_without_a_panic_and_never_verifies_by_chance(
            key in any_key(),
            id in any::<i64>(),
            content in "\\PC{0,50}",
            stored in "\\PC{0,90}",
        ) {
            let ring = ContentIntegrity::new(vec![key]).expect("one key");
            let tag = ring.tag(ContentEntity::Posts, id, &content);
            prop_assume!(stored != tag);
            let verdict = verify(&post(id, &content, POLICY_VERSION, &stored), &ring);
            prop_assert!(!verdict.serves_verbatim(), "{:?}", verdict);
        }

        #[test]
        fn a_key_id_is_eight_lowercase_hex_digits_and_equal_keys_share_it(
            bytes in proptest::collection::vec(any::<u8>(), MIN_KEY_LEN..=80),
        ) {
            let key = MacKey::new(bytes.clone()).expect("long enough");
            prop_assert_eq!(key.id().len(), KEY_ID_HEX_DIGITS);
            prop_assert!(key.id().bytes().all(is_lower_hex));
            let again = MacKey::from_base64(&STANDARD.encode(&bytes)).expect("valid");
            prop_assert_eq!(again.id(), key.id());
            prop_assert_eq!(again, key);
        }

        #[test]
        fn only_the_published_bytes_are_the_published_key(
            bytes in proptest::collection::vec(any::<u8>(), MIN_KEY_LEN..=120),
            tail in proptest::collection::vec(any::<u8>(), 0..=16),
            cut in MIN_KEY_LEN..=PUBLISHED_LOCAL_KEY_TEXT.len(),
            at in any::<proptest::sample::Index>(),
            flip in 1_u8..=255,
        ) {
            // Any key: the published one exactly when its bytes are.
            let key = MacKey::new(bytes.clone()).expect("long enough");
            prop_assert_eq!(key.is_published_local_key(), bytes == PUBLISHED_LOCAL_KEY_TEXT);
            // The published bytes with more after them are another key.
            let mut longer = PUBLISHED_LOCAL_KEY_TEXT.to_vec();
            longer.extend_from_slice(&tail);
            let longer = MacKey::new(longer).expect("long enough");
            prop_assert_eq!(longer.is_published_local_key(), tail.is_empty());
            // So is a prefix of them that a key may be.
            let prefix = MacKey::new(PUBLISHED_LOCAL_KEY_TEXT[..cut].to_vec()).expect("long enough");
            prop_assert_eq!(
                prefix.is_published_local_key(),
                cut == PUBLISHED_LOCAL_KEY_TEXT.len()
            );
            // And so are they with any one byte changed.
            let mut near = PUBLISHED_LOCAL_KEY_TEXT.to_vec();
            near[at.index(PUBLISHED_LOCAL_KEY_TEXT.len())] ^= flip;
            prop_assert!(!MacKey::new(near).expect("long enough").is_published_local_key());
        }

        #[test]
        fn a_ring_takes_keys_with_distinct_ids_the_first_one_current(
            pool in proptest::collection::vec(any_key(), 3),
            picks in proptest::collection::vec(0_usize..3, 0..=4),
        ) {
            prop_assume!(pool[0].id() != pool[1].id() && pool[1].id() != pool[2].id());
            prop_assume!(pool[0].id() != pool[2].id());
            // Picks from three keys, so a key may come more than once.
            let keys: Vec<MacKey> = picks.iter().map(|&pick| pool[pick].clone()).collect();
            // What the ring must say, worked out here on its own: the first
            // key whose id an earlier key has is refused with that id.
            let mut seen = std::collections::HashSet::new();
            let repeated = keys
                .iter()
                .map(MacKey::id)
                .find(|id| !seen.insert(*id))
                .map(str::to_owned);
            let ids: Vec<String> = keys.iter().map(|key| key.id().to_owned()).collect();
            let first = keys.first().cloned();
            match (ContentIntegrity::new(keys), repeated, first) {
                (Err(error), _, None) => prop_assert_eq!(error, RingError::Empty),
                (Err(error), Some(id), Some(_)) => {
                    prop_assert_eq!(error, RingError::SameKeyId { id });
                }
                (Ok(ring), None, Some(first)) => {
                    prop_assert_eq!(ring.current(), &first);
                    prop_assert_eq!(ring.key_ids().collect::<Vec<_>>(), ids);
                }
                (outcome, repeated, first) => {
                    return Err(TestCaseError::fail(format!(
                        "{outcome:?} for a repeated id {repeated:?} and a first key {first:?}"
                    )));
                }
            }
        }

        #[test]
        fn hex_round_trips_through_the_tag_reader(bytes in any::<[u8; 32]>(), id in any::<[u8; 4]>()) {
            let tag = format!("k{}:{}", hex(&id), hex(&bytes));
            let (key_id, mac) = parse_tag(&tag).expect("the written form");
            prop_assert_eq!(key_id, hex(&id));
            prop_assert_eq!(mac, bytes);
        }

        #[test]
        fn equality_is_byte_equality(
            left in proptest::collection::vec(any::<u8>(), MIN_KEY_LEN..=48),
            right in proptest::collection::vec(any::<u8>(), MIN_KEY_LEN..=48),
        ) {
            let equal = MacKey::new(left.clone()).expect("long enough")
                == MacKey::new(right.clone()).expect("long enough");
            prop_assert_eq!(equal, left == right);
            prop_assert_eq!(same_bytes(&left, &right), left == right);
        }
    }
}
