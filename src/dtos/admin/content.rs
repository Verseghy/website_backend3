//! Wire types of the admin API's rich-text bodies (editor.md §7.6, §7.7).
//!
//! An admin write whose body the server refuses answers `422` with a
//! [`ContentErrorEnvelope`]: the error envelope of ADR 0021 §4 on the field
//! `content`, whose `error`, `description` and `params` are the first
//! finding's, and beside it `problems`, the list of [`ContentError`], the
//! `{code, index, detail}` of editor.md §7.6, one per finding of
//! `domain::rich_text::validate_content` (at most
//! `domain::rich_text::validate::MAX_FINDINGS`, the first ones) or the
//! sanitiser's own refusal (`domain::rich_text::refusal`) (ADR 0094). A
//! client that knows only the envelope shows the first finding; the editor
//! shows each one next to its image or embed as the Hungarian
//! `errors.<code>` message, filled with `index` and the `detail` values
//! (ADR 0021 §4).
//!
//! An admin write whose body the sanitiser changed is stored as the
//! sanitiser wrote it, and its answer carries [`ContentNormalized`], the
//! drift canary of ADR 0013 §5: the stored body, how many removals each
//! rule made and what was removed.
//!
//! The editor loads a record's body from a route of its own, which answers a
//! [`ContentResponse`]: the stored bytes when the server wrote them, and its
//! sanitiser's copy otherwise (editor.md §8.2), with the
//! [`ContentRefusal`] of a body that the sanitiser refused, which it serves
//! empty (D97; ADR 0108 Q6, research: DECISIONS R69 (D325)).

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use super::error::{ErrorCode, ErrorEnvelope, ErrorParam};
use crate::domain::rich_text::{RemovalReport, RemovalRule, serve::ReadRefusal, validate};

/// The largest integer that a JSON reader holds exactly, 2^53 - 1
/// (ADR 0005 §3): a `detail` number never goes above it.
const MAX_SAFE_INTEGER: i64 = (1 << 53) - 1;

/// One reason the admin API refused a rich-text body. A refused body gets
/// at most 100 of them, the first ones: images, then embeds, each in
/// document order (editor.md §7.6).
///
/// - `code`: the finding; the admin shows `errors.<code>`.
/// - `index`: the 1-based position of the image among the body's images,
///   or of the embed among its embeds, in document order; `null` for a
///   finding about the whole body, or when the server could not trace the
///   position back to the submitted body. The second case cannot happen by
///   construction, but a client that gets it shows the finding without a
///   position: the `errors.<code>` messages of the image and embed codes
///   need `index`, and are not filled with a `null` one.
/// - `detail`: the values that explain the finding and fill the message's
///   placeholders beside `index`. `src` (text) comes with
///   `image_alt_missing` (the source as stored), `image_src_rejected` and
///   `embed_rejected` (as submitted, cut after 100 characters and then
///   ended with `…`), and is absent when there was none; `iframe_content`
///   has no detail. `content_too_large` has `limit` and `actual` (numbers)
///   and `measured` (text): `input` when the submitted body is over its
///   limit, `output` when what the sanitiser wrote from it is, both in
///   bytes, which the admin shows as sizes (ADR 0021 §5); `attributes` when
///   one tag of the submitted body, or all its `<html>` start tags together,
///   have more attributes than the limit (ADR 0093), and then both numbers
///   count attributes. `content_too_deep` has
///   `limit` (levels) and `line`, and `content_not_normalisable` has
///   `passes`.
// The doc comment above is exported into the TypeScript binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct ContentError {
    /// The stable error code.
    pub code: ErrorCode,
    /// The position of the image or embed, from 1, or `null`.
    pub index: Option<u32>,
    /// Named values that explain the finding; `{}` when there are none.
    #[ts(type = "Record<string, string | number>")]
    pub detail: BTreeMap<String, ErrorParam>,
}

