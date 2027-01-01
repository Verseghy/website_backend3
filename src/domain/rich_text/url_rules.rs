//! The URL rules of content-v1 (editor.md §3.6): which `href` and `src`
//! values the sanitiser keeps, and in which spelling.
//!
//! Every check parses with the `url` crate, which implements the WHATWG URL
//! standard the browsers use, so `java\tscript:`, `/\host` and similar
//! spellings are seen the way a browser sees them. Relative URLs are
//! resolved against [`SAME_ORIGIN_BASE`], a reserved host that stands for
//! "the page's own origin".
//!
//! An `http` or `https` address without the two slashes after its scheme
//! (`https:/x`, `https:x`) has two readings. On a page of the same scheme a
//! browser resolves it against the page, as if the scheme were not there; on
//! any other page its first name is a host (the URL standard, "special
//! relative or authority state"). [`Url::parse`] knows no page and gives the
//! second reading. [`link_href`], which keeps the text as it was written,
//! judges both. [`image_src`] and [`embed_src`] need only the second: they
//! admit an address with a scheme only on a host of their lists, and what
//! they write means the same on every page, [`image_src`] a root-relative
//! path and [`embed_src`] a full `https` address. [`scheme_admitted`] and
//! [`is_relative`] ask only for the scheme, which is the same in both.
//!
//! ammonia's order matters for safety (editor.md §3.6, §7.4): it checks the
//! scheme of a URL attribute first ([`scheme_admitted`]), then runs the
//! attribute filter, and finally applies [`same_origin_relative`] to filter
//! output that is relative; filter output is never checked against the
//! scheme list again. The rules are safe under that order because
//! [`image_src`] returns a root-relative path, [`embed_src`] an `https` URL,
//! and [`link_href`] its input unchanged.

use std::borrow::Cow;
use std::sync::LazyLock;

use percent_encoding::percent_decode_str;
use url::{ParseError, Url};

use super::policy::{
    EMBED_ID_ALPHABET, EMBED_SCHEME, EmbedQuery, FORBIDDEN_STORAGE_LINK_EXTENSIONS,
    IMAGE_EXTENSIONS, STORAGE_PATH_PREFIX, SanitizePolicy, URL_SCHEMES,
};

/// The base that relative URLs are resolved against. `.invalid` is reserved
/// (RFC 2606), so it can never be a real origin a URL points to.
pub const SAME_ORIGIN_BASE: &str = "https://same-origin.invalid/";

static BASE: LazyLock<Url> =
    LazyLock::new(|| Url::parse(SAME_ORIGIN_BASE).expect("the same-origin base is a valid URL"));

/// The page that a link stands on, as a browser may have opened it: with
/// `https`, which is [`SAME_ORIGIN_BASE`], or with `http`.
static PAGES: LazyLock<[Url; 2]> = LazyLock::new(|| {
    let http = SAME_ORIGIN_BASE.replacen("https:", "http:", 1);
    [
        BASE.clone(),
        Url::parse(&http).expect("the same-origin base is a valid URL over http"),
    ]
});

/// Whether `value` is a relative URL: one that has no scheme, as ammonia
/// decides it.
///
/// - `value`: an attribute value after HTML character references are decoded.
#[must_use]
pub fn is_relative(value: &str) -> bool {
    matches!(Url::parse(value), Err(ParseError::RelativeUrlWithoutBase))
}

/// The scheme check that ammonia 4.2.9 makes at its allow-list step
/// (ammonia@4.2.9:src/lib.rs, `clean_child`): an absolute URL must use one of
/// [`URL_SCHEMES`], a relative URL passes on to the later rules, and a value
/// that does not parse at all is dropped. ammonia checks each candidate of a
/// `srcset` and each address of a `ping` on its own, but only once the
/// allow-list admitted the attribute, and content-v1 admits neither anywhere.
///
/// - `value`: the attribute value.
#[must_use]
pub fn scheme_admitted(value: &str) -> bool {
    match Url::parse(value) {
        Ok(url) => URL_SCHEMES.contains(&url.scheme()),
        Err(ParseError::RelativeUrlWithoutBase) => true,
        Err(_) => false,
    }
}

/// ammonia's relative-URL rule (`UrlRelative::Custom`): keeps a relative URL
/// unchanged when it resolves to the page's own origin, and drops it
/// otherwise.
///
/// The `url` crate calls `//host`, `/\host` and their tab- or
/// newline-obfuscated forms relative, though a browser loads them from
/// `host`. They are refused by their shape, whatever the host: resolving
/// them would keep `//same-origin.invalid/x`, which names the base itself.
/// `#fragment`, `?query` and path-relative links stay on the page's origin
/// and are kept. An absolute URL is not relative and returns `None`; ammonia
/// never passes one.
///
/// - `value`: the filtered attribute value.
#[must_use]
pub fn same_origin_relative(value: &str) -> Option<Cow<'_, str>> {
    if !is_relative(value) || leading_slashes(value) > 1 {
        return None;
    }
    let resolved = BASE.join(value).ok()?;
    (resolved.origin() == BASE.origin()).then_some(Cow::Borrowed(value))
}

