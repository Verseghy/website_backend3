//! content-v1 as data: the tags, the attributes in canonical order with their
//! value rules, the removed and forbidden elements, the URL constants, and
//! the deployment-specific [`SanitizePolicy`] (editor.md §3.2, §3.5, §3.6,
//! §7.2).
//!
//! The tables are `const` data rather than code so that the ammonia builder,
//! the attribute filter, the removal report and the policy manifest
//! ([`super::manifest`], editor.md §3.9) read one source. The per-element
//! CSS grammar of editor.md §3.3 is the same kind of data and lives beside
//! its parser, in [`super::css::grammar`]. Any change here or there is a
//! policy change: it bumps [`POLICY_VERSION`] and ships with a
//! `content_normalize` run (editor.md §3). Two changes made before any body
//! was stored went in without a bump; [`POLICY_VERSION`] records them.
//!
//! [`SanitizePolicy`] holds what differs between deployments: the embed
//! providers, the image path prefix, backend3's own hosts, and the bounds on
//! the work one body may cost (input size, nesting depth, output size). It
//! is built once at boot from the typed settings and passed in explicitly
//! (ADR 0008); [`SanitizePolicy::validate`] names the bad key, and
//! `Sanitizer::new` refuses a policy that fails it, so a bad value stops the
//! process at startup.

use url::{Host, Url};

/// The stored HTML dialect this policy defines. Rows record it in
/// `content_policy` (ADR 0013 §1, §6).
///
/// The hardening of research: DECISIONS R11 (the stricter `img[src]` rule
/// and the §3.5 wording) changed content-v1 in place, without a bump, because
/// no body was stored yet; the maintainer confirmed that on 2026-10-25
/// ("Confirm all four as built", item D87, research: DECISIONS R15). The
/// nested-link rule of the structural pass was added in place too (item
/// D112, research: DECISIONS R21; ADR 0037).
///
/// `content-v2` is the first bump, and the name the second register gave the
/// next version (D87). It carries the `YouTube` rules of ADR 0043: a video id
/// of exactly 11 characters, `videoseries` only together with `list`, and
/// the locked `min-height: 200px` on the player (items D129, D132 and D133,
/// research: DECISIONS R28; ADR 0043 §7). The empty first paragraph that
/// editor.md §3.7 keeps in front of a list item's nested lists shares it
/// (item D148, research: DECISIONS R31). No body was stored under
/// `content-v1`, so `content_normalize` has nothing to rewrite (editor.md
/// §3). Every later change bumps this version again.
///
/// `content-v3` is the second bump: the structural pass removes an `iframe`
/// without `src`, together with its child nodes, as it removes an `img`
/// without `src`, where `content-v2` kept an empty `iframe` with the forced
/// embed attributes (the maintainer's answer "Remove it entirely" of
/// 2026-12-20, item D326, research: DECISIONS R69; editor.md §7.5). A body
/// stored under `content-v2` is read through `serve_content`'s fallback,
/// which serves the sanitiser's copy without such an `iframe`, until
/// `content_normalize` rewrites it and tags it under the current version
/// (editor.md §3, §8.3).
///
/// `content-v4` is the third bump: an `http` or `https` address without the
/// two slashes after the scheme is resolved against the page's own address,
/// as a browser does it, before the rule for links into `/storage/` is
/// applied ([`super::url_rules::link_href`], editor.md §3.6). A body stored
/// under `content-v3` takes the same fallback until `content_normalize` has
/// run.
pub const POLICY_VERSION: &str = "content-v4";

/// How the value of one allowed attribute is checked (editor.md §3.2, §7.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueRule {
    /// `style`: the per-element CSS grammar of editor.md §3.3
    /// ([`super::css::sanitize_style`]).
    Style,
    /// Free text kept as written (`img[alt]`, `iframe[title]`).
    Text,
    /// An embed marker whose value is always the empty string.
    Marker,
    /// A decimal integer from `min` to `max`. `default` is the value that
    /// HTML assumes when the attribute is absent, so it is omitted.
    Integer {
        /// The smallest accepted value.
        min: u32,
        /// The largest accepted value.
        max: u32,
        /// The value that is omitted instead of stored.
        default: Option<u32>,
    },
    /// `iframe[width]`: an integer from `min` to `max`, or exactly `100%`.
    IntegerOrFull {
        /// The smallest accepted integer.
        min: u32,
        /// The largest accepted integer.
        max: u32,
    },
    /// One of `values`. ammonia admits it only through `tag_attribute_values`
    /// (editor.md §7.2); `default` is omitted.
    Enumerated {
        /// Every accepted spelling.
        values: &'static [&'static str],
        /// The value that is omitted instead of stored.
        default: Option<&'static str>,
    },
    /// Exactly this value. ammonia admits the attribute only with it and adds
    /// it when it is missing (`set_tag_attribute_values`, editor.md §7.4).
    Forced(&'static str),
    /// `a[rel]`: never on the allow-list; ammonia's `link_rel` writes it.
    LinkRel,
    /// `img[src]`: [`super::url_rules::image_src`].
    ImageSrc,
    /// `iframe[src]`: [`super::url_rules::embed_src`].
    EmbedSrc,
    /// `a[href]`: the scheme list, the same-origin rule and
    /// [`super::url_rules::link_href`].
    LinkHref,
}

impl ValueRule {
    /// Whether ammonia treats the attribute as a URL: it checks the scheme
    /// at its allow-list step and the relative-URL rule after the filter.
    #[must_use]
    pub const fn is_url(self) -> bool {
        matches!(self, Self::ImageSrc | Self::EmbedSrc | Self::LinkHref)
    }
}