impl From<&validate::ContentError> for ContentError {
    fn from(error: &validate::ContentError) -> Self {
        use validate::ContentError as Finding;
        let mut detail = BTreeMap::new();
        let mut text = |name: &str, value: Option<&String>| {
            if let Some(value) = value {
                detail.insert(name.to_owned(), ErrorParam::Text(value.clone()));
            }
        };
        let code = match error {
            Finding::ImageAltMissing { src, .. } => {
                text("src", src.as_ref());
                ErrorCode::ImageAltMissing
            }
            Finding::ImageSrcRejected { src, .. } => {
                text("src", src.as_ref());
                ErrorCode::ImageSrcRejected
            }
            Finding::EmbedRejected { src, .. } => {
                text("src", src.as_ref());
                ErrorCode::EmbedRejected
            }
            Finding::IframeContent { .. } => ErrorCode::IframeContent,
            Finding::ContentTooLarge {
                measured,
                limit,
                actual,
            } => {
                detail.insert("limit".to_owned(), number(*limit));
                detail.insert("actual".to_owned(), number(*actual));
                detail.insert(
                    "measured".to_owned(),
                    ErrorParam::Text(measured.as_str().to_owned()),
                );
                ErrorCode::ContentTooLarge
            }
            Finding::ContentTooDeep { limit, line } => {
                detail.insert("limit".to_owned(), number(*limit));
                detail.insert("line".to_owned(), number(*line));
                ErrorCode::ContentTooDeep
            }
            Finding::ContentNotNormalisable { passes } => {
                detail.insert("passes".to_owned(), number(*passes));
                ErrorCode::ContentNotNormalisable
            }
        };
        Self {
            code,
            // A body within the input limit (at most 16 MiB, editor.md §7.2)
            // holds fewer than 2^32 images or embeds, so this never
            // saturates.
            index: error
                .index()
                .map(|index| u32::try_from(index.get()).unwrap_or(u32::MAX)),
            detail,
        }
    }
}

/// A `detail` number, held at [`MAX_SAFE_INTEGER`] so a JSON reader gets it
/// exactly. The limits and lines it carries stay far below that.
fn number(value: impl TryInto<i64>) -> ErrorParam {
    ErrorParam::Number(
        value
            .try_into()
            .unwrap_or(MAX_SAFE_INTEGER)
            .min(MAX_SAFE_INTEGER),
    )
}

/// The request field that a refused body belongs to.
pub const CONTENT_FIELD: &str = "content";

/// The answer to an admin write whose rich-text body the server refused,
/// `422` (ADR 0094, which amends ADR 0021 §4): the error envelope, whose
/// `error`, `description` and `params` are those of the first finding (its
/// `index`, when it has one, and its `detail` values in `params`) and whose
/// `field` is `content`, and `problems`, every finding in its order, at most
/// 100, the first one included. A client that knows only the envelope shows
/// the first finding's message; the editor shows each one.
// The doc comment above is exported into the TypeScript binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct ContentErrorEnvelope {
    /// The envelope of the first finding.
    #[serde(flatten)]
    #[ts(flatten)]
    pub envelope: ErrorEnvelope,
    /// Every finding, in the order of the checks; never empty.
    pub problems: Vec<ContentError>,
}

/// The `422` answer to a refused body.
///
/// - `findings`: the findings of the refusal, at least one, in the order of
///   the checks (`domain::rich_text::check_admin_write`); only the first
///   [`validate::MAX_FINDINGS`] are sent.
///
/// `None` for no findings, which is no refusal.
#[must_use]
pub fn content_error_envelope(findings: &[validate::ContentError]) -> Option<ContentErrorEnvelope> {
    let first = findings.first()?;
    let problems: Vec<ContentError> = findings
        .iter()
        .take(validate::MAX_FINDINGS)
        .map(ContentError::from)
        .collect();
    let wire = ContentError::from(first);
    let mut params = wire.detail;
    if let Some(index) = wire.index {
        params.insert("index".to_owned(), ErrorParam::Number(i64::from(index)));
    }
    Some(ContentErrorEnvelope {
        envelope: ErrorEnvelope {
            error: wire.code,
            description: first.to_string(),
            field: Some(CONTENT_FIELD.to_owned()),
            params,
        },
        problems,
    })
}

/// The most entries of [`ContentNormalized::removals`].
pub const MAX_REMOVALS: usize = 100;

