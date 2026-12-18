//! Classification of `/admin` request paths and their `Cache-Control` policy
//! (ADR 0004 §3).
//!
//! backend3 serves the built admin single-page app under `/admin` with
//! browser-history routing. Every request under that prefix is one of two
//! things: a request for a file of the Vite build (`dist/`), or a client-side
//! route that the app shell (`index.html`) renders in the browser. The server
//! cannot ask the app which routes exist, so the decision is made from the
//! path alone:
//!
//! - **The last path segment contains a dot: a file request.** Client routes
//!   never put a dot in their last segment (ADR 0004 §3); the media library,
//!   for example, passes folder paths as a query parameter. A file request
//!   that matches no file is a `404`, never `index.html`, so a missing
//!   `app-1a2b.js` cannot come back as HTML with a confusing MIME error.
//! - **The first segment is `assets`: a build asset.** Vite writes its hashed
//!   output there, so a hit is cached as immutable for a year. The directory
//!   is reserved for build output: every path under it is a file request,
//!   whether or not its last segment has a dot.
//! - **Everything else: a client route**, answered with `index.html`.
//!
//! The classifier works on the percent-decoded path, as tower-http's
//! `ServeDir` does, so `app%2Ejs` and `app.js` are classified alike. A path
//! with a `..` segment, invalid UTF-8 after decoding, or a NUL byte is
//! rejected outright, before anything touches the file system. So is a file
//! request that names a compressed copy of a build file: the copies are
//! encodings of `app.js`, picked by `Accept-Encoding`, not files of their own
//! (ADR 0055).

use percent_encoding::percent_decode_str;

/// What a request below `/admin` asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AdminRequest {
    /// `/admin` or `/admin/`: the app shell, `dist/index.html`.
    Index,
    /// A client-side route such as `/admin/posts/12/show`: also
    /// `dist/index.html`, because the browser router renders it.
    ClientRoute,
    /// A file under `/admin/assets/`: Vite's content-hashed build output.
    Asset,
    /// Any other file request, such as `/admin/favicon.ico`.
    File,
    /// A path that must never reach the file system: a `..` segment, invalid
    /// UTF-8 after percent-decoding, a NUL byte, or no leading slash; or a
    /// file request for a compressed copy ([`COPY_SUFFIXES`]), with a name
    /// longer than [`MAX_NAME_BYTES`] or a path longer than
    /// [`MAX_PATH_BYTES`].
    Rejected,
}

impl AdminRequest {
    /// Whether the response body is `dist/index.html` rather than a file
    /// looked up from the path.
    #[must_use]
    pub const fn serves_index(self) -> bool {
        matches!(self, Self::Index | Self::ClientRoute)
    }
}

/// The name of the build-output directory inside `dist/` (Vite's default
/// `build.assetsDir`).
pub const ASSETS_DIR: &str = "assets";

/// The suffixes of the compressed copies that the admin build writes beside
/// its text files: `app.js.br` (Brotli) and `app.js.gz` (gzip) for `app.js`.
/// `COPIES` of `admin/scripts/precompress.mjs` lists the same two.
pub const COPY_SUFFIXES: [&str; 2] = [".br", ".gz"];

/// The longest file name that can be looked up, in bytes: Linux allows 255,
/// and the lookup of a compressed copy adds a suffix of [`COPY_SUFFIXES`]. A
/// longer name fails with an error other than "not found", which `ServeDir`
/// answers with `500` instead of `404`.
pub const MAX_NAME_BYTES: usize = 252;

/// The longest decoded path of a file request, in bytes, slashes included.
/// Linux allows 4,095 for the whole path, the directory of the build
/// included, and `ServeDir` answers a longer one with `500` too. No path of
/// the build comes near this bound.
pub const MAX_PATH_BYTES: usize = 1024;