/// One allowed attribute of one element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttributeRule {
    /// The attribute name, lower-case as the HTML parser reports it.
    pub name: &'static str,
    /// How its value is checked.
    pub rule: ValueRule,
}

/// One content-v1 element with its attributes in canonical order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ElementRule {
    /// The tag name.
    pub name: &'static str,
    /// The allowed attributes, in the order the stored HTML writes them.
    pub attributes: &'static [AttributeRule],
}

impl ElementRule {
    /// The rule for the attribute `name` on this element, if it is allowed.
    ///
    /// - `name`: the attribute name as the HTML parser reports it.
    #[must_use]
    pub fn attribute(&self, name: &str) -> Option<&'static AttributeRule> {
        self.attributes
            .iter()
            .find(|attribute| attribute.name == name)
    }
}

const fn attribute(name: &'static str, rule: ValueRule) -> AttributeRule {
    AttributeRule { name, rule }
}

const fn element(name: &'static str, attributes: &'static [AttributeRule]) -> ElementRule {
    ElementRule { name, attributes }
}

/// An integer attribute with no default.
const fn integer(min: u32, max: u32) -> ValueRule {
    ValueRule::Integer {
        min,
        max,
        default: None,
    }
}

/// An integer attribute whose HTML default is `1`, which is omitted.
const fn integer_or_one(min: u32, max: u32) -> ValueRule {
    ValueRule::Integer {
        min,
        max,
        default: Some(1),
    }
}

/// `rel` on every link (ammonia's `link_rel`).
pub const LINK_REL: &str = "noopener noreferrer";
/// The one `target` of a link.
pub const LINK_TARGET: &str = "_blank";
/// The one `allow` of an embed.
pub const IFRAME_ALLOW: &str = "accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture; web-share";
/// The one `referrerpolicy` of an embed.
pub const IFRAME_REFERRER_POLICY: &str = "strict-origin-when-cross-origin";
/// The one `style` of a table. Both of its declarations are locked and
/// always present (editor.md §3.3), so the whole attribute is forced like
/// the iframe attributes: ammonia then adds it to every table, which the
/// attribute filter alone cannot, because it only sees attributes that
/// exist. The CSS grammar lists the same declarations, and a test keeps the
/// two equal.
pub const TABLE_STYLE: &str = "border-collapse: collapse; max-width: fit-content";
/// The one `style` of a table body, forced for the same reason as
/// [`TABLE_STYLE`].
pub const TBODY_STYLE: &str = "display: table-row-group";

const NO_ATTRIBUTES: &[AttributeRule] = &[];
const STYLE_ONLY: &[AttributeRule] = &[attribute("style", ValueRule::Style)];
const CELL: &[AttributeRule] = &[
    attribute("colspan", integer_or_one(2, 1000)),
    attribute("rowspan", integer_or_one(2, 65534)),
    attribute("style", ValueRule::Style),
];

/// The content-v1 elements in the order of editor.md §3.2, each with its
/// attributes in canonical order.
pub const ELEMENTS: &[ElementRule] = &[
    element(
        "p",
        &[
            attribute("style", ValueRule::Style),
            attribute("data-youtube-video", ValueRule::Marker),
            attribute("data-padlet-embed", ValueRule::Marker),
        ],
    ),
    element("h1", STYLE_ONLY),
    element("h2", STYLE_ONLY),
    element("h3", STYLE_ONLY),
    element("h4", STYLE_ONLY),
    element("strong", NO_ATTRIBUTES),
    element("em", NO_ATTRIBUTES),
    element("u", NO_ATTRIBUTES),
    element("s", NO_ATTRIBUTES),
    element("sub", NO_ATTRIBUTES),
    element("sup", NO_ATTRIBUTES),
    element("br", NO_ATTRIBUTES),
    element("hr", NO_ATTRIBUTES),
    element("blockquote", NO_ATTRIBUTES),
    element("li", NO_ATTRIBUTES),
    element("tr", NO_ATTRIBUTES),
    element(
        "tbody",
        &[attribute("style", ValueRule::Forced(TBODY_STYLE))],
    ),
    element("span", STYLE_ONLY),
    element("ul", STYLE_ONLY),
    element(
        "ol",
        &[
            // "A non-negative integer of at most 4 digits; 1 is omitted."
            attribute("start", integer_or_one(0, 9999)),
            attribute(
                "type",
                ValueRule::Enumerated {
                    values: OL_TYPES,
                    default: Some("1"),
                },
            ),
        ],
    ),
    element(
        "a",
        &[
            attribute("href", ValueRule::LinkHref),
            attribute("target", ValueRule::Forced(LINK_TARGET)),
            attribute("rel", ValueRule::LinkRel),
        ],
    ),
    element(
        "img",
        &[
            attribute("src", ValueRule::ImageSrc),
            attribute("alt", ValueRule::Text),
            attribute("width", integer(1, 5000)),
            attribute("height", integer(1, 5000)),
            attribute("style", ValueRule::Style),
        ],
    ),
    element(
        "table",
        &[attribute("style", ValueRule::Forced(TABLE_STYLE))],
    ),
    element("td", CELL),
    element("th", CELL),
    element(
        "iframe",
        &[
            attribute("src", ValueRule::EmbedSrc),
            attribute("width", ValueRule::IntegerOrFull { min: 1, max: 4000 }),
            attribute("height", integer(1, 4000)),
            attribute("title", ValueRule::Text),
            attribute("style", ValueRule::Style),
            attribute("allow", ValueRule::Forced(IFRAME_ALLOW)),
            attribute("allowfullscreen", ValueRule::Forced("")),
            attribute("referrerpolicy", ValueRule::Forced(IFRAME_REFERRER_POLICY)),
        ],
    ),
];

