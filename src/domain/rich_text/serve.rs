//! The pure parts of the read path of a stored rich-text body,
//! `serve_content` (ADR 0013 §6, editor.md §8.2), and of the history's
//! display copy of a body (editor.md §12.3, §12.4).
//!
//! A body leaves backend3 verbatim only when its integrity tag verifies with
//! a key of the ring and its policy is the current one ([`plan`], over
//! `super::integrity::verify`). Anything else is sanitised again on the way
//! out, `S(content)`, so bytes that backend3 did not write never reach a
//! renderer, the admin's editor included. A NULL body stays NULL. The bytes
//! that a read serves verbatim are the sanitiser's output, which a copy of a
//! page takes as it is ([`verified_html`]).
//!
//! **The copy.** [`make_copy`] makes `S(content)` for a row and for an
//! ordinary revision, and `S(normalise(raw))` for an `import_original`
//! revision, the one snapshot that no sanitiser has seen ([`CopyKind`]). An
//! inline `data:` image of such a snapshot shows the file that the import
//! wrote for it (data-migration.md §7.1, N4), so the copy is the body that
//! the import stored, and a revert to it keeps its pictures. A
//! body that the sanitiser or the normaliser refuses
//! (`content_too_large`, `content_too_deep`, `content_not_normalisable`, or
//! a broken invariant, a bug) is served as the empty body, never as the
//! stored bytes and never as an error: the maintainer's answer to D97
//! (research: DECISIONS R15), "Same as §7.5", which is what editor.md §7.5
//! has a read do for a broken invariant ([`ReadRefusal`],
//! [`CachedCopy::body`]).
//!
//! **The cache.** `S` is pure and idempotent, so a copy depends only on the
//! bytes, the kind of copy and the policy: the caller caches it in Loco's
//! in-memory cache under [`cache_key`], `(sha256(content), POLICY_VERSION)`
//! as editor.md §8.2 has it, with the kind beside them, for [`CACHE_TTL`].
//! ADR 0016 §2 holds every value well below 64 KiB serialised, so a copy is
//! cached only when its serialised value fits [`MAX_CACHED_BYTES`]
//! ([`fits_cache`]); a longer one is made again on every read. So is the
//! copy of a legacy body with an inline image, which names files of its own
//! record ([`MadeCopy::of_one_record`]): another record with the same bytes
//! would find it under its key, and only a handful of bodies are such. ADR 0108
//! records why the read path is the first user of the cache, with the
//! measurement that ADR 0016 §2 asks for.
//!
//! **The once-log.** A fallback is logged once per row and process
//! (editor.md §8.2). [`OnceLog`] remembers what it has logged, up to a fixed
//! number of keys, so its memory is bounded: once it is full it records
//! nothing more and says so once, and later rows are counted by the metrics
//! alone. `content_normalize`'s dry run lists every such row (editor.md
//! §8.3).

use std::{collections::HashSet, hash::Hash, time::Duration};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::{
    POLICY_VERSION, SanitizeError, SanitizedHtml, Sanitizer,
    integrity::{ContentIntegrity, StoredBody, Unverified, Verdict, hex, verify},
};
use crate::domain::normalise::{InlineImages, NormaliseError, normalise_with_images};

/// The longest serialised value that the read path caches, in bytes: half
/// of the 64 KiB that ADR 0016 §2 keeps every value well below, so that the
/// in-memory cache's 1,000 entries hold at most about 32 MiB of copies.
pub const MAX_CACHED_BYTES: usize = 32 * 1024;

/// How long a cached copy lives. ADR 0016 §2 lets public content live at
/// most 60 seconds. A copy cannot go stale, since its key holds the hash of
/// the bytes it was made from, so the bound only limits how long a body that
/// no reader asks for any more takes room.
pub const CACHE_TTL: Duration = Duration::from_secs(60);

/// How many keys the once-log of a process remembers
/// ([`OnceLog::new`]'s usual capacity): more rows than the posts and pages
/// together hold, so a restored backup, whose every body takes the fallback,
/// still has each of them logged once. The read path's keys
/// (`models::content_serve`) take 48 bytes each, and a hash set of 16,384 of
/// them has 32,768 slots of 49 bytes, so the set stays at about 1.6 MB,
/// under 2 MB.
pub const ONCE_LOG_CAPACITY: usize = 16_384;

/// What a read serves for a stored body, before any copy is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServePlan<'a> {
    /// The body is NULL: the answer holds NULL, which the public API serves
    /// as `""` (public-api.md DEC-5a).
    Null,
    /// The tag verifies with a key of the ring and the policy is the
    /// current one: the stored bytes, verbatim.
    Verbatim(&'a str),
    /// Anything else: `S(content)`, for the reason given.
    Fallback {
        /// The stored body.
        content: &'a str,
        /// Why it does not verify, for the log line.
        reason: Unverified,
    },
}