/// Classifies the part of a request path that follows the `/admin` prefix.
///
/// - `rest`: the raw (still percent-encoded) path after `/admin`, for example
///   `""` for `/admin`, `"/"` for `/admin/`, or `"/assets/app-1a2b.js"`. It
///   must be empty or start with `/`; anything else is
///   [`AdminRequest::Rejected`], because the router never produces it.
///
/// Empty segments and `.` segments are ignored, as `ServeDir` ignores them.
#[must_use]
pub fn classify(rest: &str) -> AdminRequest {
    if !(rest.is_empty() || rest.starts_with('/')) {
        return AdminRequest::Rejected;
    }
    let Ok(decoded) = percent_decode_str(rest).decode_utf8() else {
        return AdminRequest::Rejected;
    };
    if decoded.contains('\0') {
        return AdminRequest::Rejected;
    }

    let segments: Vec<&str> = decoded
        .split('/')
        .filter(|segment| !segment.is_empty() && *segment != ".")
        .collect();
    if segments.contains(&"..") {
        return AdminRequest::Rejected;
    }

    let (Some(&first), Some(&last)) = (segments.first(), segments.last()) else {
        return AdminRequest::Index;
    };
    let file = if first == ASSETS_DIR {
        AdminRequest::Asset
    } else if last.contains('.') {
        AdminRequest::File
    } else {
        return AdminRequest::ClientRoute;
    };
    if COPY_SUFFIXES.iter().any(|suffix| last.ends_with(suffix))
        || segments.iter().any(|name| name.len() > MAX_NAME_BYTES)
        || decoded.len() > MAX_PATH_BYTES
    {
        return AdminRequest::Rejected;
    }
    file
}

/// The members of an `Accept-Encoding` value that the file services may
/// choose a compressed copy from: those that the client wants at least as
/// much as `identity`, the plain file.
///
/// - `accept_encoding`: the header's value, for example
///   `br, identity;q=0.5, gzip;q=0.2`. Several header lines must be joined
///   first, because `identity` counts against the members of every line.
///
/// Returns these members, unchanged and in order, here `br`; empty when there
/// are none, which means the plain file. `identity` itself is never among
/// them. Without an `identity` member every other one stays.
///
/// Why `identity` goes: when it is listed and the file is missing, `ServeDir`
/// of tower-http 0.6.11 cuts the extension off the name and looks again, so
/// the missing `app.js.map` would be answered with `app.js` instead of `404`
/// (`open_file_with_fallback`). The members below it go too, because
/// `ServeDir` would otherwise send a copy that the client wants less than the
/// plain file.
#[must_use]
pub fn preferred_to_identity(accept_encoding: &str) -> String {
    let (identity, others): (Vec<_>, Vec<_>) = accept_encoding
        .split(',')
        .map(|member| {
            let (coding, weight) = member.split_once(';').unwrap_or((member, "q=1"));
            (member, coding.trim(), quality(weight))
        })
        .partition(|(_, coding, _)| coding.eq_ignore_ascii_case("identity"));
    let plain = identity
        .into_iter()
        .filter_map(|(_, _, quality)| quality)
        .reduce(f32::max);
    others
        .into_iter()
        // `None` is less than every `Some`: without `identity` all stay, and
        // with it a member whose weight is invalid goes, which `ServeDir`
        // ignores anyway.
        .filter(|(_, _, quality)| *quality >= plain)
        .map(|(member, _, _)| member)
        .collect::<Vec<_>>()
        .join(",")
}

/// Reads the weight of an `Accept-Encoding` member, such as `q=0.5`.
///
/// - `weight`: what follows the member's semicolon.
///
/// Returns `None` when it is not a number from 0 to 1 (RFC 9110 §12.4.2).
fn quality(weight: &str) -> Option<f32> {
    weight
        .trim()
        .strip_prefix(['q', 'Q'])?
        .strip_prefix('=')?
        .parse()
        .ok()
        .filter(|quality| (0.0..=1.0).contains(quality))
}

/// `Cache-Control` of `index.html`, of root files and of client routes: the
/// browser may keep a copy but must revalidate it, so a reload after a
/// deploy fetches the new app shell (ADR 0004 §5).
pub const CACHE_REVALIDATE: &str = "no-cache";
/// `Cache-Control` of a found build asset. Asset names carry a content hash,
/// so a given URL never changes its content.
pub const CACHE_IMMUTABLE: &str = "public, max-age=31536000, immutable";
/// `Cache-Control` of every error response. A `404` must never be cached for
/// long: during a rolling update a newer pod may serve the asset that an
/// older pod did not have (ADR 0004 §3).
pub const CACHE_NO_STORE: &str = "no-store";

/// Whether a status counts as a successful file response for caching: `200`,
/// `206` (a byte range) or `304` (a successful revalidation).
#[must_use]
pub const fn is_cacheable_success(status: u16) -> bool {
    matches!(status, 200 | 206 | 304)
}