/// The `ol[type]` values. `1` is the default and is omitted.
const OL_TYPES: &[&str] = &["a", "A", "i", "I", "1"];

/// Elements removed together with their content (ammonia's
/// `clean_content_tags`, editor.md §3.5): executable or raw-text content,
/// Word's `<xml>` metadata, the `svg` and `math` subtrees, form controls, and
/// the paragraph-scope boundaries `button` and `marquee`.
pub const REMOVED_WITH_CONTENT: &[&str] = &[
    "script", "style", "title", "xml", "template", "noscript", "noembed", "noframes", "object",
    "embed", "applet", "svg", "math", "textarea", "select", "button", "marquee", "video", "audio",
    "canvas", "frameset", "frame",
];

/// Tags that must never enter [`ELEMENTS`] (editor.md §3.5): their parsing
/// depends on the scripting flag, raw text or quirks mode, which differ
/// along the public sites' sink chain.
#[rustfmt::skip]
pub const FORBIDDEN_TAGS: &[&str] = &[
    "noscript", "template", "style", "script", "xmp", "noembed", "noframes", "plaintext",
    "textarea", "title", "listing", "select", "option",
];

/// The URL schemes a URL attribute may carry (editor.md §3.6, §7.2).
pub const URL_SCHEMES: &[&str] = &["http", "https", "mailto", "tel"];

/// The file extensions an image source may end in, compared case-insensitively.
pub const IMAGE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "gif", "webp"];

/// The path under which backend3's hosts serve the uploads volume.
pub const STORAGE_PATH_PREFIX: &str = "/storage/";

/// Extensions a link into [`STORAGE_PATH_PREFIX`] on an own host must not end
/// in: a browser could render such a file as a document (editor.md §3.6).
pub const FORBIDDEN_STORAGE_LINK_EXTENSIONS: &[&str] = &[
    "svg", "svgz", "htm", "html", "xhtml", "xht", "xml", "xsl", "xslt",
];

/// backend3's own hosts, including the retired one (editor.md §3.6, ADR 0014).
pub const OWN_HOSTS: &[&str] = &[
    "verseghy-gimnazium.net",
    "backend.microshift.verseghy-gimnazium.net",
    "backend3.microshift.verseghy-gimnazium.net",
    "backend.verseghy-gimnazium.net",
];

/// The prefix every image source must start with.
pub const IMAGE_PATH_PREFIX: &str = "/storage/uploads/";

/// The path prefix of both embed providers.
pub const EMBED_PATH_PREFIX: &str = "/embed/";

/// The only scheme an embed URL may use (editor.md §3.6).
pub const EMBED_SCHEME: &str = "https";

/// The characters of an embed id (the part of the path after the provider's
/// prefix) and of a `YouTube` `list` value: `[A-Za-z0-9_-]`, at least one
/// (editor.md §3.6).
pub const EMBED_ID_ALPHABET: &str =
    "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_-";

/// The length of a `YouTube` video id: exactly 11 characters of
/// [`EMBED_ID_ALPHABET`], the only length `YouTube` documents (its `IFrame`
/// API refuses any other with error 2). Every video id of the legacy content
/// has it (ADR 0043 §3, item D132, research: DECISIONS R28).
pub const YOUTUBE_VIDEO_ID_LENGTH: usize = 11;

/// The literal `YouTube` path id that embeds a whole playlist, the one that
/// `list` names. It is a path only together with `list` (ADR 0043 §3, item
/// D129, research: DECISIONS R28).
pub const YOUTUBE_LIST_ONLY_ID: &str = "videoseries";

/// The one non-integer value of `iframe[width]` ([`ValueRule::IntegerOrFull`]).
pub const IFRAME_FULL_WIDTH: &str = "100%";

/// The default input limit, above the largest legacy body (editor.md §7.2).
pub const DEFAULT_MAX_INPUT_BYTES: usize = 2 * 1024 * 1024;

/// The accepted range of [`SanitizePolicy::max_input_bytes`].
pub const MAX_INPUT_BYTES_RANGE: core::ops::RangeInclusive<usize> = 1024..=16 * 1024 * 1024;

/// The default nesting-depth limit (editor.md §7.2; research: DECISIONS R11).
pub const DEFAULT_MAX_NESTING_DEPTH: usize = 256;

/// The accepted range of [`SanitizePolicy::max_nesting_depth`]. The lower
/// bound is well above the deepest shape the editor writes (the marks inside
/// a table cell are about a dozen levels down, plus any list nesting). The
/// upper bound keeps the HTML tree builder, whose cost grows with the depth
/// of its stack of open elements, inside one request: in one release-build
/// run (best of five), a 2 MiB body of `div`s nested 1024 deep took about
/// 1 s to sanitise, one nested 256 deep about 0.4 s, and a flat 2 MiB body
/// of short paragraphs about 0.1 s. The maintainer
/// confirmed this range as built (item D87, research: DECISIONS R15).
pub const MAX_NESTING_DEPTH_RANGE: core::ops::RangeInclusive<usize> = 32..=1024;

