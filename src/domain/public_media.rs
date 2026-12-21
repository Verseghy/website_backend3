//! The absolute media URLs of the public read API (public-api.md §2.3):
//! `{media.public_base_url}/{disk}/{stored path}`.
//!
//! Every image or file field of `/api/v1` is such a URL, built here and
//! nowhere else, so that one rule makes every URL equal to the one backend2
//! makes for the same row (§2.3, checked on the rehearsal import, §16.4):
//!
//! - **The base** is `media.public_base_url`, a [`BaseUrl`] that the settings
//!   checked at boot (absolute, canonical, no trailing slash), passed in by
//!   the caller and never read from the environment here (ADR 0008).
//! - **The path** is the file's path below `media.root`. An entity image
//!   stores only its name below its folder's disk (`index/<name>` for a
//!   post's index image, `<name>` for a gallery image or an author's
//!   picture, `media_rules::stored_value`), so [`entity_media_url`] puts
//!   the folder's disk in front of it; a file of the media library stores
//!   its whole path, `uploads/` included (ADR 0015 §5), which [`media_url`]
//!   takes as it is, so the disk is not added a second time.
//! - **Each segment is percent-encoded as an RFC 3986 path segment**: the
//!   unreserved characters stay, every other byte of its UTF-8 is `%XX`, and
//!   the `/` between segments stays (`storage_rules::SEGMENT`). Media-library
//!   names hold spaces, accents, brackets and parentheses; the legacy hex
//!   names hold unreserved characters only, so their URLs are byte for byte
//!   backend2's. The Angular slideshow puts a gallery URL into a CSS `url()`
//!   (§6.2), so an unencoded space or parenthesis would break it.
//! - **A path that names no file has no URL** (DEC-5d): by the rule of
//!   `media_rules::relative_segments`, an empty value, an absolute one (a
//!   leading `/`), and one with a segment that is empty (`a//b`, a trailing
//!   `/`), starts with a dot (`.`, `..`, `.kep.jpg`: the media server serves
//!   no dot-segment, ADR 0015 §1), holds a backslash or a control
//!   character, or is longer than 255 bytes. backend3 never stores one, so
//!   the caller answers `null` or leaves it out, with a warning; it never
//!   sends a directory URL such as `…/posts_images/`, which backend2 did for
//!   a post without an index image (public-api.md §13, row 10).
//!
//! These are never the root-relative addresses that the admin loads
//! (`storage_rules::entity_image_url`, ADR 0015 §3), nor the links to the
//! public website that `super::public_urls` builds on `public_site_url`.

use percent_encoding::utf8_percent_encode;

use super::{
    base_url::BaseUrl,
    media_rules::{EntityImageFolder, PathRuleError, relative_segments},
    storage_rules::SEGMENT,
};

/// The public URL of the file at `path` below `media.root`:
/// `{base}/{path}`, each segment percent-encoded (public-api.md §2.3).
///
/// - `base`: `media.public_base_url`.
/// - `path`: the file's whole path below `media.root`, its disk included,
///   such as a media-library path `uploads/diaktoll/szám 1.pdf`.
///
/// # Errors
///
/// The [`PathRuleError`] of a path that names no file below the root (the
/// module documentation): no URL, never a directory's.
pub fn media_url(base: &BaseUrl, path: &str) -> Result<String, PathRuleError> {
    let segments = relative_segments(path)?;
    Ok(join(base, segments))
}

/// The public URL of a stored entity image: `{base}/{disk}/{stored value}`,
/// where the disk is the folder's (`posts_images`, `authors_images`,
/// `colleagues_images`; `media_rules::EntityImageFolder::disk`) and each
/// segment of the stored value is percent-encoded (public-api.md §2.3).
///
/// - `base`: `media.public_base_url`.
/// - `folder`: the image's folder, which names its disk. A post's index
///   image and its gallery share the disk `posts_images`: the index image
///   stores `index/<name>` below it.
/// - `stored_value`: the column's value as stored, a legacy one included,
///   such as `index/0123456789abcdef0123456789abcdef.jpg`.
///
/// # Errors
///
/// The [`PathRuleError`] of a stored value that names no file below the
/// disk, such as an empty one: no URL, never the disk's own.
pub fn entity_media_url(
    base: &BaseUrl,
    folder: EntityImageFolder,
    stored_value: &str,
) -> Result<String, PathRuleError> {
    let segments = relative_segments(stored_value)?;
    Ok(join(base, std::iter::once(folder.disk()).chain(segments)))
}