/// What the sanitiser changed in a body that an admin write stored: the
/// drift canary (ADR 0013 §5, editor.md §7.7). An answer carries it only
/// when the stored body differs from the submitted one, which the editor
/// never causes: it writes bodies that the sanitiser leaves as they are.
/// The editor puts `content` in place of what it sent and says that the
/// server changed the body.
///
/// `rules` counts every removal; `removals` names at most 100 kinds of
/// them, the first by rule, element and attribute, so its counts can add up
/// to less. Both can be empty, because the sanitiser does not count every
/// rewrite, such as the serializer's own spelling of a void tag.
// The doc comment above is exported into the TypeScript binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct ContentNormalized {
    /// The body as stored.
    pub content: String,
    /// How many removals each rule made, by rule; only rules that removed
    /// something.
    pub rules: Vec<RuleCount>,
    /// What was removed, by rule, element and attribute.
    pub removals: Vec<RemovalCount>,
}

/// How many removals one rule made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct RuleCount {
    /// The rule.
    pub rule: RemovalRuleName,
    /// How many removals it made, over every element and attribute.
    pub count: u32,
}

/// How many times one rule removed or rewrote one element, or one attribute
/// of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct RemovalCount {
    /// The rule.
    pub rule: RemovalRuleName,
    /// The tag name, or `#comment` for a comment, cut after 100 characters.
    pub element: String,
    /// The attribute name for the attribute rules, cut after 100 characters,
    /// or `null`.
    pub attribute: Option<String>,
    /// How many times.
    pub count: u32,
}

/// Why the sanitiser removed or rewrote something (`RemovalRule` of
/// `domain::rich_text::report`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../admin/src/bindings/")]
pub enum RemovalRuleName {
    /// A comment was removed.
    CommentRemoved,
    /// An element was removed together with its content.
    ElementRemoved,
    /// An element outside content-v1 was removed and its content kept.
    ElementUnwrapped,
    /// An attribute that its element does not allow was removed.
    AttributeNotAllowed,
    /// An allowed attribute had a value outside its rule and was removed.
    AttributeValueRejected,
    /// An attribute that held its default value was omitted.
    DefaultValueOmitted,
    /// An attribute's value was rewritten into its canonical spelling.
    ValueCanonicalised,
    /// A `style` attribute was removed: none of its declarations is allowed.
    StyleRejected,
    /// Some declarations of a `style` attribute were removed.
    StyleDeclarationRejected,
    /// A `style` attribute was dropped by the alphabet guard, a bug of the
    /// style grammar.
    StyleOutsideAlphabet,
    /// An image's `src` was removed.
    ImageSrcRejected,
    /// An embed's `src` was removed.
    EmbedSrcRejected,
    /// A link's `href` was removed.
    LinkHrefRejected,
    /// The content of an embed was removed.
    IframeContentRemoved,
    /// An image without `src` was removed.
    ImageWithoutSrcRemoved,
    /// An embed without `src` was removed with its content.
    IframeWithoutSrcRemoved,
    /// A `sub` or `sup` inside another one was unwrapped.
    NestedSubSupUnwrapped,
    /// The `font-size` of a `span` inside another sized `span` was removed.
    NestedFontSizeRemoved,
    /// A link inside another link was unwrapped.
    NestedLinkUnwrapped,
}

impl From<RemovalRule> for RemovalRuleName {
    fn from(rule: RemovalRule) -> Self {
        match rule {
            RemovalRule::CommentRemoved => Self::CommentRemoved,
            RemovalRule::ElementRemoved => Self::ElementRemoved,
            RemovalRule::ElementUnwrapped => Self::ElementUnwrapped,
            RemovalRule::AttributeNotAllowed => Self::AttributeNotAllowed,
            RemovalRule::AttributeValueRejected => Self::AttributeValueRejected,
            RemovalRule::DefaultValueOmitted => Self::DefaultValueOmitted,
            RemovalRule::ValueCanonicalised => Self::ValueCanonicalised,
            RemovalRule::StyleRejected => Self::StyleRejected,
            RemovalRule::StyleDeclarationRejected => Self::StyleDeclarationRejected,
            RemovalRule::StyleOutsideAlphabet => Self::StyleOutsideAlphabet,
            RemovalRule::ImageSrcRejected => Self::ImageSrcRejected,
            RemovalRule::EmbedSrcRejected => Self::EmbedSrcRejected,
            RemovalRule::LinkHrefRejected => Self::LinkHrefRejected,
            RemovalRule::IframeContentRemoved => Self::IframeContentRemoved,
            RemovalRule::ImageWithoutSrcRemoved => Self::ImageWithoutSrcRemoved,
            RemovalRule::IframeWithoutSrcRemoved => Self::IframeWithoutSrcRemoved,
            RemovalRule::NestedSubSupUnwrapped => Self::NestedSubSupUnwrapped,
            RemovalRule::NestedFontSizeRemoved => Self::NestedFontSizeRemoved,
            RemovalRule::NestedLinkUnwrapped => Self::NestedLinkUnwrapped,
        }
    }
}