/// The most attributes one tag of a body may carry, start or end tag, each
/// attribute counted as it is written, so a repeated name counts each time
/// (editor.md §7.2), and the most that all the `<html>` start tags of a body
/// may carry together, since the parser gathers theirs on one element (ADR
/// 0093 §6; research: DECISIONS R63 (D283)). A body with more is refused
/// before anything is parsed, with `content_too_large`
/// ([`super::attribute_count`]). content-v1 allows
/// at most eight attributes on an element (`iframe`), and the editor writes
/// no more, so the limit leaves ample room for pasted and legacy markup.
/// It is the maintainer's answer (ADR 0093; research: DECISIONS R41
/// (D181)), so it is a constant, not a setting of [`SanitizePolicy`].
pub const MAX_ATTRIBUTES_PER_TAG: usize = 256;

/// The default output limit (editor.md §7.2; research: DECISIONS R11).
pub const DEFAULT_MAX_OUTPUT_BYTES: usize = 8 * 1024 * 1024;

/// The upper end of the accepted range of [`SanitizePolicy::max_output_bytes`];
/// the lower end is the policy's own `max_input_bytes`, because a lower
/// output limit would refuse an unchanged canonical body of the largest
/// accepted size. The maintainer confirmed this range as built (item D87,
/// research: DECISIONS R15).
pub const MAX_OUTPUT_BYTES_CEILING: usize = 64 * 1024 * 1024;

/// The content-v1 rule for `name`, or `None` when `name` is not a content-v1
/// element (it is then unwrapped or removed).
///
/// - `name`: a tag name as the HTML parser reports it.
#[must_use]
pub fn element_rule(name: &str) -> Option<&'static ElementRule> {
    ELEMENTS.iter().find(|element| element.name == name)
}

/// Which query parameters an embed provider's URLs may carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmbedQuery {
    /// No query at all (Padlet).
    None,
    /// `start=<integer>` and `list=<id>`, each optional, in that order
    /// (the `youtube.com` hosts).
    StartAndList,
}

/// The kind of value an embed query parameter takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmbedQueryValue {
    /// One or more ASCII digits (`start`, in seconds).
    Digits,
    /// One or more characters of [`EMBED_ID_ALPHABET`] (`list`).
    Id,
}

/// One query parameter an embed URL may carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmbedQueryParameter {
    /// The parameter name, as written before `=`.
    pub name: &'static str,
    /// What its value may be.
    pub value: EmbedQueryValue,
}

impl EmbedQuery {
    /// The parameters a URL under this rule may carry, in the order they
    /// must appear. Each is optional, but a query that is present holds at
    /// least one, and nothing else. This is the data form of the rule that
    /// [`super::url_rules::embed_src`] applies, which the policy manifest
    /// exports (editor.md §3.9); a test in [`super::manifest`] keeps the two
    /// in step.
    #[must_use]
    pub const fn parameters(self) -> &'static [EmbedQueryParameter] {
        match self {
            Self::None => &[],
            Self::StartAndList => &[
                EmbedQueryParameter {
                    name: "start",
                    value: EmbedQueryValue::Digits,
                },
                EmbedQueryParameter {
                    name: "list",
                    value: EmbedQueryValue::Id,
                },
            ],
        }
    }
}

/// One embed provider: the hosts its iframes may load from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbedProvider {
    /// Exact host names, lower-case.
    pub hosts: Vec<String>,
    /// The path prefix before the video or board id, such as `/embed/`.
    pub path_prefix: String,
    /// The exact length of an id, or `None` for any length of at least one
    /// character. [`Self::list_only_id`] is exempt.
    pub id_length: Option<usize>,
    /// A literal id that is accepted only when the query carries `list`,
    /// whatever [`Self::id_length`] says: `YouTube`'s `videoseries`, which
    /// embeds the playlist that `list` names. `None` when the provider has
    /// none.
    pub list_only_id: Option<String>,
    /// The query parameters the provider's URLs may carry.
    pub query: EmbedQuery,
}

/// The deployment-specific part of the policy (editor.md §7.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SanitizePolicy {
    /// The providers an `iframe` may embed.
    pub embed_providers: Vec<EmbedProvider>,
    /// The prefix every image source must start with.
    pub image_path_prefix: String,
    /// backend3's own hosts: absolute image URLs on them become root-relative,
    /// and links to them follow the `/storage` rule.
    pub own_hosts: Vec<String>,
    /// The largest input the sanitiser accepts, in bytes.
    pub max_input_bytes: usize,
    /// The deepest element nesting the sanitiser accepts. It is checked by a
    /// scan of the tags before anything is parsed into a tree, because the HTML
    /// tree builder's cost grows with the nesting depth (editor.md §7.2).
    pub max_nesting_depth: usize,
    /// The largest output of one sanitiser pass, in bytes. The output can be
    /// many times the input (every link gains `target` and `rel`), so it is
    /// bounded on its own (editor.md §7.2).
    pub max_output_bytes: usize,
}

/// A [`SanitizePolicy`] value that cannot be used, naming the key to fix.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("rich-text policy `{key}`: {problem}")]
pub struct PolicyError {
    /// The key, relative to the policy, for example `own_hosts[1]`. The
    /// caller prefixes it with the settings path it read the policy from.
    pub key: String,
    /// What is wrong and what is expected.
    pub problem: String,
}

