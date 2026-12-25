//! The home page's partner banners as the public read API lists them
//! (public-api.md §6.12, §7.15; ADR 0019 §5, ADR 0082; parity NEW-02).
//!
//! `models::banners::Model::live_public_banners` reads the banners that the
//! site shows, and is the one place that says which those are: not in the
//! trash, and with the `visible` flag (§3). [`public_banners`] makes the
//! answer of them:
//!
//! - **The order** is the editors': by position, then by id. The live
//!   positions are unique (`banners_live_position`) and dense (ADR 0082), but
//!   the answer relies on neither: a gap changes nothing, and two banners at
//!   one position go by their ids, as the public menu's siblings do
//!   (`super::public_menu`).
//! - **The image is an absolute URL** (`super::public_media::media_url`,
//!   §2.3), made of the stored path of the media-library file, `uploads/`
//!   included. A path that names no file of the library
//!   (`super::library_refs::stored_file`), such as a folder that ends in a
//!   `/`, has none: the banner is left out and reported, because `image` is
//!   never `null` (§6.12). It is the rule by which the admin shows a banner's
//!   image as missing. Whether the file is on the volume is not asked, as for
//!   every other image (DEC-5d).
//! - **The alternative text is never empty.** Every save requires one
//!   (`super::banners::BannerInput::check`), but the column is only
//!   `NOT NULL`, so SQL by hand could store an empty text or one of white
//!   space. A link whose only content is an image without a text has no name
//!   for a screen reader, so such a banner is left out and reported.
//! - **A link must have one of the two forms that a save accepts**
//!   ([`super::banners::is_link`], the save's own check of the form, so the
//!   two cannot drift). The table has no CHECK on the form, so a row written
//!   by hand could hold a `javascript:` address, which the site would put
//!   into an `href`. Such a banner is left out and reported, as the public
//!   menu leaves out an item with such a link.
//! - **Everything else goes out as it is stored**, a height of `None`
//!   included. The lengths that a save limits
//!   (`super::banners::ALT_MAX_CHARS`, `super::banners::LINK_MAX_CHARS`) are
//!   not checked again: a longer text of a row written by hand is no danger
//!   to the site.
//!
//! What is left out because the stored row is wrong, not because an editor
//! hid it, is in [`PublicBanners::left_out`], for the caller to log. A row
//! that the CHECKs of the table refuse, an image outside `uploads/` or a
//! height out of range, is a [`BrokenBanner`]: the table is not the one that
//! the migrations made, so the caller answers an error instead of a guess.

use super::{
    banners::{HEIGHT_MAX, HEIGHT_MIN, is_link},
    base_url::BaseUrl,
    input::trim,
    library_refs::stored_file,
    media_paths::UPLOADS,
    public_media::media_url,
};

/// A visible banner as the table holds it, without the flag and the audit
/// columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredBanner {
    /// `banners.id`.
    pub id: i64,
    /// `banners.image`: the file's path in the media library.
    pub image: String,
    /// `banners.alt`.
    pub alt: String,
    /// `banners.link`.
    pub link: String,
    /// `banners.height`; `None` for the image's natural height.
    pub height: Option<i32>,
    /// `banners.position`.
    pub position: i32,
}

/// A banner that the public API lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicBanner {
    /// The banner's id.
    pub id: i64,
    /// The absolute URL of the image.
    pub image: String,
    /// The alternative text of the image, as stored, never empty.
    pub alt: String,
    /// The link, as stored: a path of the public site or an absolute `http`
    /// or `https` address.
    pub link: String,
    /// The display height in CSS pixels, [`HEIGHT_MIN`] to [`HEIGHT_MAX`];
    /// `None` for the image's natural height.
    pub height: Option<i32>,
}

/// Why a visible banner is not listed although no editor hid it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LeftOutReason {
    /// The stored image names no file of the media library.
    UnusableImage,
    /// The stored alternative text is empty, or white space alone.
    EmptyAlt,
    /// The stored link has neither of the two forms that a save accepts.
    UnusableLink,
}