/// `base` followed by each of `segments`, each after a `/` and
/// percent-encoded with [`SEGMENT`].
fn join<'a>(base: &BaseUrl, segments: impl IntoIterator<Item = &'a str>) -> String {
    let mut url = base.as_str().to_owned();
    for segment in segments {
        url.push('/');
        url.extend(utf8_percent_encode(segment, SEGMENT));
    }
    url
}

#[cfg(test)]
mod tests {
    use percent_encoding::percent_decode_str;
    use proptest::prelude::*;

    use super::*;

    /// The production base of public-api.md §2.3.
    fn production() -> BaseUrl {
        BaseUrl::parse("https://backend.microshift.verseghy-gimnazium.net/storage")
            .expect("a canonical base")
    }

    #[test]
    fn a_legacy_index_image_url_is_backend2s_byte_for_byte() {
        // §6.1's example: the hex names need no encoding, so the URL is the
        // one backend2 builds from `{STORAGE_BASE_URL}/{disk}/{value}`.
        assert_eq!(
            entity_media_url(
                &production(),
                EntityImageFolder::PostIndexImages,
                "index/0123456789abcdef0123456789abcdef.jpg"
            ),
            Ok(
                "https://backend.microshift.verseghy-gimnazium.net/storage/posts_images/index/\
                0123456789abcdef0123456789abcdef.jpg"
                    .to_owned()
            )
        );
    }

    #[test]
    fn every_folder_puts_its_disk_before_the_stored_value() {
        let base = BaseUrl::parse("http://localhost/storage").expect("a base");
        for (folder, stored, url) in [
            (
                EntityImageFolder::PostImages,
                "fedcba9876543210fedcba9876543210.JPG",
                "http://localhost/storage/posts_images/fedcba9876543210fedcba9876543210.JPG",
            ),
            (
                EntityImageFolder::PostIndexImages,
                "index/a.png",
                "http://localhost/storage/posts_images/index/a.png",
            ),
            (
                EntityImageFolder::AuthorImages,
                "b.webp",
                "http://localhost/storage/authors_images/b.webp",
            ),
            (
                EntityImageFolder::ColleagueImages,
                "c.gif",
                "http://localhost/storage/colleagues_images/c.gif",
            ),
        ] {
            assert_eq!(
                entity_media_url(&base, folder, stored),
                Ok(url.to_owned()),
                "{folder:?}"
            );
        }
    }

    #[test]
    fn each_segment_is_percent_encoded_and_the_separators_stay() {
        let base = BaseUrl::parse("http://localhost:5150/storage").expect("a base");
        assert_eq!(
            media_url(&base, "uploads/Őszi kirándulás (2026)/kép [1].jpg"),
            Ok(
                "http://localhost:5150/storage/uploads/%C5%90szi%20kir%C3%A1ndul%C3%A1s%20\
                %282026%29/k%C3%A9p%20%5B1%5D.jpg"
                    .to_owned()
            )
        );
        // The unreserved characters stay; `+`, `%`, `#`, `?` and `&` are
        // encoded, so none of them changes what the URL names.
        assert_eq!(
            media_url(&base, "uploads/a-b_c.d~e+f%g#h?i&j"),
            Ok("http://localhost:5150/storage/uploads/a-b_c.d~e%2Bf%25g%23h%3Fi%26j".to_owned())
        );
        // A library path is taken whole: its disk is not added twice.
        assert_eq!(
            media_url(&base, "uploads/diaktoll/ujsag_final_2021osz.pdf"),
            Ok("http://localhost:5150/storage/uploads/diaktoll/ujsag_final_2021osz.pdf".to_owned())
        );
    }

