//! What the public read API makes of a stored post (public-api.md §3, §6.2):
//! which posts it shows at all, and the fields that it does not send as
//! they are stored.
//!
//! - **Visibility** ([`PostState::is_visible`], [`VISIBLE`]): the public API
//!   shows a post only while it is published and not in the trash (§3). This
//!   is the one place that states the rule. `models::posts` builds the
//!   query of every visible-post read from [`VISIBLE`], and its tests check
//!   the query against [`PostState::is_visible`] over every state, so the
//!   post by id (§7.3), the lists, the feeds and the sitemap
//!   (`super::sitemap`, ADR 0019 §4) read the
//!   same posts. A draft is shown only to the holder of its preview token,
//!   through a rule of its own (§7.3), never through this one.
//! - **The preview** ([`PostState::is_previewable`], [`PREVIEWABLE`]): with a
//!   token, `GET /api/v1/posts/{id}?token=` shows a post only while it is
//!   unpublished and not in the trash (§3, §7.3). So no post is both visible
//!   and previewable, and the old preview link of a published post finds
//!   nothing. The state is half of the rule: the stored token must also equal
//!   the given one byte for byte, which `models::posts` asks in the same
//!   query, so that the answer to a token that opens nothing never tells why.
//! - **The description** ([`public_description`]): absent or empty, it is
//!   `null` on the wire (§6.1), because the cards hide the paragraph when it
//!   is falsy and an empty string would read as a value. An author's
//!   introduction and an event's description follow the same rule (§2.1,
//!   §6.7).
//! - **The gallery** ([`gallery`]): the stored JSON array of file names
//!   (`posts_images/<name>`), as absolute media URLs in stored order (§2.3,
//!   §6.2). A stored value that is not an array of strings is answered as
//!   `[]` with a warning (DEC-5f): the post is still served. An entry that
//!   names no file (one that `media_rules::relative_segments` refuses, as
//!   `super::public_media` lists) is left out with a warning, so that the
//!   answer never holds a directory URL (DEC-5d); the other entries keep
//!   their order. Leaving out the entry, rather than answering `[]` for the
//!   whole gallery as for a value that is no array of strings, is the
//!   maintainer's answer (research: DECISIONS R73; public-api.md §6.2).
//!   The admin's own reader of the column
//!   (`super::owned_files::column_values`) skips entries that are no strings
//!   too, but the public rule is stricter, as DEC-5f writes it.
//!
//! backend3 writes neither shape that the gallery rules answer with a
//! warning: the column's CHECK keeps it an array, and every save takes only
//! files that an upload stored. They guard against a row that was changed
//! outside backend3, as the body's integrity tag does for the content.

use serde_json::Value;

use super::{
    base_url::BaseUrl,
    media_rules::{EntityImageFolder, PathRuleError},
    public_media::entity_media_url,
};

/// A post's state as far as the visibility rule of public-api.md §3 looks
/// at it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PostState {
    /// Whether the post is published (`posts.published`).
    pub published: bool,
    /// Whether the post is in the trash (`posts.deleted_at` is set).
    pub in_trash: bool,
}

/// The state of every post that the public read API shows: published and
/// not in the trash (public-api.md §3). The query of every visible-post
/// read takes its values from here (`models::posts::Model::find_live_visible`).
pub const VISIBLE: PostState = PostState {
    published: true,
    in_trash: false,
};

/// The state of every post that its preview token opens: unpublished and not
/// in the trash (public-api.md §3, §7.3). The preview's query takes its values
/// from here (`models::posts::Model::find_live_preview_by_id`).
pub const PREVIEWABLE: PostState = PostState {
    published: false,
    in_trash: false,
};

impl PostState {
    /// Whether the public read API shows a post in this state: only a
    /// published post outside the trash (public-api.md §3). A draft, and a
    /// published post in the trash, answer `404 not_found`, as a missing
    /// post does.
    #[must_use]
    pub const fn is_visible(self) -> bool {
        self.published == VISIBLE.published && self.in_trash == VISIBLE.in_trash
    }

    /// Whether a preview token opens a post in this state: only a draft
    /// outside the trash (public-api.md §7.3). A published post answers
    /// `404 not_found` to every token, its own included, and so does a post in
    /// the trash.
    #[must_use]
    pub const fn is_previewable(self) -> bool {
        self.published == PREVIEWABLE.published && self.in_trash == PREVIEWABLE.in_trash
    }
}

/// The description that the public API sends for a stored one, a post's, its
/// author's or an event's: `None` (`null`) when there is none or an empty one
/// (public-api.md §2.1, §6.1, §6.7), the stored text, line breaks included,
/// otherwise. A colleague's free texts go through it too (§6.10).
///
/// - `stored`: `posts.description`, `authors.description`,
///   `events.description` or one of the free texts of `colleagues`. The admin
///   stores an empty one as NULL (parity SHR-09), so an empty string comes
///   only from a row written outside it.
#[must_use]
pub fn public_description(stored: Option<&str>) -> Option<&str> {
    stored.filter(|text| !text.is_empty())
}