impl LeftOutReason {
    /// The reason's fixed name, for the log.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnusableImage => "unusable_image",
            Self::EmptyAlt => "empty_alt",
            Self::UnusableLink => "unusable_link",
        }
    }
}

/// A visible banner that is not listed because its row is wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeftOut {
    /// The banner's id.
    pub id: i64,
    /// What is wrong with it: the first reason in the order of the fields.
    pub reason: LeftOutReason,
}

/// The public banners ([`public_banners`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PublicBanners {
    /// The banners in the order to show them.
    pub banners: Vec<PublicBanner>,
    /// The banners that are not listed because their rows are wrong, in the
    /// same order.
    pub left_out: Vec<LeftOut>,
}

/// A stored banner that the CHECKs of the `banners` table refuse. The
/// messages name the row, never its texts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BrokenBanner {
    /// The image is no path below `uploads/`.
    #[error(
        "banner {id} has an image outside uploads/, which the banners_image_in_uploads CHECK \
         refuses"
    )]
    ImageOutsideUploads {
        /// The banner's id.
        id: i64,
    },
    /// The height is not [`HEIGHT_MIN`] to [`HEIGHT_MAX`].
    #[error("banner {id} has the height {height}, which the banners_height_in_range CHECK refuses")]
    HeightOutOfRange {
        /// The banner's id.
        id: i64,
        /// The stored height.
        height: i32,
    },
}

/// The banners that the public API lists, in their order (the module
/// documentation has the rules).
///
/// - `base`: `media.public_base_url`, which the image URLs start with.
/// - `stored`: the visible banners, in any order.
///
/// # Errors
///
/// The [`BrokenBanner`] of the first banner, in the answer's order, that the
/// table's CHECKs refuse.
pub fn public_banners(
    base: &BaseUrl,
    mut stored: Vec<StoredBanner>,
) -> Result<PublicBanners, BrokenBanner> {
    // The one expression of the order (public-api.md §7.15).
    stored.sort_by_key(|banner| (banner.position, banner.id));
    let mut public = PublicBanners::default();
    for banner in stored {
        check_constraints(&banner)?;
        let id = banner.id;
        match listed(base, banner) {
            Ok(banner) => public.banners.push(banner),
            Err(reason) => public.left_out.push(LeftOut { id, reason }),
        }
    }
    Ok(public)
}

/// Refuses a banner that the CHECKs of the table would not have stored.
///
/// - `banner`: the stored banner.
///
/// # Errors
///
/// The [`BrokenBanner`] of the first CHECK that refuses it.
fn check_constraints(banner: &StoredBanner) -> Result<(), BrokenBanner> {
    let id = banner.id;
    // As the CHECK writes it, `image LIKE 'uploads/%'`.
    let in_uploads = banner
        .image
        .strip_prefix(UPLOADS)
        .is_some_and(|rest| rest.starts_with('/'));
    if !in_uploads {
        return Err(BrokenBanner::ImageOutsideUploads { id });
    }
    match banner.height {
        Some(height) if !(HEIGHT_MIN..=HEIGHT_MAX).contains(&i64::from(height)) => {
            Err(BrokenBanner::HeightOutOfRange { id, height })
        }
        _ => Ok(()),
    }
}