/// Decides what a read serves for `row` (editor.md §8.2), with the verdict
/// that `content_normalize` shares (`super::integrity::verify`).
///
/// - `row`: the stored body with its policy, its tag and what the tag binds.
/// - `ring`: the deployment's key ring.
///
/// Every verdict is matched by name, with no catch-all arm: a body is
/// served as NULL only when it is NULL, so a verdict that a later change
/// adds cannot empty a real body. A tag of the previous key of a rotation
/// ([`Verdict::OlderKey`]) is served verbatim like one of the current key
/// (editor.md §8.3).
#[must_use]
pub fn plan<'a>(row: &StoredBody<'a>, ring: &ContentIntegrity) -> ServePlan<'a> {
    let Some(content) = row.content else {
        return ServePlan::Null;
    };
    match verify(row, ring) {
        Verdict::Current | Verdict::OlderKey => ServePlan::Verbatim(content),
        Verdict::Unverified(reason) => ServePlan::Fallback { content, reason },
        // `verify` answers `NoBody` only for a NULL body, which has returned
        // above. Were it ever to answer it for a body, nothing has verified
        // that body, so it takes the fallback as an untagged one does: never
        // NULL, never the stored bytes.
        Verdict::NoBody => ServePlan::Fallback {
            content,
            reason: Unverified::MissingTag,
        },
    }
}

/// The stored bytes of `row` as the sanitiser's output, when a read serves
/// them verbatim ([`plan`]): their tag verifies with a key of the ring under
/// the current policy, so the content write service stored them, and it
/// tags only the sanitiser's output (editor.md §8.1). `None` for a NULL body
/// and for every body that a read sanitises again.
///
/// - `row`: the stored body with its policy, its tag and what the tag binds.
/// - `ring`: the deployment's key ring.
///
/// What a copy of a page takes of its source's body without a second run of
/// the sanitiser (ADR 0018 §2.4, `models::content::ContentSanitising::copy_body`).
/// A second run would be more than wasted work: the sanitiser bounds its
/// input by `max_input_bytes` and only its output by the larger
/// `max_output_bytes`, so a body that it stored, and that every read serves,
/// can be too large to go through it again (an escaped `&` is five bytes).
#[must_use]
pub fn verified_html(row: &StoredBody<'_>, ring: &ContentIntegrity) -> Option<SanitizedHtml> {
    match plan(row, ring) {
        ServePlan::Verbatim(content) => Some(SanitizedHtml::verified(content)),
        ServePlan::Null | ServePlan::Fallback { .. } => None,
    }
}

/// Which copy of a body a read makes (editor.md §12.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CopyKind {
    /// `S(content)`: a row that does not verify, and the body of an
    /// ordinary revision, which the sanitiser saw when it was written.
    Sanitised,
    /// `S(normalise(raw))`: the body of an `import_original` revision, the
    /// legacy bytes, which the importer's normaliser takes to content-v1
    /// first, as it did on the import. An inline `data:` image in them shows
    /// the file that the import wrote for it, which only the record's own
    /// folder tells: the copy names the files and writes none
    /// (data-migration.md §7.1, N4).
    Normalised(InlineImages),
}

impl CopyKind {
    /// The kind's name in the cache key.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sanitised => "sanitised",
            Self::Normalised(_) => "normalised",
        }
    }
}

/// Why a read could not make the copy of a body, which it then serves empty
/// (D97). The names are the admin error codes of editor.md §7.6, and
/// `invariant_violated` for the bug of editor.md §7.5; they are the `reason`
/// label of `backend3_rich_text_sanitize_failed_total`, a set the code
/// bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadRefusal {
    /// `content_too_large`: the body, a pass's output, or the attributes of
    /// one tag are over their limits.
    ContentTooLarge,
    /// `content_too_deep`: the body nests deeper than the policy allows.
    ContentTooDeep,
    /// `content_not_normalisable`: the sanitiser's or the normaliser's
    /// passes did not settle, the normaliser's output was not the
    /// sanitiser's fixed point (N9), or the body holds an inline `data:`
    /// image that cannot become a file (N4).
    ContentNotNormalisable,
    /// The sanitiser broke one of its own invariants, a bug (editor.md
    /// §7.5).
    InvariantViolated,
}

impl ReadRefusal {
    /// Every reason, in the order of editor.md §7.6's table and then the
    /// bug.
    pub const ALL: [Self; 4] = [
        Self::ContentTooLarge,
        Self::ContentTooDeep,
        Self::ContentNotNormalisable,
        Self::InvariantViolated,
    ];

    /// The reason's name: the metric label and the log field.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ContentTooLarge => "content_too_large",
            Self::ContentTooDeep => "content_too_deep",
            Self::ContentNotNormalisable => "content_not_normalisable",
            Self::InvariantViolated => "invariant_violated",
        }
    }

    /// The reason of a sanitiser's refusal: its admin error code
    /// ([`SanitizeError::code`]), or [`Self::InvariantViolated`] for the
    /// one refusal that has none.
    ///
    /// - `error`: the sanitiser's refusal.
    #[must_use]
    pub const fn of_sanitize(error: &SanitizeError) -> Self {
        match error {
            SanitizeError::TooLarge { .. }
            | SanitizeError::TooManyAttributes { .. }
            | SanitizeError::OutputTooLarge { .. } => Self::ContentTooLarge,
            SanitizeError::TooDeep { .. } => Self::ContentTooDeep,
            SanitizeError::NotNormalisable { .. } => Self::ContentNotNormalisable,
            SanitizeError::InvariantViolated(_) => Self::InvariantViolated,
        }
    }

    /// The reason of a normaliser's refusal: the sanitiser's own for a body
    /// that N7 refused, and [`Self::ContentNotNormalisable`] for one that did
    /// not settle, whose result the sanitiser would change again (N9), or
    /// whose inline image N4 refused, since each means that no fixed point
    /// was reached. The normaliser's own message tells them apart.
    ///
    /// - `error`: the normaliser's refusal.
    #[must_use]
    pub const fn of_normalise(error: &NormaliseError) -> Self {
        match error {
            NormaliseError::SanitiseRefused(error) => Self::of_sanitize(error),
            NormaliseError::NotNormalisable { .. }
            | NormaliseError::NotSanitiserFixedPoint { .. }
            | NormaliseError::InlineImage(_) => Self::ContentNotNormalisable,
        }
    }
}