impl ContentNormalized {
    /// The canary of a stored body.
    ///
    /// - `content`: the body as stored.
    /// - `report`: what the sanitiser removed from the submitted one.
    #[must_use]
    pub fn new(content: &str, report: &RemovalReport) -> Self {
        let rules = report
            .per_rule()
            .into_iter()
            .map(|(rule, count)| RuleCount {
                rule: rule.into(),
                count: count_of(count),
            })
            .collect();
        let removals = report
            .entries()
            .take(MAX_REMOVALS)
            .map(|(removal, count)| RemovalCount {
                rule: removal.rule.into(),
                element: validate::excerpt(&removal.element),
                attribute: removal.attribute.as_deref().map(validate::excerpt),
                count: count_of(count),
            })
            .collect();
        Self {
            content: content.to_owned(),
            rules,
            removals,
        }
    }
}

/// A record's rich-text body as the editor loads it: what
/// `GET /api/admin/posts/{id}/content` answers. The server sends the stored
/// bytes only when their integrity tag shows that it wrote them itself under
/// the current policy, and otherwise its sanitiser's copy of them, which is
/// empty when the sanitiser refuses the body (editor.md §8.2). The record's
/// own answer carries no body, so the list and the record keep one shape.
///
/// - `content`: the body; `null` for a record that has never had one,
///   which the editor opens empty.
/// - `refusal`: only when the sanitiser refused the stored body, and then
///   `content` is `""`: why it did. The stored body stays as it is until a
///   save of a new body replaces it, so the editor warns before such a save.
// The doc comment above is exported into the TypeScript binding. `refusal`
// is the maintainer's answer to ADR 0108 Q6 ("Tell the editor and warn
// before saving", research: DECISIONS R69 (D325)): one optional member,
// left out when there is none (ADR 0005 §3), so the answer of every body
// that the sanitiser did not refuse keeps its one member.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct ContentResponse {
    /// The body; `null` for a record that has never had one.
    pub content: Option<String>,
    /// Why the sanitiser refused the stored body; left out when it did not.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub refusal: Option<ContentRefusal>,
}

/// Why the sanitiser refused a stored rich-text body on a read, which then
/// serves it as `""` (D97): the error codes of editor.md §7.6, and
/// `invariant_violated` for a bug of the sanitiser (editor.md §7.5). The
/// admin shows the Hungarian `editor.refused.<code>`.
// The doc comment above is exported into the TypeScript binding. The wire
// side of `domain::rich_text::serve::ReadRefusal`, which, being a domain
// type, derives no ts-rs (ADR 0008 rule 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../admin/src/bindings/")]
pub enum ContentRefusal {
    /// The body, a pass's output, or the attributes of one tag are over
    /// their limits.
    ContentTooLarge,
    /// The body nests deeper than the policy allows.
    ContentTooDeep,
    /// The sanitiser's passes did not settle.
    ContentNotNormalisable,
    /// The sanitiser broke one of its own invariants.
    InvariantViolated,
}

impl From<ReadRefusal> for ContentRefusal {
    fn from(refusal: ReadRefusal) -> Self {
        match refusal {
            ReadRefusal::ContentTooLarge => Self::ContentTooLarge,
            ReadRefusal::ContentTooDeep => Self::ContentTooDeep,
            ReadRefusal::ContentNotNormalisable => Self::ContentNotNormalisable,
            ReadRefusal::InvariantViolated => Self::InvariantViolated,
        }
    }
}

/// A count for the wire. A body within the input limit (at most 16 MiB)
/// makes fewer than 2^32 removals, so this never saturates.
fn count_of(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// Reads the `content` of an edit's request that is present: a string, never
/// `null`, which could only mean to clear the body, which no form asks for.
/// Its absence is `None`, through `#[serde(default)]` on the member, and
/// keeps the stored body (editor.md §4.5, "As built"; research: DECISIONS
/// R65 (D292)). The posts' and the pages' edits share it
/// (`super::posts::PostEditRequest`, `super::pages::PageEditRequest`).
///
/// - `deserializer`: the deserializer at the member.
///
/// # Errors
///
/// The deserializer's error for a value that is not a string, `null`
/// included.
pub fn present_body<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    String::deserialize(deserializer).map(Some)
}