/// The banner as the public API lists it.
///
/// - `base`: `media.public_base_url`.
/// - `banner`: a stored banner that the table's CHECKs accept.
///
/// # Errors
///
/// The [`LeftOutReason`] of a banner that is not listed.
fn listed(base: &BaseUrl, banner: StoredBanner) -> Result<PublicBanner, LeftOutReason> {
    let StoredBanner {
        id,
        image,
        alt,
        link,
        height,
        position: _,
    } = banner;
    let image = stored_file(&image)
        .and_then(|file| media_url(base, file.as_str()).ok())
        .ok_or(LeftOutReason::UnusableImage)?;
    if trim(&alt).is_empty() {
        return Err(LeftOutReason::EmptyAlt);
    }
    if !is_link(&link) {
        return Err(LeftOutReason::UnusableLink);
    }
    Ok(PublicBanner {
        id,
        image,
        alt,
        link,
        height,
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::domain::{
        banners::{ALT_MAX_CHARS, LINK_MAX_CHARS, check_link},
        library_refs::{file_src, library_image},
        tree::{Sibling, sibling_order},
    };

    /// The base of the examples of public-api.md §2.3 and §6.12.
    fn base() -> BaseUrl {
        BaseUrl::parse("https://media.example.org/storage").expect("a canonical base")
    }

    /// A stored banner at `position` whose every value a save would store.
    fn stored(id: i64, position: i32) -> StoredBanner {
        StoredBanner {
            id,
            image: format!("uploads/partnerek/{id}.png"),
            alt: format!("Partner {id}"),
            link: format!("/pages/partner-{id}"),
            height: None,
            position,
        }
    }

    /// The answer of `rows`, none of which is broken.
    fn public(rows: Vec<StoredBanner>) -> PublicBanners {
        public_banners(&base(), rows).expect("no broken banner")
    }

    /// The ids of the listed banners, in order.
    fn ids(public: &PublicBanners) -> Vec<i64> {
        public.banners.iter().map(|banner| banner.id).collect()
    }

    /// The answer in which the banner 3 alone is left out for `reason`.
    fn only_left_out(reason: LeftOutReason) -> PublicBanners {
        PublicBanners {
            banners: vec![],
            left_out: vec![LeftOut { id: 3, reason }],
        }
    }

    #[test]
    fn the_banners_go_by_position_whatever_their_ids_and_the_gaps() {
        let rows = vec![stored(2, 7), stored(1, 3), stored(4, 0), stored(3, 40)];
        assert_eq!(ids(&public(rows)), [4, 1, 2, 3]);
    }

    #[test]
    fn two_banners_at_one_position_go_by_their_ids() {
        let rows = vec![stored(9, 1), stored(5, 1), stored(7, 0), stored(6, 1)];
        assert_eq!(ids(&public(rows)), [7, 5, 6, 9]);
    }

    #[test]
    fn a_banner_is_listed_with_the_url_of_its_image_and_the_rest_as_stored() {
        // Every segment is encoded for itself, and neither the text nor the
        // link is touched: the site shows the text as text.
        let row = StoredBanner {
            id: 7,
            image: "uploads/régi képek/Logó (új) #1.PNG".to_owned(),
            alt: " <b>Próba</b> & \"Társa\" ".to_owned(),
            link: "HTTPS://example.org/a?b=1&c=<2>".to_owned(),
            height: Some(120),
            position: 4,
        };
        assert_eq!(
            public(vec![row.clone()]),
            PublicBanners {
                banners: vec![PublicBanner {
                    id: 7,
                    image: "https://media.example.org/storage/uploads/r%C3%A9gi%20k%C3%A9pek/\
                            Log%C3%B3%20%28%C3%BAj%29%20%231.PNG"
                        .to_owned(),
                    alt: row.alt,
                    link: row.link,
                    height: Some(120),
                }],
                left_out: vec![],
            }
        );
        assert_eq!(public(vec![]), PublicBanners::default());
    }

    #[test]
    fn an_image_that_names_no_file_of_the_library_leaves_the_banner_out() {
        let with_image = |image: &str| {
            public(vec![StoredBanner {
                image: image.to_owned(),
                ..stored(3, 0)
            }])
        };
        // An existing file of any kind and any folder has an address, also
        // one whose name no save would accept as an image.
        for image in ["uploads/a.png", "uploads/a/b/c.webp", "uploads/logo.svg"] {
            assert_eq!(ids(&with_image(image)), [3], "{image}");
        }
        for image in [
            "uploads/",
            "uploads/partnerek/",
            "uploads//a.png",
            "uploads/../a.png",
            "uploads/.rejtett.png",
            "uploads/a%2Fb.png",
            "uploads/a\\b.png",
        ] {
            assert_eq!(
                with_image(image),
                only_left_out(LeftOutReason::UnusableImage),
                "{image}"
            );
            // The admin shows the image of the same row as missing.
            assert_eq!(file_src(image), None, "{image}");
        }
        assert_eq!(LeftOutReason::UnusableImage.as_str(), "unusable_image");
    }

    #[test]
    fn an_alternative_text_without_a_character_to_read_leaves_the_banner_out() {
        for alt in ["", " ", "\n\t", "\u{a0}\u{feff}"] {
            let row = StoredBanner {
                alt: alt.to_owned(),
                ..stored(3, 0)
            };
            assert_eq!(
                public(vec![row]),
                only_left_out(LeftOutReason::EmptyAlt),
                "{alt:?}"
            );
        }
        assert_eq!(LeftOutReason::EmptyAlt.as_str(), "empty_alt");
    }

    #[test]
    fn a_link_of_neither_form_leaves_the_banner_out() {
        let with_link = |link: &str| {
            public(vec![StoredBanner {
                link: link.to_owned(),
                ..stored(3, 0)
            }])
        };
        for link in ["/", "/pages/partner?a=1#b", "http://example.org"] {
            assert_eq!(with_link(link).banners[0].link, link);
        }
        for link in [
            "",
            " ",
            " /a",
            "/két szó",
            "//example.org/a",
            "/\\example.org",
            "www.example.org",
            "javascript:alert(1)",
            "mailto:iroda@example.test",
        ] {
            assert_eq!(
                with_link(link),
                only_left_out(LeftOutReason::UnusableLink),
                "{link:?}"
            );
        }
        assert_eq!(LeftOutReason::UnusableLink.as_str(), "unusable_link");
    }

    #[test]
    fn a_banner_with_several_faults_is_reported_for_the_first_field() {
        // The reason is the log line's and a part of the once-log's key, so
        // it is fixed by the order of the fields: image, text, link.
        let every_fault = StoredBanner {
            image: "uploads/partnerek/".to_owned(),
            alt: String::new(),
            link: "javascript:alert(1)".to_owned(),
            ..stored(3, 0)
        };
        let good = stored(3, 0);
        let image_mended = StoredBanner {
            image: good.image,
            ..every_fault.clone()
        };
        let link_alone = StoredBanner {
            alt: good.alt,
            ..image_mended.clone()
        };
        for (row, reason) in [
            (every_fault, LeftOutReason::UnusableImage),
            (image_mended, LeftOutReason::EmptyAlt),
            (link_alone, LeftOutReason::UnusableLink),
        ] {
            assert_eq!(public(vec![row]), only_left_out(reason), "{reason:?}");
        }
    }

    #[test]
    fn a_text_or_a_link_longer_than_a_save_takes_goes_out_as_stored() {
        let row = StoredBanner {
            alt: "é".repeat(ALT_MAX_CHARS + 1),
            link: format!("/{}", "a".repeat(LINK_MAX_CHARS)),
            ..stored(3, 0)
        };
        assert!(check_link(&row.link).is_err(), "a save refuses the length");
        assert_eq!(
            public(vec![row.clone()]),
            PublicBanners {
                banners: vec![PublicBanner {
                    id: 3,
                    image: "https://media.example.org/storage/uploads/partnerek/3.png".to_owned(),
                    alt: row.alt,
                    link: row.link,
                    height: None,
                }],
                left_out: vec![],
            }
        );
    }

    #[test]
    fn a_wrong_banner_leaves_the_others_in_their_places() {
        let wrong = StoredBanner {
            link: "javascript:alert(1)".to_owned(),
            ..stored(3, 1)
        };
        let answer = public(vec![stored(1, 2), wrong, stored(2, 0)]);
        assert_eq!(ids(&answer), [2, 1]);
        assert_eq!(
            answer.left_out,
            [LeftOut {
                id: 3,
                reason: LeftOutReason::UnusableLink,
            }]
        );
    }

    #[test]
    fn a_row_that_the_checks_refuse_is_an_error_that_names_the_row_and_the_check() {
        let error = |row: StoredBanner| {
            public_banners(&base(), vec![stored(1, 0), row]).expect_err("a broken banner")
        };
        for image in ["", "uploads", "uploadsx/a.png", "/uploads/a.png", "a.png"] {
            let broken = error(StoredBanner {
                image: image.to_owned(),
                ..stored(2, 1)
            });
            assert_eq!(
                broken,
                BrokenBanner::ImageOutsideUploads { id: 2 },
                "{image:?}"
            );
            assert_eq!(
                broken.to_string(),
                "banner 2 has an image outside uploads/, which the banners_image_in_uploads \
                 CHECK refuses"
            );
        }
        for height in [i32::MIN, -1, 0, 1001, i32::MAX] {
            let broken = error(StoredBanner {
                height: Some(height),
                ..stored(2, 1)
            });
            assert_eq!(broken, BrokenBanner::HeightOutOfRange { id: 2, height });
            assert_eq!(
                broken.to_string(),
                format!(
                    "banner 2 has the height {height}, which the banners_height_in_range CHECK \
                     refuses"
                )
            );
        }
        for height in [1, 1000] {
            let row = StoredBanner {
                height: Some(height),
                ..stored(2, 1)
            };
            assert_eq!(public(vec![row]).banners[0].height, Some(height));
        }
    }

    proptest! {
        /// Whatever the rows and their order, each is listed or reported,
        /// each group is in the one order of §7.15, which is the admin's, and
        /// what is listed can be shown.
        #[test]
        fn every_banner_is_listed_in_the_order_or_reported(
            rows in proptest::collection::btree_map(
                1_i64..500,
                (
                    // Few positions, so that many banners share one.
                    -3_i32..4,
                    prop_oneof!["[a-zé ./]{0,8}", ".{0,8}"],
                    prop_oneof!["[ a-z]{0,3}", ".{0,8}"],
                    prop_oneof!["/[a-z]{0,5}", ".{0,8}", "https://[a-z]{1,5}"],
                ),
                0..30,
            ).prop_map(|rows| rows.into_iter().collect::<Vec<_>>()).prop_shuffle(),
        ) {
            let input: Vec<StoredBanner> = rows
                .into_iter()
                .map(|(id, (position, file, alt, link))| StoredBanner {
                    image: format!("uploads/{file}"),
                    alt,
                    link,
                    ..stored(id, position)
                })
                .collect();
            let siblings: Vec<Sibling<i64>> = input
                .iter()
                .map(|row| Sibling { id: row.id, position: row.position })
                .collect();
            let answer = public(input);

            let left_out: Vec<i64> = answer.left_out.iter().map(|left| left.id).collect();
            let (expected_out, expected_in): (Vec<i64>, Vec<i64>) = sibling_order(&siblings)
                .into_iter()
                .partition(|id| left_out.contains(id));
            prop_assert_eq!(ids(&answer), expected_in);
            prop_assert_eq!(left_out, expected_out);
            for banner in &answer.banners {
                prop_assert!(
                    banner.image.starts_with("https://media.example.org/storage/uploads/"),
                    "{:?}", banner
                );
                prop_assert!(
                    banner.image.is_ascii() && !banner.image.contains(' '),
                    "{:?}", banner
                );
                prop_assert!(!trim(&banner.alt).is_empty(), "{:?}", banner);
                prop_assert!(is_link(&banner.link), "{:?}", banner);
            }
        }

        /// An image that a save stores always has a URL, the admin's address
        /// of the same file behind the public base.
        #[test]
        fn every_image_that_a_save_accepts_has_a_url(
            folders in proptest::collection::vec("[a-zA-Z0-9áéőű ()#?%_-]{1,20}", 0..4),
            name in "[a-zA-Z0-9áéőű #()_-]{1,30}",
        ) {
            let mut path = "uploads".to_owned();
            for folder in folders {
                path.push('/');
                path.push_str(&folder);
            }
            let path = format!("{path}/{name}.png");
            prop_assume!(library_image("image", &path).is_ok());
            let answer = public(vec![StoredBanner { image: path.clone(), ..stored(3, 0) }]);
            let admin = file_src(&path).expect("the admin's address");
            prop_assert_eq!(
                &answer.banners[0].image,
                &format!("https://media.example.org{admin}")
            );
        }
    }
}