/// The `img[src]` rule: the root-relative path of an uploaded image, or
/// `None` when the value is not one.
///
/// Accepted: a path-absolute URL, or an `http` or `https` URL on one of the
/// policy's own hosts (rewritten to its path), whose path starts with the
/// image prefix and whose last segment ends in one of [`IMAGE_EXTENSIONS`],
/// with no query and no fragment. The result is the `url` crate's
/// serialisation of the path, with dot segments resolved.
///
/// The prefix and the extension are compared with that serialisation, as
/// editor.md §3.6 says, so a percent-encoded spelling of either
/// (`/%73torage/`, `a%2Ejpg`) does not match, and one file has one spelling.
/// Characters are otherwise not restricted beyond what the `url` crate
/// serialises, because legacy image paths contain `(` and `)`, with one
/// exception ([`decoded_segments_are_plain`]): the path is refused when a
/// segment, once percent-decoded, is `.` or `..`, holds a `/`, a `\` or a
/// NUL, or is not UTF-8. A static server or a renderer that decodes the
/// path would otherwise reach a file outside the image prefix, or a
/// different file than the one the path names (research: DECISIONS R11).
///
/// - `policy`: supplies the own hosts and the image prefix.
/// - `value`: the attribute value.
#[must_use]
pub fn image_src(policy: &SanitizePolicy, value: &str) -> Option<String> {
    let url = match Url::parse(value) {
        Ok(url) => {
            let plain =
                url.port().is_none() && url.username().is_empty() && url.password().is_none();
            (matches!(url.scheme(), "http" | "https") && is_own_host(policy, &url) && plain)
                .then_some(url)?
        }
        // Path-relative values are refused: they resolve against the page's
        // own path, which the sanitiser cannot know.
        Err(ParseError::RelativeUrlWithoutBase) if leading_slashes(value) == 1 => BASE
            .join(value)
            .ok()
            .filter(|url| url.origin() == BASE.origin())?,
        Err(_) => return None,
    };
    if url.query().is_some() || url.fragment().is_some() {
        return None;
    }
    let path = url.path();
    // An absolute URL such as `https://own//evil.example/x.jpg` has a path
    // that a browser reads as scheme-relative once it stands alone; refusing
    // it keeps the result root-relative even under a policy prefix of `/`.
    (path.starts_with(policy.image_path_prefix.as_str())
        && !path.starts_with("//")
        && ends_with_extension(path, IMAGE_EXTENSIONS)
        && decoded_segments_are_plain(path))
    .then(|| path.to_owned())
}

/// Whether every `/`-separated segment of the serialised `path`, once
/// percent-decoded, is valid UTF-8, is neither `.` nor `..`, and holds no
/// `/`, `\` or NUL.
///
/// The `url` crate already resolves the dot segments it recognises,
/// including `%2e` spellings, so what this refuses is what only appears
/// after decoding: an encoded separator (`a%2F..%2Fb`, `a%5Cb`), a NUL
/// (`a.svg%00.jpg`), or bytes that are not UTF-8 (`%FF`). Each segment is
/// decoded on its own, so a `/` in a decoded segment can only come from an
/// encoded one. A literal `\` never survives the parser in an `http` path,
/// so a decoded one was encoded too.
///
/// - `path`: a path as [`Url::path`] serialises it.
#[must_use]
pub fn decoded_segments_are_plain(path: &str) -> bool {
    path.split('/').all(|segment| {
        percent_decode_str(segment)
            .decode_utf8()
            .is_ok_and(|decoded| {
                !matches!(&*decoded, "." | "..") && !decoded.contains(['/', '\\', '\0'])
            })
    })
}

/// The `iframe[src]` rule: the canonical spelling of an embed URL, or `None`
/// when the value is not one.
///
/// Accepted: an `https` URL with no user info, port or fragment, whose host
/// is exactly one of a provider's hosts, whose path is the provider's prefix
/// followed by an id, and whose query follows the provider's [`EmbedQuery`].
/// The id is one or more characters of `[A-Za-z0-9_-]`, exactly
/// [`EmbedProvider::id_length`] of them when the provider sets a length
/// (11 for a `YouTube` video), or the provider's
/// [`EmbedProvider::list_only_id`] (`videoseries`), which is accepted only
/// when the query carries `list` (editor.md §3.6; ADR 0043 §3, items D129
/// and D132). Any other parameter, `listType` included, is refused, because
/// the editor maps the one `listType` form it keeps. The result is the `url`
/// crate's serialisation, so an upper-case host comes back lower-case.
///
/// - `policy`: supplies the embed providers.
/// - `value`: the attribute value.
#[must_use]
pub fn embed_src(policy: &SanitizePolicy, value: &str) -> Option<String> {
    let url = Url::parse(value).ok()?;
    let plain = url.scheme() == EMBED_SCHEME
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.fragment().is_none();
    let host = url.host_str().filter(|_| plain)?;
    let provider = policy
        .embed_providers
        .iter()
        .find(|p| p.hosts.iter().any(|h| h == host))?;
    let id = url.path().strip_prefix(provider.path_prefix.as_str())?;
    let has_list = match (provider.query, url.query()) {
        (_, None) => false,
        (EmbedQuery::None, Some(_)) => return None,
        (EmbedQuery::StartAndList, Some(query)) => start_and_list(query)?,
    };
    let id_ok = if provider.list_only_id.as_deref() == Some(id) {
        has_list
    } else {
        is_embed_id(id) && provider.id_length.is_none_or(|length| id.len() == length)
    };
    id_ok.then(|| url.as_str().to_owned())
}