#[cfg(test)]
mod tests {
    use std::{fmt::Write as _, num::NonZeroUsize};

    use super::*;
    use proptest::prelude::*;
    use serde_json::json;

    fn wire(finding: &validate::ContentError) -> serde_json::Value {
        serde_json::to_value(ContentError::from(finding)).expect("serializes")
    }

    fn at(index: usize) -> Option<NonZeroUsize> {
        NonZeroUsize::new(index)
    }

    #[test]
    fn every_finding_serializes_exactly() {
        use validate::ContentError as Finding;
        let cases = [
            (
                Finding::ImageAltMissing {
                    index: at(3),
                    src: Some("/storage/uploads/a.jpg".into()),
                },
                json!({"code": "image_alt_missing", "index": 3, "detail": {"src": "/storage/uploads/a.jpg"}}),
            ),
            (
                Finding::ImageSrcRejected {
                    index: at(2),
                    src: Some("data:image/png;base64,AA".into()),
                },
                json!({"code": "image_src_rejected", "index": 2, "detail": {"src": "data:image/png;base64,AA"}}),
            ),
            (
                Finding::ImageSrcRejected {
                    index: None,
                    src: None,
                },
                json!({"code": "image_src_rejected", "index": null, "detail": {}}),
            ),
            (
                Finding::EmbedRejected {
                    index: at(1),
                    src: Some("https://evil.example/embed/x".into()),
                },
                json!({"code": "embed_rejected", "index": 1, "detail": {"src": "https://evil.example/embed/x"}}),
            ),
            (
                Finding::IframeContent { index: at(4) },
                json!({"code": "iframe_content", "index": 4, "detail": {}}),
            ),
            (
                Finding::ContentTooLarge {
                    measured: validate::Measured::Input,
                    limit: 2_097_152,
                    actual: 2_097_153,
                },
                json!({"code": "content_too_large", "index": null, "detail": {"actual": 2_097_153, "limit": 2_097_152, "measured": "input"}}),
            ),
            (
                Finding::ContentTooLarge {
                    measured: validate::Measured::Output,
                    limit: 8_388_608,
                    actual: 19_400_000,
                },
                json!({"code": "content_too_large", "index": null, "detail": {"actual": 19_400_000, "limit": 8_388_608, "measured": "output"}}),
            ),
            (
                Finding::ContentTooLarge {
                    measured: validate::Measured::Attributes,
                    limit: 256,
                    actual: 300,
                },
                json!({"code": "content_too_large", "index": null, "detail": {"actual": 300, "limit": 256, "measured": "attributes"}}),
            ),
            (
                Finding::ContentTooDeep {
                    limit: 256,
                    line: 12,
                },
                json!({"code": "content_too_deep", "index": null, "detail": {"limit": 256, "line": 12}}),
            ),
            (
                Finding::ContentNotNormalisable { passes: 3 },
                json!({"code": "content_not_normalisable", "index": null, "detail": {"passes": 3}}),
            ),
        ];
        for (finding, expected) in cases {
            assert_eq!(wire(&finding), expected, "{finding:?}");
        }
    }

    #[test]
    fn the_wire_code_is_the_domain_code() {
        use validate::ContentError as Finding;
        for finding in [
            Finding::ImageAltMissing {
                index: None,
                src: None,
            },
            Finding::ImageSrcRejected {
                index: None,
                src: None,
            },
            Finding::EmbedRejected {
                index: None,
                src: None,
            },
            Finding::IframeContent { index: None },
            Finding::ContentTooLarge {
                measured: validate::Measured::Input,
                limit: 1,
                actual: 2,
            },
            Finding::ContentTooLarge {
                measured: validate::Measured::Output,
                limit: 1,
                actual: 2,
            },
            Finding::ContentTooLarge {
                measured: validate::Measured::Attributes,
                limit: 1,
                actual: 2,
            },
            Finding::ContentTooDeep { limit: 1, line: 1 },
            Finding::ContentNotNormalisable { passes: 3 },
        ] {
            let dto = ContentError::from(&finding);
            assert_eq!(wire(&finding)["code"], json!(finding.code()));
            assert_eq!(dto.code.status(), 422, "{finding:?}");
        }
    }