impl SanitizePolicy {
    /// The content-v1 policy with the values editor.md §3.6 and §7.2 list.
    #[must_use]
    pub fn content_v1() -> Self {
        let provider = |hosts: &[&str], query| EmbedProvider {
            hosts: hosts.iter().map(|&host| host.to_owned()).collect(),
            path_prefix: EMBED_PATH_PREFIX.to_owned(),
            id_length: None,
            list_only_id: None,
            query,
        };
        Self {
            embed_providers: vec![
                EmbedProvider {
                    id_length: Some(YOUTUBE_VIDEO_ID_LENGTH),
                    list_only_id: Some(YOUTUBE_LIST_ONLY_ID.to_owned()),
                    ..provider(
                        &["www.youtube.com", "www.youtube-nocookie.com"],
                        EmbedQuery::StartAndList,
                    )
                },
                provider(&["padlet.com"], EmbedQuery::None),
            ],
            image_path_prefix: IMAGE_PATH_PREFIX.to_owned(),
            own_hosts: OWN_HOSTS.iter().map(|&host| host.to_owned()).collect(),
            max_input_bytes: DEFAULT_MAX_INPUT_BYTES,
            max_nesting_depth: DEFAULT_MAX_NESTING_DEPTH,
            max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES,
        }
    }

    /// Checks every value and returns the first bad one.
    ///
    /// Prefixes must start and end with `/`, contain no `//` or `..`, and be
    /// written as the `url` crate serialises a path (otherwise no parsed URL
    /// could ever match them). Hosts must be lower-case domain names without
    /// a trailing dot. The input limit must lie in [`MAX_INPUT_BYTES_RANGE`]
    /// and the depth limit in [`MAX_NESTING_DEPTH_RANGE`]. The output limit
    /// must be at least the input limit, so that a canonical body of the
    /// largest accepted size, which comes out unchanged, is never refused for
    /// its output, and at most [`MAX_OUTPUT_BYTES_CEILING`].
    ///
    /// # Errors
    ///
    /// A [`PolicyError`] that names the key and the expected form.
    pub fn validate(&self) -> Result<(), PolicyError> {
        check_prefix("image_path_prefix", &self.image_path_prefix)?;
        for (index, host) in self.own_hosts.iter().enumerate() {
            check_host(&format!("own_hosts[{index}]"), host)?;
        }
        for (index, provider) in self.embed_providers.iter().enumerate() {
            let key = format!("embed_providers[{index}]");
            check_prefix(&format!("{key}.path_prefix"), &provider.path_prefix)?;
            if provider.hosts.is_empty() {
                return Err(error(
                    &format!("{key}.hosts"),
                    "must list at least one host",
                ));
            }
            for (host_index, host) in provider.hosts.iter().enumerate() {
                check_host(&format!("{key}.hosts[{host_index}]"), host)?;
            }
            check_ids(&key, provider)?;
        }
        if !MAX_INPUT_BYTES_RANGE.contains(&self.max_input_bytes) {
            return Err(error(
                "max_input_bytes",
                &format!(
                    "must be from {} to {} bytes, got {}",
                    MAX_INPUT_BYTES_RANGE.start(),
                    MAX_INPUT_BYTES_RANGE.end(),
                    self.max_input_bytes
                ),
            ));
        }
        if !MAX_NESTING_DEPTH_RANGE.contains(&self.max_nesting_depth) {
            return Err(error(
                "max_nesting_depth",
                &format!(
                    "must be from {} to {} levels, got {}",
                    MAX_NESTING_DEPTH_RANGE.start(),
                    MAX_NESTING_DEPTH_RANGE.end(),
                    self.max_nesting_depth
                ),
            ));
        }
        if !(self.max_input_bytes..=MAX_OUTPUT_BYTES_CEILING).contains(&self.max_output_bytes) {
            return Err(error(
                "max_output_bytes",
                &format!(
                    "must be from max_input_bytes ({}) to {MAX_OUTPUT_BYTES_CEILING} bytes, got {}",
                    self.max_input_bytes, self.max_output_bytes
                ),
            ));
        }
        Ok(())
    }
}

fn error(key: &str, problem: &str) -> PolicyError {
    PolicyError {
        key: key.to_owned(),
        problem: problem.to_owned(),
    }
}

fn check_prefix(key: &str, prefix: &str) -> Result<(), PolicyError> {
    let shape_ok = prefix.starts_with('/')
        && prefix.ends_with('/')
        && !prefix.contains("//")
        && !prefix.contains("..");
    // A prefix the URL parser would rewrite (a space, `%`, `\`, `?`, `#`, a
    // non-ASCII letter) never equals the start of a parsed path.
    let serialised = Url::parse("https://policy.invalid")
        .and_then(|base| base.join(prefix))
        .is_ok_and(|url| url.path() == prefix && url.query().is_none() && url.fragment().is_none());
    if shape_ok && serialised {
        Ok(())
    } else {
        Err(error(
            key,
            &format!(
                "must start and end with `/`, contain no `//` or `..`, and use only characters a URL path keeps as they are, got `{prefix}`"
            ),
        ))
    }
}

/// The id rules of one provider: an id length of at least 1, and a list-only
/// id written in [`EMBED_ID_ALPHABET`] on a provider whose query takes
/// `list`, since without one it could never be accepted.
fn check_ids(key: &str, provider: &EmbedProvider) -> Result<(), PolicyError> {
    if provider.id_length == Some(0) {
        return Err(error(
            &format!("{key}.id_length"),
            "must be at least 1, or none for any length",
        ));
    }
    if let Some(id) = &provider.list_only_id {
        let in_alphabet = !id.is_empty()
            && id
                .bytes()
                .all(|b| EMBED_ID_ALPHABET.as_bytes().contains(&b));
        let takes_list = provider
            .query
            .parameters()
            .iter()
            .any(|parameter| parameter.value == EmbedQueryValue::Id);
        if !in_alphabet || !takes_list {
            return Err(error(
                &format!("{key}.list_only_id"),
                &format!(
                    "must be one or more characters of [A-Za-z0-9_-], on a provider whose query takes `list`, got `{id}`"
                ),
            ));
        }
    }
    Ok(())
}

