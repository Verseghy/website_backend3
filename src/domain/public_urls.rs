//! Links to the public website: absolute URLs on
//! `settings.public_site_url`, which editors copy or send to others.
//!
//! [`public_url`] builds one from its path segments and is the only place
//! that joins the site address and a path; a new kind of link gets a function
//! of its own here, as [`media_url`] is the media library's „URL másolása”
//! (ADR 0015 §5), [`post_url`] a published post's address and
//! [`post_preview_url`] a draft's preview link (ADR 0018 §1.5, parity
//! POS-H07), [`page_url`] an information page's address, which the
//! page form's „Megnyitás a honlapon” opens (ADR 0018 §2.5), and
//! [`fixed_page_urls`] the public site's own pages that the sitemap lists
//! (ADR 0019 §4).
//!
//! These are never the media URLs of the public API, which start with
//! `media.public_base_url` (public-api.md §2.3), nor the URLs that the admin
//! loads, which are root-relative (ADR 0015 §3).

use percent_encoding::utf8_percent_encode;

use super::{
    base_url::BaseUrl,
    media_paths::UploadsPath,
    storage_rules::{SEGMENT, STORAGE_PREFIX},
};

/// The URL of a path on the public website, with no trailing slash. Each
/// segment is percent-encoded with [`SEGMENT`].
///
/// - `site`: `settings.public_site_url`.
/// - `segments`: the path's segments, decoded, outermost first. None is `.`
///   or `..`: a browser would resolve it, encoded or not.
#[must_use]
pub fn public_url<'a>(site: &BaseUrl, segments: impl IntoIterator<Item = &'a str>) -> String {
    let mut url = site.as_str().to_owned();
    for segment in segments {
        url.push('/');
        url.extend(utf8_percent_encode(segment, SEGMENT));
    }
    url
}

/// The public URL of a file of the media library,
/// `{site}/storage/uploads/<percent-encoded path>` (ADR 0015 §5, "Copy URL").
///
/// - `site`: `settings.public_site_url`.
/// - `path`: the file's path below `media.root`.
#[must_use]
pub fn media_url(site: &BaseUrl, path: &UploadsPath) -> String {
    let prefix = STORAGE_PREFIX
        .split('/')
        .filter(|segment| !segment.is_empty());
    public_url(site, prefix.chain(path.segments()))
}

/// The path segment of the public site under which a post is served, as the
/// Angular router of the public site has it (`/posts/:id`, public-api.md
/// §7.3).
const POSTS_SEGMENT: &str = "posts";

/// The path segment of a draft's preview below [`POSTS_SEGMENT`]
/// (`/posts/preview/:id?token=`, public-api.md §7.3).
const PREVIEW_SEGMENT: &str = "preview";

/// The query parameter of a preview link that carries the token, the one that
/// the public API reads too (public-api.md §7.3).
pub const PREVIEW_TOKEN_PARAMETER: &str = "token";

/// The public address of a published post, `{site}/posts/{id}` (parity
/// POS-H07): what the post form's „Közzététel” tab shows for a published post,
/// and what the sitemap lists (parity SITE-01).
///
/// - `site`: `settings.public_site_url`.
/// - `id`: the post's id. Any `i64` gives a valid address; posts' ids are
///   positive.
#[must_use]
pub fn post_url(site: &BaseUrl, id: i64) -> String {
    public_url(site, [POSTS_SEGMENT, &id.to_string()])
}

/// The preview link of a draft, `{site}/posts/preview/{id}?token={token}`
/// (ADR 0018 §1.5, parity POS-H07, MEDIA-03): with it, the public site shows
/// the draft to whoever has the link, without a sign-in.
///
/// - `site`: `settings.public_site_url`.
/// - `id`: the post's id, as for [`post_url`].
/// - `token`: the post's preview token as stored, a legacy one of 80
///   characters included (POS-H05).
///
/// The token is percent-encoded with [`SEGMENT`], so every byte but the
/// RFC 3986 unreserved characters is. A stored token is ASCII letters and
/// digits, which need no encoding, but ADR 0018 §1.5 asks for it anyway: a
/// `+` that slipped in would reach the public site as a space, which every
/// hop on the way reads it as (public-api.md §7.3).
#[must_use]
pub fn post_preview_url(site: &BaseUrl, id: i64, token: &str) -> String {
    let mut url = public_url(site, [POSTS_SEGMENT, PREVIEW_SEGMENT, &id.to_string()]);
    url.push('?');
    url.push_str(PREVIEW_TOKEN_PARAMETER);
    url.push('=');
    url.extend(utf8_percent_encode(token, SEGMENT));
    url
}

/// The path segment of the public site under which an information page is
/// served, as the Angular router of the public site has it
/// (`/information/:slug`, ADR 0018 §2.5).
const INFORMATION_SEGMENT: &str = "information";