    #[test]
    fn numbers_stay_exact_for_a_json_reader() {
        assert_eq!(number(12_usize), ErrorParam::Number(12));
        assert_eq!(number(u64::MAX), ErrorParam::Number(MAX_SAFE_INTEGER));
        assert_eq!(number(usize::MAX), ErrorParam::Number(MAX_SAFE_INTEGER));
        assert_eq!(
            number(MAX_SAFE_INTEGER.unsigned_abs() + 1),
            ErrorParam::Number(MAX_SAFE_INTEGER)
        );
    }

    #[test]
    fn the_documented_cap_is_the_validators() {
        // The doc comment above, exported into the TypeScript binding, and
        // editor.md §7.6 name the number.
        assert_eq!(validate::MAX_FINDINGS, 100);
    }

    #[test]
    fn the_typescript_declaration() {
        let declaration = ContentError::decl(&ts_rs::Config::default());
        assert!(declaration.contains("code: ErrorCode"), "{declaration}");
        assert!(
            declaration.contains("index: number | null"),
            "{declaration}"
        );
        assert!(
            declaration.contains("detail: Record<string, string | number>"),
            "{declaration}"
        );
    }

    #[test]
    fn a_refusal_is_the_envelope_of_its_first_finding_with_every_problem() {
        use validate::ContentError as Finding;
        let findings = [
            Finding::ImageAltMissing {
                index: at(2),
                src: Some("/storage/uploads/a.jpg".into()),
            },
            Finding::IframeContent { index: at(1) },
        ];
        let envelope = content_error_envelope(&findings).expect("a refusal");
        assert_eq!(
            serde_json::to_value(&envelope).expect("serializes"),
            json!({
                "error": "image_alt_missing",
                "description": "image 2 has no alt text",
                "field": "content",
                "params": {"index": 2, "src": "/storage/uploads/a.jpg"},
                "problems": [
                    {"code": "image_alt_missing", "index": 2, "detail": {"src": "/storage/uploads/a.jpg"}},
                    {"code": "iframe_content", "index": 1, "detail": {}},
                ],
            })
        );
        assert_eq!(envelope.envelope.error.status(), 422);
        // A finding about the whole body has no index among its params.
        let too_deep = [Finding::ContentTooDeep {
            limit: 256,
            line: 9,
        }];
        assert_eq!(
            serde_json::to_value(content_error_envelope(&too_deep)).expect("serializes"),
            json!({
                "error": "content_too_deep",
                "description": too_deep[0].to_string(),
                "field": "content",
                "params": {"limit": 256, "line": 9},
                "problems": [{"code": "content_too_deep", "index": null, "detail": {"limit": 256, "line": 9}}],
            })
        );
        assert_eq!(content_error_envelope(&[]), None);
    }

    #[test]
    fn a_refusal_sends_at_most_the_cap() {
        let findings: Vec<_> = (1..=validate::MAX_FINDINGS + 5)
            .map(|index| validate::ContentError::IframeContent { index: at(index) })
            .collect();
        let envelope = content_error_envelope(&findings).expect("a refusal");
        assert_eq!(envelope.problems.len(), validate::MAX_FINDINGS);
        assert_eq!(envelope.problems.last().and_then(|p| p.index), Some(100));
    }

    #[test]
    fn every_rule_has_its_report_name_on_the_wire() {
        for rule in RemovalRule::ALL {
            assert_eq!(
                serde_json::to_value(RemovalRuleName::from(rule)).expect("serializes"),
                json!(rule.as_str())
            );
        }
    }

    /// The report of sanitising `body` with content-v1.
    fn report_of(body: &str) -> RemovalReport {
        use crate::domain::rich_text::{SanitizePolicy, Sanitizer};
        Sanitizer::new(SanitizePolicy::content_v1())
            .expect("a valid policy")
            .sanitize(body)
            .expect("a small body")
            .report
    }