/// The `Cache-Control` value for a response to a classified `/admin` request.
///
/// - `request`: the classification of the request path ([`classify`]).
/// - `status`: the HTTP status code of the response that is about to be sent.
///
/// Successful responses get [`CACHE_IMMUTABLE`] for assets and
/// [`CACHE_REVALIDATE`] for everything else. Every other status, and every
/// rejected path, gets [`CACHE_NO_STORE`], so the one-year lifetime is never
/// attached to an error. `405` responses come from the router, not from here,
/// and carry no `Cache-Control` at all.
#[must_use]
pub const fn cache_control(request: AdminRequest, status: u16) -> &'static str {
    if !is_cacheable_success(status) {
        return CACHE_NO_STORE;
    }
    match request {
        AdminRequest::Asset => CACHE_IMMUTABLE,
        AdminRequest::Index | AdminRequest::ClientRoute | AdminRequest::File => CACHE_REVALIDATE,
        AdminRequest::Rejected => CACHE_NO_STORE,
    }
}

/// The `charset` parameter that [`utf8_text_content_type`] adds.
pub const UTF8_CHARSET: &str = "charset=utf-8";

/// The `Content-Type` for a text file of the admin build, with its charset
/// stated.
///
/// - `content_type`: the value the file server derived from the file name,
///   for example `text/plain` for the licence notices file `licenses.txt`
///   (ADR 0038) or `text/javascript` for a chunk.
///
/// Returns the value with `; charset=utf-8` added when it is a `text/*`
/// media type without a `charset` parameter, and `None` when it needs no
/// change: another top-level type (JSON and SVG declare their encoding
/// themselves), a value that already names a charset, or one that is not a
/// media type at all.
///
/// Why: tower-http's `ServeDir` sends the bare type that `mime_guess`
/// knows, and a browser decodes a `text/plain` body without a charset with
/// a locale-dependent default, which need not be UTF-8, so the accented
/// names of the licence notices could be garbled. Every text file of the
/// admin build is UTF-8: Vite writes its output in UTF-8, and the files it
/// copies from `admin/public/` are repository files, which are UTF-8 too.
#[must_use]
pub fn utf8_text_content_type(content_type: &str) -> Option<String> {
    let mut parts = content_type.split(';');
    let essence = parts.next().unwrap_or_default().trim();
    let (top_level, subtype) = essence.split_once('/')?;
    if !top_level.eq_ignore_ascii_case("text")
        || subtype.is_empty()
        || subtype.contains(char::is_whitespace)
    {
        return None;
    }
    let names_charset = parts.any(|parameter| {
        parameter
            .split_once('=')
            .is_some_and(|(name, _)| name.trim().eq_ignore_ascii_case("charset"))
    });
    if names_charset {
        return None;
    }
    Some(format!("{}; {UTF8_CHARSET}", content_type.trim_end()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn text_types_get_the_utf8_charset() {
        for (given, expected) in [
            ("text/plain", "text/plain; charset=utf-8"),
            ("text/markdown", "text/markdown; charset=utf-8"),
            ("text/html", "text/html; charset=utf-8"),
            ("text/css", "text/css; charset=utf-8"),
            ("text/javascript", "text/javascript; charset=utf-8"),
            ("TEXT/Plain", "TEXT/Plain; charset=utf-8"),
            // Other parameters stay as they are.
            (
                "text/plain; format=flowed",
                "text/plain; format=flowed; charset=utf-8",
            ),
            ("text/plain ", "text/plain; charset=utf-8"),
        ] {
            assert_eq!(
                utf8_text_content_type(given).as_deref(),
                Some(expected),
                "{given}"
            );
        }
    }

    #[test]
    fn other_types_and_stated_charsets_are_left_alone() {
        for given in [
            "image/svg+xml",
            "application/json",
            "application/octet-stream",
            "font/woff2",
            "text/plain; charset=utf-8",
            "text/html;charset=UTF-8",
            "text/plain; CHARSET = iso-8859-2",
            "text",
            "text/",
            "text/pl ain",
            "",
            "plain",
        ] {
            assert_eq!(utf8_text_content_type(given), None, "{given}");
        }
    }

    #[test]
    fn index_paths() {
        assert_eq!(classify(""), AdminRequest::Index);
        assert_eq!(classify("/"), AdminRequest::Index);
        assert_eq!(classify("//"), AdminRequest::Index);
        assert_eq!(classify("/./"), AdminRequest::Index);
    }

    #[test]
    fn client_routes() {
        assert_eq!(classify("/posts"), AdminRequest::ClientRoute);
        assert_eq!(classify("/posts/12/show"), AdminRequest::ClientRoute);
        assert_eq!(classify("/posts/12/show/"), AdminRequest::ClientRoute);
        assert_eq!(classify("/media"), AdminRequest::ClientRoute);
        // A dot in an earlier segment does not make a file request.
        assert_eq!(classify("/v1.2/posts"), AdminRequest::ClientRoute);
        // `assets` only counts as the first segment.
        assert_eq!(classify("/posts/assets"), AdminRequest::ClientRoute);
        assert_eq!(classify("/assetsx"), AdminRequest::ClientRoute);
    }

    #[test]
    fn assets_are_always_file_requests() {
        assert_eq!(classify("/assets/index-B7xKq2Lm.js"), AdminRequest::Asset);
        assert_eq!(classify("/assets/missing.css"), AdminRequest::Asset);
        assert_eq!(classify("/assets/fonts/inter.woff2"), AdminRequest::Asset);
        assert_eq!(classify("/assets/"), AdminRequest::Asset);
        assert_eq!(classify("/assets"), AdminRequest::Asset);
        assert_eq!(classify("/assets/no-extension"), AdminRequest::Asset);
        assert_eq!(classify("//assets//app.js"), AdminRequest::Asset);
    }

    #[test]
    fn root_and_nested_files() {
        assert_eq!(classify("/favicon.ico"), AdminRequest::File);
        assert_eq!(classify("/index.html"), AdminRequest::File);
        assert_eq!(classify("/icons/logo.svg"), AdminRequest::File);
        assert_eq!(classify("/posts/12/show.json"), AdminRequest::File);
        // A leading dot is still a dot: never an index.html fallback.
        assert_eq!(classify("/.env"), AdminRequest::File);
        assert_eq!(classify("/trailing."), AdminRequest::File);
    }

    #[test]
    fn percent_encoding_is_decoded_before_classifying() {
        assert_eq!(classify("/app%2Ejs"), AdminRequest::File);
        assert_eq!(classify("/%61ssets/app.js"), AdminRequest::Asset);
        assert_eq!(classify("/posts%2F12"), AdminRequest::ClientRoute);
        assert_eq!(classify("/caf%C3%A9"), AdminRequest::ClientRoute);
    }

    #[test]
    fn traversal_and_garbage_are_rejected() {
        assert_eq!(classify("/.."), AdminRequest::Rejected);
        assert_eq!(classify("/../Cargo.toml"), AdminRequest::Rejected);
        assert_eq!(classify("/assets/../../Cargo.toml"), AdminRequest::Rejected);
        assert_eq!(
            classify("/assets/%2e%2e/%2E%2E/Cargo.toml"),
            AdminRequest::Rejected
        );
        assert_eq!(classify("/..%2f..%2fCargo.toml"), AdminRequest::Rejected);
        assert_eq!(classify("/posts/../.."), AdminRequest::Rejected);
        assert_eq!(classify("/%FF"), AdminRequest::Rejected);
        assert_eq!(classify("/a%00b"), AdminRequest::Rejected);
        assert_eq!(classify("posts"), AdminRequest::Rejected);
        assert_eq!(classify("x/"), AdminRequest::Rejected);
    }

    #[test]
    fn compressed_copies_are_not_files_of_their_own() {
        for copy in [
            "/assets/app.js.br",
            "/assets/app.js.gz",
            "/assets/app.js.gz/",
            "/assets/app.js%2Ebr",
            "/index.html.gz",
            "/licenses.txt.br",
        ] {
            assert_eq!(classify(copy), AdminRequest::Rejected, "{copy}");
        }
        // Only the last segment names the file, and only these suffixes count.
        assert_eq!(classify("/assets/a.br/app.js"), AdminRequest::Asset);
        assert_eq!(classify("/assets/app.gz.js"), AdminRequest::Asset);
        assert_eq!(classify("/assets/br"), AdminRequest::Asset);
        assert_eq!(classify("/a.gz/posts"), AdminRequest::ClientRoute);
    }

    #[test]
    fn a_file_name_leaves_room_for_the_longest_copy_suffix() {
        let longest_suffix = COPY_SUFFIXES.iter().map(|suffix| suffix.len()).max();
        assert_eq!(Some(255 - MAX_NAME_BYTES), longest_suffix);

        let longest = "a".repeat(MAX_NAME_BYTES);
        assert_eq!(classify(&format!("/assets/{longest}")), AdminRequest::Asset);
        for too_long in [format!("/assets/{longest}a"), format!("/{longest}a/x.js")] {
            assert_eq!(classify(&too_long), AdminRequest::Rejected, "{too_long}");
        }
        // A client route looks up no file by its path.
        assert_eq!(classify(&format!("/{longest}a")), AdminRequest::ClientRoute);
    }

    #[test]
    fn a_file_request_has_a_longest_path() {
        // `/assets/` is 8 bytes, each `a/` 2 and `x.js` 4.
        let deep = format!("/assets/{}x.js", "a/".repeat((MAX_PATH_BYTES - 12) / 2));
        assert_eq!(deep.len(), MAX_PATH_BYTES);
        assert_eq!(classify(&deep), AdminRequest::Asset);
        assert_eq!(classify(&format!("{deep}x")), AdminRequest::Rejected);
        // The decoded path counts, since that is what is looked up.
        assert_eq!(classify(&deep.replace('a', "%61")), AdminRequest::Asset);
        // A client route looks up no file by its path.
        let route = "/a".repeat(MAX_PATH_BYTES);
        assert_eq!(classify(&route), AdminRequest::ClientRoute);
    }

    #[test]
    fn only_what_is_wanted_as_much_as_identity_stays() {
        for (given, expected) in [
            ("identity", ""),
            ("Identity;q=1, *;q=0", ""),
            ("identity, gzip;q=0.5", ""),
            ("identity;q=0.5, br;q=0.4, gzip;q=0.6", " gzip;q=0.6"),
            // Equally welcome: the copy, which is smaller.
            ("identity, br", " br"),
            ("identity;q=0.5, br;Q=0.500", " br;Q=0.500"),
            ("gzip, identity ; q=0.5, br", "gzip, br"),
            ("identity;q=0, br;q=0.001", " br;q=0.001"),
            // A weight that is no weight does not count.
            ("identity;q=2, br;q=0.5", " br;q=0.5"),
            ("identity;q=nan, br;q=0.5", " br;q=0.5"),
            ("identity;q=0.5, br;q=high", ""),
            // No `identity`: nothing changes.
            ("gzip, deflate, br, zstd", "gzip, deflate, br, zstd"),
            ("identityx", "identityx"),
            ("br;q=0", "br;q=0"),
            ("", ""),
        ] {
            assert_eq!(preferred_to_identity(given), expected, "{given:?}");
        }
    }

    #[test]
    fn serves_index_only_for_index_and_client_routes() {
        assert!(AdminRequest::Index.serves_index());
        assert!(AdminRequest::ClientRoute.serves_index());
        assert!(!AdminRequest::Asset.serves_index());
        assert!(!AdminRequest::File.serves_index());
        assert!(!AdminRequest::Rejected.serves_index());
    }

    #[test]
    fn cache_control_table() {
        // Rows of the ADR 0004 §3 routing table.
        assert_eq!(cache_control(AdminRequest::Index, 200), CACHE_REVALIDATE);
        assert_eq!(cache_control(AdminRequest::Index, 304), CACHE_REVALIDATE);
        assert_eq!(
            cache_control(AdminRequest::ClientRoute, 200),
            CACHE_REVALIDATE
        );
        assert_eq!(cache_control(AdminRequest::Asset, 200), CACHE_IMMUTABLE);
        assert_eq!(cache_control(AdminRequest::Asset, 206), CACHE_IMMUTABLE);
        assert_eq!(cache_control(AdminRequest::Asset, 304), CACHE_IMMUTABLE);
        assert_eq!(cache_control(AdminRequest::Asset, 404), CACHE_NO_STORE);
        assert_eq!(cache_control(AdminRequest::File, 200), CACHE_REVALIDATE);
        assert_eq!(cache_control(AdminRequest::File, 404), CACHE_NO_STORE);
        assert_eq!(cache_control(AdminRequest::Index, 404), CACHE_NO_STORE);
        assert_eq!(cache_control(AdminRequest::Asset, 416), CACHE_NO_STORE);
        assert_eq!(cache_control(AdminRequest::Asset, 500), CACHE_NO_STORE);
        assert_eq!(cache_control(AdminRequest::Rejected, 200), CACHE_NO_STORE);
        assert_eq!(cache_control(AdminRequest::Rejected, 404), CACHE_NO_STORE);
    }

    #[test]
    fn cacheable_success_statuses() {
        for status in [200, 206, 304] {
            assert!(is_cacheable_success(status), "{status}");
        }
        for status in [
            0, 100, 201, 204, 301, 302, 400, 403, 404, 405, 416, 500, 503,
        ] {
            assert!(!is_cacheable_success(status), "{status}");
        }
    }

    /// A path segment without `/`, `.` or `%`, so it cannot be empty, a dot
    /// segment, a file name or an escape.
    fn plain_segment() -> impl Strategy<Value = String> {
        "[a-zA-Z0-9_~-]{1,12}"
    }

    /// Percent-encodes every byte of `segment`, `a` included, as `%61`.
    fn encode_every_byte(segment: &str) -> String {
        use std::fmt::Write as _;
        segment.bytes().fold(String::new(), |mut encoded, byte| {
            let _ = write!(encoded, "%{byte:02X}");
            encoded
        })
    }

    fn any_request() -> impl Strategy<Value = AdminRequest> {
        prop_oneof![
            Just(AdminRequest::Index),
            Just(AdminRequest::ClientRoute),
            Just(AdminRequest::Asset),
            Just(AdminRequest::File),
            Just(AdminRequest::Rejected),
        ]
    }

    proptest! {
        #[test]
        fn never_panics(rest in any::<String>()) {
            let _ = classify(&rest);
        }

        #[test]
        fn dotless_paths_outside_assets_are_client_routes(
            segments in proptest::collection::vec(plain_segment(), 1..6),
            trailing_slash in any::<bool>(),
        ) {
            prop_assume!(segments[0] != ASSETS_DIR);
            let mut rest = format!("/{}", segments.join("/"));
            if trailing_slash {
                rest.push('/');
            }
            prop_assert_eq!(classify(&rest), AdminRequest::ClientRoute);
        }

        #[test]
        fn a_dot_in_the_last_segment_makes_a_file_request(
            segments in proptest::collection::vec(plain_segment(), 0..5),
            stem in plain_segment(),
            extension in "[a-z0-9]{1,5}",
        ) {
            prop_assume!(segments.first().is_none_or(|first| first != ASSETS_DIR));
            prop_assume!(!["br", "gz"].contains(&extension.as_str()));
            let mut parts = segments.clone();
            parts.push(format!("{stem}.{extension}"));
            let rest = format!("/{}", parts.join("/"));
            prop_assert_eq!(classify(&rest), AdminRequest::File);
        }

        #[test]
        fn everything_under_assets_is_an_asset(
            segments in proptest::collection::vec(plain_segment(), 0..5),
            file in proptest::option::of("[a-z0-9]{1,8}\\.[a-z0-9]{1,4}"),
        ) {
            let is_copy = |name: &String| COPY_SUFFIXES.iter().any(|suffix| name.ends_with(suffix));
            prop_assume!(!file.as_ref().is_some_and(is_copy));
            let mut parts = vec![ASSETS_DIR.to_owned()];
            parts.extend(segments);
            parts.extend(file);
            let rest = format!("/{}", parts.join("/"));
            prop_assert_eq!(classify(&rest), AdminRequest::Asset);
        }

        #[test]
        fn a_compressed_copy_is_rejected_wherever_it_lies(
            segments in proptest::collection::vec(plain_segment(), 0..5),
            stem in "[a-z0-9.]{1,12}",
            suffix in proptest::sample::select(COPY_SUFFIXES.to_vec()),
        ) {
            let mut parts = segments;
            parts.push(format!("{stem}{suffix}"));
            let rest = format!("/{}", parts.join("/"));
            prop_assert_eq!(classify(&rest), AdminRequest::Rejected);
        }

        #[test]
        fn a_member_stays_unless_identity_is_wanted_more(
            members in proptest::collection::vec(
                ("gzip|br|zstd|\\*|identity|IDENTITY", 0_u8..10),
                0..6,
            ),
        ) {
            let is_identity = |coding: &str| coding.eq_ignore_ascii_case("identity");
            let header = |members: &[&(String, u8)]| {
                let members: Vec<_> = members
                    .iter()
                    .map(|(coding, tenths)| format!("{coding};q=0.{tenths}"))
                    .collect();
                members.join(",")
            };
            let plain = members
                .iter()
                .filter(|(coding, _)| is_identity(coding))
                .map(|(_, tenths)| *tenths)
                .max()
                .unwrap_or(0);
            let expected: Vec<_> = members
                .iter()
                .filter(|(coding, tenths)| !is_identity(coding) && *tenths >= plain)
                .collect();
            let all: Vec<_> = members.iter().collect();
            prop_assert_eq!(preferred_to_identity(&header(&all)), header(&expected));
        }

        #[test]
        fn preferred_to_identity_never_panics(accept_encoding in any::<String>()) {
            let _ = preferred_to_identity(&accept_encoding);
        }

        #[test]
        fn any_dot_dot_segment_is_rejected(
            before in proptest::collection::vec(plain_segment(), 0..4),
            after in proptest::collection::vec(plain_segment(), 0..4),
            spelling in prop_oneof![Just(".."), Just("%2e%2e"), Just("%2E."), Just(".%2E")],
        ) {
            let mut parts = before;
            parts.push(spelling.to_owned());
            parts.extend(after);
            let rest = format!("/{}", parts.join("/"));
            prop_assert_eq!(classify(&rest), AdminRequest::Rejected);
        }

        #[test]
        fn percent_encoding_every_byte_does_not_change_the_class(
            segments in proptest::collection::vec("[a-zA-Z0-9_.~-]{1,12}", 0..6),
        ) {
            let rest = format!("/{}", segments.join("/"));
            let encoded: String = rest
                .split('/')
                .map(encode_every_byte)
                .collect::<Vec<_>>()
                .join("/");
            prop_assert_eq!(classify(&encoded), classify(&rest));
        }

        #[test]
        fn exactly_200_206_and_304_are_cacheable_successes(status in any::<u16>()) {
            let documented = [200, 206, 304];
            prop_assert_eq!(is_cacheable_success(status), documented.contains(&status));
        }

        #[test]
        fn no_error_or_informational_status_is_cacheable(
            status in prop_oneof![0u16..200, 400u16..=u16::MAX],
        ) {
            prop_assert!(!is_cacheable_success(status));
        }

        #[test]
        fn utf8_text_content_type_never_panics(content_type in any::<String>()) {
            let _ = utf8_text_content_type(&content_type);
        }

        #[test]
        fn a_bare_text_type_gets_exactly_the_utf8_charset(
            subtype in "[a-z][a-z0-9.+-]{0,15}",
        ) {
            let content_type = format!("text/{subtype}");
            prop_assert_eq!(
                utf8_text_content_type(&content_type),
                Some(format!("{content_type}; {UTF8_CHARSET}"))
            );
        }

        #[test]
        fn adding_the_charset_is_idempotent(content_type in "[ -~]{0,40}") {
            if let Some(with_charset) = utf8_text_content_type(&content_type) {
                prop_assert!(with_charset.starts_with(content_type.trim_end()));
                prop_assert!(with_charset.ends_with(UTF8_CHARSET));
                prop_assert_eq!(utf8_text_content_type(&with_charset), None);
            }
        }

        #[test]
        fn only_text_types_are_changed(
            top_level in "[a-z]{1,12}",
            subtype in "[a-z][a-z0-9.+-]{0,15}",
        ) {
            prop_assume!(top_level != "text");
            prop_assert_eq!(utf8_text_content_type(&format!("{top_level}/{subtype}")), None);
        }

        #[test]
        fn immutable_only_on_successful_asset_responses(
            request in any_request(),
            status in any::<u16>(),
        ) {
            let value = cache_control(request, status);
            if value == CACHE_IMMUTABLE {
                prop_assert_eq!(request, AdminRequest::Asset);
                prop_assert!(is_cacheable_success(status));
            }
            if !is_cacheable_success(status) {
                prop_assert_eq!(value, CACHE_NO_STORE);
            }
        }
    }
}