/// A copy of a body as a read serves it and as the cache holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CachedCopy {
    /// The copy: content-v1, the sanitiser's fixed point.
    Clean(String),
    /// The body was refused; the read serves the empty body (D97).
    Refused(ReadRefusal),
}

impl CachedCopy {
    /// What the read serves: the copy, or `""` for a refused body.
    #[must_use]
    pub fn body(&self) -> &str {
        match self {
            Self::Clean(html) => html,
            Self::Refused(_) => "",
        }
    }

    /// What the read serves, owned.
    #[must_use]
    pub fn into_body(self) -> String {
        match self {
            Self::Clean(html) => html,
            Self::Refused(_) => String::new(),
        }
    }

    /// Why the body was refused, if it was.
    #[must_use]
    pub const fn refusal(&self) -> Option<ReadRefusal> {
        match self {
            Self::Clean(_) => None,
            Self::Refused(reason) => Some(*reason),
        }
    }
}

/// A copy that [`make_copy`] made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MadeCopy {
    /// The copy.
    pub copy: CachedCopy,
    /// Whether the copy depends on the record whose body it is, and not only
    /// on what its [`cache_key`] holds, because the body has an inline image:
    /// the copy names a file in the record's folder, or was refused for the
    /// image. Such a copy never goes into the cache.
    pub of_one_record: bool,
}

/// Makes the copy of `body` (editor.md §8.2, §12.4). It can keep a CPU busy
/// for seconds, so the caller runs it on a blocking thread under one of the
/// sanitiser's permits (`models::content::ContentSanitising::run`).
///
/// - `kind`: which copy.
/// - `body`: the stored body.
/// - `sanitizer`: the deployment's sanitiser, the one every write path uses
///   (ADR 0013 §5), which the normaliser takes too.
#[must_use]
pub fn make_copy(kind: CopyKind, body: &str, sanitizer: &Sanitizer) -> MadeCopy {
    match kind {
        CopyKind::Sanitised => MadeCopy {
            copy: match sanitizer.sanitize(body) {
                Ok(output) => CachedCopy::Clean(output.html.into_string()),
                Err(error) => CachedCopy::Refused(ReadRefusal::of_sanitize(&error)),
            },
            of_one_record: false,
        },
        // N9 has made sure that the sanitiser leaves the normaliser's output
        // as it is, so that output is already `S(normalise(raw))`.
        CopyKind::Normalised(images) => match normalise_with_images(body, sanitizer, images) {
            Ok(normalised) => MadeCopy {
                of_one_record: !normalised.inline_images.is_empty(),
                copy: CachedCopy::Clean(normalised.html),
            },
            Err(error) => MadeCopy {
                of_one_record: matches!(error, NormaliseError::InlineImage(_)),
                copy: CachedCopy::Refused(ReadRefusal::of_normalise(&error)),
            },
        },
    }
}

/// The cache key of the copy of `content`: the kind, the current
/// [`POLICY_VERSION`] and the SHA-256 of the bytes in lowercase hex, so two
/// rows with one body share their copy, and a new policy never serves a copy
/// of the old one. The record of a legacy body is not in it: the copies that
/// depend on the record are never cached ([`MadeCopy::of_one_record`]).
///
/// - `kind`: which copy.
/// - `content`: the stored body.
#[must_use]
pub fn cache_key(kind: CopyKind, content: &str) -> String {
    let digest = Sha256::digest(content.as_bytes());
    format!(
        "rich_text_copy:{}:{POLICY_VERSION}:{}",
        kind.as_str(),
        hex(&digest)
    )
}

/// Whether `copy` may go into the cache: its value, serialised as Loco's
/// cache serialises it (JSON), is at most [`MAX_CACHED_BYTES`] long.
///
/// - `copy`: the copy that a read made.
#[must_use]
pub fn fits_cache(copy: &CachedCopy) -> bool {
    // The JSON is at least as long as the HTML, so a longer HTML is never
    // serialised only to be measured.
    if copy.body().len() > MAX_CACHED_BYTES {
        return false;
    }
    serde_json::to_vec(copy).is_ok_and(|json| json.len() <= MAX_CACHED_BYTES)
}

/// What [`OnceLog::note`] found for a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sighting {
    /// The key is new and now remembered: log it.
    First,
    /// The key was noted before: log nothing.
    Again,
    /// The key is new, but the log is full and does not remember it.
    /// `announce` is `true` the first time this happens, when the caller
    /// logs once that later keys are not logged.
    Full {
        /// Whether this is the first key that found the log full.
        announce: bool,
    },
}

/// The keys that a process has logged, so that each is logged once: at most
/// `capacity` of them, so the memory is bounded however many rows a read
/// path meets (the module documentation).
#[derive(Debug, Clone)]
pub struct OnceLog<K> {
    /// The keys noted so far.
    seen: HashSet<K>,
    /// How many keys it remembers at most.
    capacity: usize,
    /// Whether a key has found it full yet.
    announced: bool,
}