    #[test]
    fn the_canary_sends_the_body_the_rules_and_the_removals() {
        let report = report_of(r#"<p class="a" id="b">x<!-- c --><font>y</font></p>"#);
        let canary = ContentNormalized::new("<p>xy</p>", &report);
        assert_eq!(
            serde_json::to_value(&canary).expect("serializes"),
            json!({
                "content": "<p>xy</p>",
                "rules": [
                    {"rule": "comment_removed", "count": 1},
                    {"rule": "element_unwrapped", "count": 1},
                    {"rule": "attribute_not_allowed", "count": 2},
                ],
                "removals": [
                    {"rule": "comment_removed", "element": "#comment", "attribute": null, "count": 1},
                    {"rule": "element_unwrapped", "element": "font", "attribute": null, "count": 1},
                    {"rule": "attribute_not_allowed", "element": "p", "attribute": "class", "count": 1},
                    {"rule": "attribute_not_allowed", "element": "p", "attribute": "id", "count": 1},
                ],
            })
        );
        let empty = ContentNormalized::new("<p>a<br>b</p>", &RemovalReport::default());
        assert_eq!(
            serde_json::to_value(&empty).expect("serializes"),
            json!({"content": "<p>a<br>b</p>", "rules": [], "removals": []})
        );
    }

    #[test]
    fn the_canary_names_at_most_the_cap_and_cuts_long_names() {
        // Distinct attribute names, each a removal of its own kind, and one
        // name longer than an excerpt, which sorts before them, so the cap
        // keeps it.
        let long = "a".repeat(150);
        let mut attributes = String::new();
        for n in 0..MAX_REMOVALS + 20 {
            write!(attributes, " data-a{n:03}=\"x\"").expect("a String takes it");
        }
        let body = format!("<p{attributes} {long}=\"y\">z</p>");
        let canary = ContentNormalized::new("<p>z</p>", &report_of(&body));
        assert_eq!(canary.removals.len(), MAX_REMOVALS);
        assert_eq!(
            canary.rules,
            [RuleCount {
                rule: RemovalRuleName::AttributeNotAllowed,
                count: u32::try_from(MAX_REMOVALS + 21).expect("small"),
            }]
        );
        let long_name = canary
            .removals
            .iter()
            .filter_map(|removal| removal.attribute.as_deref())
            .find(|name| name.starts_with("aa"));
        let cut = format!("{}…", "a".repeat(100));
        assert_eq!(long_name, Some(cut.as_str()));
    }

    #[test]
    fn the_typescript_declarations_of_the_envelope_and_the_canary() {
        let envelope = ContentErrorEnvelope::decl(&ts_rs::Config::default());
        assert!(
            envelope.contains("problems: Array<ContentError>"),
            "{envelope}"
        );
        assert!(envelope.contains("ErrorEnvelope"), "{envelope}");
        let canary = ContentNormalized::decl(&ts_rs::Config::default());
        assert!(canary.contains("content: string"), "{canary}");
        assert!(canary.contains("rules: Array<RuleCount>"), "{canary}");
        assert!(canary.contains("removals: Array<RemovalCount>"), "{canary}");
    }

    #[test]
    fn a_body_and_its_absence_serialize_as_the_editor_reads_them() {
        let body = ContentResponse {
            content: Some("<p>Szia</p>".to_owned()),
            refusal: None,
        };
        assert_eq!(
            serde_json::to_value(body).expect("serializes"),
            json!({"content": "<p>Szia</p>"})
        );
        assert_eq!(
            serde_json::to_value(ContentResponse {
                content: None,
                refusal: None
            })
            .expect("serializes"),
            json!({"content": null})
        );
    }

    #[test]
    fn a_refused_body_names_its_reason_beside_the_empty_body() {
        // Every reason of a read, by the name of its metric label, which is
        // the admin error code of editor.md §7.6 (or the bug's name).
        for reason in ReadRefusal::ALL {
            let body = ContentResponse {
                content: Some(String::new()),
                refusal: Some(reason.into()),
            };
            assert_eq!(
                serde_json::to_value(body).expect("serializes"),
                json!({"content": "", "refusal": reason.as_str()}),
                "{reason:?}"
            );
        }
        let declaration = ContentResponse::decl(&ts_rs::Config::default());
        assert!(
            declaration.contains("refusal?: ContentRefusal"),
            "{declaration}"
        );
    }

    proptest! {
        // Whatever the findings, the envelope is the first one's, and the
        // problems are the first ones of the list, in its order.
        #[test]
        fn the_envelope_is_the_first_finding_s(
            positions in prop::collection::vec(proptest::option::of(1usize..1000), 1..250),
        ) {
            let findings: Vec<_> = positions
                .iter()
                .map(|&index| validate::ContentError::IframeContent { index: index.and_then(NonZeroUsize::new) })
                .collect();
            let envelope = content_error_envelope(&findings).expect("a refusal");
            let first = ContentError::from(&findings[0]);
            prop_assert_eq!(envelope.envelope.error, first.code);
            prop_assert_eq!(envelope.envelope.field.as_deref(), Some("content"));
            let index = first.index.map(|index| ErrorParam::Number(i64::from(index)));
            prop_assert_eq!(envelope.envelope.params.get("index"), index.as_ref());
            let expected: Vec<_> = findings.iter().take(validate::MAX_FINDINGS).map(ContentError::from).collect();
            prop_assert_eq!(envelope.problems, expected);
        }

        #[test]
        fn counts_pass_through(count in 0usize..1 << 40) {
            prop_assert_eq!(u64::from(count_of(count)), u64::try_from(count).expect("small").min(u64::from(u32::MAX)));
        }

        #[test]
        fn positions_pass_through_unchanged(index in 1u32..=u32::MAX) {
            let position = NonZeroUsize::new(usize::try_from(index).expect("a 64-bit usize"));
            let finding = validate::ContentError::IframeContent { index: position };
            prop_assert_eq!(ContentError::from(&finding).index, Some(index));
        }

        #[test]
        fn limits_pass_through_below_the_safe_bound(limit in 0usize..1 << 40, line in 0u64..1 << 40) {
            let dto = ContentError::from(&validate::ContentError::ContentTooDeep { limit, line });
            prop_assert_eq!(&dto.detail["limit"], &ErrorParam::Number(i64::try_from(limit).expect("small")));
            prop_assert_eq!(&dto.detail["line"], &ErrorParam::Number(i64::try_from(line).expect("small")));
        }

        #[test]
        fn sizes_pass_through_with_what_they_measured(
            limit in 0usize..1 << 40,
            actual in 0usize..1 << 40,
            measured in prop::sample::select(&[
                validate::Measured::Input,
                validate::Measured::Output,
                validate::Measured::Attributes,
            ][..]),
        ) {
            let dto = ContentError::from(&validate::ContentError::ContentTooLarge { measured, limit, actual });
            prop_assert_eq!(dto.detail.len(), 3);
            prop_assert_eq!(&dto.detail["limit"], &ErrorParam::Number(i64::try_from(limit).expect("small")));
            prop_assert_eq!(&dto.detail["actual"], &ErrorParam::Number(i64::try_from(actual).expect("small")));
            prop_assert_eq!(&dto.detail["measured"], &ErrorParam::Text(measured.as_str().to_owned()));
        }

        #[test]
        fn a_source_is_repeated_as_given(src in ".{0,120}") {
            let finding = validate::ContentError::EmbedRejected { index: None, src: Some(src.clone()) };
            prop_assert_eq!(&ContentError::from(&finding).detail["src"], &ErrorParam::Text(src));
        }
    }

    /// A member read with [`present_body`], as the edits read `content`.
    #[derive(Debug, PartialEq, Eq, Deserialize)]
    struct Edit {
        #[serde(default, deserialize_with = "present_body")]
        content: Option<String>,
    }

    #[test]
    fn a_present_body_is_a_string_and_an_absent_one_none() {
        let read = |body: serde_json::Value| serde_json::from_value::<Edit>(body);
        assert_eq!(read(json!({})).expect("absent").content, None);
        for content in ["", "<p>Szöveg</p>"] {
            assert_eq!(
                read(json!({"content": content})).expect("a string").content,
                Some(content.to_owned())
            );
        }
        // `null` never clears a body, and no other value is one.
        for value in [json!(null), json!(5), json!(["<p>x</p>"]), json!({})] {
            assert!(read(json!({"content": value})).is_err(), "{value}");
        }
    }

    proptest! {
        #[test]
        fn any_present_string_is_read_as_it_is(content in any::<String>()) {
            let read = serde_json::from_value::<Edit>(json!({"content": content.clone()}));
            prop_assert_eq!(read.expect("a string").content, Some(content));
        }
    }
}