/// The public address of an information page, `{site}/information/{slug}`
/// (ADR 0018 §2.5, parity PAGE-01): what the page form's „Megnyitás a
/// honlapon” opens. Whether the page is published, and so whether the
/// address shows it, is the caller's question.
///
/// - `site`: `settings.public_site_url`.
/// - `slug`: the page's stored slug. A stored slug is lowercase ASCII letters,
///   digits and `-` (`domain::slug::is_slug`), which need no encoding; any
///   other text is percent-encoded with [`SEGMENT`], as every segment is.
#[must_use]
pub fn page_url(site: &BaseUrl, slug: &str) -> String {
    public_url(site, [INFORMATION_SEGMENT, slug])
}

/// The addresses of the public site's fixed pages, which no record stands
/// for: the home page, `/`, then `/events`, `/archive` and `/canteen`, in the
/// order in which ADR 0019 §4 lists them for the sitemap.
///
/// - `site`: `settings.public_site_url`.
///
/// The home page's address ends with a slash, unlike every other address
/// here: its path is `/`, as ADR 0019 §4 writes it and as a browser requests
/// it, where [`public_url`] of no segments would give the bare host.
#[must_use]
pub fn fixed_page_urls(site: &BaseUrl) -> [String; 4] {
    [
        format!("{site}/"),
        public_url(site, ["events"]),
        public_url(site, ["archive"]),
        public_url(site, ["canteen"]),
    ]
}

#[cfg(test)]
mod tests {
    use percent_encoding::percent_decode_str;
    use proptest::prelude::*;
    use url::Url;

    use super::*;

    fn site(text: &str) -> BaseUrl {
        BaseUrl::parse(text).expect("a base URL")
    }

    #[test]
    fn a_media_url_is_on_the_public_site_with_each_segment_encoded() {
        let production = site("https://verseghy-gimnazium.net");
        for (path, url) in [
            (
                "uploads/docs/Felvételi 2026.pdf",
                "https://verseghy-gimnazium.net/storage/uploads/docs/Felv%C3%A9teli%202026.pdf",
            ),
            // NFD stays NFD: the URL names the file as the volume has it.
            (
                "uploads/ke\u{301}p.jpg",
                "https://verseghy-gimnazium.net/storage/uploads/ke%CC%81p.jpg",
            ),
            (
                "uploads/a-b_c~d (1)+100%?#&'.png",
                "https://verseghy-gimnazium.net/storage/uploads/a-b_c~d%20%281%29%2B100%25%3F%23%26%27.png",
            ),
        ] {
            let path = UploadsPath::parse(path).expect(path);
            assert_eq!(media_url(&production, &path), url);
        }
    }

    #[test]
    fn a_public_url_joins_the_site_and_the_segments() {
        assert_eq!(
            public_url(&site("http://localhost:5150"), ["hírek", "a/b"]),
            "http://localhost:5150/h%C3%ADrek/a%2Fb"
        );
        assert_eq!(
            public_url(&site("https://example.org"), []),
            "https://example.org"
        );
    }

    #[test]
    fn a_post_url_is_the_posts_address_on_the_public_site() {
        assert_eq!(
            post_url(&site("https://verseghy-gimnazium.net"), 1234),
            "https://verseghy-gimnazium.net/posts/1234"
        );
        // A site under a path keeps it, as every link does.
        assert_eq!(
            post_url(&site("http://localhost:5150/site"), 7),
            "http://localhost:5150/site/posts/7"
        );
    }

    #[test]
    fn a_page_url_is_the_information_address_of_its_slug() {
        assert_eq!(
            page_url(&site("https://verseghy-gimnazium.net"), "felveteli-2026"),
            "https://verseghy-gimnazium.net/information/felveteli-2026"
        );
        assert_eq!(
            page_url(&site("http://localhost:5150/site"), "a--b"),
            "http://localhost:5150/site/information/a--b"
        );
    }

    #[test]
    fn the_fixed_pages_are_those_of_adr_0019_in_its_order() {
        assert_eq!(
            fixed_page_urls(&site("https://verseghy-gimnazium.net")),
            [
                "https://verseghy-gimnazium.net/",
                "https://verseghy-gimnazium.net/events",
                "https://verseghy-gimnazium.net/archive",
                "https://verseghy-gimnazium.net/canteen",
            ]
        );
    }

    #[test]
    fn a_preview_url_carries_the_token_percent_encoded() {
        let production = site("https://verseghy-gimnazium.net");
        // A legacy token of 80 letters and digits stays as it is (POS-H05).
        let legacy = "aB3".repeat(26) + "xY";
        assert_eq!(legacy.len(), 80);
        assert_eq!(
            post_preview_url(&production, 99, &legacy),
            format!("https://verseghy-gimnazium.net/posts/preview/99?token={legacy}")
        );
        for (token, encoded) in [
            // What the public site would read as a space or as the end of the
            // parameter: ADR 0018 §1.5 encodes the token anyway.
            ("a+b", "a%2Bb"),
            ("a b", "a%20b"),
            ("a&b=c#d", "a%26b%3Dc%23d"),
            ("a/b?c%d", "a%2Fb%3Fc%25d"),
            ("-._~", "-._~"),
            ("é", "%C3%A9"),
            ("", ""),
        ] {
            assert_eq!(
                post_preview_url(&production, 5, token),
                format!("https://verseghy-gimnazium.net/posts/preview/5?token={encoded}"),
                "{token:?}"
            );
        }
    }