impl<K: Eq + Hash> OnceLog<K> {
    /// An empty log that remembers at most `capacity` keys.
    ///
    /// - `capacity`: the bound; [`ONCE_LOG_CAPACITY`] in the server. With
    ///   `0` every key finds it full.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            seen: HashSet::new(),
            capacity,
            announced: false,
        }
    }

    /// Notes `key` and says whether the caller logs it.
    ///
    /// - `key`: what was seen, such as a row.
    pub fn note(&mut self, key: K) -> Sighting {
        if self.seen.contains(&key) {
            return Sighting::Again;
        }
        if self.seen.len() >= self.capacity {
            let announce = !self.announced;
            self.announced = true;
            return Sighting::Full { announce };
        }
        self.seen.insert(key);
        Sighting::First
    }

    /// How many keys it remembers.
    #[must_use]
    pub fn len(&self) -> usize {
        self.seen.len()
    }

    /// How many keys it remembers at most, the bound it was made with.
    #[must_use]
    pub const fn capacity(&self) -> usize {
        self.capacity
    }

    /// Whether it remembers no key.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.seen.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::domain::{
        normalise::{InlineImageError, InlineImageFolder, InlineImageProblem},
        rich_text::{
            RemovalReport, SanitizePolicy, Violation,
            integrity::{ContentEntity, MIN_KEY_LEN, MacKey},
        },
    };

    /// The copy of a legacy body of post 7.
    const NORMALISED: CopyKind = CopyKind::Normalised(InlineImages::PlannedIn(
        InlineImageFolder::new(ContentEntity::Posts, 7),
    ));

    /// The copy that [`make_copy`] makes, without what the cache is told.
    fn copy_of(kind: CopyKind, body: &str, sanitizer: &Sanitizer) -> CachedCopy {
        make_copy(kind, body, sanitizer).copy
    }

    /// The sanitiser of the committed configurations.
    fn sanitizer() -> Sanitizer {
        Sanitizer::new(SanitizePolicy::content_v1()).expect("a valid policy")
    }

    /// A ring of one key made of `byte`.
    fn key_ring(byte: u8) -> ContentIntegrity {
        ContentIntegrity::new(vec![
            MacKey::new(vec![byte; MIN_KEY_LEN]).expect("long enough"),
        ])
        .expect("one key")
    }

    /// A ring during a rotation: the key made of `current` first, then the
    /// previous one, made of `previous`.
    fn rotation(current: u8, previous: u8) -> ContentIntegrity {
        ContentIntegrity::new(vec![
            MacKey::new(vec![current; MIN_KEY_LEN]).expect("long enough"),
            MacKey::new(vec![previous; MIN_KEY_LEN]).expect("long enough"),
        ])
        .expect("two keys")
    }

    /// Post 7 with `content` and `tag` under the current policy.
    fn post<'a>(content: &'a str, tag: &'a str) -> StoredBody<'a> {
        StoredBody {
            entity: ContentEntity::Posts,
            id: 7,
            content: Some(content),
            policy: Some(POLICY_VERSION),
            mac: Some(tag),
        }
    }

    #[test]
    fn a_verified_body_is_served_verbatim_and_anything_else_falls_back() {
        let ring = key_ring(1);
        let content = "<p>Szia</p><script>x</script>";
        let tag = ring.tag(ContentEntity::Posts, 7, content);
        assert_eq!(
            plan(&post(content, &tag), &ring),
            ServePlan::Verbatim(content)
        );
        // During a rotation the old key is the ring's second: a body that it
        // tagged is still served verbatim until content_normalize re-tags it
        // (editor.md §8.3), never as NULL.
        let rotated = rotation(2, 1);
        assert_eq!(
            plan(&post(content, &tag), &rotated),
            ServePlan::Verbatim(content)
        );
        let new_tag = rotated.tag(ContentEntity::Posts, 7, content);
        assert_eq!(
            plan(&post(content, &new_tag), &rotated),
            ServePlan::Verbatim(content)
        );
        // Once the old key has left the ring, its tag is an unknown key's.
        assert_eq!(
            plan(&post(content, &tag), &key_ring(2)),
            ServePlan::Fallback {
                content,
                reason: Unverified::UnknownKey
            }
        );
        // Another deployment's key, a missing tag, a changed body, another
        // row's tag and an older policy fall back.
        assert_eq!(
            plan(&post(content, &tag), &key_ring(2)),
            ServePlan::Fallback {
                content,
                reason: Unverified::UnknownKey
            }
        );
        let untagged = StoredBody {
            mac: None,
            ..post(content, &tag)
        };
        assert_eq!(
            plan(&untagged, &ring),
            ServePlan::Fallback {
                content,
                reason: Unverified::MissingTag
            }
        );
        let changed = post("<p>Más</p>", &tag);
        assert_eq!(
            plan(&changed, &ring),
            ServePlan::Fallback {
                content: "<p>Más</p>",
                reason: Unverified::Mismatch
            }
        );
        let page = StoredBody {
            entity: ContentEntity::Pages,
            ..post(content, &tag)
        };
        assert_eq!(
            plan(&page, &ring),
            ServePlan::Fallback {
                content,
                reason: Unverified::Mismatch
            }
        );
        // The tag binds the policy: a row that names another one does not
        // verify (an authentic older-policy tag is `integrity`'s test).
        let relabelled = StoredBody {
            policy: Some("content-v1"),
            ..post(content, &tag)
        };
        assert_eq!(
            plan(&relabelled, &ring),
            ServePlan::Fallback {
                content,
                reason: Unverified::Mismatch
            }
        );
        let null = StoredBody {
            content: None,
            ..post(content, &tag)
        };
        assert_eq!(plan(&null, &ring), ServePlan::Null);
    }

    #[test]
    fn only_a_body_that_a_read_serves_verbatim_is_taken_as_sanitiser_output() {
        let ring = key_ring(1);
        let content = "<p>Első&amp;második</p>";
        let tag = ring.tag(ContentEntity::Posts, 7, content);
        assert_eq!(
            verified_html(&post(content, &tag), &ring).map(SanitizedHtml::into_string),
            Some(content.to_owned())
        );
        // The previous key of a rotation, which a read serves verbatim too.
        assert_eq!(
            verified_html(&post(content, &tag), &rotation(2, 1)).map(SanitizedHtml::into_string),
            Some(content.to_owned())
        );
        // A body larger than the sanitiser's input limit, which only its
        // output limit bounds, is its output all the same.
        let large = format!(
            "<p>{}</p>",
            "&amp;".repeat(sanitizer().policy().max_input_bytes / 5 + 1)
        );
        assert!(large.len() > sanitizer().policy().max_input_bytes);
        let large_tag = ring.tag(ContentEntity::Posts, 7, &large);
        assert_eq!(
            verified_html(&post(&large, &large_tag), &ring).map(SanitizedHtml::into_string),
            Some(large.clone())
        );
        // Every body that a read sanitises again, and a NULL one, is not.
        let untagged = StoredBody {
            mac: None,
            ..post(content, &tag)
        };
        let older = StoredBody {
            policy: Some("content-v1"),
            ..post(content, &tag)
        };
        let other_row = StoredBody {
            id: 8,
            ..post(content, &tag)
        };
        let null = StoredBody {
            content: None,
            ..post(content, &tag)
        };
        for row in [untagged, older, other_row, null] {
            assert_eq!(verified_html(&row, &ring), None, "{row:?}");
        }
        assert_eq!(verified_html(&post(content, &tag), &key_ring(2)), None);
        assert_eq!(verified_html(&post("<p>Más</p>", &tag), &ring), None);
    }

    #[test]
    fn a_copy_is_the_sanitiser_s_output_or_empty_with_its_reason() {
        let sanitizer = sanitizer();
        assert_eq!(
            copy_of(
                CopyKind::Sanitised,
                r#"<p>Szia<script>x</script></p><p><img src="x"></p>"#,
                &sanitizer
            ),
            CachedCopy::Clean("<p>Szia</p><p></p>".to_owned())
        );
        let deep = "<div>".repeat(300);
        let refused = copy_of(CopyKind::Sanitised, &deep, &sanitizer);
        assert_eq!(refused, CachedCopy::Refused(ReadRefusal::ContentTooDeep));
        assert_eq!(refused.body(), "");
        assert_eq!(refused.into_body(), "");
        let large = "a".repeat(sanitizer.policy().max_input_bytes + 1);
        assert_eq!(
            copy_of(CopyKind::Sanitised, &large, &sanitizer).refusal(),
            Some(ReadRefusal::ContentTooLarge)
        );
    }

    #[test]
    fn a_foreign_embed_and_a_script_go() {
        // The embed goes whole, as the image does, because the policy
        // refuses its address (research: DECISIONS R69 (D326)).
        let dirty = "<p>Hír<script>alert(1)</script></p><p><img src=\"x\"></p>\
             <p><iframe src=\"https://evil.example/embed\"></iframe></p>";
        assert_eq!(
            copy_of(CopyKind::Sanitised, dirty, &sanitizer()),
            CachedCopy::Clean("<p>Hír</p><p></p><p></p>".to_owned())
        );
    }

    #[test]
    fn a_legacy_body_is_normalised_before_it_is_shown() {
        let sanitizer = sanitizer();
        // N3 unwraps `<center>` and centres its blocks, which the sanitiser
        // alone would unwrap without the centring.
        let legacy = "<center><p>Ünnep</p></center>";
        let normalised = copy_of(NORMALISED, legacy, &sanitizer);
        let sanitised = copy_of(CopyKind::Sanitised, legacy, &sanitizer);
        assert_ne!(normalised, sanitised);
        let CachedCopy::Clean(html) = &normalised else {
            panic!("a small legacy body is normalised: {normalised:?}");
        };
        assert!(html.contains("text-align: center"), "{html}");
        // The copy is the sanitiser's fixed point (N9).
        assert_eq!(copy_of(CopyKind::Sanitised, html, &sanitizer), normalised);
        assert_eq!(
            copy_of(NORMALISED, &"<blockquote>".repeat(300), &sanitizer),
            CachedCopy::Refused(ReadRefusal::ContentTooDeep)
        );
    }

    #[test]
    fn a_legacy_body_shows_the_files_of_its_own_record() {
        let sanitizer = sanitizer();
        let legacy = r#"<p><img src="data:image/gif;base64,R0lGODlhAgABAAAAAA==" alt="Kép"></p>"#;
        let of_post = |id| {
            let folder = InlineImageFolder::new(ContentEntity::Posts, id);
            let kind = CopyKind::Normalised(InlineImages::PlannedIn(folder));
            make_copy(kind, legacy, &sanitizer)
        };
        for id in [7, 8] {
            let made = of_post(id);
            // The address that the imported body has, so that a revert to
            // the legacy version keeps the picture.
            let address = format!(r#"src="/storage/uploads/posts/{id}/inline-1.gif""#);
            assert!(made.copy.body().contains(&address), "{made:?}");
            // The two posts have one cache key for these bytes, so neither
            // copy may be cached.
            assert!(made.of_one_record, "{made:?}");
        }
        // Without a record there is no file to show, which is no answer for
        // the record that has one.
        assert_eq!(
            make_copy(
                CopyKind::Normalised(InlineImages::Refused),
                legacy,
                &sanitizer
            ),
            MadeCopy {
                copy: CachedCopy::Refused(ReadRefusal::ContentNotNormalisable),
                of_one_record: true,
            }
        );
        // Every other copy is the same for every record.
        for (kind, body) in [
            (NORMALISED, "<center><p>Ünnep</p></center>".to_owned()),
            (NORMALISED, "<div>".repeat(300)),
            (CopyKind::Sanitised, legacy.to_owned()),
            (CopyKind::Sanitised, "<div>".repeat(300)),
        ] {
            assert!(
                !make_copy(kind, &body, &sanitizer).of_one_record,
                "{kind:?}"
            );
        }
    }

    #[test]
    fn every_refusal_has_its_reason() {
        for (error, expected) in [
            (
                SanitizeError::TooLarge {
                    limit: 1,
                    actual: 2,
                },
                ReadRefusal::ContentTooLarge,
            ),
            (
                SanitizeError::TooManyAttributes {
                    limit: 1,
                    actual: 2,
                    line: 1,
                },
                ReadRefusal::ContentTooLarge,
            ),
            (
                SanitizeError::OutputTooLarge {
                    limit: 1,
                    actual: 2,
                },
                ReadRefusal::ContentTooLarge,
            ),
            (
                SanitizeError::TooDeep { limit: 1, line: 1 },
                ReadRefusal::ContentTooDeep,
            ),
            (
                SanitizeError::NotNormalisable { passes: 3 },
                ReadRefusal::ContentNotNormalisable,
            ),
            (
                SanitizeError::InvariantViolated(Violation::TableInsideParagraph),
                ReadRefusal::InvariantViolated,
            ),
        ] {
            assert_eq!(ReadRefusal::of_sanitize(&error), expected, "{error}");
            // The admin's code where there is one, so the read and the
            // write name a refusal alike.
            if let Some(code) = error.code() {
                assert_eq!(expected.as_str(), code);
            }
            assert_eq!(
                ReadRefusal::of_normalise(&NormaliseError::SanitiseRefused(error)),
                expected
            );
        }
        assert_eq!(
            ReadRefusal::of_normalise(&NormaliseError::NotNormalisable { passes: 3 }),
            ReadRefusal::ContentNotNormalisable
        );
        assert_eq!(
            ReadRefusal::of_normalise(&NormaliseError::NotSanitiserFixedPoint {
                at: 0,
                report: RemovalReport::default(),
            }),
            ReadRefusal::ContentNotNormalisable
        );
        assert_eq!(
            ReadRefusal::of_normalise(&NormaliseError::InlineImage(InlineImageError {
                position: 1,
                problem: InlineImageProblem::NotImported,
            })),
            ReadRefusal::ContentNotNormalisable
        );
        assert_eq!(
            ReadRefusal::ALL.map(ReadRefusal::as_str),
            [
                "content_too_large",
                "content_too_deep",
                "content_not_normalisable",
                "invariant_violated"
            ]
        );
    }

    #[test]
    fn the_cache_key_names_the_kind_the_policy_and_the_hash() {
        // SHA-256 of the empty string.
        assert_eq!(
            cache_key(CopyKind::Sanitised, ""),
            format!(
                "rich_text_copy:sanitised:{POLICY_VERSION}:\
                 e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
            )
        );
        assert_ne!(
            cache_key(CopyKind::Sanitised, "<p>a</p>"),
            cache_key(NORMALISED, "<p>a</p>")
        );
        assert_eq!(CopyKind::Sanitised.as_str(), "sanitised");
        assert_eq!(NORMALISED.as_str(), "normalised");
    }

    #[test]
    fn a_copy_over_the_bound_is_not_cached() {
        let fits = CachedCopy::Clean("a".repeat(MAX_CACHED_BYTES - 12));
        assert_eq!(
            serde_json::to_string(&fits).expect("json").len(),
            MAX_CACHED_BYTES
        );
        assert!(fits_cache(&fits));
        assert!(!fits_cache(&CachedCopy::Clean(
            "a".repeat(MAX_CACHED_BYTES - 11)
        )));
        assert!(!fits_cache(&CachedCopy::Clean(
            "a".repeat(MAX_CACHED_BYTES + 1)
        )));
        // Escapes count: a quote takes two bytes in the value.
        assert!(!fits_cache(&CachedCopy::Clean(
            "\"".repeat(MAX_CACHED_BYTES / 2)
        )));
        assert!(fits_cache(&CachedCopy::Refused(
            ReadRefusal::ContentTooDeep
        )));
        assert!(fits_cache(&CachedCopy::Clean(String::new())));
    }

    #[test]
    fn a_cached_copy_reads_back_as_it_was_written() {
        for copy in [
            CachedCopy::Clean("<p>„Ünnep” &amp; \"idézet\"</p>".to_owned()),
            CachedCopy::Refused(ReadRefusal::InvariantViolated),
        ] {
            let json = serde_json::to_string(&copy).expect("json");
            assert_eq!(
                serde_json::from_str::<CachedCopy>(&json).expect("read back"),
                copy
            );
        }
        assert_eq!(
            serde_json::to_string(&CachedCopy::Refused(ReadRefusal::ContentTooDeep)).expect("json"),
            r#"{"Refused":"content_too_deep"}"#
        );
    }

    #[test]
    fn the_once_log_logs_each_key_once_and_stops_when_full() {
        let mut log = OnceLog::new(2);
        assert!(log.is_empty());
        assert_eq!(log.capacity(), 2);
        assert_eq!(log.note(1), Sighting::First);
        assert_eq!(log.note(1), Sighting::Again);
        assert_eq!(log.note(2), Sighting::First);
        assert_eq!(log.note(3), Sighting::Full { announce: true });
        assert_eq!(log.note(4), Sighting::Full { announce: false });
        assert_eq!(log.note(3), Sighting::Full { announce: false });
        // What it remembers is still known.
        assert_eq!(log.note(2), Sighting::Again);
        assert_eq!(log.len(), 2);
        let mut none = OnceLog::new(0);
        assert_eq!(none.note("a"), Sighting::Full { announce: true });
        assert!(none.is_empty());
    }

    /// Any table.
    fn any_entity() -> impl Strategy<Value = ContentEntity> {
        prop_oneof![Just(ContentEntity::Posts), Just(ContentEntity::Pages)]
    }

    /// Any refusal of the sanitiser, with any numbers in it.
    fn any_sanitize_error() -> impl Strategy<Value = SanitizeError> {
        prop_oneof![
            (any::<usize>(), any::<usize>())
                .prop_map(|(limit, actual)| SanitizeError::TooLarge { limit, actual }),
            (any::<usize>(), any::<usize>(), any::<u64>()).prop_map(|(limit, actual, line)| {
                SanitizeError::TooManyAttributes {
                    limit,
                    actual,
                    line,
                }
            }),
            (any::<usize>(), any::<usize>())
                .prop_map(|(limit, actual)| SanitizeError::OutputTooLarge { limit, actual }),
            (any::<usize>(), any::<u64>())
                .prop_map(|(limit, line)| SanitizeError::TooDeep { limit, line }),
            any::<usize>().prop_map(|passes| SanitizeError::NotNormalisable { passes }),
            prop_oneof![
                Just(Violation::TableInsideParagraph),
                "[a-z]{1,8}".prop_map(|element| Violation::ElementOutsidePolicy { element }),
            ]
            .prop_map(SanitizeError::InvariantViolated),
        ]
    }

    proptest! {
        #[test]
        fn only_a_null_body_is_served_as_null(
            entity in any_entity(),
            id in any::<i64>(),
            content in proptest::option::of("\\PC{0,64}"),
            mac in proptest::option::of("[0-9a-z:=+/]{0,80}"),
            policy in proptest::option::of(prop_oneof![Just("content-v1"), Just(POLICY_VERSION)]),
        ) {
            let row = StoredBody {
                entity,
                id,
                content: content.as_deref(),
                policy,
                mac: mac.as_deref(),
            };
            let served = plan(&row, &rotation(5, 6));
            prop_assert_eq!(served == ServePlan::Null, content.is_none(), "{:?}", served);
        }

        #[test]
        fn a_tag_of_either_key_of_a_rotation_is_served_verbatim(
            entity in any_entity(),
            id in any::<i64>(),
            content in "\\PC{0,200}",
            previous in any::<bool>(),
        ) {
            // A ring of one key tags as the rotation's ring tags with it.
            let signer = key_ring(if previous { 3 } else { 4 });
            let tag = signer.tag(entity, id, &content);
            let row = StoredBody {
                entity,
                id,
                content: Some(&content),
                policy: Some(POLICY_VERSION),
                mac: Some(&tag),
            };
            prop_assert_eq!(plan(&row, &rotation(4, 3)), ServePlan::Verbatim(content.as_str()));
        }

        #[test]
        fn a_body_is_taken_as_sanitiser_output_exactly_when_a_read_serves_it_verbatim(
            entity in any_entity(),
            id in any::<i64>(),
            content in proptest::option::of("\\PC{0,200}"),
            signer in 3_u8..=7,
            tag_id in prop_oneof![Just(None), any::<i64>().prop_map(Some)],
            policy in prop_oneof![Just("content-v1"), Just(POLICY_VERSION)],
        ) {
            // A tag by one of five keys, of which the rotation's ring holds
            // two, made for this row or another one, under either policy
            // name: every verdict of `verify` comes up.
            let tag = content
                .as_deref()
                .map(|body| key_ring(signer).tag(entity, tag_id.unwrap_or(id), body));
            let row = StoredBody {
                entity,
                id,
                content: content.as_deref(),
                policy: Some(policy),
                mac: tag.as_deref(),
            };
            let ring = rotation(4, 3);
            let verified = verified_html(&row, &ring);
            match plan(&row, &ring) {
                ServePlan::Verbatim(served) => {
                    prop_assert_eq!(verified.as_ref().map(SanitizedHtml::as_str), Some(served));
                }
                ServePlan::Null | ServePlan::Fallback { .. } => prop_assert_eq!(verified, None),
            }
        }

        #[test]
        fn a_refusal_is_named_by_the_admins_code_whatever_its_numbers(
            error in any_sanitize_error(),
        ) {
            let reason = ReadRefusal::of_sanitize(&error);
            prop_assert_eq!(reason.as_str(), error.code().unwrap_or("invariant_violated"));
            prop_assert!(ReadRefusal::ALL.contains(&reason));
            // The normaliser passes the sanitiser's refusal on unchanged.
            prop_assert_eq!(
                ReadRefusal::of_normalise(&NormaliseError::SanitiseRefused(error)),
                reason
            );
        }

        #[test]
        fn a_normaliser_that_reaches_no_fixed_point_is_not_normalisable(
            passes in any::<usize>(),
            at in any::<usize>(),
        ) {
            prop_assert_eq!(
                ReadRefusal::of_normalise(&NormaliseError::NotNormalisable { passes }),
                ReadRefusal::ContentNotNormalisable
            );
            prop_assert_eq!(
                ReadRefusal::of_normalise(&NormaliseError::NotSanitiserFixedPoint {
                    at,
                    report: RemovalReport::default(),
                }),
                ReadRefusal::ContentNotNormalisable
            );
        }

        #[test]
        fn a_copy_serves_its_html_or_nothing_and_reads_back_from_the_cache(
            html in "\\PC{0,64}",
            reason in proptest::sample::select(ReadRefusal::ALL.to_vec()),
        ) {
            let clean = CachedCopy::Clean(html.clone());
            prop_assert_eq!(clean.body(), html.as_str());
            prop_assert_eq!(clean.refusal(), None);
            prop_assert_eq!(clean.clone().into_body(), html.clone());
            let refused = CachedCopy::Refused(reason);
            prop_assert_eq!(refused.body(), "");
            prop_assert_eq!(refused.refusal(), Some(reason));
            prop_assert_eq!(refused.clone().into_body(), String::new());
            for copy in [clean, refused] {
                let json = serde_json::to_string(&copy).expect("json");
                prop_assert_eq!(serde_json::from_str::<CachedCopy>(&json).expect("read back"), copy);
            }
        }

        #[test]
        fn a_body_is_verbatim_only_with_its_own_tag(
            entity in any_entity(),
            id in any::<i64>(),
            content in "\\PC{0,200}",
            other in "\\PC{0,200}",
        ) {
            let ring = key_ring(3);
            let tag = ring.tag(entity, id, &content);
            let row = StoredBody {
                entity,
                id,
                content: Some(&content),
                policy: Some(POLICY_VERSION),
                mac: Some(&tag),
            };
            prop_assert_eq!(plan(&row, &ring), ServePlan::Verbatim(content.as_str()));
            let moved = StoredBody { content: Some(&other), ..row };
            let expected = if other == content {
                ServePlan::Verbatim(other.as_str())
            } else {
                ServePlan::Fallback { content: other.as_str(), reason: Unverified::Mismatch }
            };
            prop_assert_eq!(plan(&moved, &ring), expected);
        }

        #[test]
        fn a_copy_is_a_fixed_point_without_a_script_or_a_foreign_address(
            body in "(<p>|</p>|<script>|</script>|<img src=\"x\">|<iframe src=\"https://evil\\.example/\"></iframe>|<b>|[a-z ]{0,8}){0,24}",
        ) {
            let sanitizer = sanitizer();
            let copy = copy_of(CopyKind::Sanitised, &body, &sanitizer);
            let CachedCopy::Clean(html) = &copy else {
                return Err(TestCaseError::fail(format!("a small body is sanitised: {copy:?}")));
            };
            prop_assert!(!html.contains("<script"), "{}", html);
            // An iframe whose address the policy refuses goes whole, as an
            // image without `src` does (research: DECISIONS R69 (D326)).
            prop_assert!(!html.contains("evil.example"), "{}", html);
            prop_assert!(!html.contains("<iframe"), "{}", html);
            prop_assert!(!html.contains("src="), "{}", html);
            prop_assert!(!html.contains("<img"), "{}", html);
            prop_assert_eq!(copy_of(CopyKind::Sanitised, html, &sanitizer), copy.clone());
        }

        #[test]
        fn one_body_has_one_key_and_two_bodies_two(
            a in "\\PC{0,64}",
            b in "\\PC{0,64}",
        ) {
            let key = cache_key(CopyKind::Sanitised, &a);
            prop_assert_eq!(&key, &cache_key(CopyKind::Sanitised, &a));
            prop_assert_eq!(key == cache_key(CopyKind::Sanitised, &b), a == b);
            prop_assert!(key.len() < 128);
        }

        #[test]
        fn a_cached_copy_is_never_over_the_bound(
            unit in "[a-z\"<>\\\\\u{1}é]{1,4}",
            times in 0_usize..20_000,
        ) {
            let copy = CachedCopy::Clean(unit.repeat(times));
            let json = serde_json::to_string(&copy).expect("json");
            prop_assert_eq!(fits_cache(&copy), json.len() <= MAX_CACHED_BYTES);
        }

        #[test]
        fn the_once_log_never_remembers_more_than_its_capacity(
            capacity in 0_usize..16,
            keys in proptest::collection::vec(0_u8..32, 0..64),
        ) {
            let mut log = OnceLog::new(capacity);
            let mut firsts = HashSet::new();
            let mut announced = 0;
            for key in keys {
                match log.note(key) {
                    Sighting::First => prop_assert!(firsts.insert(key), "{} twice", key),
                    Sighting::Again => prop_assert!(firsts.contains(&key)),
                    Sighting::Full { announce } => {
                        prop_assert!(!firsts.contains(&key));
                        prop_assert_eq!(firsts.len(), capacity);
                        announced += usize::from(announce);
                    }
                }
                prop_assert!(log.len() <= capacity);
            }
            prop_assert_eq!(log.len(), firsts.len());
            prop_assert!(announced <= 1);
        }
    }
}