/// What the public API makes of a post's stored gallery: the URLs it sends
/// and what it could not send, which the caller logs as warnings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gallery {
    /// The absolute media URL of each file of the gallery, in stored order.
    pub urls: Vec<String>,
    /// Why a stored value, or entries of it, are not in `urls`; empty for
    /// every gallery that backend3 wrote.
    pub problems: Vec<GalleryProblem>,
}

/// Why the public API left out a stored gallery, or an entry of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum GalleryProblem {
    /// The stored value is no JSON array of strings, and the gallery is
    /// answered as `[]` (DEC-5f). The value itself is not repeated, so a log
    /// line never holds stored content.
    #[error("the stored gallery is not an array of strings")]
    NotAnArrayOfStrings,
    /// The entry at `position` (0 for the first) names no file below the
    /// gallery's folder, and is left out: never a directory URL (DEC-5d).
    #[error("gallery entry {position} names no file: {error}")]
    NoFile {
        /// The entry's place in the stored array, counted from 0.
        position: usize,
        /// The rule that the entry breaks.
        error: PathRuleError,
    },
}

/// The public form of a post's stored gallery (public-api.md §2.3, §6.2,
/// DEC-5d, DEC-5f).
///
/// - `base`: `media.public_base_url`.
/// - `stored`: `posts.images`, a JSON array of file names below
///   `posts_images/`.
///
/// A value that is not an array, or an array with an entry that is not a
/// string, gives no URL and [`GalleryProblem::NotAnArrayOfStrings`]. In an
/// array of strings, an entry that names no file is left out with
/// [`GalleryProblem::NoFile`], and the others keep their order.
#[must_use]
pub fn gallery(base: &BaseUrl, stored: &Value) -> Gallery {
    let Some(names) = stored.as_array().and_then(|entries| {
        entries
            .iter()
            .map(Value::as_str)
            .collect::<Option<Vec<_>>>()
    }) else {
        return Gallery {
            urls: Vec::new(),
            problems: vec![GalleryProblem::NotAnArrayOfStrings],
        };
    };
    let mut gallery = Gallery {
        urls: Vec::with_capacity(names.len()),
        problems: Vec::new(),
    };
    for (position, name) in names.into_iter().enumerate() {
        match entity_media_url(base, EntityImageFolder::PostImages, name) {
            Ok(url) => gallery.urls.push(url),
            Err(error) => gallery
                .problems
                .push(GalleryProblem::NoFile { position, error }),
        }
    }
    gallery
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;

    fn base() -> BaseUrl {
        BaseUrl::parse("http://localhost/storage").expect("a base")
    }

    #[test]
    fn a_live_post_is_visible_when_published_and_previewable_when_not() {
        // Every state there is: the rules of public-api.md §3 and §7.3. No
        // state has both, and the trash has neither.
        for (published, in_trash, visible, previewable) in [
            (true, false, true, false),
            (true, true, false, false),
            (false, false, false, true),
            (false, true, false, false),
        ] {
            let state = PostState {
                published,
                in_trash,
            };
            assert_eq!(state.is_visible(), visible, "{state:?}");
            assert_eq!(state.is_previewable(), previewable, "{state:?}");
        }
        assert!(VISIBLE.is_visible());
        assert!(PREVIEWABLE.is_previewable());
    }

    #[test]
    fn an_absent_or_empty_description_is_null_and_any_other_is_kept() {
        assert_eq!(public_description(None), None);
        assert_eq!(public_description(Some("")), None);
        assert_eq!(
            public_description(Some("Két sor\nszöveg")),
            Some("Két sor\nszöveg")
        );
        // Only an empty one is null: white space is text the editor typed
        // (the admin trims it before a save, so none is stored).
        assert_eq!(public_description(Some(" ")), Some(" "));
    }

    #[test]
    fn a_gallery_is_its_files_as_urls_in_stored_order() {
        assert_eq!(
            gallery(
                &base(),
                &json!(["b.JPG", "a.jpg", "kép (1).png", "jegyzet.pdf"])
            ),
            Gallery {
                urls: vec![
                    "http://localhost/storage/posts_images/b.JPG".to_owned(),
                    "http://localhost/storage/posts_images/a.jpg".to_owned(),
                    "http://localhost/storage/posts_images/k%C3%A9p%20%281%29.png".to_owned(),
                    "http://localhost/storage/posts_images/jegyzet.pdf".to_owned(),
                ],
                problems: Vec::new(),
            }
        );
        assert_eq!(
            gallery(&base(), &json!([])),
            Gallery {
                urls: Vec::new(),
                problems: Vec::new()
            }
        );
    }

    #[test]
    fn a_value_that_is_no_array_of_strings_is_an_empty_gallery_with_a_problem() {
        for stored in [
            json!(null),
            json!({ "0": "a.jpg" }),
            json!("a.jpg"),
            json!(3),
            json!(["a.jpg", 3]),
            json!(["a.jpg", null]),
            json!([["a.jpg"]]),
            json!([{ "name": "a.jpg" }]),
        ] {
            assert_eq!(
                gallery(&base(), &stored),
                Gallery {
                    urls: Vec::new(),
                    problems: vec![GalleryProblem::NotAnArrayOfStrings],
                },
                "{stored}"
            );
        }
    }

    #[test]
    fn an_entry_that_names_no_file_is_left_out_and_the_rest_keep_their_order() {
        assert_eq!(
            gallery(&base(), &json!(["", "a.jpg", "../b.jpg", "c.jpg", "d/"])),
            Gallery {
                urls: vec![
                    "http://localhost/storage/posts_images/a.jpg".to_owned(),
                    "http://localhost/storage/posts_images/c.jpg".to_owned(),
                ],
                problems: vec![
                    GalleryProblem::NoFile {
                        position: 0,
                        error: PathRuleError::Empty
                    },
                    GalleryProblem::NoFile {
                        position: 2,
                        error: PathRuleError::DotSegment
                    },
                    GalleryProblem::NoFile {
                        position: 4,
                        error: PathRuleError::EmptySegment
                    },
                ],
            }
        );
        // The warning names the entry and the rule, never the stored value.
        assert_eq!(
            GalleryProblem::NoFile {
                position: 2,
                error: PathRuleError::DotSegment
            }
            .to_string(),
            "gallery entry 2 names no file: a path segment is or starts with a dot"
        );
    }

    /// A gallery file name as uploads and legacy rows have them, or one that
    /// names no file.
    fn entry() -> impl Strategy<Value = String> {
        prop_oneof![
            4 => "[a-zA-Z0-9][a-zA-Z0-9 ._()éőű-]{0,20}",
            1 => proptest::sample::select(vec!["", ".", "..", "a/", "/a", ".a"])
                .prop_map(str::to_owned),
        ]
    }

    /// Any JSON value a column could hold, nested two levels.
    fn json_value() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::Bool),
            any::<i64>().prop_map(Value::from),
            "[a-z.]{0,8}".prop_map(Value::from),
        ];
        leaf.prop_recursive(2, 16, 4, |inner| {
            prop_oneof![
                proptest::collection::vec(inner.clone(), 0..4).prop_map(Value::Array),
                proptest::collection::btree_map("[a-z]{1,3}", inner, 0..3)
                    .prop_map(|map| Value::Object(map.into_iter().collect())),
            ]
        })
    }

    proptest! {
        #[test]
        fn every_entry_is_either_a_url_in_order_or_a_problem(
            entries in proptest::collection::vec(entry(), 0..8),
        ) {
            let base = base();
            let result = gallery(&base, &json!(entries));
            // Each entry ends up in exactly one place, in stored order.
            prop_assert_eq!(result.urls.len() + result.problems.len(), entries.len());
            let expected: Vec<String> = entries
                .iter()
                .filter_map(|name| {
                    entity_media_url(&base, EntityImageFolder::PostImages, name).ok()
                })
                .collect();
            prop_assert_eq!(&result.urls, &expected);
            for url in &result.urls {
                prop_assert!(url.starts_with("http://localhost/storage/posts_images/"));
                prop_assert!(!url.ends_with('/'), "never a directory URL: {}", url);
            }
            // An array of strings is read; the problems name its entries in
            // stored order.
            prop_assert!(!result.problems.contains(&GalleryProblem::NotAnArrayOfStrings));
            let positions: Vec<usize> = result
                .problems
                .iter()
                .filter_map(|problem| match problem {
                    GalleryProblem::NoFile { position, .. } => Some(*position),
                    GalleryProblem::NotAnArrayOfStrings => None,
                })
                .collect();
            prop_assert_eq!(positions.len(), result.problems.len());
            prop_assert!(positions.windows(2).all(|pair| pair[0] < pair[1]));
        }

        #[test]
        fn any_other_value_is_an_empty_gallery_or_its_strings(value in json_value()) {
            let result = gallery(&base(), &value);
            let strings = value
                .as_array()
                .is_some_and(|entries| entries.iter().all(Value::is_string));
            if strings {
                prop_assert!(!result.problems.contains(&GalleryProblem::NotAnArrayOfStrings));
            } else {
                prop_assert_eq!(
                    result,
                    Gallery { urls: Vec::new(), problems: vec![GalleryProblem::NotAnArrayOfStrings] }
                );
            }
        }

        #[test]
        fn a_non_empty_description_is_kept_byte_for_byte(text in any::<String>()) {
            let kept = public_description(Some(&text));
            if text.is_empty() {
                prop_assert_eq!(kept, None);
            } else {
                prop_assert_eq!(kept, Some(text.as_str()));
            }
        }
    }
}
