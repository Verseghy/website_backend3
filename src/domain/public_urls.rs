//! Links to the public website: absolute URLs on
//! `settings.public_site_url`, which editors copy or send to others.
//!
//! [`public_url`] builds one from its path segments and is the only place
//! that joins the site address and a path; a new kind of link gets a function
//! of its own here, as [`media_url`] is the media library's „URL másolása”
//! (ADR 0015 §5).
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

    proptest! {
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