    #[test]
    fn a_value_that_names_no_file_has_no_url() {
        // DEC-5d: never a directory URL such as `…/posts_images/`.
        for (stored, error) in [
            ("", PathRuleError::Empty),
            ("/etc/passwd", PathRuleError::Absolute),
            ("index/", PathRuleError::EmptySegment),
            ("index//a.jpg", PathRuleError::EmptySegment),
            ("../a.jpg", PathRuleError::DotSegment),
            (".hidden.jpg", PathRuleError::DotSegment),
            ("a\\b.jpg", PathRuleError::ForbiddenCharacter),
            ("a\nb.jpg", PathRuleError::ForbiddenCharacter),
        ] {
            let base = production();
            assert_eq!(
                entity_media_url(&base, EntityImageFolder::PostImages, stored),
                Err(error),
                "{stored:?}"
            );
            assert_eq!(media_url(&base, stored), Err(error), "{stored:?}");
        }
        assert_eq!(
            media_url(&production(), &"a".repeat(256)),
            Err(PathRuleError::SegmentTooLong)
        );
    }

    /// A path segment as the library and the legacy rows have them: letters
    /// with accents, digits, spaces, brackets and the reserved characters,
    /// never starting with a dot.
    fn segment() -> impl Strategy<Value = String> {
        "[a-zA-Z0-9ÁÉÍÓÖŐÚÜŰáéíóöőúüű _()\\[\\]+%#?&=~'-][a-zA-Z0-9ÁÉÍÓÖŐÚÜŰáéíóöőúüű ._()\\[\\]+%#?&=~'-]{0,20}"
    }

    proptest! {
        #[test]
        fn a_url_is_the_base_then_the_disk_then_each_segment_decoding_back(
            segments in proptest::collection::vec(segment(), 1..4),
            folder in proptest::sample::select(EntityImageFolder::ALL.to_vec()),
        ) {
            let base = production();
            let stored = segments.join("/");
            let url = entity_media_url(&base, folder, &stored).expect("plain segments");
            let rest = url
                .strip_prefix(base.as_str())
                .and_then(|rest| rest.strip_prefix('/'))
                .expect("the URL starts with the base and a slash");
            let mut parts = rest.split('/');
            prop_assert_eq!(parts.next(), Some(folder.disk()));
            let decoded: Vec<String> = parts
                .map(|part| percent_decode_str(part).decode_utf8().expect("UTF-8").into_owned())
                .collect();
            prop_assert_eq!(decoded, segments);
            // Only unreserved characters, `%` escapes and the separators are
            // left, so the URL is one a CSS `url()` and every client read
            // as it is.
            prop_assert!(rest.bytes().all(|byte| byte.is_ascii_alphanumeric()
                || b"-._~%/".contains(&byte)), "{}", url);
        }

        #[test]
        fn a_library_url_is_the_base_then_the_whole_path(
            segments in proptest::collection::vec(segment(), 1..5),
        ) {
            let base = production();
            let path = segments.join("/");
            let url = media_url(&base, &path).expect("plain segments");
            let rest = url
                .strip_prefix(base.as_str())
                .and_then(|rest| rest.strip_prefix('/'))
                .expect("the URL starts with the base and a slash");
            let decoded: Vec<String> = rest
                .split('/')
                .map(|part| percent_decode_str(part).decode_utf8().expect("UTF-8").into_owned())
                .collect();
            prop_assert_eq!(decoded, segments);
        }

        #[test]
        fn a_value_with_an_empty_or_dot_segment_never_gets_a_url(
            before in proptest::collection::vec(segment(), 0..3),
            bad in proptest::sample::select(vec!["", ".", "..", ".x"]),
            after in proptest::collection::vec(segment(), 0..3),
        ) {
            let stored = before
                .iter()
                .map(String::as_str)
                .chain(std::iter::once(bad))
                .chain(after.iter().map(String::as_str))
                .collect::<Vec<_>>()
                .join("/");
            prop_assert!(
                entity_media_url(&production(), EntityImageFolder::AuthorImages, &stored).is_err(),
                "{:?}",
                stored
            );
            prop_assert!(media_url(&production(), &stored).is_err(), "{:?}", stored);
        }
    }
}