fn check_host(key: &str, host: &str) -> Result<(), PolicyError> {
    let is_domain = matches!(Host::parse(host), Ok(Host::Domain(parsed)) if parsed == host);
    if is_domain && !host.ends_with('.') {
        Ok(())
    } else {
        Err(error(
            key,
            &format!("must be a lower-case domain name without a trailing dot, got `{host}`"),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn the_element_list_is_exactly_content_v1() {
        let names: Vec<&str> = ELEMENTS.iter().map(|element| element.name).collect();
        assert_eq!(
            names,
            [
                "p",
                "h1",
                "h2",
                "h3",
                "h4",
                "strong",
                "em",
                "u",
                "s",
                "sub",
                "sup",
                "br",
                "hr",
                "blockquote",
                "li",
                "tr",
                "tbody",
                "span",
                "ul",
                "ol",
                "a",
                "img",
                "table",
                "td",
                "th",
                "iframe",
            ]
        );
    }

    #[test]
    fn the_attribute_order_is_the_canonical_one() {
        let order = |name: &str| -> Vec<&str> {
            element_rule(name)
                .unwrap()
                .attributes
                .iter()
                .map(|a| a.name)
                .collect()
        };
        assert_eq!(
            order("p"),
            ["style", "data-youtube-video", "data-padlet-embed"]
        );
        assert_eq!(order("ol"), ["start", "type"]);
        assert_eq!(order("a"), ["href", "target", "rel"]);
        assert_eq!(order("img"), ["src", "alt", "width", "height", "style"]);
        assert_eq!(order("td"), ["colspan", "rowspan", "style"]);
        assert_eq!(
            order("iframe"),
            [
                "src",
                "width",
                "height",
                "title",
                "style",
                "allow",
                "allowfullscreen",
                "referrerpolicy"
            ]
        );
        for name in [
            "strong",
            "em",
            "u",
            "s",
            "sub",
            "sup",
            "br",
            "hr",
            "blockquote",
            "li",
            "tr",
        ] {
            assert!(order(name).is_empty(), "{name}");
        }
        for name in ["h1", "h4", "tbody", "span", "ul", "table"] {
            assert_eq!(order(name), ["style"], "{name}");
        }
    }

    #[test]
    fn the_tables_keep_their_invariants() {
        for element in ELEMENTS {
            assert!(
                !FORBIDDEN_TAGS.contains(&element.name),
                "{} is forbidden",
                element.name
            );
            // ammonia panics when a tag is both kept and removed with content.
            assert!(
                !REMOVED_WITH_CONTENT.contains(&element.name),
                "{}",
                element.name
            );
            for (index, attribute) in element.attributes.iter().enumerate() {
                assert_eq!(
                    element.attribute(attribute.name),
                    Some(attribute),
                    "duplicate"
                );
                // ammonia decides by name which attributes are URLs.
                let named_as_url = matches!(attribute.name, "href" | "src");
                assert_eq!(attribute.rule.is_url(), named_as_url, "{}", attribute.name);
                if attribute.rule == ValueRule::LinkRel {
                    // `link_rel` pushes `rel` after everything else.
                    assert_eq!((element.name, index + 1), ("a", element.attributes.len()));
                }
            }
        }
        assert_eq!(element_rule("div"), None);
        assert_eq!(element_rule("P"), None, "the parser lower-cases tag names");
    }

    #[test]
    fn each_embed_query_lists_its_parameters_in_order() {
        assert_eq!(EmbedQuery::None.parameters(), []);
        let parameters: Vec<(&str, EmbedQueryValue)> = EmbedQuery::StartAndList
            .parameters()
            .iter()
            .map(|parameter| (parameter.name, parameter.value))
            .collect();
        assert_eq!(
            parameters,
            [
                ("start", EmbedQueryValue::Digits),
                ("list", EmbedQueryValue::Id)
            ]
        );
    }

    #[test]
    fn the_embed_constants_are_the_editor_md_values() {
        // editor.md §3.6: `https` only, ids of `[A-Za-z0-9_-]`.
        assert_eq!(EMBED_SCHEME, "https");
        let expected: String = ('A'..='Z')
            .chain('a'..='z')
            .chain('0'..='9')
            .chain(['_', '-'])
            .collect();
        assert_eq!(EMBED_ID_ALPHABET, expected);
        assert_eq!(IFRAME_FULL_WIDTH, "100%");
    }

    #[test]
    fn the_youtube_id_rules_are_the_adr_0043_values() {
        // ADR 0043 §3: exactly 11 characters (D132), and `videoseries` only
        // with `list` (D129); Padlet keys keep any length.
        assert_eq!(YOUTUBE_VIDEO_ID_LENGTH, 11);
        assert_eq!(YOUTUBE_LIST_ONLY_ID, "videoseries");
        let policy = SanitizePolicy::content_v1();
        let [youtube, padlet] = &policy.embed_providers[..] else {
            panic!("two providers");
        };
        assert_eq!(
            youtube.hosts,
            ["www.youtube.com", "www.youtube-nocookie.com"]
        );
        assert_eq!(youtube.id_length, Some(11));
        assert_eq!(youtube.list_only_id.as_deref(), Some("videoseries"));
        assert_eq!(youtube.query, EmbedQuery::StartAndList);
        assert_eq!(padlet.hosts, ["padlet.com"]);
        assert_eq!(padlet.id_length, None);
        assert_eq!(padlet.list_only_id, None);
        assert_eq!(padlet.query, EmbedQuery::None);
    }

    #[test]
    fn validate_refuses_id_rules_that_could_never_match() {
        let check = |change: fn(&mut SanitizePolicy)| {
            let mut policy = SanitizePolicy::content_v1();
            change(&mut policy);
            policy.validate().map_err(|error| error.to_string())
        };
        assert_eq!(
            check(|p| p.embed_providers[0].id_length = Some(0)),
            Err(
                "rich-text policy `embed_providers[0].id_length`: must be at least 1, or none \
                 for any length"
                    .to_owned()
            )
        );
        assert_eq!(check(|p| p.embed_providers[0].id_length = None), Ok(()));
        assert_eq!(check(|p| p.embed_providers[1].id_length = Some(16)), Ok(()));
        for (change, id) in [
            (
                (|p: &mut SanitizePolicy| p.embed_providers[0].list_only_id = Some(String::new()))
                    as fn(&mut SanitizePolicy),
                "",
            ),
            (
                |p| p.embed_providers[0].list_only_id = Some("video series".into()),
                "video series",
            ),
            (
                // Padlet's query takes no `list`.
                |p| p.embed_providers[1].list_only_id = Some("videoseries".into()),
                "videoseries",
            ),
        ] {
            let error = check(change).unwrap_err();
            assert!(error.contains("`embed_providers["), "{error}");
            assert!(error.contains(".list_only_id`"), "{error}");
            assert!(error.ends_with(&format!("got `{id}`")), "{error}");
        }
    }

    #[test]
    fn content_v1_is_valid() {
        assert_eq!(SanitizePolicy::content_v1().validate(), Ok(()));
    }

    #[test]
    fn validate_names_the_bad_key() {
        let check = |change: fn(&mut SanitizePolicy)| {
            let mut policy = SanitizePolicy::content_v1();
            change(&mut policy);
            policy.validate().unwrap_err().key
        };
        assert_eq!(
            check(|p| p.image_path_prefix = "storage/".into()),
            "image_path_prefix"
        );
        assert_eq!(
            check(|p| p.image_path_prefix = "/storage".into()),
            "image_path_prefix"
        );
        assert_eq!(
            check(|p| p.image_path_prefix = "/a//b/".into()),
            "image_path_prefix"
        );
        assert_eq!(
            check(|p| p.image_path_prefix = "/a/../b/".into()),
            "image_path_prefix"
        );
        assert_eq!(
            check(|p| p.image_path_prefix = "/a b/".into()),
            "image_path_prefix"
        );
        assert_eq!(
            check(|p| p.image_path_prefix = "/képek/".into()),
            "image_path_prefix"
        );
        assert_eq!(
            check(|p| p.own_hosts[1] = "Example.org".into()),
            "own_hosts[1]"
        );
        assert_eq!(
            check(|p| p.own_hosts[0] = "127.0.0.1".into()),
            "own_hosts[0]"
        );
        assert_eq!(
            check(|p| p.own_hosts[0] = "example.0x".into()),
            "own_hosts[0]"
        );
        assert_eq!(check(|p| p.own_hosts[0] = String::new()), "own_hosts[0]");
        assert_eq!(
            check(|p| p.own_hosts[0] = "example.org.".into()),
            "own_hosts[0]"
        );
        assert_eq!(
            check(|p| p.own_hosts[0] = "exa mple.org".into()),
            "own_hosts[0]"
        );
        assert_eq!(
            check(|p| p.embed_providers[1].path_prefix = "/embed".into()),
            "embed_providers[1].path_prefix"
        );
        assert_eq!(
            check(|p| p.embed_providers[0].hosts[1] = "WWW.youtube.com".into()),
            "embed_providers[0].hosts[1]"
        );
        assert_eq!(
            check(|p| p.embed_providers[1].hosts.clear()),
            "embed_providers[1].hosts"
        );
        assert_eq!(check(|p| p.max_input_bytes = 1023), "max_input_bytes");
        assert_eq!(
            check(|p| p.max_input_bytes = 16 * 1024 * 1024 + 1),
            "max_input_bytes"
        );
        assert_eq!(check(|p| p.max_nesting_depth = 31), "max_nesting_depth");
        assert_eq!(check(|p| p.max_nesting_depth = 1025), "max_nesting_depth");
        assert_eq!(check(|p| p.max_nesting_depth = 0), "max_nesting_depth");
        assert_eq!(
            check(|p| p.max_output_bytes = p.max_input_bytes - 1),
            "max_output_bytes"
        );
        assert_eq!(
            check(|p| p.max_output_bytes = 64 * 1024 * 1024 + 1),
            "max_output_bytes"
        );
    }

    #[test]
    fn the_limits_default_to_the_maintainer_answers() {
        // research: DECISIONS R11: depth 256, output 8 MiB.
        let policy = SanitizePolicy::content_v1();
        assert_eq!(policy.max_nesting_depth, 256);
        assert_eq!(policy.max_output_bytes, 8 * 1024 * 1024);
        assert_eq!(policy.max_input_bytes, 2 * 1024 * 1024);
        // The output bound may equal the input bound, the smallest value
        // that never refuses an unchanged canonical body.
        let tight = SanitizePolicy {
            max_output_bytes: policy.max_input_bytes,
            ..policy
        };
        assert_eq!(tight.validate(), Ok(()));
    }

    #[test]
    fn the_limit_messages_say_what_to_fix() {
        let depth = SanitizePolicy {
            max_nesting_depth: 2048,
            ..SanitizePolicy::content_v1()
        };
        assert_eq!(
            depth.validate().unwrap_err().to_string(),
            "rich-text policy `max_nesting_depth`: must be from 32 to 1024 levels, got 2048"
        );
        let output = SanitizePolicy {
            max_output_bytes: 1024,
            ..SanitizePolicy::content_v1()
        };
        assert_eq!(
            output.validate().unwrap_err().to_string(),
            "rich-text policy `max_output_bytes`: must be from max_input_bytes (2097152) to \
             67108864 bytes, got 1024"
        );
    }

    #[test]
    fn the_message_says_what_to_fix() {
        let mut policy = SanitizePolicy::content_v1();
        policy.own_hosts[2] = "Backend3.example".into();
        assert_eq!(
            policy.validate().unwrap_err().to_string(),
            "rich-text policy `own_hosts[2]`: must be a lower-case domain name without a \
             trailing dot, got `Backend3.example`"
        );
    }

    proptest! {
        #[test]
        fn the_byte_limit_is_valid_exactly_inside_its_range(limit in 0usize..20 * 1024 * 1024) {
            // The output bound follows the input bound, so it cannot be the
            // key that fails.
            let policy = SanitizePolicy { max_input_bytes: limit, max_output_bytes: limit.max(1024), ..SanitizePolicy::content_v1() };
            prop_assert_eq!(policy.validate().is_ok(), MAX_INPUT_BYTES_RANGE.contains(&limit));
        }

        #[test]
        fn the_depth_limit_is_valid_exactly_inside_its_range(limit in 0usize..4096) {
            let policy = SanitizePolicy { max_nesting_depth: limit, ..SanitizePolicy::content_v1() };
            prop_assert_eq!(policy.validate().is_ok(), MAX_NESTING_DEPTH_RANGE.contains(&limit));
        }

        #[test]
        fn the_output_limit_is_valid_from_the_input_limit_to_the_ceiling(
            input in MAX_INPUT_BYTES_RANGE,
            output in 0usize..=2 * MAX_OUTPUT_BYTES_CEILING,
        ) {
            let policy = SanitizePolicy { max_input_bytes: input, max_output_bytes: output, ..SanitizePolicy::content_v1() };
            let valid = input <= output && output <= MAX_OUTPUT_BYTES_CEILING;
            prop_assert_eq!(policy.validate().is_ok(), valid);
            if !valid {
                prop_assert_eq!(policy.validate().unwrap_err().key, "max_output_bytes");
            }
        }

        #[test]
        fn an_id_length_is_valid_exactly_when_it_is_positive(length in proptest::option::of(0usize..64)) {
            let mut policy = SanitizePolicy::content_v1();
            policy.embed_providers[0].id_length = length;
            prop_assert_eq!(policy.validate().is_ok(), length != Some(0));
        }

        #[test]
        fn a_list_only_id_is_valid_exactly_in_the_id_alphabet(id in "[ -~]{0,12}") {
            let mut youtube = SanitizePolicy::content_v1();
            youtube.embed_providers[0].list_only_id = Some(id.clone());
            let in_alphabet = !id.is_empty() && id.bytes().all(|b| EMBED_ID_ALPHABET.as_bytes().contains(&b));
            prop_assert_eq!(youtube.validate().is_ok(), in_alphabet);
            let mut padlet = SanitizePolicy::content_v1();
            padlet.embed_providers[1].list_only_id = Some(id);
            prop_assert!(padlet.validate().is_err(), "Padlet's query takes no list");
        }

        #[test]
        fn lower_case_domains_are_valid_hosts(labels in prop::collection::vec("[a-z][a-z0-9]{0,9}", 1..4)) {
            // Labels start with a letter: a last label that looks like a
            // number (`123`, `0x`) makes the host an IPv4 address, and no
            // hyphen, which could form an invalid `xn--` label.
            let host = labels.join(".");
            let policy = SanitizePolicy { own_hosts: vec![host.clone()], ..SanitizePolicy::content_v1() };
            prop_assert!(policy.validate().is_ok(), "{}", host);
            let upper = SanitizePolicy { own_hosts: vec![format!("X{host}")], ..SanitizePolicy::content_v1() };
            prop_assert!(upper.validate().is_err());
        }

        #[test]
        fn prefixes_of_plain_segments_are_valid(segments in prop::collection::vec("[a-z0-9_-]{1,8}", 0..4)) {
            let prefix = if segments.is_empty() { "/".to_owned() } else { format!("/{}/", segments.join("/")) };
            let policy = SanitizePolicy { image_path_prefix: prefix.clone(), ..SanitizePolicy::content_v1() };
            prop_assert_eq!(policy.validate(), Ok(()));
            let open = SanitizePolicy { image_path_prefix: prefix.trim_end_matches('/').to_owned() + "x", ..SanitizePolicy::content_v1() };
            prop_assert!(open.validate().is_err());
        }

        #[test]
        fn element_rule_finds_only_content_v1_tags(name in "[a-z0-9:-]{1,12}") {
            let found = element_rule(&name);
            prop_assert_eq!(found.is_some(), ELEMENTS.iter().any(|e| e.name == name));
            if let Some(rule) = found {
                prop_assert_eq!(rule.name, name.as_str());
            }
        }

        #[test]
        fn attribute_finds_only_listed_attributes(name in "[a-z-]{1,20}") {
            for element in ELEMENTS {
                let found = element.attribute(&name);
                prop_assert_eq!(found.is_some(), element.attributes.iter().any(|a| a.name == name));
            }
        }
    }
}