/// The `a[href]` rule beyond the scheme list and [`same_origin_relative`]:
/// the value unchanged, or `None` for a link to a file under `/storage/` on
/// an own host (a relative link counts as one) whose last segment ends in one
/// of [`FORBIDDEN_STORAGE_LINK_EXTENSIONS`].
///
/// The value is resolved as a browser resolves it, against the page that
/// holds it, once for a page opened with `https` and once with `http`. An
/// address without the two slashes after its scheme is one on the page or
/// one on another host, depending on the page's scheme (the module
/// documentation), and is refused when either is such a link. One that leads
/// to no such file on either page is kept as it was written, `https:/hirek/12`
/// too: from a page opened with `https`, it leads to `/hirek/12`.
///
/// A relative link is resolved as from a page at the root, the position from
/// which the most relative forms reach `/storage/`; `https:storage/x` counts
/// as `storage/x` does. The rule is about the file the link reaches, so the
/// path is compared the way a static server maps it to a file:
/// percent-decoded, with its dot segments resolved and repeated slashes merged
/// after decoding (nginx normalises the decoded URI), and lower-cased.
/// `/%73torage/x.svg`, `/x/..%2Fstorage/x.svg` and `/STORAGE/x.SVG` are
/// refused with `/storage/x.svg`. The maintainer confirmed this reading of
/// editor.md §3.6's "resolves to" as built (item D87, research: DECISIONS
/// R15).
///
/// - `policy`: supplies the own hosts.
/// - `value`: the attribute value.
#[must_use]
pub fn link_href<'a>(policy: &SanitizePolicy, value: &'a str) -> Option<Cow<'a, str>> {
    let forbidden = PAGES.iter().any(|page| {
        page.join(value).is_ok_and(|url| {
            let own = url.origin() == page.origin()
                || matches!(url.scheme(), "http" | "https") && is_own_host(policy, &url);
            own && is_forbidden_storage_file(url.path())
        })
    });
    (!forbidden).then_some(Cow::Borrowed(value))
}

/// Whether a static server that is asked for `path` serves a file under
/// `/storage/` that no link may lead to ([`link_href`]).
///
/// - `path`: a path as [`Url::path`] serialises it.
fn is_forbidden_storage_file(path: &str) -> bool {
    let decoded = percent_decode_str(path).decode_utf8_lossy().to_lowercase();
    let served = served_path(&decoded);
    served.starts_with(STORAGE_PATH_PREFIX)
        && ends_with_extension(&served, FORBIDDEN_STORAGE_LINK_EXTENSIONS)
}

/// The file path a static server serves for the decoded, `/`-led `path`:
/// `.` and `..` segments resolved and empty segments merged. A trailing
/// slash is kept, because it names a directory rather than a file.
fn served_path(path: &str) -> String {
    let mut segments: Vec<&str> = Vec::new();
    let mut parts = path.split('/').skip(1).peekable();
    while let Some(segment) = parts.next() {
        let last = parts.peek().is_none();
        match segment {
            "." => {}
            ".." => {
                segments.pop();
            }
            "" if !last => {}
            _ => segments.push(segment),
        }
        if last && matches!(segment, "." | "..") {
            segments.push("");
        }
    }
    format!("/{}", segments.join("/"))
}

/// Whether the URL's host is one of the policy's own hosts. A trailing dot
/// names the same host to DNS, so it is ignored.
fn is_own_host(policy: &SanitizePolicy, url: &Url) -> bool {
    url.domain()
        .map(|domain| domain.strip_suffix('.').unwrap_or(domain))
        .is_some_and(|domain| policy.own_hosts.iter().any(|own| own == domain))
}

/// How many of the first two characters of a relative URL are `/` or `\`
/// (which WHATWG parsing treats as `/`), after the parser's own clean-up:
/// leading and trailing C0 controls and spaces are trimmed, tabs and
/// newlines removed. One means path-absolute; two means scheme-relative.
fn leading_slashes(value: &str) -> usize {
    value
        .trim_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .take(2)
        .take_while(|c| matches!(c, '/' | '\\'))
        .count()
}

/// Whether the last `/`-separated segment of `path` ends in `.` and one of
/// `extensions`, ignoring ASCII case.
fn ends_with_extension(path: &str, extensions: &[&str]) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    extensions.iter().any(|extension| {
        name.strip_suffix(extension)
            .is_some_and(|stem| stem.ends_with('.'))
    })
}

fn is_embed_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| EMBED_ID_ALPHABET.as_bytes().contains(&b))
}