    /// The sites that the properties below build on: a bare host, a port,
    /// and a path.
    const SITES: [&str; 3] = [
        "https://verseghy-gimnazium.net",
        "http://localhost:5150",
        "https://example.org/a/b",
    ];

    /// The path segments of `url` below the path of `site`, decoded.
    fn segments_below(site: &str, url: &Url) -> Vec<String> {
        let skip = Url::parse(site)
            .expect("a URL")
            .path_segments()
            .map_or(0, |segments| segments.filter(|s| !s.is_empty()).count());
        url.path_segments()
            .expect("a path")
            .skip(skip)
            .map(|segment| percent_decode_str(segment).decode_utf8_lossy().into_owned())
            .collect()
    }

    proptest! {
        #[test]
        fn a_post_url_is_canonical_and_names_the_post(
            site_index in 0..SITES.len(),
            id in any::<i64>(),
        ) {
            let text = SITES[site_index];
            let url = post_url(&site(text), id);
            let parsed = Url::parse(&url).expect("a URL");
            prop_assert_eq!(parsed.as_str(), url.as_str());
            prop_assert!(url.starts_with(text));
            prop_assert_eq!(parsed.query(), None);
            prop_assert_eq!(
                segments_below(text, &parsed),
                vec!["posts".to_owned(), id.to_string()]
            );
        }

        #[test]
        fn a_page_url_is_canonical_and_names_the_slug(
            site_index in 0..SITES.len(),
            slug in "[a-z0-9-]{1,191}",
        ) {
            let text = SITES[site_index];
            let url = page_url(&site(text), &slug);
            let parsed = Url::parse(&url).expect("a URL");
            prop_assert_eq!(parsed.as_str(), url.as_str());
            // A slug needs no encoding, so the address ends with it.
            prop_assert_eq!(url, format!("{text}/information/{slug}"));
            prop_assert_eq!(parsed.query(), None);
            prop_assert_eq!(
                segments_below(text, &parsed),
                vec!["information".to_owned(), slug.clone()]
            );
        }

        #[test]
        fn the_fixed_pages_are_canonical_addresses_of_the_site(
            text in "https?://[a-z]{1,20}\\.test(:81[0-9]{2})?(/[a-z&']{1,8}){0,2}",
        ) {
            let urls = fixed_page_urls(&site(&text));
            let start = format!("{text}/");
            for url in &urls {
                let parsed = Url::parse(url).expect("a URL");
                prop_assert_eq!(parsed.as_str(), url.as_str());
                prop_assert!(url.starts_with(&start));
            }
            let distinct: std::collections::BTreeSet<&String> = urls.iter().collect();
            prop_assert_eq!(distinct.len(), urls.len());
        }

        #[test]
        fn a_preview_url_is_canonical_and_gives_its_token_back(
            site_index in 0..SITES.len(),
            id in any::<i64>(),
            token in "\\PC{0,100}",
        ) {
            let text = SITES[site_index];
            let url = post_preview_url(&site(text), id, &token);
            let parsed = Url::parse(&url).expect("a URL");
            // A browser keeps the link byte for byte, so the copied link is
            // the one that is opened.
            prop_assert_eq!(parsed.as_str(), url.as_str());
            prop_assert!(url.starts_with(text));
            prop_assert_eq!(parsed.fragment(), None);
            prop_assert_eq!(
                segments_below(text, &parsed),
                vec!["posts".to_owned(), "preview".to_owned(), id.to_string()]
            );
            // Read as a form query, as the public site's router reads it: a
            // `+` would be a space there, so none is left unencoded.
            let pairs: Vec<(String, String)> = parsed.query_pairs().into_owned().collect();
            prop_assert_eq!(pairs, vec![(PREVIEW_TOKEN_PARAMETER.to_owned(), token.clone())]);
            let query = parsed.query().expect("a query");
            prop_assert!(
                query[PREVIEW_TOKEN_PARAMETER.len() + 1..]
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-._~%".contains(&byte)),
                "{}",
                query
            );
        }

        #[test]
        fn a_url_is_canonical_and_decodes_to_its_segments(
            segments in proptest::collection::vec(
                "\\PC{1,12}".prop_filter("a dot segment", |segment| {
                    // What a browser resolves: `.` and `..`.
                    segment != "." && segment != ".."
                }),
                1..5,
            ),
        ) {
            let url = public_url(&site("https://example.org"), segments.iter().map(String::as_str));
            let parsed = Url::parse(&url).expect("a URL");
            // A browser keeps the URL byte for byte.
            prop_assert_eq!(parsed.as_str(), url.as_str());
            let decoded: Vec<String> = parsed
                .path_segments()
                .expect("a path")
                .map(|segment| percent_decode_str(segment).decode_utf8_lossy().into_owned())
                .collect();
            prop_assert_eq!(decoded, segments);
        }
    }
}