/// Reads a query of `start=<digits>`, `list=<id>`, or both in that order:
/// whether it carries `list`, or `None` when it is not such a query.
fn start_and_list(query: &str) -> Option<bool> {
    let start_ok = |param: &str| {
        param
            .strip_prefix("start=")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    };
    let list_ok = |param: &str| param.strip_prefix("list=").is_some_and(is_embed_id);
    match query.split_once('&') {
        None if start_ok(query) => Some(false),
        None => list_ok(query).then_some(true),
        Some((start, list)) => (start_ok(start) && list_ok(list)).then_some(true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::rich_text::policy::{IMAGE_PATH_PREFIX, OWN_HOSTS};
    use proptest::prelude::*;

    fn policy() -> SanitizePolicy {
        SanitizePolicy::content_v1()
    }

    #[test]
    fn scheme_admitted_follows_the_scheme_list() {
        for value in [
            "https://x.example/",
            "http://x",
            "mailto:a@b.example",
            "tel:+3612345",
            "/x",
            "x",
            "#f",
            "",
        ] {
            assert!(scheme_admitted(value), "{value}");
        }
        for value in [
            "javascript:alert(1)",
            "java\tscript:x",
            " javascript:x",
            "data:image/png;base64,AA",
            "vbscript:x",
            "blob:https://x/1",
            "file:///etc/passwd",
            "cid:abc",
            "http://[::1",
            "https://",
        ] {
            assert!(!scheme_admitted(value), "{value}");
        }
    }

    #[test]
    fn is_relative_means_no_scheme() {
        for value in ["/x", "x", "#f", "?q=1", "", "//host/x", "\\x", "%41:x"] {
            assert!(is_relative(value), "{value}");
        }
        for value in [
            "https://x.example/",
            "mailto:a@b.example",
            "javascript:x",
            "data:,x",
            // Unparsable absolute URLs are errors of another kind.
            "http://[::1",
            "https://",
        ] {
            assert!(!is_relative(value), "{value}");
        }
    }

    #[test]
    fn same_origin_relative_rejects_other_hosts() {
        for value in ["/x", "x/y", "../x", "#top", "?q=1", "", "/%2F/evil", ":x"] {
            assert_eq!(
                same_origin_relative(value),
                Some(Cow::Borrowed(value)),
                "{value}"
            );
        }
        for value in [
            "//evil.example/x",
            "/\\evil.example/x",
            "\\\\evil.example",
            "\t//evil.example",
            "/\t/evil.example",
            " //evil.example",
            "\\/evil.example",
            "//same-origin.invalid/x",
            "\\\\same-origin.invalid/x",
            "https://evil.example/",
        ] {
            assert_eq!(same_origin_relative(value), None, "{value:?}");
        }
    }

    #[test]
    fn image_src_accepts_uploads_and_rewrites_own_hosts() {
        let accept = |value: &str, expected: &str| {
            assert_eq!(
                image_src(&policy(), value).as_deref(),
                Some(expected),
                "{value}"
            );
        };
        accept(
            "/storage/uploads/posts/612/kep.jpg",
            "/storage/uploads/posts/612/kep.jpg",
        );
        for extension in ["jpg", "JPEG", "png", "gif", "WebP"] {
            let path = format!("/storage/uploads/a.{extension}");
            accept(&path, &path);
        }
        for host in OWN_HOSTS {
            accept(
                &format!("https://{host}/storage/uploads/a.png"),
                "/storage/uploads/a.png",
            );
            accept(
                &format!("http://{host}/storage/uploads/a.png"),
                "/storage/uploads/a.png",
            );
        }
        accept(
            "https://verseghy-gimnazium.net./storage/uploads/a.png",
            "/storage/uploads/a.png",
        );
        accept(
            "https://verseghy-gimnazium.net:443/storage/uploads/a.png",
            "/storage/uploads/a.png",
        );
        accept(
            "/storage/uploads/kép (1).jpg",
            "/storage/uploads/k%C3%A9p%20(1).jpg",
        );
        accept("/storage/uploads/a/../b.gif", "/storage/uploads/b.gif");
        accept("\\storage\\uploads\\c.jpg", "/storage/uploads/c.jpg");
        accept(" /storage/uploads/d.jpg ", "/storage/uploads/d.jpg");
        // Characters the `url` crate serialises as they are, or encodes as
        // UTF-8, are not restricted.
        accept(
            "/storage/uploads/a+b,c;d=e~f!g$h'i*j@k.png",
            "/storage/uploads/a+b,c;d=e~f!g$h'i*j@k.png",
        );
        accept(
            "/storage/uploads/%C3%A1rv%C3%ADz.jpg",
            "/storage/uploads/%C3%A1rv%C3%ADz.jpg",
        );
        accept(
            "/storage/uploads/a%2520b.jpg",
            "/storage/uploads/a%2520b.jpg",
        );
    }

    #[test]
    fn image_src_refuses_what_only_decoding_reveals() {
        // research: DECISIONS R11 (1), editor.md §3.6.
        for value in [
            // An encoded `/` or `\`, also forming a dot segment once decoded.
            "/storage/uploads/a%2Fb.jpg",
            "/storage/uploads/a%2fb.jpg",
            "/storage/uploads/x%2F..%2F..%2Fsecret.jpg",
            "/storage/uploads/a%5Cb.jpg",
            "/storage/uploads/..%5C..%5Cx.jpg",
            // A NUL.
            "/storage/uploads/a.svg%00.jpg",
            "/storage/uploads/%00/a.jpg",
            // Bytes that are not UTF-8.
            "/storage/uploads/%FF.jpg",
            "/storage/uploads/%C3.jpg",
            "/storage/uploads/%ED%A0%80.jpg",
            "https://verseghy-gimnazium.net/storage/uploads/%FE/a.jpg",
        ] {
            assert_eq!(image_src(&policy(), value), None, "{value:?}");
        }
    }

    #[test]
    fn decoded_segments_are_plain_checks_each_segment() {
        for path in [
            "/storage/uploads/a.jpg",
            "/",
            "",
            "/a/%C3%A9/b",
            "/a%20b",
            "/%2525",
            "/a//b",
            "/...",
            "/.a",
        ] {
            assert!(decoded_segments_are_plain(path), "{path}");
        }
        for path in [
            "/%2E",
            "/%2e%2E/x",
            "/a/./b",
            "/a/../b",
            "/a%2Fb",
            "/a%5cb",
            "/a\\b",
            "/a%00",
            "/%80",
            "/%F0%9F%98",
        ] {
            assert!(!decoded_segments_are_plain(path), "{path}");
        }
    }

    #[test]
    fn image_src_stays_root_relative_under_any_prefix() {
        let root = SanitizePolicy {
            image_path_prefix: "/".into(),
            ..policy()
        };
        assert_eq!(image_src(&root, "/x.jpg").as_deref(), Some("/x.jpg"));
        for value in [
            "https://verseghy-gimnazium.net//evil.example/x.jpg",
            "/\\evil.example/x.jpg",
        ] {
            assert_eq!(image_src(&root, value), None, "{value}");
        }
    }

    #[test]
    fn image_src_rejects_everything_else() {
        for value in [
            "data:image/png;base64,iVBORw0KGgo=",
            "blob:https://verseghy-gimnazium.net/1",
            "file:///C:/kep.jpg",
            "cid:image001.png@01D",
            "javascript:alert(1)",
            "https://evil.example/storage/uploads/a.jpg",
            "https://verseghy-gimnazium.net.evil.example/storage/uploads/a.jpg",
            "https://verseghy-gimnazium.net:8443/storage/uploads/a.jpg",
            "https://user@verseghy-gimnazium.net/storage/uploads/a.jpg",
            "ftp://verseghy-gimnazium.net/storage/uploads/a.jpg",
            "//evil.example/storage/uploads/a.jpg",
            "/\\evil.example/storage/uploads/a.jpg",
            "storage/uploads/a.jpg",
            "../storage/uploads/a.jpg",
            "/storage/uploads/a.jpg?x=1",
            "/storage/uploads/a.jpg?",
            "/storage/uploads/a.jpg#f",
            "/storage/a.jpg",
            "/storage/uploadsx/a.jpg",
            "/storage/uploads/a.svg",
            "/storage/uploads/a.jpg.html",
            "/storage/uploads/jpg",
            "/storage/uploads/",
            "/storage/uploads/../../x.jpg",
            "/storage/uploads/%2e%2e/x.jpg",
            "/storage/uploads/a.svg%00.jpg/..",
            // The prefix and the extension are compared as serialised.
            "/%73torage/uploads/a.jpg",
            "/storage/%75ploads/a.jpg",
            "/storage%2Fuploads/a.jpg",
            "/storage/uploads/a%2Ejpg",
            "/storage/uploads/a.%6Apg",
            "https://verseghy-gimnazium.net//storage/uploads/a.jpg",
            "",
        ] {
            assert_eq!(image_src(&policy(), value), None, "{value:?}");
        }
    }

    #[test]
    fn embed_src_accepts_the_providers() {
        let accept = |value: &str, expected: &str| {
            assert_eq!(
                embed_src(&policy(), value).as_deref(),
                Some(expected),
                "{value}"
            );
        };
        for url in [
            "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ",
            "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ?start=30",
            "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ?list=PLa_b-1",
            "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ?start=0&list=PL1",
            "https://www.youtube.com/embed/a-b_C9d-E_f",
            // A whole playlist (ADR 0043, D129).
            "https://www.youtube-nocookie.com/embed/videoseries?list=PLMOZDTW7ZvXM",
            "https://www.youtube.com/embed/videoseries?start=5&list=PL1",
            // Padlet keys keep any length.
            "https://padlet.com/embed/KEY123",
            "https://padlet.com/embed/k",
            "https://padlet.com/embed/bbcgkx6oq8valf3lbbcgkx6oq8valf3l",
        ] {
            accept(url, url);
        }
        accept(
            "https://WWW.YouTube-NoCookie.com/embed/AbCdEfGhIjK",
            "https://www.youtube-nocookie.com/embed/AbCdEfGhIjK",
        );
        accept(
            "https://padlet.com:443/embed/k",
            "https://padlet.com/embed/k",
        );
    }

    #[test]
    fn embed_src_rejects_everything_else() {
        for value in [
            "http://www.youtube-nocookie.com/embed/AbCdEfGhIjK",
            "https://youtube.com/embed/AbCdEfGhIjK",
            "https://m.youtube.com/embed/AbCdEfGhIjK",
            "https://www.youtube.com.evil.example/embed/AbCdEfGhIjK",
            "https://www.youtube.com./embed/AbCdEfGhIjK",
            "https://www.youtube.com@evil.example/embed/AbCdEfGhIjK",
            "https://evil@www.youtube.com/embed/AbCdEfGhIjK",
            "https://www.youtube.com:8443/embed/AbCdEfGhIjK",
            "https://www.youtube.com/embed/",
            "https://www.youtube.com/embed/AbCdEfGhIjK/b",
            "https://www.youtube.com/embed/AbCdEfGh%20jK",
            "https://www.youtube.com/watch?v=AbCdEfGhIjK",
            "https://www.youtube.com/embed/AbCdEfGhIjK?si=abc",
            "https://www.youtube.com/embed/AbCdEfGhIjK?list=a&start=1",
            "https://www.youtube.com/embed/AbCdEfGhIjK?start=",
            "https://www.youtube.com/embed/AbCdEfGhIjK?start=-1",
            "https://www.youtube.com/embed/AbCdEfGhIjK?start=1&list=a&rel=0",
            "https://www.youtube.com/embed/AbCdEfGhIjK?",
            "https://www.youtube.com/embed/AbCdEfGhIjK#t=1",
            // A video id of any other length than 11 (ADR 0043, D132).
            "https://www.youtube.com/embed/x",
            "https://www.youtube.com/embed/abc",
            "https://www.youtube.com/embed/AbCdEfGhIj",
            "https://www.youtube.com/embed/AbCdEfGhIjKl",
            "https://www.youtube-nocookie.com/embed/AbCdEfGhIjKlmnopqrst?list=PL1",
            // `videoseries` only together with `list` (D129).
            "https://www.youtube.com/embed/videoseries",
            "https://www.youtube.com/embed/videoseries?start=5",
            // `listType` is never accepted: the editor maps it.
            "https://www.youtube.com/embed?listType=playlist&list=PLC77007E23FF423C6",
            "https://www.youtube.com/embed/?listType=playlist&list=PL1",
            "https://www.youtube.com/embed/videoseries?listType=playlist&list=PL1",
            "https://www.youtube.com/embed/AbCdEfGhIjK?listType=user_uploads&list=x",
            "https://padlet.com/embed/k?x=1",
            "https://padlet.com/embed/videoseries?list=PL1",
            "https://evil.example/embed/AbCdEfGhIjK",
            "/embed/AbCdEfGhIjK",
            "javascript:alert(1)",
        ] {
            assert_eq!(embed_src(&policy(), value), None, "{value}");
        }
    }

    #[test]
    fn embed_src_follows_the_provider_id_rules() {
        let mut policy = policy();
        policy.embed_providers[0].id_length = None;
        assert!(embed_src(&policy, "https://www.youtube.com/embed/x").is_some());
        policy.embed_providers[0].list_only_id = None;
        assert!(
            embed_src(&policy, "https://www.youtube.com/embed/videoseries").is_some(),
            "without a list-only id, videoseries is an ordinary id"
        );
        policy.embed_providers[1].id_length = Some(3);
        assert!(embed_src(&policy, "https://padlet.com/embed/abc").is_some());
        assert!(embed_src(&policy, "https://padlet.com/embed/abcd").is_none());
        // The list-only id is matched exactly: `Videoseries` is an ordinary
        // 11-character id.
        assert!(
            embed_src(
                &SanitizePolicy::content_v1(),
                "https://www.youtube.com/embed/Videoseries"
            )
            .is_some()
        );
    }

    #[test]
    fn link_href_refuses_documents_under_storage_on_own_hosts() {
        for value in [
            "/storage/x.svg",
            "/storage/uploads/a/b.HTML",
            "storage/x.xml",
            "../storage/x.xsl",
            "/storage/x.svg?download=1",
            "/storage/x%2Esvg",
            "/%73torage/x.svg",
            "/STORAGE/x.SVGZ",
            // Dot segments and slashes that only appear after decoding.
            "/x/..%2Fstorage/x.svg",
            "/a%2F..%2Fstorage%2Fx.svg",
            "/%2Fstorage/x.svg",
            "/storage/uploads/%2e%2e/x.html",
            "https://backend3.microshift.verseghy-gimnazium.net/storage/x.xhtml",
            "http://verseghy-gimnazium.net./storage/x.xht",
            "https://verseghy-gimnazium.net:8443/storage/x.htm",
        ] {
            assert_eq!(link_href(&policy(), value), None, "{value}");
        }
        for value in [
            "/storage/uploads/doc.pdf",
            "/storage/uploads/kep.jpg",
            "/storage/x.svg/",
            "/storage/..%2Fx.svg",
            "https://example.org/storage/x.svg",
            "https://example.org/",
            "mailto:titkarsag@example.org",
            "#top",
            "/hirek/12",
        ] {
            assert_eq!(
                link_href(&policy(), value),
                Some(Cow::Borrowed(value)),
                "{value}"
            );
        }
    }

    #[test]
    fn link_href_resolves_an_address_without_two_slashes_against_the_page() {
        // editor.md §3.6: such an address names no host on a page of its own
        // scheme, so the rule for links into /storage/ sees the page's path.
        for value in [
            "https:/storage/x.svg",
            "http:/storage/x.svg",
            // Path-relative, resolved as `storage/x.svg` is.
            "https:storage/x.svg",
            "http:storage/x.svg",
            "https:../storage/x.xml",
            // What the parser cleans up first.
            "HTTPS:/storage/x.svg",
            "https:\\storage\\x.svg",
            " https:/storage/x.svg\n",
            "ht\ttps:/storage/x.svg",
            "https:\r\n/storage/x.svg",
            "https:/\tstorage/x.svg",
            // The path is read as every other one.
            "https:/%73torage/x.SVG",
            "https:/x/..%2Fstorage/x.html",
            "https:/storage/x.svg?download=1#top",
            // On a page of the other scheme the first name is a host.
            "https:/verseghy-gimnazium.net/storage/x.svg",
            "http:verseghy-gimnazium.net/storage/x.svg",
        ] {
            assert_eq!(link_href(&policy(), value), None, "{value:?}");
        }
        for value in [
            "https:/hirek/12",
            "https:hirek/12",
            "http:/hirek/12",
            "https:/storage/uploads/doc.pdf",
            "https:/storage/x.svg/",
            "https:/example.org/storage/x.svg",
            // Two slashes, however they are written, name a host.
            "https://storage/x.svg",
            "http://storage/x.svg",
            "https:\\\\storage/x.svg",
            "https:/\\storage/x.svg",
            "https:/\t/storage/x.svg",
            "https:///storage/x.svg",
        ] {
            assert_eq!(
                link_href(&policy(), value),
                Some(Cow::Borrowed(value)),
                "{value:?}"
            );
        }
    }

    #[test]
    fn the_other_rules_need_no_page_for_an_address_without_two_slashes() {
        // `image_src` and `embed_src` admit such an address only on a host of
        // their lists, and write a root-relative path and a full `https`
        // address, whose meaning the page's scheme does not change.
        assert_eq!(
            image_src(&policy(), "https:/storage/uploads/a.jpg"),
            None,
            "`storage` is no own host"
        );
        for value in [
            "https:verseghy-gimnazium.net/storage/uploads/a.jpg",
            "http:/verseghy-gimnazium.net/storage/uploads/a.jpg",
        ] {
            assert_eq!(
                image_src(&policy(), value).as_deref(),
                Some("/storage/uploads/a.jpg"),
                "{value}"
            );
        }
        assert_eq!(embed_src(&policy(), "https:/embed/AbCdEfGhIjK"), None);
        assert_eq!(
            embed_src(&policy(), "https:/www.youtube.com/embed/AbCdEfGhIjK").as_deref(),
            Some("https://www.youtube.com/embed/AbCdEfGhIjK")
        );
        // It has a scheme, one of the list, which the page does not change;
        // so it is not relative, and the check of relative URLs is not asked.
        for value in ["https:/x", "https:x", "http:\\x"] {
            assert!(scheme_admitted(value), "{value}");
            assert!(!is_relative(value), "{value}");
            assert_eq!(same_origin_relative(value), None, "{value}");
        }
        // Without a name to read as a host it is no address on its own.
        for value in ["https:", "https:/", "https:#top", "http:?q=1", "https:/a b"] {
            assert!(!scheme_admitted(value), "{value}");
        }
    }

    proptest! {
        #[test]
        fn the_rules_never_panic(value in any::<String>()) {
            let _ = (scheme_admitted(&value), same_origin_relative(&value), is_relative(&value));
            let _ = (image_src(&policy(), &value), embed_src(&policy(), &value), link_href(&policy(), &value));
            let _ = decoded_segments_are_plain(&value);
        }

        #[test]
        fn accepted_image_sources_are_fixed_points(value in "(https://verseghy-gimnazium\\.net)?/storage/uploads/[a-zA-Z0-9 ()%._/-]{0,20}\\.(jpg|png|webp|txt)") {
            if let Some(path) = image_src(&policy(), &value) {
                prop_assert!(path.starts_with(IMAGE_PATH_PREFIX));
                prop_assert_eq!(image_src(&policy(), &path), Some(path.clone()));
                prop_assert_eq!(same_origin_relative(&path), Some(Cow::Borrowed(path.as_str())));
            }
        }

        // Whatever is accepted decodes to UTF-8 segments without dot
        // segments, separators or NUL, so a decoding server reaches the file
        // the path names.
        #[test]
        fn accepted_image_sources_decode_to_plain_segments(
            name in "([a-z0-9.]|%[0-9A-F]{2}){1,12}",
            folder in proptest::option::of("([a-z]|%[0-9A-F]{2}){1,6}"),
        ) {
            let folder = folder.map(|f| format!("{f}/")).unwrap_or_default();
            let value = format!("/storage/uploads/{folder}{name}.jpg");
            if let Some(path) = image_src(&policy(), &value) {
                for segment in path.split('/') {
                    let decoded = percent_decode_str(segment).decode_utf8();
                    prop_assert!(decoded.is_ok(), "{}", path);
                    let decoded = decoded.unwrap_or_default();
                    prop_assert!(decoded != "." && decoded != "..", "{}", path);
                    prop_assert!(!decoded.contains(['/', '\\', '\0']), "{}", path);
                }
            }
        }

        #[test]
        fn decoded_segments_are_plain_matches_a_per_segment_decode(path in "(/([a-z.]|%(2[EeFf]|5[Cc]|00|C3|A9|FF|41)){0,4}){0,4}") {
            let expected = path.split('/').all(|segment| {
                let bytes: Vec<u8> = percent_decode_str(segment).collect();
                std::str::from_utf8(&bytes).is_ok_and(|text| text != "." && text != ".." && !text.contains(['/', '\\', '\0']))
            });
            prop_assert_eq!(decoded_segments_are_plain(&path), expected, "{}", path);
        }

        #[test]
        fn image_sources_are_root_relative(value in any::<String>(), root in any::<bool>()) {
            let policy = if root { SanitizePolicy { image_path_prefix: "/".into(), ..policy() } } else { policy() };
            if let Some(path) = image_src(&policy, &value) {
                prop_assert!(path.starts_with('/') && !path.starts_with("//"), "{}", path);
            }
        }

        #[test]
        fn foreign_hosts_never_give_an_image(host in "[a-z]{1,10}\\.example", scheme in "https?|//") {
            let value = if scheme == "//" { format!("//{host}/storage/uploads/a.jpg") } else { format!("{scheme}://{host}/storage/uploads/a.jpg") };
            prop_assert_eq!(image_src(&policy(), &value), None);
        }

        #[test]
        fn accepted_embeds_are_https_fixed_points(id in "[A-Za-z0-9_-]{1,20}", start in proptest::option::of(0u32..100_000), list in proptest::option::of("[A-Za-z0-9_-]{1,12}")) {
            let query = match (start, &list) {
                (None, None) => String::new(),
                (Some(s), None) => format!("?start={s}"),
                (None, Some(l)) => format!("?list={l}"),
                (Some(s), Some(l)) => format!("?start={s}&list={l}"),
            };
            // A YouTube video id is kept exactly when it has 11 characters,
            // and `videoseries` exactly when there is a list (ADR 0043).
            let url = format!("https://www.youtube-nocookie.com/embed/{id}{query}");
            let kept = if id == "videoseries" { list.is_some() } else { id.len() == 11 };
            prop_assert_eq!(embed_src(&policy(), &url), kept.then(|| url.clone()));
            let playlist = format!("https://www.youtube.com/embed/videoseries{query}");
            prop_assert_eq!(embed_src(&policy(), &playlist), list.is_some().then(|| playlist.clone()));
            let padlet = format!("https://padlet.com/embed/{id}{query}");
            prop_assert_eq!(embed_src(&policy(), &padlet).is_some(), query.is_empty());
        }

        #[test]
        fn eleven_character_video_ids_are_kept(id in "[A-Za-z0-9_-]{11}", start in proptest::option::of(0u32..100_000)) {
            let query = start.map_or_else(String::new, |s| format!("?start={s}"));
            for host in ["www.youtube.com", "www.youtube-nocookie.com"] {
                let url = format!("https://{host}/embed/{id}{query}");
                prop_assert_eq!(embed_src(&policy(), &url), Some(url.clone()));
            }
        }

        #[test]
        fn root_relative_links_stay_and_scheme_relative_ones_go(path in "[a-z0-9._~-]{0,20}", host in "[a-z]{1,10}\\.example") {
            let local = format!("/{path}");
            prop_assert_eq!(same_origin_relative(&local), Some(Cow::Borrowed(local.as_str())));
            for value in [format!("//{host}/{path}"), format!("/\\{host}/{path}"), format!("\\\\{host}"), format!("//same-origin.invalid/{path}")] {
                prop_assert_eq!(same_origin_relative(&value), None);
            }
        }

        // However the scheme, the clean-up and the slashes are written: with
        // fewer than two slashes the address is one on the page, with more
        // its first name is a host.
        #[test]
        fn link_href_counts_the_slashes_after_the_scheme(
            scheme in "[ \t]?[hH]\t?[tT][tT]\n?[pP][sS]?\r?:",
            slashes in proptest::collection::vec("[/\\\\]\t?", 0..4),
            name in "[a-z0-9]{1,10}",
            extension in proptest::sample::select(FORBIDDEN_STORAGE_LINK_EXTENSIONS),
        ) {
            let on_the_page = slashes.len() < 2;
            let start = format!("{scheme}{}", slashes.concat());
            let document = format!("{start}storage/{name}.{extension}");
            prop_assert_eq!(link_href(&policy(), &document).is_none(), on_the_page, "{:?}", document);
            let page = format!("{start}hirek/{name}.{extension}");
            prop_assert_eq!(link_href(&policy(), &page), Some(Cow::Borrowed(page.as_str())));
            let own = format!("{start}verseghy-gimnazium.net/storage/{name}.{extension}");
            prop_assert_eq!(link_href(&policy(), &own), None, "{:?}", own);
        }

        #[test]
        fn link_href_returns_its_input_or_refuses(value in any::<String>(), name in "[a-z0-9]{1,10}", extension in proptest::sample::select(FORBIDDEN_STORAGE_LINK_EXTENSIONS)) {
            if let Some(kept) = link_href(&policy(), &value) {
                prop_assert_eq!(kept, Cow::Borrowed(value.as_str()));
            }
            for document in [format!("/storage/{name}.{extension}"), format!("/{name}/..%2Fstorage/{name}.{extension}"), format!("/%2Fstorage%2F{name}.{extension}")] {
                prop_assert_eq!(link_href(&policy(), &document), None, "{}", document);
            }
        }
    }
}
